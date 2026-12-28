//! Files AI tools download: only while the owner allows it, and only from the sites they've listed.
//!
//! What may be fetched is decided in `drift_mcp::downloads`, the same on every system. The owner's
//! switch and list are kept in a file of their own, apart from the other settings, on this Mac only.
//!
//! A tool never gives an address. It clicks something in a tab it may use, and for a short while
//! after, the first file that sets off is caught before the page gets it. WebKit says which part of which
//! page sent for it: one that another page or another site's frame sent for isn't it.
//!
//! What WebKit doesn't say is which address it connected to. So Drift goes for the file itself, one address
//! at a time, as the Linux host does. It looks up where a name leads, turns away what's at home, and
//! connects to the address it looked at and no other: see line.rs. Nothing of this goes through a proxy,
//! which would hide that.
//!
//! The tab's sign-ins go along the way a browser sends them. They're asked of WebKit afresh for each
//! address on the way, for that address alone, and are never written down.

use crate::app::{after, app, emit, from_worker, later};
use crate::line::{Line, Stop, Wrong};
use crate::util::{self, ns};
use crate::wire::{self, Body, Cookie, Extent};
use crate::{agents, bridge, downloads, jars, log, pages, peek, rest, web};
use agents::Done;
use block2::RcBlock;
use drift_mcp::address;
use drift_mcp::downloads::{Asked, MOST, Rules, SHORTCUT, Step, beside, on, public, turned_down};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, Message, msg_send, sel};
use objc2_foundation::{NSArray, NSDate, NSDictionary, NSHTTPCookie, NSHTTPCookieSameSiteStrict, NSProgressReporting, NSURL, NSURLQuarantinePropertiesKey, NSURLResponse};
use objc2_web_kit::{WKDownload, WKNavigationAction, WKWebView};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::io::{BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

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
    /// Where it's being asked for now, how many there have been, and what the site calls it.
    url: String,
    hops: u32,
    kind: String,
    /// Which page sent for it, as the page would have said, and whether every address so far was one of
    /// that page's own site: some sign-ins only go along then.
    from: String,
    alike: bool,
    /// Stops the thread that goes for it.
    stop: Arc<Stop>,
    /// The owner stopped it.
    stopped: bool,
    /// One the page made comes as a download of WebKit's instead: it's in the page already, so
    /// there's nowhere to go for it.
    download: Option<Retained<WKDownload>>,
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
    // The page that's there, which isn't the one it may be on its way to.
    app(|app| app.views.get(id).map(|view| view.landed.clone())).unwrap_or_default()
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
    if pages::let_past(&at) {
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
        url: String::new(),
        hops: 0,
        kind: String::new(),
        from: String::new(),
        alike: true,
        stop: Arc::default(),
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

/// The click for a file is about to be made. What set off before this is the page's own doing. Says whether
/// it may be: the page still has to be on its site.
pub fn pressing(number: u64) -> bool {
    let at = place_of(&job(|job| (job.number == number && job.stage == Stage::Ready).then(|| job.tab.clone())).flatten().unwrap_or_default());
    let doubtful = pages::let_past(&at);
    let there = job(|job| {
        let there = !doubtful && rules(|rules| on(&rules.sites, &at).is_some_and(|site| site.host == job.site));
        if there {
            (job.page, job.stage) = (at.clone(), Stage::Pressed);
        }
        there
    });
    if there != Some(true) {
        finish(Err(if doubtful { DOUBTFUL } else { "The page went to another site before the click." }.into()));
        return false;
    }
    after(PERMIT, move || {
        if job(|job| job.number == number && job.stage == Stage::Pressed).unwrap_or(false) {
            end(number, Err(format!("No file set off within {} seconds of the click. Read the page again: it may have opened something to choose from. A sign-in, a payment or terms to agree to are for the person you're working for.", PERMIT / 1000)));
        }
    });
    true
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
    job.stop.call();
    let download = job.download.take();
    if job.stage == Stage::Coming && result.is_err() {
        if let Some(download) = download {
            unsafe { download.cancel(None) };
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
    let page = job(|job| (job.stage == Stage::Pressed).then(|| job.tab.clone())).flatten().and_then(|tab| web::web(&tab));
    // WebKit stops Drift if a page that's asleep is told to stop.
    if let Some(page) = page.filter(|page| !rest::sleeping(page)) {
        unsafe { page.stopLoading() };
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

/// What becomes of something a page has set off for.
pub enum Caught {
    /// It has nothing to do with a file: it goes as it would have.
    No,
    /// It's the file, or no file may come of it. The page doesn't go there.
    Yes,
    /// It's the file, and it's in the page already: WebKit hands it over.
    Made,
}

/// A page, or a frame in it, is about to go to `url`, or to open a `window` for it.
pub fn caught(id: &str, page: &WKWebView, action: &WKNavigationAction, url: &str, window: bool) -> Caught {
    let Some(number) = waiting_in(id) else { return Caught::No };
    let made = url.starts_with("blob:") || url.starts_with("data:");
    if url.starts_with("about:") || !(address::web(url) || made && !window) || sent_on(action) {
        return Caught::No;
    }
    let at = job(|job| job.page.clone()).unwrap_or_default();
    let Some(whose) = whose(page, action, &at) else { return Caught::No };
    if made {
        // What it shows itself, such as a picture in a frame, is no file.
        if !unsafe { action.shouldPerformDownload() } {
            return Caught::No;
        }
        if url.strip_prefix("blob:").is_some_and(|rest| address::site(rest) == address::site(&at)) {
            return Caught::Made;
        }
        later(move || end(number, Err(UNCHECKED.into())));
        return Caught::Yes;
    }
    // A page can fill a frame with anything as it's clicked, an advertisement too: that isn't put to the owner.
    if whose == Part::Frame && job(|job| job.site.clone()).is_none_or(|site| step(&site, url) != Step::Go) {
        return Caught::No;
    }
    let request = unsafe { action.request() };
    let verb = request.HTTPMethod().map_or_else(|| "GET".to_string(), |verb| verb.to_string());
    // WebKit may have written which page it was, as far as the page lets that be known.
    let from = request.valueForHTTPHeaderField(&ns("Referer")).map(|from| from.to_string()).unwrap_or_default();
    catch(number, url, &verb, &from);
    Caught::Yes
}

/// Whether something was sent on from another address, and so began before this. If that can't be told,
/// it's taken to have been.
fn sent_on(action: &WKNavigationAction) -> bool {
    !web::responds(action, sel!(_isRedirect)) || unsafe { msg_send![action, _isRedirect] }
}

#[derive(PartialEq)]
enum Part {
    /// The page itself, for itself or for a new window.
    Page,
    /// A frame of the page's own site, or the page for a frame in it.
    Frame,
}

/// Which part of the page at `at` is behind what's setting off. Nothing if it's a frame of another site's,
/// such as an advertisement, or another page altogether: one that opened this one can send it anywhere.
/// Nor is it anything if WebKit doesn't say.
fn whose(page: &WKWebView, action: &WKNavigationAction, at: &str) -> Option<Part> {
    unsafe {
        let source = action.sourceFrame()?;
        let own = source.webView().is_some_and(|theirs| std::ptr::eq(&*theirs, page)) && pages::origin_text(&source.securityOrigin()) == address::site(at);
        let whole = source.isMainFrame() && action.targetFrame().is_none_or(|target| target.isMainFrame());
        own.then_some(if whole { Part::Page } else { Part::Frame })
    }
}

fn step(site: &str, address: &str) -> Step {
    rules(|rules| rules.sites.iter().find(|listed| listed.host == site).map_or(Step::Never("The site isn't allowed any more."), |site| site.step(address)))
}

/// What to do about an address, once the owner's rules have been asked: nothing if it may be gone
/// to, or why the file can't be had. One the owner could allow is put to them. A page can make up
/// any address, so the tool isn't told which it was in Drift's own words.
fn refused(site: &str, address: &str) -> Option<String> {
    match step(site, address) {
        Step::Go => None,
        Step::Never(why) => Some(format!("Drift didn't fetch the file. {why}")),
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
fn catch(number: u64, url: &str, verb: &str, from: &str) {
    if verb != "GET" {
        return later(move || end(number, Err("The button sends a form, which Drift doesn't do for a file. Ask the person you're working for to download it.".into())));
    }
    let Some(tab) = job(|job| {
        (job.stage, job.moved) = (Stage::Asking, Instant::now());
        // The site is enough where the page wasn't written.
        job.from = if from.is_empty() { format!("{}/", address::site(&job.page)) } else { from.split('#').next().unwrap_or("").to_string() };
        loose(job)
    }) else {
        return;
    };
    log!("ai downloads: {number} set off");
    after(STUCK.as_millis() as u64, move || watch_over(number));
    let url = url.split('#').next().unwrap_or(url).to_string();
    // WebKit is still asking about the page.
    later(move || {
        tab.let_go();
        hop(number, url);
    });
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

const UNCHECKED: &str = "The page made the file itself in a way Drift can't check. Ask the person you're working for to download it.";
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
pub fn started(id: &str, download: &WKDownload) {
    let url = unsafe { download.originalRequest() }.map(|request| util::url_text(request.URL().as_deref())).unwrap_or_default();
    let waiting = job(|job| (job.tab == id && job.stage == Stage::Pressed && job.download.is_none()).then(|| (job.number, job.page.clone()))).flatten();
    let own = url.strip_prefix("blob:").map(address::site);
    match waiting {
        Some((number, page)) if own == Some(address::site(&page)) => {
            job(|job| job.download = Some(download.retain()));
            if let Some(tab) = job(loose) {
                tab.let_go();
            }
            after(STUCK.as_millis() as u64, move || watch_over(number));
            after(EVERY.as_millis() as u64, move || look(number));
        }
        _ => {
            unsafe { download.cancel(None) };
            // Of several, the first is the one.
            if job(|job| job.tab == id && job.download.is_some()) != Some(true) {
                missed(id);
            }
        }
    }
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
    /// It's packed in a way that can't be undone here.
    packed: bool,
}

/// One address to go to, and what goes along.
struct Asking {
    url: String,
    host: String,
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
    } else if pages::let_past(&url) {
        Some("Drift didn't fetch the file: the connection can't be trusted. The owner only let that past to look at the site.".to_string())
    } else {
        refused(&site, &url)
    };
    if let Some(why) = why {
        return finish(Err(why));
    }
    let Some((jar, alike, from, stop)) = job(|job| {
        job.alike &= wire::related(&address::host(&job.page), &address::host(&url));
        // Another site is told which site it was, and not which page.
        let from = if job.from.is_empty() || address::site(&job.from) == address::site(&url) { job.from.clone() } else { format!("{}/", address::site(&job.from)) };
        // Once it has been elsewhere, the page isn't said again.
        job.from = from.clone();
        (job.jar.clone(), job.alike, from, job.stop.clone())
    }) else {
        return;
    };
    // Without the dot that may end a name, which certificates and sign-ins don't have.
    let host = address::host(&url).trim_end_matches('.').to_string();
    sign_ins(&jar, move |found| {
        if still(number) {
            let cookies = wire::theirs(found, &url, &host, alike);
            std::thread::spawn(move || objc2::rc::autoreleasepool(|_| go(number, &Asking { url, host, cookies, from }, &stop)));
        }
    });
}

/// The sign-ins of a tab's workspace, which may be asked for on the window's thread alone.
fn sign_ins(jar: &str, then: impl FnOnce(Vec<Cookie>) + 'static) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let store = unsafe { jars::store(jar, mtm).httpCookieStore() };
    let then = RefCell::new(Some(then));
    let found = RcBlock::new(move |all: std::ptr::NonNull<NSArray<NSHTTPCookie>>| {
        let now = NSDate::now();
        let read = |cookie: Retained<NSHTTPCookie>| {
            // One that's only for when its site is inside another, and one that has had its day, go nowhere.
            let apart: Option<Retained<AnyObject>> = if web::responds(&cookie, sel!(_storagePartition)) { unsafe { msg_send![&*cookie, _storagePartition] } } else { None };
            let over = cookie.expiresDate().is_some_and(|until| until.timeIntervalSinceDate(&now) <= 0.0);
            let strict = cookie.sameSitePolicy().is_some_and(|policy| policy.isEqualToString(unsafe { NSHTTPCookieSameSiteStrict }));
            (apart.is_none() && !over).then(|| Cookie { name: cookie.name().to_string(), value: cookie.value().to_string(), domain: cookie.domain().to_string(), path: cookie.path().to_string(), strict })
        };
        let all = unsafe { all.as_ref() }.iter().filter_map(read).collect();
        if let Some(then) = then.borrow_mut().take() {
            then(all);
        }
    });
    unsafe { store.getAllCookies(&found) };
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
const PROXY: &str = "Drift didn't fetch the file: this Mac reaches the internet through a proxy, so Drift can't tell where a file really comes from. Ask the person you're working for to download it.";
const TOO_LARGE: &str = "The file is larger than 1 GB, the most Drift fetches for an AI tool. Ask the person you're working for to download it.";
const BROKE_OFF: &str = "The file broke off on the way. Call download again to start over.";
const NO_ROOM: &str = "Drift couldn't write the file. The disk may be full.";

/// Goes to one address for the file, on a thread of its own, and hands what it answers to the window's.
/// If that's the file, it takes it in.
fn go(number: u64, asking: &Asking, stop: &Stop) {
    let over = move |why: String| from_worker(move || end(number, Err(why)));
    let (said, from) = match asked(asking, stop) {
        Ok(asked) => asked,
        Err(why) => return over(why),
    };
    let header = |name: &str| said.one(name).unwrap_or("").to_string();
    let packed = header("content-encoding").to_ascii_lowercase();
    let extent = match said.extent() {
        Ok(extent) => extent,
        Err(error) => {
            log!("ai downloads: {error}");
            return over(UNREADABLE.into());
        }
    };
    let head = Head {
        status: said.status,
        location: said.one("location").map(str::to_string),
        kind: header("content-type").split(';').next().unwrap_or("").trim().to_lowercase(),
        disposition: header("content-disposition"),
        // What's packed on the way is unpacked as it comes, and its length is that of the packed one.
        length: if let (Extent::Bytes(length), "" | "identity") = (extent, packed.as_str()) { Some(length) } else { None },
        whole: extent != Extent::Unsaid,
        packed: !matches!(packed.as_str(), "" | "identity" | "gzip" | "x-gzip"),
    };
    let (give, given): (Sender<std::fs::File>, Receiver<std::fs::File>) = channel();
    let whole = head.whole;
    from_worker(move || answered(number, head, give));
    // Dropped unanswered if it isn't to be had.
    let Ok(file) = given.recv() else { return };
    let body = Body::new(from, extent);
    let poured = if packed.contains("gzip") { pour(number, flate2::read::MultiGzDecoder::new(body), file) } else { pour(number, body, file) };
    match poured {
        Ok(()) => from_worker(move || arrived(number, whole)),
        Err(why) => over(why),
    }
}

const UNREADABLE: &str = "The site answered in a way Drift can't read. Ask the person you're working for to download it.";
const PACKED: &str = "The site packs the file in a way Drift can't unpack. Ask the person you're working for to download it.";

/// Where a name leads. All of it is looked at, and one address at home is enough to turn it away.
fn looked_up(host: &str) -> Result<Vec<SocketAddr>, String> {
    #[cfg(feature = "trial")]
    if let Some(found) = crate::trial::look_up(host) {
        return if found.iter().any(|at| home(*at)) { Err(HOME.into()) } else { Ok(found.into_iter().map(|at| SocketAddr::new(at, 443)).collect()) };
    }
    let found: Vec<SocketAddr> = (host, 443).to_socket_addrs().map(Iterator::collect).unwrap_or_default();
    if found.is_empty() {
        return Err("The site couldn't be reached safely (its name leads nowhere).".into());
    }
    if found.iter().any(|at| home(at.ip())) { Err(HOME.into()) } else { Ok(found) }
}

/// What Drift says it is when it goes for a file itself: not the browser the page saw.
const AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Drift";
/// How many of the addresses a name leads to are tried.
const TRIES: usize = 4;

/// Asks for one address. Nothing is sent before the address that's connected to has been looked at.
fn asked(asking: &Asking, stop: &Stop) -> Result<(wire::Head, BufReader<Line>), String> {
    let unreached = |why: &str| format!("The site couldn't be reached safely ({why}).");
    // Through a proxy, it's the proxy that's connected to.
    if !crate::line::straight(&asking.url) {
        return Err(PROXY.into());
    }
    let headers = [
        ("User-Agent", AGENT),
        ("Accept", "*/*"),
        // So that how much there is can be checked.
        ("Accept-Encoding", "identity"),
        ("Referer", &asking.from),
        ("Cookie", &asking.cookies),
    ];
    let words = wire::question(&asking.url, &asking.host, &headers).ok_or_else(|| unreached("its address can't be read"))?;
    let mut line = Err(Wrong::Unreached);
    for at in looked_up(&asking.host)?.into_iter().take(TRIES) {
        line = Line::open(at, &asking.host, stop);
        if !matches!(line, Err(Wrong::Unreached)) || stop.called() {
            break;
        }
    }
    let line = line.map_err(|why| unreached(if why == Wrong::Untrusted { "its certificate can't be trusted" } else { "it didn't answer, or the connection broke" }))?;
    // It was gone to by its number. This is the system's word that it's there.
    match line.address {
        None => return Err(UNKNOWN.into()),
        Some(address) if home(address) => return Err(HOME.into()),
        Some(_) => {}
    }
    let broke = |error: std::io::Error| {
        log!("ai downloads: {error}");
        if error.kind() == std::io::ErrorKind::InvalidData { UNREADABLE.to_string() } else { unreached("it didn't answer, or the connection broke") }
    };
    line.say(&words).map_err(broke)?;
    let mut from = BufReader::new(line);
    let head = wire::Head::read(&mut from).map_err(broke)?;
    Ok((head, from))
}

/// Takes the file in, piece by piece.
fn pour(number: u64, mut from: impl Read, mut file: std::fs::File) -> Result<(), String> {
    let mut piece = vec![0u8; 256 * 1024];
    let (mut got, mut said) = (0u64, Instant::now());
    loop {
        let read = match from.read(&mut piece) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            read => read.map_err(|error| {
                log!("ai downloads: {error}");
                BROKE_OFF
            })?,
        };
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
        let next = util::url(&url).and_then(|url| NSURL::URLWithString_relativeToURL(&ns(&to), Some(&url))).map(|to| util::url_text(Some(&to))).filter(|to| !to.is_empty());
        return match next {
            Some(to) => hop(number, to.split('#').next().unwrap_or("").to_string()),
            None => finish(Err("The file leads to an address that can't be read.".into())),
        };
    }
    let attached = head.disposition.trim_start().to_lowercase().starts_with("attachment");
    let why = if head.status != 200 {
        Some(turned_down(head.status.into()))
    } else if !attached && matches!(head.kind.as_str(), "" | "text/html" | "application/xhtml+xml") {
        Some("That leads to a page, not a file. Use click to go there, and look for the download on it.".to_string())
    } else if head.length > Some(MOST) {
        Some(TOO_LARGE.to_string())
    } else if head.packed {
        Some(PACKED.to_string())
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
    let folder = downloads::folder().ok_or("Drift couldn't find the owner's download folder.")?.join(FOLDER);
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
        if whose.is_none_or(|whose| whose == std::process::id() || ended(whose)) {
            let _ = std::fs::remove_file(each.path());
        }
    }
    let _ = std::fs::remove_dir(folder.join(ARRIVING));
}

/// Whether a program with this number has ended.
fn ended(program: u32) -> bool {
    // SAFETY: nothing is sent: it only says whether something could be.
    i32::try_from(program).is_ok_and(|program| program > 0 && unsafe { libc::kill(program, 0) } != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH))
}

/// Where a file is while it isn't whole.
fn part(folder: &Path) -> Result<PathBuf, String> {
    let there = folder.join(ARRIVING);
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&there);
    if !std::fs::symlink_metadata(&there).is_ok_and(|about| about.is_dir()) {
        return Err(NO_FOLDER.into());
    }
    Ok(there.join(format!("drift-{}-{}.part", std::process::id(), web::random_word())))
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

/// Whether a download is a file for a tool, that the page made by itself.
pub fn has(download: &WKDownload) -> bool {
    job(|job| job.download.as_ref().is_some_and(|own| std::ptr::eq(&**own, download))).unwrap_or(false)
}

/// WebKit asks where one of those is to go. Nowhere, if it isn't to be had.
pub fn destination(response: &NSURLResponse, suggested: &str) -> Option<PathBuf> {
    let number = job(|job| job.number)?;
    let ready = drift_mcp::downloads::name(suggested).map_err(|_| SHORTCUT.to_string()).and_then(|name| {
        if drift_mcp::downloads::program(&name) {
            return Err("The page made a program by itself, which Drift doesn't take from a page. Ask the person you're working for to download it.".into());
        }
        let (total, kind) = (response.expectedContentLength(), response.MIMEType().map(|kind| kind.to_string()).unwrap_or_default());
        if total > MOST as i64 {
            return Err(TOO_LARGE.into());
        }
        job(|job| {
            if job.stage != Stage::Pressed {
                return Err(BROKE_OFF.to_string());
            }
            let part = part(&job.folder)?;
            (job.stage, job.name, job.kind, job.total, job.moved) = (Stage::Coming, name, kind, total.max(0), Instant::now());
            job.part = part.clone();
            tell(job, "going", &job.folder.join(&job.name));
            Ok(part)
        })
        .unwrap_or(Err(BROKE_OFF.into()))
    });
    ready
        .map_err(|why| {
            later(move || end(number, Err(why)));
        })
        .ok()
}

/// Looks at how far one of those has got, until it's here.
fn look(number: u64) {
    let Some(download) = job(|job| if job.number == number { job.download.clone() } else { None }).flatten() else { return };
    let got = download.progress().completedUnitCount();
    if got > MOST as i64 {
        return finish(Err(TOO_LARGE.into()));
    }
    if got > 0 {
        came(number, got);
    }
    after(EVERY.as_millis() as u64, move || look(number));
}

/// One of those has come to its end.
pub fn over(error: Option<isize>) {
    let Some(number) = job(|job| job.number) else { return };
    if let Some(error) = error {
        log!("ai downloads: {number} failed: {error}");
        return end(number, Err("The page's file didn't come through.".into()));
    }
    arrived(number, true);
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
        tell(job, "done", &path);
        // The page made a `blob:` itself. Otherwise the last address on the way is where it was.
        let from = if job.url.is_empty() { format!("{origin}, made by the page itself") } else { origin };
        json!({
            "text": format!("The file from {} is saved. What it's called and what it's said to be come from the site.{cut}{warning}", job.short),
            "page": { "name": path.file_name().map(|name| name.to_string_lossy().into_owned()), "bytes": size, "type": job.kind, "path": path.to_string_lossy(), "page_site": address::site(&job.page), "came_from": from },
        })
    });
    let _ = std::fs::remove_dir(folder.join(ARRIVING));
    finish(Ok(answer.unwrap_or_default()));
}

/// Makes a file one the owner's programs can read and nobody can run, and marks it as from the internet, so
/// that macOS has a look at it before it's opened. The mark names the site alone. One that can't be marked
/// isn't kept.
fn ready(path: &Path, origin: &str) -> std::io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644))?;
    let mark = NSDictionary::<objc2_foundation::NSString, AnyObject>::from_retained_objects(&[&*ns("LSQuarantineAgentName"), &*ns("LSQuarantineType"), &*ns("LSQuarantineOriginURL")], &[
        ns("Drift").into(),
        ns("LSQuarantineTypeWebDownload").into(),
        util::url(origin).map_or_else(|| ns("").into(), Into::into),
    ]);
    // SAFETY: that's what goes under that name.
    unsafe { NSURL::fileURLWithPath(&ns(&path.to_string_lossy())).setResourceValue_forKey_error(Some(&mark), NSURLQuarantinePropertiesKey) }.map_err(|error| std::io::Error::other(util::error_text(&error)))?;
    if marked(path) { Ok(()) } else { Err(std::io::Error::other("it can't be marked as from the internet")) }
}

/// Whether macOS will look at a file before it's opened.
fn marked(path: &Path) -> bool {
    // SAFETY: both names end in a zero, and it only says how long the mark is.
    CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| unsafe { libc::getxattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), std::ptr::null_mut(), 0, 0, 0) } > 0)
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
        let moved = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
        let mut result = if moved == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) };
        // Some disks can't do that in one go. A second name for the same file is refused as well.
        if result.as_ref().is_err_and(|error| matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL))) {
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
            assert!(!part.exists() && marked(&path));
            names.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
        assert_eq!(names, ["model (3).stl", "model (4).stl"]);
        assert_eq!(std::fs::read_to_string(folder.join("model.stl")).unwrap(), "the owner's");
        assert!(place(&folder.join("not there"), &folder, "x.stl").is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn home_is_told_from_away() {
        let at = |text: &str| home(text.parse().unwrap());
        assert!(at("127.0.0.1") && at("192.168.1.1") && at("::1") && at("fe80::1") && !at("1.1.1.1"));
        assert!(own("1.1.1.1".parse().unwrap()).iter().all(|own| home(*own)));
    }

    #[test]
    fn programs_that_have_ended() {
        assert!(!ended(std::process::id()) && !ended(1) && !ended(0));
        let mut other = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        other.wait().unwrap();
        assert!(ended(other.id()));
    }
}
