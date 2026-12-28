//! Files AI tools download: only while the owner allows it, and only from the sites they've listed.
//!
//! What may be fetched is decided in `drift_mcp::downloads`, the same on every system. The owner's
//! switch and list are kept in a file of their own, apart from the other settings, on this computer only.
//!
//! A tool never gives an address. It clicks something in a tab it may use, and for a short while
//! after, the first file that sets off is caught before the page gets it. This is the Windows host's
//! fetch.rs, with one difference that matters: WebKitGTK doesn't say which address it connected to.
//! So Drift goes for the file itself, with the library the engine uses, one address at a time. Where a
//! name leads is looked at before anything is sent there, and again on the connection that's made: what
//! answers is what was looked at. Nothing of this goes through a proxy, which would hide that.
//!
//! The tab's sign-ins go along the way a browser sends them. They're asked of the engine afresh for each
//! address on the way, for that address alone, and are never written down.
//!
//! WebKitGTK doesn't say either which part of a page wants to go somewhere. tools_guard.js finds that
//! out from inside the page. Where it can't, a file is only taken from an address the owner has allowed
//! already, and the tool is told.

use crate::app::{self, after, emit, from_worker, later};
use crate::{agents, bridge, jars, log, peek, secure, util, view};
use agents::Done;
use drift_mcp::address;
use drift_mcp::downloads::{Asked, MOST, Rules, SHORTCUT, Step, beside, on, public, turned_down};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use serde_json::{Value, json};
use soup::prelude::*;
use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::io::{Read, Write};
use std::net::{IpAddr, ToSocketAddrs, UdpSocket};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};
use webkit::prelude::*;

/// The file the owner's rules are kept in.
const KEPT: &str = "ai-downloads";

thread_local! {
    static RULES: RefCell<Option<Rules>> = const { RefCell::new(None) };
}

fn rules<T>(act: impl FnOnce(&mut Rules) -> T) -> T {
    RULES.with(|rules| act(rules.borrow_mut().get_or_insert_with(|| Rules::from(&bridge::stored(KEPT)))))
}

/// The rules, for the interface and Settings to show.
pub fn shown() -> Value {
    rules(|rules| rules.kept())
}

fn keep() {
    bridge::save(KEPT, &shown());
    agents::tell();
}

/// The owner changed something in Settings. `Err` says what was wrong with it.
pub fn change(what: &Value) -> Result<(), &'static str> {
    rules(|rules| rules.change(what))?;
    log!("ai downloads: the owner changed the rules");
    keep();
    // One under way that's no longer allowed goes no further.
    let site = job(|job| job.site.clone());
    if site.is_some_and(|site| !rules(|rules| rules.on && rules.sites.iter().any(|listed| listed.host == site))) {
        job(|job| job.stopped = true);
        finish(Err("The owner stopped it: this site's files aren't allowed any more.".into()));
    }
    Ok(())
}

/// The owner's answer about an address a site's files come from.
pub fn answer(site: &str, from: &str, yes: bool) {
    if rules(|rules| rules.answer(site, from, yes)) {
        keep();
    }
}

// ---------------------------------------------------------------------------------------------
// One file on its way
// ---------------------------------------------------------------------------------------------

/// How long a tool's call waits before it's told how far the file is.
const WAIT: u64 = 55_000;
/// How long after the click a file has to set off.
const PERMIT: u64 = 30_000;
/// How long a file may go with hardly any of it coming before it's given up.
const STUCK: Duration = Duration::from_secs(90);
/// Less than this many bytes in that time counts as hardly any.
const LITTLE: i64 = 100_000;
/// The longest one file may take in all, however steadily it comes: others wait for it.
const LONGEST: Duration = Duration::from_secs(2 * 60 * 60);
/// How long a site may take to answer, or to send anything more, in seconds.
const PATIENCE: u32 = 60;
/// How long how one ended is kept for the tool to ask, and of how many.
const OVER_KEPT: Duration = Duration::from_secs(10 * 60);
const OVER_MOST: usize = 8;
/// How often the interface is told how far a file has got.
const EVERY: Duration = Duration::from_millis(300);
/// The most addresses one file may lead through.
const HOPS: u32 = 20;
/// What a file goes by in the list of downloads starts with this.
pub const MARK: &str = "ai";
/// The folder they end up in, within the owner's own.
const FOLDER: &str = "AI downloads";
/// Where one is while it isn't whole.
const ARRIVING: &str = ".arriving";

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// Getting ready to click.
    Ready,
    /// The click is being made: the next file is the one.
    Pressed,
    /// It has been caught, and is asked for apart from the page.
    Asking,
    /// It's coming in.
    Coming,
}

struct Job {
    number: u64,
    connection: u64,
    by: String,
    short: String,
    tab: String,
    selector: String,
    /// Which sign-ins the tab uses.
    jar: String,
    /// The site on the owner's list, and the page there that it was started from.
    site: String,
    page: String,
    stage: Stage,
    /// The page is drawn, and kept awake, until the file has set off.
    held: bool,
    /// Nothing says which part of the page wanted this file.
    unsure: bool,
    /// Something has gone to another site since the click: a frame of that site's may have been here.
    strangers: bool,
    /// Where it's being asked for now, how many there have been, and what the site calls it.
    url: String,
    hops: u32,
    kind: String,
    /// Which page sent for it, as the page would have said, and whether every address so far was one of
    /// that page's own site: some sign-ins only go along then.
    from: String,
    alike: bool,
    /// Stops the thread that goes for it.
    stop: gio::Cancellable,
    /// The owner stopped it.
    stopped: bool,
    /// One the page made comes as a download of the engine's instead: it's in the page already, so
    /// there's nowhere to go for it.
    download: Option<webkit::Download>,
    name: String,
    part: PathBuf,
    folder: PathBuf,
    got: i64,
    total: i64,
    since: Instant,
    /// When it last got anywhere, and how much there was then.
    moved: Instant,
    marked: i64,
    waiter: Option<Done>,
    /// Counts the calls that have waited, so a wait that ran out can't end a later one.
    turn: u64,
}

impl Job {
    /// This much of the file is here.
    fn came(&mut self, got: i64) {
        self.got = got;
        if got - self.marked >= LITTLE {
            (self.marked, self.moved) = (got, Instant::now());
        }
    }
}

/// How one ended when nobody was waiting to hear: kept for the next call that asks.
struct Over {
    connection: u64,
    tab: String,
    selector: String,
    page: String,
    at: Instant,
    result: Result<Value, String>,
}

thread_local! {
    static JOB: RefCell<Option<Job>> = const { RefCell::new(None) };
    static OVER: RefCell<Vec<Over>> = const { RefCell::new(Vec::new()) };
    static MADE: Cell<u64> = const { Cell::new(0) };
}

fn job<T>(act: impl FnOnce(&mut Job) -> T) -> Option<T> {
    JOB.with(|job| job.borrow_mut().as_mut().map(act))
}

/// Whether this is still the file that's on its way, for what's heard back later.
fn still(number: u64) -> bool {
    job(|job| job.number == number).unwrap_or(false)
}

/// Where a tab is.
fn place_of(id: &str) -> String {
    app::sheet(id).map(|sheet| view::address(&sheet)).unwrap_or_default()
}

/// A tool's call: clicks `selector` in a tab it may use and fetches the file that sets off, or waits on
/// for one it asked for before.
pub fn start(connection: u64, by: String, short: &str, id: &str, selector: &str, done: Done) {
    let same = |other: (u64, &str, &str)| other == (connection, id, selector);
    let at = place_of(id);
    let over = OVER.with(|over| {
        let mut over = over.borrow_mut();
        over.retain(|over| over.at.elapsed() < OVER_KEPT);
        let found = over.iter().position(|over| over.page == at && same((over.connection, &over.tab, &over.selector)));
        found.map(|found| over.remove(found))
    });
    if let Some(over) = over {
        return done(over.result);
    }
    match job(|job| same((job.connection, &job.tab, &job.selector))) {
        Some(true) => return wait(done),
        Some(false) => return done(Err("Another file is on its way, and Drift fetches one at a time for AI tools. Try again once it's here.".into())),
        None => {}
    }
    if !rules(|rules| rules.on) {
        return done(Err("The owner hasn't let AI tools download files. It's in Drift's Settings, under AI tools: only they can turn it on.".into()));
    }
    let Some(site) = rules(|rules| on(&rules.sites, &at).map(|site| site.host.clone())) else {
        return done(Err(format!("The site {short} is on isn't on the owner's list of sites to download from. Only they can add it, in Drift's Settings, under AI tools.")));
    };
    if secure::let_past(&at) {
        return done(Err(DOUBTFUL.into()));
    }
    let folder = match folder() {
        Ok(folder) => folder,
        Err(why) => return done(Err(why)),
    };
    let number = MADE.get() + 1;
    MADE.set(number);
    peek::hold(id);
    let made = Job {
        number,
        connection,
        by,
        short: short.into(),
        tab: id.into(),
        selector: selector.into(),
        jar: jars::of(id),
        site,
        page: at,
        stage: Stage::Ready,
        held: true,
        unsure: false,
        strangers: false,
        url: String::new(),
        hops: 0,
        kind: String::new(),
        from: String::new(),
        alike: true,
        stop: gio::Cancellable::new(),
        stopped: false,
        download: None,
        name: String::new(),
        part: PathBuf::new(),
        folder,
        got: 0,
        total: 0,
        since: Instant::now(),
        moved: Instant::now(),
        marked: 0,
        waiter: None,
        turn: 0,
    };
    JOB.with(|job| *job.borrow_mut() = Some(made));
    agents::began(connection, id);
    wait(done);
    log!("ai downloads: {number} gets ready in {id}");
    agents::click(short, id, selector, Some(number), Box::new(move |clicked| {
        // A click that did nothing yet is waited on. One that couldn't be made is the end.
        if let Err(why) = clicked
            && job(|job| job.number == number && matches!(job.stage, Stage::Ready | Stage::Pressed)).unwrap_or(false)
        {
            end(number, Err(why));
        }
    }));
}

const DOUBTFUL: &str = "Drift doesn't download from this site: its connection can't be trusted, and the owner only let that past to look at it.";

/// The click for a file is about to be made. What set off before this is the page's own doing. Gives the
/// site the page has to be on as it's clicked, or nothing if it may not be.
pub fn pressing(number: u64) -> Option<String> {
    let at = place_of(&job(|job| (job.number == number && job.stage == Stage::Ready).then(|| job.tab.clone())).flatten()?);
    let doubtful = secure::let_past(&at);
    let there = job(|job| {
        let there = !doubtful && rules(|rules| on(&rules.sites, &at).is_some_and(|site| site.host == job.site));
        if there {
            (job.page, job.stage) = (at.clone(), Stage::Pressed);
        }
        there
    });
    if there != Some(true) {
        finish(Err(if doubtful { DOUBTFUL } else { "The page went to another site before the click." }.into()));
        return None;
    }
    after(PERMIT, move || {
        if job(|job| job.number == number && job.stage == Stage::Pressed).unwrap_or(false) {
            end(number, Err(format!("No file set off within {} seconds of the click. Read the page again: it may have opened something to choose from. A sign-in, a payment or terms to agree to are for the person you're working for.", PERMIT / 1000)));
        }
    });
    Some(address::site(&at))
}

/// Has a call wait for the file, but not for ever.
fn wait(done: Done) {
    let Some((number, turn, before)) = job(|job| {
        job.turn += 1;
        (job.number, job.turn, job.waiter.replace(done))
    }) else {
        return;
    };
    if let Some(before) = before {
        before(Err("Another call is waiting for this file now.".into()));
    }
    after(WAIT, move || {
        let waiter = job(|job| if job.number == number && job.turn == turn { job.waiter.take().map(|waiter| (waiter, job.got, job.total, job.short.clone())) } else { None }).flatten();
        if let Some((waiter, got, total, short)) = waiter {
            let far = if total > 0 { format!("{got} of {total} bytes are here") } else { format!("{got} bytes are here") };
            waiter(Ok(json!({ "text": format!("The file from {short} is still on its way: {far}. Call download again with the same tab and selector to keep waiting for it.") })));
        }
    });
}

/// Ends a file by its number, if it's still the one.
fn end(number: u64, result: Result<Value, String>) {
    if still(number) {
        finish(result);
    }
}

/// It's over, one way or the other: nothing of it is left but the file, if there is one.
fn finish(result: Result<Value, String>) {
    let Some(mut job) = JOB.with(|job| job.borrow_mut().take()) else { return };
    let tab = loose(&mut job);
    log!("ai downloads: {} ended: {}", job.number, result.as_ref().map_or_else(|why| why.as_str(), |_| "saved"));
    tab.let_go();
    job.stop.cancel();
    let download = job.download.take();
    if job.stage == Stage::Coming && result.is_err() {
        if let Some(download) = download {
            download.cancel();
        }
        tell(&job, if job.stopped { "stopped" } else { "failed" }, &job.part);
        sweep(&job.folder);
    }
    match job.waiter.take() {
        Some(waiter) => waiter(result),
        None => {
            // Where the page is by now: the click may have changed the end of its address.
            let page = Some(place_of(&job.tab)).filter(|page| !page.is_empty()).unwrap_or_else(|| job.page.clone());
            let mut over = OVER.with(|over| over.take());
            if over.len() >= OVER_MOST {
                over.remove(0);
            }
            over.push(Over { connection: job.connection, tab: job.tab.clone(), selector: job.selector.clone(), page, at: Instant::now(), result });
            OVER.with(|kept| kept.replace(over));
        }
    }
}

/// What a file has of the tab it was started in, taken from it to be let go of outside [`job`]: what
/// that touches may ask about the file.
struct Loose {
    tab: String,
    connection: u64,
    held: bool,
}

fn loose(job: &mut Job) -> Loose {
    Loose { tab: job.tab.clone(), connection: job.connection, held: std::mem::take(&mut job.held) }
}

impl Loose {
    fn let_go(self) {
        if self.held {
            peek::release(&self.tab);
            agents::ended(self.connection, &self.tab);
        }
    }
}

/// The owner stops one, by what it goes by in their list.
pub fn stop(name: &str) -> bool {
    let theirs = job(|job| {
        job.stopped |= called(job.number) == name;
        called(job.number) == name
    }) == Some(true);
    if theirs {
        finish(Err("The owner stopped the download.".into()));
    }
    theirs
}

/// The tool has gone. What it was fetching stops, and what it hadn't heard is forgotten.
pub fn gone(connection: u64) {
    OVER.with(|over| over.borrow_mut().retain(|over| over.connection != connection));
    if job(|job| job.connection == connection).unwrap_or(false) {
        hush();
        finish(Err("The tool went.".into()));
    }
}

/// The page was clicked for a file that hasn't set off, and the tool won't have it any more. The owner
/// may be keeping the tab: what the click began doesn't become a download of theirs.
fn hush() {
    if let Some(sheet) = job(|job| (job.stage == Stage::Pressed).then(|| job.tab.clone())).flatten().and_then(|tab| app::sheet(&tab)) {
        sheet.stop_loading();
    }
}

/// A tab has closed, or is the owner's now. A file that has set off comes all the same.
pub fn closed(id: &str) {
    if job(|job| job.tab == id) == Some(true) {
        hush();
    }
    given_back(id);
}

/// A tab that was shared is the owner's alone again. Its page goes on with what it was at: nothing it has
/// begun becomes a download of theirs, since a tool has used it.
pub fn given_back(id: &str) {
    OVER.with(|over| over.borrow_mut().retain(|over| over.tab != id));
    if job(|job| job.tab == id && matches!(job.stage, Stage::Ready | Stage::Pressed)).unwrap_or(false) {
        finish(Err("The tab closed, or was taken back, before a file set off.".into()));
    }
}

/// The window is going, and everything with it.
pub fn ending() {
    finish(Err("Drift closed.".into()));
}

// ---------------------------------------------------------------------------------------------
// Catching it, in the tool's tab
// ---------------------------------------------------------------------------------------------

/// Whether a file is being waited for in a tab, which has just been clicked for it.
fn waiting_in(id: &str) -> Option<u64> {
    job(|job| (job.tab == id && job.stage == Stage::Pressed).then_some(job.number)).flatten()
}

/// Whether a tool has clicked for a file in a tab, and it hasn't set off yet.
pub fn expects(id: &str) -> bool {
    waiting_in(id).is_some()
}

/// The page, or a frame in it, is about to go somewhere or to open a window. True if that waits until
/// it's known which part of the page it is, and is then either the file or let go on.
pub fn caught(id: &str, decision: &webkit::PolicyDecision, kind: webkit::PolicyDecisionType, action: &webkit::NavigationAction) -> bool {
    let Some(number) = waiting_in(id) else { return false };
    let Some(request) = action.request() else { return false };
    let url = request.uri().unwrap_or_default().to_string();
    let window = kind == webkit::PolicyDecisionType::NewWindowAction;
    job(|job| job.strangers |= !window && address::site(&url) != address::site(&job.page));
    // Where something is sent on to began before this.
    if !address::web(&url) || url.starts_with("about:") || action.is_redirect() {
        return false;
    }
    let verb = request.http_method().map_or_else(|| "GET".to_string(), |verb| verb.to_string());
    // The engine may have written which page it was, as far as the page lets that be known.
    let from = request.http_headers().and_then(|headers| headers.one("Referer")).map(|from| from.to_string()).unwrap_or_default();
    let (id, decision) = (id.to_string(), decision.clone());
    let held = app::Parcel::new(decision);
    whose(number, &id.clone(), &url.clone(), window, move |whose| {
        let decision = held.into_inner();
        match whose.filter(|_| still(number)) {
            Some(sure) => {
                decision.ignore();
                catch(number, &url, &verb, &from, sure);
            }
            // The tool may not use the tab any more: what the click began doesn't go on as the owner's.
            None if !agents::uses(&id) || agents::leaving(&id) => decision.ignore(),
            // As it would have gone without the click.
            None => {
                if !view::decided(&id, &decision, kind) {
                    decision.use_();
                }
            }
        }
    });
    true
}

/// Finds out whether a part of the page that may start the file is behind what's going to `url`: true if
/// it is, false if nothing says so, and nothing if it isn't, or if it can't be told and `url` isn't one
/// the owner has allowed. A page can make up any address, and an advertisement's isn't put to the owner.
fn whose(number: u64, id: &str, url: &str, window: bool, then: impl FnOnce(Option<bool>) + 'static) {
    let address = url.to_string();
    agents::set_off(id, url, window, move |whose| {
        let (site, strangers) = job(|job| (job.number == number && job.stage == Stage::Pressed).then(|| (job.site.clone(), job.strangers))).flatten().unwrap_or_default();
        let allowed = step(&site, &address) == Step::Go;
        then(match whose.as_deref() {
            Ok("page") => Some(true),
            Ok("alone") if !strangers => Some(true),
            // A page can fill a frame with anything as it's clicked, an advertisement too.
            Ok("frame") if allowed => Some(true),
            Ok("alone" | "unsure") if allowed => Some(false),
            _ => None,
        });
    });
}

/// The page asked for a new window. Says whether that's to do with the file, which then needs none.
pub fn window(opener: &str, address: &str) -> bool {
    let Some(number) = waiting_in(opener) else { return false };
    if !address::web(address) || address.starts_with("about:") {
        return false;
    }
    let (url, page) = (address.to_string(), format!("{}/", address::site(&place_of(opener))));
    whose(number, opener, address, true, move |whose| {
        if let Some(sure) = whose.filter(|_| still(number)) {
            catch(number, &url, "GET", if sure { &page } else { "" }, sure);
        }
    });
    true
}

fn step(site: &str, address: &str) -> Step {
    rules(|rules| rules.sites.iter().find(|listed| listed.host == site).map_or(Step::Never("The site isn't allowed any more."), |site| site.step(address)))
}

/// What to do about an address, once the owner's rules have been asked: nothing if it may be gone
/// to, or why the file can't be had. One the owner could allow is put to them. A page can make up
/// any address, so the tool isn't told which it was in Drift's own words. Nor is the owner asked about one
/// unless the page itself is behind it, and not an advertisement, so far as Drift can tell: `sure`.
fn refused(site: &str, address: &str, sure: bool) -> Option<String> {
    match step(site, address) {
        Step::Go => None,
        Step::Never(why) => Some(format!("Drift didn't fetch the file. {why}")),
        Step::Ask(_) if !sure => Some(format!("{site} sends this file from another address, which the owner hasn't allowed. Drift couldn't tell that the page itself asked for it, so it hasn't asked them. They can download it by hand.")),
        Step::Ask(from) => Some(match rules(|rules| rules.ask(site, &from)) {
            Asked::Asking => {
                keep();
                agents::nudge();
                format!("{site} sends this file from another address, which the owner hasn't allowed yet. Drift is asking them now, and shows them which. Once they've allowed it, call download again.")
            }
            Asked::Refused => format!("{site} sends this file from another address, and the owner has said no to that one."),
            Asked::Busy => format!("{site} sends this file from another address, which the owner hasn't allowed. Drift is still asking them about a different one: try again once they've answered."),
        }),
    }
}

/// The file has set off for `url`: it's asked for again apart from the page.
fn catch(number: u64, url: &str, verb: &str, from: &str, sure: bool) {
    if waiting_in(&job(|job| job.tab.clone()).unwrap_or_default()) != Some(number) {
        return;
    }
    if verb != "GET" {
        return finish(Err("The button sends a form, which Drift doesn't do for a file. Ask the person you're working for to download it.".into()));
    }
    let Some(tab) = job(|job| {
        (job.stage, job.moved, job.unsure) = (Stage::Asking, Instant::now(), !sure);
        // Some sign-ins only go along for the page itself, and this may not be its doing.
        job.alike = sure;
        // The site is enough where the page wasn't written.
        job.from = if from.is_empty() && !sure { String::new() } else if from.is_empty() { format!("{}/", address::site(&job.page)) } else { from.split('#').next().unwrap_or("").to_string() };
        loose(job)
    }) else {
        return;
    };
    tab.let_go();
    log!("ai downloads: {number} set off");
    after(STUCK.as_millis() as u64, move || watch_over(number));
    hop(number, url.split('#').next().unwrap_or(url).to_string());
}

/// Gives up on a file that has stopped coming.
fn watch_over(number: u64) {
    let Some((left, since)) = job(|job| (job.number == number).then(|| (STUCK.saturating_sub(job.moved.elapsed()), job.since))).flatten() else { return };
    if since.elapsed() > LONGEST {
        return finish(Err("The file took too long, so Drift gave up on it.".into()));
    }
    if left.is_zero() {
        return finish(Err("The file stopped coming, or came too slowly, so Drift gave up on it.".into()));
    }
    after(left.as_millis() as u64 + 100, move || watch_over(number));
}

const UNSURE: &str = "Drift couldn't tell which part of the page started that file, so it was stopped.";

/// A file has come as an answer in one of the tools' own tabs, without having been caught as it set off.
/// It isn't taken in.
pub fn missed(id: &str) {
    match waiting_in(id) {
        Some(number) => end(number, Err(UNSURE.into())),
        None => agents::stopped(id),
    }
}

/// A file has started in one of the tools' own tabs. It's stopped, unless it's one the page made
/// itself in answer to the click, which no other address has anything to do with.
pub fn started(id: &str, download: &webkit::Download) {
    let url = download.request().and_then(|request| request.uri()).unwrap_or_default().to_string();
    let Some((number, page)) = job(|job| (job.tab == id && job.stage == Stage::Pressed).then(|| (job.number, job.page.clone()))).flatten() else {
        download.cancel();
        return missed(id);
    };
    // Of several, the first is the one.
    if job(|job| job.download.is_some()) == Some(true) {
        return download.cancel();
    }
    if url.strip_prefix("blob:").is_some_and(|rest| address::site(rest) == address::site(&page)) {
        if let Some(tab) = job(loose) {
            tab.let_go();
        }
        after(STUCK.as_millis() as u64, move || watch_over(number));
        return take_in(number, download);
    }
    download.cancel();
    let made = url.starts_with("data:") || url.starts_with("blob:");
    end(number, Err(if made { "The page made the file itself in a way Drift can't check. Ask the person you're working for to download it." } else { UNSURE }.into()));
}

// ---------------------------------------------------------------------------------------------
// Going for it
// ---------------------------------------------------------------------------------------------

/// What one address answered.
struct Head {
    status: u32,
    location: Option<String>,
    kind: String,
    disposition: String,
    /// How large it is, if the site says so.
    length: Option<u64>,
    /// Whether one that breaks off can be told from one that's whole: by its length, or by its end.
    whole: bool,
}

/// One address to go to, and what goes along.
struct Asking {
    url: String,
    cookies: String,
    from: String,
}

/// Looks at the next address on the way, then goes to it.
fn hop(number: u64, url: String) {
    let Some((site, hops)) = job(|job| {
        (job.number == number && job.stage == Stage::Asking).then(|| {
            job.hops += 1;
            (job.url, job.moved) = (url.clone(), Instant::now());
            (job.site.clone(), job.hops)
        })
    })
    .flatten() else {
        return;
    };
    let why = if hops > HOPS {
        Some("The file led through too many addresses.".to_string())
    } else if secure::let_past(&url) {
        Some("Drift didn't fetch the file: the connection can't be trusted. The owner only let that past to look at the site.".to_string())
    } else {
        refused(&site, &url, job(|job| !job.unsure) == Some(true))
    };
    if let Some(why) = why {
        return finish(Err(why));
    }
    let Some((jar, alike, from, stop)) = job(|job| {
        job.alike &= related(&job.page, &url);
        // Another site is told which site it was, and not which page.
        let from = if job.from.is_empty() || address::site(&job.from) == address::site(&url) { job.from.clone() } else { format!("{}/", address::site(&job.from)) };
        // Once it has been elsewhere, the page isn't said again.
        job.from = from.clone();
        (job.jar.clone(), job.alike, from, job.stop.clone())
    }) else {
        return;
    };
    let go = move |cookies: String| {
        if still(number) {
            std::thread::spawn(move || go(number, Asking { url, cookies, from }, stop));
        }
    };
    let Some(cookies) = jars::session(&jar).cookie_manager() else { return go(String::new()) };
    let address = job(|job| job.url.clone()).unwrap_or_default();
    let held = app::Parcel::new(go);
    cookies.cookies(&address.clone(), gio::Cancellable::NONE, move |found| held.into_inner()(theirs(found.unwrap_or_default(), &address, alike)));
}

/// Whether two addresses belong to the same site, as sign-ins go by: `cdn.example.com` and
/// `www.example.com` do.
fn related(one: &str, other: &str) -> bool {
    let whole = |address: &str| {
        let host = secure::host_of(address)?;
        Some(secure::registered(&host).unwrap_or(host))
    };
    address::scheme(one) == address::scheme(other) && whole(one).is_some_and(|site| Some(site) == whole(other))
}

/// The sign-ins that go along to `url`, as a browser going there from a link would send them. The engine
/// has looked at most of this already. `alike` is whether it's all within the page's own site.
fn theirs(found: Vec<soup::Cookie>, url: &str, alike: bool) -> String {
    let (Ok(uri), Some(host)) = (glib::Uri::parse(url, glib::UriFlags::NONE), secure::host_of(url)) else { return String::new() };
    let all: Vec<String> = found
        .into_iter()
        .filter_map(|mut cookie| {
            let goes = cookie.domain_matches(&host) && cookie.applies_to_uri(&uri) && (alike || cookie.same_site_policy() != soup::SameSitePolicy::Strict);
            goes.then(|| cookie.to_cookie_header()).flatten().map(|cookie| cookie.to_string())
        })
        .collect();
    all.join("; ")
}

/// Whether an address is on this computer or the home network, as far as can be told from here.
fn home(address: IpAddr) -> bool {
    !public(address) || beside(address, &own(address))
}

/// The addresses this computer has towards the internet, and on the way to `address`, which with a VPN
/// may be others. Nothing is sent to find out: the system only says which way it would go, and the
/// first two asked about are kept for examples.
fn own(address: IpAddr) -> Vec<IpAddr> {
    let towards = if address.is_ipv6() { format!("[{address}]:9") } else { "192.0.2.1:9".into() };
    [("0.0.0.0:0", "192.0.2.1:9"), ("[::]:0", "[2001:db8::1]:9"), (if address.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" }, towards.as_str())]
        .into_iter()
        .filter_map(|(from, to)| {
            let socket = UdpSocket::bind(from).ok()?;
            socket.connect(to).ok()?;
            Some(socket.local_addr().ok()?.ip())
        })
        .collect()
}

const HOME: &str = "Drift didn't fetch the file: its address leads to the home network or this computer.";
const UNKNOWN: &str = "Drift didn't fetch the file: it couldn't tell which address it really came from.";
const PROXY: &str = "Drift didn't fetch the file: this computer reaches the internet through a proxy, so Drift can't tell where a file really comes from. Ask the person you're working for to download it.";
const TOO_LARGE: &str = "The file is larger than 1 GB, the most Drift fetches for an AI tool. Ask the person you're working for to download it.";
const BROKE_OFF: &str = "The file broke off on the way. Call download again to start over.";
const NO_ROOM: &str = "Drift couldn't write the file. The disk may be full.";

/// Goes to one address for the file, on a thread of its own, and hands what it answers to the window's.
/// If that's the file, it takes it in.
fn go(number: u64, asking: Asking, stop: gio::Cancellable) {
    let over = move |why: String| from_worker(move || end(number, Err(why)));
    let (message, stream) = match asked(&asking, &stop) {
        Ok(asked) => asked,
        Err(why) => return over(why),
    };
    let said = message.response_headers();
    let header = |name: &str| said.as_ref().and_then(|said| said.one(name)).map(|value| value.trim().to_string());
    let how = said.as_ref().map(|said| said.encoding());
    // What's packed on the way is unpacked as it comes, and its length is that of the packed one.
    let plain = header("Content-Encoding").is_none_or(|how| how.eq_ignore_ascii_case("identity"));
    let head = Head {
        status: message.status_code(),
        location: header("Location"),
        kind: header("Content-Type").unwrap_or_default().split(';').next().unwrap_or("").trim().to_lowercase(),
        disposition: header("Content-Disposition").unwrap_or_default(),
        length: said.as_ref().filter(|_| plain && how == Some(soup::Encoding::ContentLength)).and_then(|said| u64::try_from(said.content_length()).ok()),
        whole: how == Some(soup::Encoding::Chunked) && tells_ends(),
    };
    let length = head.length;
    let (give, given): (Sender<std::fs::File>, Receiver<std::fs::File>) = channel();
    let whole = head.whole || length.is_some();
    from_worker(move || answered(number, head, give));
    // Dropped unanswered if it isn't to be had.
    let Ok(file) = given.recv() else { return };
    match pour(number, stream, file, length, &stop) {
        Ok(()) => from_worker(move || arrived(number, whole)),
        Err(why) => over(why),
    }
}

/// Whether the library notices that a file sent in pieces ended before its last one. It does from 3.6.5.
fn tells_ends() -> bool {
    // SAFETY: they take nothing, and only say which version it is.
    unsafe { (soup::ffi::soup_get_major_version(), soup::ffi::soup_get_minor_version(), soup::ffi::soup_get_micro_version()) >= (3, 6, 5) }
}

/// What the connection has shown so far.
const NOTHING: u8 = 0;
const AWAY: u8 = 1;
const AT_HOME: u8 = 2;
const UNTOLD: u8 = 3;

/// Asks for one address. Nothing is sent before the address that's connected to has been looked at.
fn asked(asking: &Asking, stop: &gio::Cancellable) -> Result<(soup::Message, gio::InputStream), String> {
    let unreached = |why: &str| format!("The site couldn't be reached safely ({why}).");
    let host = secure::host_of(&asking.url).ok_or(UNKNOWN)?;
    // Through a proxy, it's the proxy that's connected to.
    let straight = gio::ProxyResolver::default().lookup(&asking.url, Some(stop)).is_ok_and(|ways| ways.iter().all(|way| way == "direct://"));
    if !straight {
        return Err(PROXY.into());
    }
    let port = 443;
    if (host.as_str(), port).to_socket_addrs().is_ok_and(|mut found| found.any(|at| home(at.ip()))) {
        return Err(HOME.into());
    }
    let message = soup::Message::new("GET", &asking.url).map_err(|_| unreached("its address can't be read"))?;
    message.set_flags(soup::MessageFlags::NO_REDIRECT | soup::MessageFlags::DO_NOT_USE_AUTH_CACHE | soup::MessageFlags::NEW_CONNECTION);
    // The library can go round for ever when an HTTP/2 connection is closed halfway through a file.
    message.set_force_http1(true);
    if let Some(headers) = message.request_headers() {
        headers.replace("Accept", "*/*");
        // So that how much there is can be checked.
        headers.replace("Accept-Encoding", "identity");
        if !asking.from.is_empty() {
            headers.replace("Referer", &asking.from);
        }
        if !asking.cookies.is_empty() {
            headers.replace("Cookie", &asking.cookies);
        }
    }
    let shown = Arc::new(AtomicU8::new(NOTHING));
    // Its own, so that calling it off here isn't taken for the owner's doing.
    let off = gio::Cancellable::new();
    let both = off.clone();
    let linked = stop.connect_cancelled(move |_| both.cancel());
    let judge = {
        let (shown, off) = (shown.clone(), off.clone());
        move |address: Option<IpAddr>| {
            let found = match address {
                Some(address) if home(address) => AT_HOME,
                Some(_) => AWAY,
                None => UNTOLD,
            };
            shown.fetch_max(found, Ordering::SeqCst);
            if found != AWAY {
                off.cancel();
            }
            found == AWAY
        }
    };
    let early = judge.clone();
    message.connect_network_event(move |_, event, stream| {
        // As it's about to be connected to, and once it is. What comes later is about what's sent over it.
        if matches!(event, gio::SocketClientEvent::Connecting | gio::SocketClientEvent::Connected) {
            let connection = stream.downcast_ref::<gio::SocketConnection>();
            if !early(connection.and_then(|connection| connection.remote_address().ok()).as_ref().and_then(ip))
                && let Some(connection) = connection
            {
                // Calling it off doesn't keep the system from knocking. This does.
                let _ = connection.socket().close();
            }
        }
    });
    // The last word: the connection this very request goes over.
    message.connect_starting(move |message| {
        judge(message.remote_address().as_ref().and_then(ip));
    });
    let session = soup::Session::builder().user_agent(crate::net::AGENT).timeout(PATIENCE).build();
    session.set_proxy_resolver(None::<&gio::ProxyResolver>);
    let sent = session.send(&message, Some(&off));
    if let Some(linked) = linked {
        stop.disconnect_cancelled(linked);
    }
    match (shown.load(Ordering::SeqCst), sent) {
        (AT_HOME, _) => Err(HOME.into()),
        (UNTOLD, _) | (NOTHING, Ok(_)) => Err(UNKNOWN.into()),
        (_, Ok(stream)) => Ok((message, stream)),
        (_, Err(error)) => {
            log!("ai downloads: {error}");
            Err(if error.is::<gio::TlsError>() { unreached("its certificate can't be trusted") } else { unreached("it didn't answer, or the connection broke") })
        }
    }
}

fn ip(address: &gio::SocketAddress) -> Option<IpAddr> {
    // A proxy's says where it leads as well, and isn't one to go by.
    if address.is::<gio::ProxyAddress>() {
        return None;
    }
    Some(IpAddr::from(address.downcast_ref::<gio::InetSocketAddress>()?.address()))
}

/// Takes the file in, piece by piece. `length` is how long it has to be, if the site said so.
fn pour(number: u64, stream: gio::InputStream, mut file: std::fs::File, length: Option<u64>, stop: &gio::Cancellable) -> Result<(), String> {
    let mut piece = vec![0u8; 256 * 1024];
    let (mut got, mut said) = (0u64, Instant::now());
    loop {
        let read = stream.read(&mut piece, Some(stop)).map_err(|error| {
            log!("ai downloads: {error}");
            BROKE_OFF
        })?;
        if read == 0 {
            break;
        }
        got += read as u64;
        if got > MOST {
            return Err(TOO_LARGE.into());
        }
        file.write_all(&piece[..read]).map_err(|_| NO_ROOM)?;
        if said.elapsed() >= EVERY {
            said = Instant::now();
            from_worker(move || came(number, got as i64));
        }
    }
    // The library takes a connection that just ends for the end of the file.
    if length.is_some_and(|length| length != got) {
        return Err(BROKE_OFF.into());
    }
    file.flush().map_err(|_| NO_ROOM)?;
    from_worker(move || came(number, got as i64));
    Ok(())
}

fn came(number: u64, got: i64) {
    job(|job| {
        if job.number == number {
            job.came(got);
            tell(job, "going", &job.folder.join(&job.name));
        }
    });
}

/// One address has answered: it sends Drift on, or has the file, or neither. `give` is for what the file
/// is to be written to.
fn answered(number: u64, head: Head, give: Sender<std::fs::File>) {
    let Some(url) = job(|job| (job.number == number && job.stage == Stage::Asking).then(|| job.url.clone())).flatten() else { return };
    if (300..400).contains(&head.status)
        && let Some(to) = &head.location
    {
        let to: String = to.chars().filter(|each| !each.is_whitespace() && !each.is_control()).collect();
        return match glib::Uri::resolve_relative(Some(&url), &to, glib::UriFlags::NONE) {
            Ok(to) => hop(number, to.split('#').next().unwrap_or("").to_string()),
            Err(_) => finish(Err("The file leads to an address that can't be read.".into())),
        };
    }
    let attached = head.disposition.trim_start().to_lowercase().starts_with("attachment");
    let why = if head.status != 200 {
        Some(turned_down(head.status.into()))
    } else if !attached && matches!(head.kind.as_str(), "" | "text/html" | "application/xhtml+xml") {
        Some("That leads to a page, not a file. Use click to go there, and look for the download on it.".to_string())
    } else if head.length > Some(MOST) {
        Some(TOO_LARGE.to_string())
    } else {
        None
    };
    if let Some(why) = why {
        return finish(Err(why));
    }
    let ready = drift_mcp::downloads::name(&drift_mcp::downloads::called(&head.disposition, &url, &head.kind)).map_err(str::to_string).and_then(|name| {
        job(|job| {
            let part = part(&job.folder)?;
            let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&part).map_err(|_| NO_FOLDER)?;
            (job.stage, job.name, job.kind, job.part) = (Stage::Coming, name, head.kind, part);
            (job.total, job.moved) = (head.length.unwrap_or(0) as i64, Instant::now());
            tell(job, "going", &job.folder.join(&job.name));
            Ok(file)
        })
        .unwrap_or(Err(BROKE_OFF.into()))
    });
    match ready {
        Ok(file) => {
            let _ = give.send(file);
        }
        Err(why) => finish(Err(why)),
    }
}

// ---------------------------------------------------------------------------------------------
// Taking it in
// ---------------------------------------------------------------------------------------------

const NO_FOLDER: &str = "Drift couldn't write the file in the owner's download folder.";

/// The folder files are put in, made if it isn't there: a real one, not a link to somewhere else.
fn folder() -> Result<PathBuf, String> {
    let folder = util::downloads_chosen().ok_or("Drift couldn't find the owner's download folder.")?.join(FOLDER);
    for each in [folder.clone(), folder.join(ARRIVING)] {
        // While one isn't whole it's nobody else's to see.
        let _ = std::fs::DirBuilder::new().mode(if each == folder { 0o777 } else { 0o700 }).create(&each);
        if !std::fs::symlink_metadata(&each).is_ok_and(|about| about.is_dir()) {
            return Err("Drift couldn't make a folder for the file in the owner's download folder.".into());
        }
    }
    // What an earlier run left half done.
    sweep(&folder);
    Ok(folder)
}

/// Clears away files of Drift's own that never became whole. A private window is a Drift by itself, and
/// what another one is still taking in is left alone.
fn sweep(folder: &Path) {
    for each in std::fs::read_dir(folder.join(ARRIVING)).into_iter().flatten().flatten() {
        let name = each.file_name().to_string_lossy().into_owned();
        let Some(whose) = name.strip_prefix("drift-") else { continue };
        let whose = whose.split('-').next().and_then(|number| number.parse::<u32>().ok());
        if whose.is_none_or(|whose| whose == std::process::id() || !Path::new("/proc").join(whose.to_string()).exists()) {
            let _ = std::fs::remove_file(each.path());
        }
    }
    let _ = std::fs::remove_dir(folder.join(ARRIVING));
}

/// Where a file is while it isn't whole.
fn part(folder: &Path) -> Result<PathBuf, String> {
    let there = folder.join(ARRIVING);
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&there);
    if !std::fs::symlink_metadata(&there).is_ok_and(|about| about.is_dir()) {
        return Err(NO_FOLDER.into());
    }
    Ok(there.join(format!("drift-{}-{}.part", std::process::id(), util::word())))
}

/// What a file goes by between Drift and its list of downloads.
fn called(number: u64) -> String {
    format!("{MARK}{number}-{:x}", std::process::id())
}

/// Tells the interface how it stands, for the owner's list of downloads.
fn tell(job: &Job, state: &str, path: &Path) {
    let message = json!({ "e": "download", "name": called(job.number), "tab": "", "state": state, "got": job.got, "total": job.total.max(0), "why": 0, "url": job.url, "path": path.to_string_lossy(), "by": job.by });
    later(move || emit(message));
}

/// Takes in a file that the page made by itself.
fn take_in(number: u64, download: &webkit::Download) {
    download.set_allow_overwrite(false);
    job(|job| job.download = Some(download.clone()));
    download.connect_decide_destination(move |download, suggested| {
        let stop = |why: &str| {
            let why = why.to_string();
            download.cancel();
            later(move || end(number, Err(why)));
            true
        };
        let name = match drift_mcp::downloads::name(suggested) {
            Ok(name) => name,
            Err(_) => return stop(SHORTCUT),
        };
        if drift_mcp::downloads::program(&name) {
            return stop("The page made a program by itself, which Drift doesn't take from a page. Ask the person you're working for to download it.");
        }
        let (total, kind) = download.response().map(|response| (response.content_length(), response.mime_type().unwrap_or_default().to_string())).unwrap_or_default();
        if total > MOST {
            return stop(TOO_LARGE);
        }
        let ready = job(|job| {
            if job.number != number || job.stage != Stage::Pressed {
                return Err(BROKE_OFF.to_string());
            }
            let part = part(&job.folder)?;
            (job.stage, job.name, job.kind, job.total, job.moved) = (Stage::Coming, name, kind, total as i64, Instant::now());
            job.part = part.clone();
            tell(job, "going", &job.folder.join(&job.name));
            Ok(part)
        });
        match ready {
            Some(Ok(part)) => download.set_destination(&part.to_string_lossy()),
            Some(Err(why)) => return stop(&why),
            None => download.cancel(),
        }
        true
    });
    let said = Cell::new(Instant::now());
    download.connect_received_data(move |download, _| {
        let got = download.received_data_length();
        if got > MOST {
            return later(move || end(number, Err(TOO_LARGE.into())));
        }
        if said.get().elapsed() >= EVERY {
            said.set(Instant::now());
            came(number, got as i64);
        }
    });
    let failed = std::rc::Rc::new(Cell::new(false));
    let broke = failed.clone();
    download.connect_failed(move |_, error| {
        log!("ai downloads: {error}");
        broke.set(true);
        later(move || end(number, Err("The page's file didn't come through.".into())));
    });
    download.connect_finished(move |_| {
        // Said last, after a failure as well.
        if !failed.get() {
            later(move || arrived(number, true));
        }
    });
}

/// The whole file is here: it's marked, given its name beside the others and told of. `whole` is whether
/// one that broke off would have been noticed.
fn arrived(number: u64, whole: bool) {
    let Some((part, folder, name, origin)) = job(|job| (job.number == number && job.stage == Stage::Coming).then(|| (job.part.clone(), job.folder.clone(), job.name.clone(), address::site(if job.url.is_empty() { &job.page } else { &job.url })))).flatten() else { return };
    let size = std::fs::symlink_metadata(&part).ok().filter(|about| about.is_file()).map(|about| about.len());
    let saved = match size {
        Some(size) if size > MOST => Err(TOO_LARGE.to_string()),
        Some(size) => ready(&part, &origin).and_then(|()| place(&part, &folder, &name)).map(|path| (path, size)).map_err(|error| {
            log!("ai downloads: {number} can't be put in place: {error}");
            "The file came, but Drift couldn't put it in the download folder.".to_string()
        }),
        None => Err("The file was taken away as it arrived.".into()),
    };
    let (path, size) = match saved {
        Ok(saved) => saved,
        Err(why) => return finish(Err(why)),
    };
    let mut first = [0u8; 16];
    let read = std::fs::File::open(&path).and_then(|mut file| file.read(&mut first)).unwrap_or(0);
    let warning = if drift_mcp::downloads::disguised(&name, &first[..read]) { " Careful: it's a program, although its name says it's something else. Tell the person you're working for, and don't use it." } else { "" };
    let answer = job(|job| {
        job.got = size as i64;
        let cut = if !whole && size > 0 { " The site didn't say how large it is, so Drift couldn't check that all of it came." } else { "" };
        let unsure = if job.unsure { " Drift couldn't tell what started this file, and an advertisement in the page or another page could have: check that it's the one you meant." } else { "" };
        tell(job, "done", &path);
        // The page made a `blob:` itself. Otherwise the last address on the way is where it was.
        let from = if job.url.is_empty() { format!("{origin}, made by the page itself") } else { origin };
        json!({
            "text": format!("The file from {} is saved. What it's called and what it's said to be come from the site.{unsure}{cut}{warning}", job.short),
            "page": { "name": path.file_name().map(|name| name.to_string_lossy().into_owned()), "bytes": size, "type": job.kind, "path": path.to_string_lossy(), "page_site": address::site(&job.page), "came_from": from },
        })
    });
    let _ = std::fs::remove_dir(folder.join(ARRIVING));
    finish(Ok(answer.unwrap_or_default()));
}

/// Makes a file one the owner's programs can read and nobody can run, and notes which site it's from the
/// way other browsers do. Not every disk can hold that note.
fn ready(path: &Path, origin: &str) -> std::io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644))?;
    if let Ok(path) = CString::new(path.as_os_str().as_bytes()) {
        // SAFETY: both names end in a zero, and the note is as long as it's said to be.
        unsafe { libc::setxattr(path.as_ptr(), c"user.xdg.origin.url".as_ptr(), origin.as_ptr().cast(), origin.len(), 0) };
    }
    Ok(())
}

/// Gives a file its name, or the next one that's free. It never takes the place of another: the system
/// refuses that itself, however close together two come.
fn place(part: &Path, folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let (stem, ending) = name.rfind('.').filter(|dot| *dot > 0).map_or((name, ""), |dot| name.split_at(dot));
    let plain = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(std::io::Error::other);
    for number in 1..1000 {
        let path = folder.join(if number == 1 { name.to_string() } else { format!("{stem} ({number}){ending}") });
        let (from, to) = (plain(part)?, plain(&path)?);
        // SAFETY: both names end in a zero.
        let moved = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_NOREPLACE) };
        let mut result = if moved == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) };
        // Some disks can't do that in one go. A second name for the same file is refused as well.
        if result.as_ref().is_err_and(|error| matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS))) {
            result = std::fs::hard_link(part, &path).and_then(|()| std::fs::remove_file(part));
        }
        match result {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, domain: &str, path: &str, secure: bool, policy: soup::SameSitePolicy) -> soup::Cookie {
        let mut cookie = soup::Cookie::new(name, "1", domain, path, 1000);
        cookie.set_secure(secure);
        cookie.set_same_site_policy(policy);
        cookie
    }

    #[test]
    fn sign_ins_go_only_where_they_belong() {
        use soup::SameSitePolicy::{Lax, None as Any, Strict};
        let all = || {
            vec![
                cookie("own", "files.example.com", "/", true, Lax),
                cookie("wide", ".example.com", "/", true, Any),
                cookie("deep", "files.example.com", "/private", true, Lax),
                cookie("strict", "files.example.com", "/", true, Strict),
                cookie("other", "example.net", "/", true, Any),
                cookie("sibling", "www.example.com", "/", true, Any),
            ]
        };
        assert_eq!(theirs(all(), "https://files.example.com/a", true), "own=1; wide=1; strict=1");
        assert_eq!(theirs(all(), "https://files.example.com/a", false), "own=1; wide=1");
        assert_eq!(theirs(all(), "https://files.example.com/private/a", false), "own=1; wide=1; deep=1");
        assert_eq!(theirs(all(), "https://evil.org/", false), "");
        assert_eq!(theirs(all(), "http://files.example.com/a", true), "");
    }

    #[test]
    fn sites_are_told_apart() {
        assert!(related("https://www.example.com/a", "https://cdn.example.com/b"));
        for other in ["https://example.net/", "http://www.example.com/", "https://example.com.evil.org/"] {
            assert!(!related("https://www.example.com/a", other), "{other}");
        }
        assert!(!related("https://one.co.uk/", "https://two.co.uk/"));
    }

    #[test]
    fn a_file_never_takes_anothers_place() {
        let folder = std::env::temp_dir().join(format!("drift-place-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("model.stl"), "the owner's").unwrap();
        // A link that leads nowhere has the name as well.
        std::os::unix::fs::symlink("/nowhere/at/all", folder.join("model (2).stl")).unwrap();
        let mut names = Vec::new();
        for turn in ["one", "two"] {
            let part = folder.join("drift-x.part");
            std::fs::write(&part, turn).unwrap();
            std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).unwrap();
            ready(&part, "https://example.com").unwrap();
            let path = place(&part, &folder, "model.stl").unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), turn);
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o111, 0);
            assert!(!part.exists());
            names.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
        assert_eq!(names, ["model (3).stl", "model (4).stl"]);
        assert_eq!(std::fs::read_to_string(folder.join("model.stl")).unwrap(), "the owner's");
        assert!(place(&folder.join("not there"), &folder, "x.stl").is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn home_is_told_from_the_connection() {
        let at = |text: &str| ip(&gio::InetSocketAddress::new(&gio::InetAddress::from(text.parse::<IpAddr>().unwrap()), 443).upcast());
        assert_eq!(at("127.0.0.1"), Some("127.0.0.1".parse().unwrap()));
        assert!(home(at("192.168.1.1").unwrap()) && home(at("::1").unwrap()) && !home(at("1.1.1.1").unwrap()));
        let proxy = gio::ProxyAddress::new(&gio::InetAddress::from("1.1.1.1".parse::<IpAddr>().unwrap()), 80, "http", "example.com", 443, None, None);
        assert_eq!(ip(proxy.upcast_ref()), None);
    }
}
