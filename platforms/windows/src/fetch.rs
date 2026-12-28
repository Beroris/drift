//! Files AI tools download: only while the owner allows it, and only from the sites they've listed.
//!
//! What may be fetched is decided in `drift_mcp::downloads`, the same on every system. The owner's
//! switch and list are kept in a file of their own, apart from the other settings, on this PC only.
//!
//! A tool never gives an address. It clicks something in a tab it may use, and for a short while
//! after, the first file that sets off is caught before the page gets it. Drift then goes to the
//! same address in a view of its own, with the same sign-ins, where every address on the way is
//! looked at before it's gone to, and where each really led is looked at before a byte is kept.
//! The page can't reach that view. One file is fetched at a time.
//!
//! Drift writes the file itself, from what the engine hands it. The engine's own downloads won't do: it
//! goes back by itself for the rest of one that broke off, with nothing looking at where that leads,
//! and it doesn't survive that in a view whose requests are held.
//!
//! What this can't rule out: the engine says whether the file came from the internet, the home network or
//! this computer, but not the exact address. So a device at home that has an address of its own on the
//! internet, as IPv6 gives them, looks like any other site if the name leads elsewhere when Drift looks it
//! up and to the device a moment later. The owner has to have listed that name, and the device has to
//! hold a certificate for it that the whole world trusts.

use crate::app::{Target, after, app, emit, from_worker, later};
use crate::util::wide;
use crate::view::{self, text};
use crate::{agents, bridge, jars, log, page, peek, secure};
use agents::Done;
use drift_mcp::address;
use drift_mcp::downloads::{Asked, MOST, Rules, SHORTCUT, Step, beside, on, public, turned_down};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::net::{IpAddr, ToSocketAddrs, UdpSocket};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BasicAuthenticationRequestedEventHandler, BytesReceivedChangedEventHandler, DevToolsProtocolEventReceivedEventHandler, DownloadStartingEventHandler, LaunchingExternalUriSchemeEventHandler, NewWindowRequestedEventHandler, StateChangedEventHandler,
};
use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, MOVE_FILE_FLAGS, MoveFileExW};
use windows::core::{Interface, PCWSTR};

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
/// How long the page may take to be ready for the click.
const READY: u64 = 30_000;
/// How long after the click a file has to set off.
const PERMIT: u64 = 30_000;
/// How long the page's own go at a file that was caught may take to be told of.
const CALLED_OFF: Duration = Duration::from_secs(5);
/// How long the engine has to say who really answered, once there's an answer.
const REAL_WAIT: Duration = Duration::from_secs(5);
/// How long a file may go with hardly any of it coming before it's given up.
const STUCK: Duration = Duration::from_secs(90);
/// Less than this many bytes in that time counts as hardly any.
const LITTLE: i64 = 100_000;
/// The longest one file may take in all, however steadily it comes: others wait for it.
const LONGEST: Duration = Duration::from_secs(2 * 60 * 60);
/// How long how one ended is kept for the tool to ask, and of how many.
const OVER_KEPT: Duration = Duration::from_secs(10 * 60);
const OVER_MOST: usize = 8;
/// How much of a file is taken from the engine at a time.
const PIECE: usize = 1 << 20;
/// The most addresses one file may lead through.
const HOPS: u32 = 20;
/// What a file's view is called, before its number. Each has one of its own, so that nothing said late
/// about one file is taken for another's.
const VIEW: &str = "~fetch";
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
    /// The mouse is being pressed: the next file is the one.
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
    /// The site on the owner's list, and the page there that it was started from.
    site: String,
    page: String,
    stage: Stage,
    /// The page's main frame, as the engine calls it.
    main: String,
    listening: Vec<Listening>,
    /// Nothing says whether the page itself wanted this file.
    unsure: bool,
    /// The page is drawn, and kept awake, until the file has set off.
    held: bool,
    busy: bool,
    /// Where it's being asked for now, how many there have been, and what the site calls it.
    url: String,
    hops: u32,
    kind: String,
    /// What the engine holds until Drift has looked where it leads, or has all of the file.
    pending: Option<Value>,
    /// Where the engine says the last answer came from: `Public` is out on the internet.
    space: Option<String>,
    /// The owner stopped it.
    stopped: bool,
    /// What it's written to. One the page made comes as a download of the engine's instead: it's in the
    /// page already, so there's nowhere to go for it.
    file: Option<std::fs::File>,
    download: Option<ICoreWebView2DownloadOperation>,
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

type Listening = (ICoreWebView2DevToolsProtocolEventReceiver, i64);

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
    /// The tab and the address of the last one that was caught. The page's own go at it, which was
    /// called off, may still be told of as a download, soon after.
    static CAUGHT: RefCell<Option<(String, String, Instant)>> = const { RefCell::new(None) };
    static MADE: Cell<u64> = const { Cell::new(0) };
    /// What each fetching view listens to, by the file's number, held for as long as the view is there.
    static VIEWS: RefCell<Vec<(u64, Listening)>> = const { RefCell::new(Vec::new()) };
}

fn job<T>(act: impl FnOnce(&mut Job) -> T) -> Option<T> {
    JOB.with(|job| job.borrow_mut().as_mut().map(act))
}

/// Whether this is still the file that's on its way, for what's heard back later.
fn still(number: u64) -> bool {
    job(|job| job.number == number).unwrap_or(false)
}

/// Drift is ending: see [`crate::app::ending`].
pub fn ending() {
    let (job, views) = (JOB.with(|job| job.take()), VIEWS.with(|views| views.take()));
    // Half a file is no use to anyone. One the engine still has hold of goes the next time.
    if let Some(mut job) = job {
        drop(job.file.take());
        let _ = std::fs::remove_file(&job.part);
        let _ = std::fs::remove_dir(job.folder.join(ARRIVING));
    }
    drop(views);
}

/// A tool's call: clicks `selector` in a tab it may use and fetches the file that sets off, or waits on
/// for one it asked for before.
pub fn start(connection: u64, by: String, short: &str, id: &str, selector: &str, done: Done) {
    let same = |other: (u64, &str, &str)| other == (connection, id, selector);
    let at = view::webview(id).map(|webview| text(|value| unsafe { webview.Source(value) })).unwrap_or_default();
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
    let Some(webview) = view::webview(id) else { return done(Err(format!("{short} has no page."))) };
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
    let made = Job {
        number,
        connection,
        by,
        short: short.into(),
        tab: id.into(),
        selector: selector.into(),
        site,
        page: at,
        stage: Stage::Ready,
        main: String::new(),
        listening: Vec::new(),
        unsure: false,
        held: crate::agents::draw(id),
        busy: true,
        url: String::new(),
        hops: 0,
        kind: String::new(),
        pending: None,
        space: None,
        stopped: false,
        file: None,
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
    after(READY, move || {
        if job(|job| job.number == number && job.stage == Stage::Ready).unwrap_or(false) {
            end(number, Err("The page was too busy to be clicked.".into()));
        }
    });
    log!("ai downloads: {number} gets ready in {id}");
    let heard = listen(&webview, "Fetch.requestPaused", move |about| paused(number, about));
    job(|job| job.listening.extend(heard));
    let (page, short, selector) = (id.to_string(), short.to_string(), selector.to_string());
    page::tool(id, "Page.getFrameTree", &json!({}), move |tree| {
        let Some(main) = tree.ok().and_then(|tree| tree["frameTree"]["frame"]["id"].as_str().map(str::to_string)).filter(|_| still(number)) else {
            return end(number, Err("Drift couldn't look at the page.".into()));
        };
        job(|job| job.main = main);
        // A site may have a worker in the browser that answers for it. What goes through one isn't held
        // for the page, so it's left out while Drift waits for the file.
        page::tool(&page, "Network.enable", &json!({ "maxTotalBufferSize": 0, "maxResourceBufferSize": 0, "maxPostDataSize": 0 }), |_| {});
        page::tool(&page, "Network.setBypassServiceWorker", &json!({ "bypass": true }), |_| {});
        let stages = json!({ "patterns": [{ "urlPattern": "*", "resourceType": "Document", "requestStage": "Request" }] });
        page::tool(&page.clone(), "Fetch.enable", &stages, move |on| {
            if !still(number) {
                return;
            }
            if on.is_err() {
                return end(number, Err("Drift couldn't watch the page for the file.".into()));
            }
            agents::click(&short, &page, &selector, Some(number), Box::new(move |clicked| {
                // A click that did nothing yet is waited on. One that couldn't be made is the end.
                if let Err(why) = clicked
                    && job(|job| job.number == number && matches!(job.stage, Stage::Ready | Stage::Pressed)).unwrap_or(false)
                {
                    end(number, Err(why));
                }
            }));
        });
    });
}

const DOUBTFUL: &str = "Drift doesn't download from this site: its connection can't be trusted, and the owner only let that past to look at it.";

/// The mouse is about to be pressed for a file. What sets off before this is the page's own doing.
/// Whether it still may be.
pub fn pressing(number: u64) -> bool {
    let Some(webview) = job(|job| (job.number == number && job.stage == Stage::Ready).then(|| job.tab.clone())).flatten().and_then(|tab| view::webview(&tab)) else { return false };
    // The page may have gone elsewhere since it was looked at.
    let at = text(|value| unsafe { webview.Source(value) });
    let doubtful = secure::let_past(&at);
    let there = job(|job| {
        let there = !doubtful && rules(|rules| on(&rules.sites, &at).is_some_and(|site| site.host == job.site));
        if there {
            (job.page, job.stage) = (at, Stage::Pressed);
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
    // Let go of, it would go on to where it was headed.
    if let Some(request) = job.pending.take() {
        fail(job.number, &request);
    }
    drop(job.file.take());
    let download = job.download.take();
    if job.stage == Stage::Coming {
        if result.is_err() {
            if let Some(download) = download {
                let _ = unsafe { download.Cancel() };
            }
            tell(&job, if job.stopped { "stopped" } else { "failed" }, &job.part);
            sweep(&job.folder);
        }
    }
    // Not from inside the view's own event.
    let number = job.number;
    later(move || unview(number));
    match job.waiter.take() {
        Some(waiter) => waiter(result),
        None => {
            // Where the page is by now: the click may have changed the end of its address.
            let page = view::webview(&job.tab).map_or_else(|| job.page.clone(), |webview| text(|value| unsafe { webview.Source(value) }));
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
    listening: Vec<Listening>,
    held: bool,
    busy: bool,
}

fn loose(job: &mut Job) -> Loose {
    Loose { tab: job.tab.clone(), connection: job.connection, listening: std::mem::take(&mut job.listening), held: std::mem::take(&mut job.held), busy: std::mem::take(&mut job.busy) }
}

impl Loose {
    fn let_go(self) {
        for (receiver, token) in &self.listening {
            let _ = unsafe { receiver.remove_DevToolsProtocolEventReceived(*token) };
        }
        if self.held {
            peek::release(&self.tab);
        }
        if self.busy {
            if view::webview(&self.tab).is_some() {
                page::tool(&self.tab, "Fetch.disable", &json!({}), |_| {});
                page::tool(&self.tab, "Network.setBypassServiceWorker", &json!({ "bypass": false }), |_| {});
                // One of the owner's may be watched, to see whether it's busy.
                if !crate::work::watching(&self.tab) {
                    page::tool(&self.tab, "Network.disable", &json!({}), |_| {});
                }
            }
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

/// The view a file is fetched in.
fn view_of(number: u64) -> String {
    format!("{VIEW}{number}")
}

fn unview(number: u64) {
    let heard: Vec<_> = VIEWS.with(|views| views.borrow_mut().extract_if(.., |(of, _)| *of == number).collect());
    for (_, (receiver, token)) in heard {
        let _ = unsafe { receiver.remove_DevToolsProtocolEventReceived(token) };
    }
    let view = view_of(number);
    if app(|app| app.views.contains_key(&view) || app.pending.contains_key(&view)) {
        view::close(&view);
    }
}

/// Calls off a request that's held in a file's view.
fn fail(number: u64, request: &Value) {
    page::tool(&view_of(number), "Fetch.failRequest", &json!({ "requestId": request, "errorReason": "BlockedByClient" }), |_| {});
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
    if let Some(webview) = job(|job| (job.stage == Stage::Pressed).then(|| job.tab.clone())).flatten().and_then(|tab| view::webview(&tab)) {
        let _ = unsafe { webview.Stop() };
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

/// Listens to one of the engine's developer events.
fn listen(webview: &ICoreWebView2, event: &str, then: impl Fn(Value) + 'static) -> Option<Listening> {
    let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, arguments| {
        if let Some(arguments) = arguments
            && let Ok(about) = serde_json::from_str::<Value>(&text(|value| unsafe { arguments.ParameterObjectAsJson(value) }))
        {
            then(about);
        }
        Ok(())
    }));
    let mut token = 0i64;
    unsafe {
        let receiver = webview.GetDevToolsProtocolEventReceiver(PCWSTR(wide(event).as_ptr())).ok()?;
        receiver.add_DevToolsProtocolEventReceived(&handler, &mut token).ok()?;
        Some((receiver, token))
    }
}

// ---------------------------------------------------------------------------------------------
// Catching it, in the tool's tab
// ---------------------------------------------------------------------------------------------

/// The page, or a frame in it, is about to go somewhere, and is held until it's let go on.
fn paused(number: u64, about: Value) {
    let Some((tab, main, pressed)) = job(|job| (job.number == number).then(|| (job.tab.clone(), job.main.clone(), job.stage == Stage::Pressed))).flatten() else { return };
    let (request, url, frame) = (about["requestId"].clone(), word(&about["request"]["url"]), word(&about["frameId"]));
    let go_on = move |tab: &str, request: &Value| page::tool(tab, "Fetch.continueRequest", &json!({ "requestId": request }), |_| {});
    if !pressed {
        return go_on(&tab, &request);
    }
    let verb = word(&about["request"]["method"]);
    let from = about["request"]["headers"].as_object().and_then(|headers| headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("referer"))).map(|(_, value)| word(value)).unwrap_or_default();
    let by = from.clone();
    let take = move |tab: &str, request: &Value, sure: bool| {
        page::tool(tab, "Fetch.failRequest", &json!({ "requestId": request, "errorReason": "Aborted" }), |_| {});
        catch(number, &url, &verb, &from, sure);
    };
    if frame == main {
        // An advertisement in the page can send all of it elsewhere, and so can a page that opened this one
        // or was opened by it. The engine writes down which site asked, unless that site won't have it
        // said: then it may be any of them.
        let page = job(|job| job.page.clone()).unwrap_or_default();
        if !by.is_empty() && address::site(&by) == address::site(&page) {
            return take(&tab, &request, true);
        }
        let allowed = by.is_empty() && job(|job| job.site.clone()).is_some_and(|site| step(&site, &word(&about["request"]["url"])) == Step::Go);
        return if allowed { take(&tab, &request, false) } else { go_on(&tab, &request) };
    }
    // A hidden frame of the page's own is a common way to start a file. One from another site isn't
    // the page, and one that goes somewhere the owner hasn't allowed may be nothing to do with it:
    // both are left alone, as they would be without the click.
    let url = word(&about["request"]["url"]);
    let here = tab.clone();
    page::tool(&tab, "Page.getFrameTree", &json!({}), move |tree| {
        let ours = tree.is_ok_and(|tree| own_frame(&tree["frameTree"], &frame));
        let allowed = job(|job| (job.number == number && job.stage == Stage::Pressed).then(|| job.site.clone())).flatten().is_some_and(|site| step(&site, &url) == Step::Go);
        if ours && allowed {
            return take(&here, &request, true);
        }
        go_on(&here, &request);
    });
}

/// Whether a frame is the page's own: from the same site to the scheme and port, or with nothing in it
/// yet, all the way up. A frame the engine doesn't list isn't.
fn own_frame(top: &Value, frame: &str) -> bool {
    fn find(branch: &Value, frame: &str, site: &str) -> bool {
        let url = word(&branch["frame"]["url"]);
        if !(url.is_empty() || url.starts_with("about:") || address::site(&url) == site) {
            return false;
        }
        word(&branch["frame"]["id"]) == frame || branch["childFrames"].as_array().into_iter().flatten().any(|child| find(child, frame, site))
    }
    find(top, frame, &address::site(&word(&top["frame"]["url"])))
}

fn word(value: &Value) -> String {
    value.as_str().unwrap_or("").to_string()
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
    let Some((site, tab)) = job(|job| (job.number == number && job.stage == Stage::Pressed).then(|| (job.site.clone(), job.tab.clone()))).flatten() else { return };
    CAUGHT.with(|caught| *caught.borrow_mut() = Some((tab, url.to_string(), Instant::now())));
    if verb != "GET" {
        return finish(Err("The button sends a form, which Drift doesn't do for a file. Ask the person you're working for to download it.".into()));
    }
    if let Some(why) = refused(&site, url, sure) {
        return finish(Err(why));
    }
    let Some(tab) = job(|job| {
        (job.stage, job.url, job.moved, job.unsure) = (Stage::Asking, url.to_string(), Instant::now(), !sure);
        loose(job)
    }) else {
        return;
    };
    let from_tab = tab.tab.clone();
    tab.let_go();
    log!("ai downloads: {number} set off");
    let (url, from) = (url.to_string(), from.to_string());
    later(move || {
        if !still(number) {
            return;
        }
        jars::put(&view_of(number), &jars::of(&from_tab));
        let then = move |webview: Option<&ICoreWebView2>| match webview.cloned() {
            Some(webview) => later(move || ask(number, &webview, url, from)),
            None => end(number, Err("Drift couldn't open a view to fetch the file in.".into())),
        };
        view::create(Target::Page(view_of(number)), None, Some(Box::new(then)));
    });
    after(STUCK.as_millis() as u64, move || watch_over(number));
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

/// The owner has a page of their own in a tab: what a tool had there is nothing to do with it.
pub fn forget(id: &str) {
    CAUGHT.with(|caught| caught.borrow_mut().take_if(|(tab, ..)| tab == id));
}

/// Whether a tool has clicked for a file in a tab, and it hasn't set off yet.
pub fn awaits(id: &str) -> bool {
    job(|job| job.tab == id && job.stage == Stage::Pressed) == Some(true)
}

/// Whether a file that has started in a tab is to do with the click a tool made for one there.
pub fn expects(id: &str, url: &str) -> bool {
    awaits(id) || CAUGHT.with(|caught| caught.borrow().as_ref().is_some_and(|(tab, at, when)| tab == id && at == url && when.elapsed() < CALLED_OFF))
}

/// The page asked for a new window. Says whether that was the file, which then needs none.
pub fn window(opener: &str, address: &str, arguments: &ICoreWebView2NewWindowRequestedEventArgs) -> bool {
    let Some((number, page)) = job(|job| (job.tab == opener && job.stage == Stage::Pressed).then(|| (job.number, job.page.clone()))).flatten() else { return false };
    if !address::web(address) || address.starts_with("about:") {
        return false;
    }
    // Only for the page itself, or a frame from the same site.
    let by = arguments.cast::<ICoreWebView2NewWindowRequestedEventArgs3>().and_then(|arguments| unsafe { arguments.OriginalSourceFrameInfo() }).map(|frame| text(|value| unsafe { frame.Source(value) })).unwrap_or_default();
    if address::site(&by) != address::site(&page) {
        return false;
    }
    // Which page it was is only said if the link lets it be, and that isn't known here: the site is enough.
    catch(number, address, "GET", &format!("{}/", address::site(&by)), true);
    true
}

/// A file has started in one of the tools' own tabs, or in one where a tool has clicked for it. It's stopped, unless it's one the page made
/// itself in answer to the click, which no other address has anything to do with.
pub fn started(id: &str, arguments: &ICoreWebView2DownloadStartingEventArgs) -> windows::core::Result<()> {
    begun(id, arguments).or_else(|_| unsafe { arguments.SetCancel(true) })
}

fn begun(id: &str, arguments: &ICoreWebView2DownloadStartingEventArgs) -> windows::core::Result<()> {
    let download = unsafe { arguments.DownloadOperation()? };
    let url = text(|value| unsafe { download.Uri(value) });
    // The page's own go at one that was caught.
    if CAUGHT.with(|caught| caught.borrow_mut().take_if(|(tab, at, when)| tab == id && *at == url && when.elapsed() < CALLED_OFF)).is_some() {
        return unsafe { arguments.SetCancel(true) };
    }
    let Some((number, page)) = job(|job| (job.tab == id && job.stage == Stage::Pressed).then(|| (job.number, job.page.clone()))).flatten() else {
        unsafe { arguments.SetCancel(true)? };
        agents::stopped(id);
        return Ok(());
    };
    if url.strip_prefix("blob:").is_some_and(|rest| address::site(rest) == address::site(&page)) {
        if let Some(tab) = job(loose) {
            tab.let_go();
        }
        after(STUCK.as_millis() as u64, move || watch_over(number));
        return take_in(number, arguments, &download);
    }
    unsafe { arguments.SetCancel(true)? };
    let why = if url.starts_with("data:") || url.starts_with("blob:") {
        "The page made the file itself in a way Drift can't check. Ask the person you're working for to download it.".to_string()
    } else {
        "Drift couldn't tell which part of the page started that file, so it was stopped.".to_string()
    };
    end(number, Err(why));
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Fetching it, in a view of its own
// ---------------------------------------------------------------------------------------------

/// Sets up the view files are fetched in. Nothing is ever shown in it, or run.
pub fn dress(id: &str, webview: &ICoreWebView2) -> windows::core::Result<bool> {
    let Some(number) = id.strip_prefix(VIEW).and_then(|number| number.parse::<u64>().ok()) else { return Ok(false) };
    unsafe {
        let settings = webview.Settings()?;
        settings.SetIsScriptEnabled(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        let mut token = 0i64;
        webview.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(|_, arguments| arguments.map_or(Ok(()), |arguments| arguments.SetHandled(true)))), &mut token)?;
        webview.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, arguments| {
                // What's fetched never comes this way, so this got past Drift somehow.
                later(move || end(number, Err("The file came in a way Drift can't check, so it was stopped.".into())));
                arguments.map_or(Ok(()), |arguments| arguments.SetCancel(true))
            })),
            &mut token,
        )?;
        // Nothing else on this PC is started by where a file leads.
        webview.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(&LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, arguments| arguments.map_or(Ok(()), |arguments| arguments.SetCancel(true)))), &mut token)?;
        // One that asks who's there is for the owner to answer, in a tab of theirs.
        if let Ok(webview) = webview.cast::<ICoreWebView2_10>() {
            webview.add_BasicAuthenticationRequested(&BasicAuthenticationRequestedEventHandler::create(Box::new(|_, arguments| arguments.map_or(Ok(()), |arguments| arguments.SetCancel(true)))), &mut token)?;
        }
    }
    Ok(true)
}

/// Asks for the file, with every step of the way held until it has been looked at.
fn ask(number: u64, webview: &ICoreWebView2, url: String, from: String) {
    if !still(number) {
        return;
    }
    let heard = [
        listen(webview, "Fetch.requestPaused", move |about| hop(number, about)),
        listen(webview, "Network.requestWillBeSent", move |about| answered(number, &about["redirectResponse"])),
        listen(webview, "Network.responseReceivedExtraInfo", move |about| {
            job(|job| if job.number == number { job.space = Some(word(&about["resourceIPAddressSpace"])) });
        }),
    ];
    let all = heard.iter().all(Option::is_some);
    VIEWS.with(|views| views.borrow_mut().extend(heard.into_iter().flatten().map(|heard| (number, heard))));
    if !all {
        return finish(Err("Drift couldn't watch where the file comes from.".into()));
    }
    // Each has to be in place before the next: without them nothing would be looked at.
    let steps = vec![
        ("Network.enable", json!({ "maxTotalBufferSize": 0, "maxResourceBufferSize": 0, "maxPostDataSize": 0 })),
        // Straight from the site: neither of these says where a file came from.
        ("Network.setCacheDisabled", json!({ "cacheDisabled": true })),
        ("Network.setBypassServiceWorker", json!({ "bypass": true })),
        ("Fetch.enable", json!({ "patterns": [{ "urlPattern": "*", "requestStage": "Request" }, { "urlPattern": "*", "requestStage": "Response" }] })),
    ];
    fn next(number: u64, mut steps: std::vec::IntoIter<(&'static str, Value)>, then: Box<dyn FnOnce()>) {
        let Some((method, parameters)) = steps.next() else { return then() };
        page::tool(&view_of(number), method, &parameters, move |done| match done {
            Ok(_) if still(number) => next(number, steps, then),
            Ok(_) => {}
            Err(_) => end(number, Err("Drift couldn't watch where the file comes from.".into())),
        });
    }
    next(
        number,
        steps.into_iter(),
        Box::new(move || {
            // The site sees the page it came from as it would have from the page, or less.
            let mut go = json!({ "url": url });
            if !from.is_empty() {
                (go["referrer"], go["referrerPolicy"]) = (json!(from), json!("strictOriginWhenCrossOrigin"));
            }
            page::tool(&view_of(number), "Page.navigate", &go, move |went| {
                // A file isn't a page, so going to one is always called off. Anything else is why it
                // couldn't be had: the name isn't there, or the certificate can't be trusted.
                let why = went.ok().map(|went| word(&went["errorText"])).unwrap_or_default();
                if !matches!(why.as_str(), "" | "net::ERR_ABORTED") {
                    end(number, Err(format!("The site couldn't be reached safely ({why}).")));
                }
            });
        }),
    );
}

/// Drift is about to go somewhere for the file, or has been answered, and is held until this says.
fn hop(number: u64, about: Value) {
    let request = about["requestId"].clone();
    let Some(site) = job(|job| (job.number == number && job.stage == Stage::Asking).then(|| job.site.clone())).flatten() else { return fail(number, &request) };
    let url = word(&about["request"]["url"]);
    if let Some(status) = about["responseStatusCode"].as_u64() {
        job(|job| job.pending = Some(request));
        return whence(number, Instant::now(), status, about["responseHeaders"].clone());
    }
    if about["resourceType"] != json!("Document") {
        return fail(number, &request);
    }
    if about["request"]["method"] != json!("GET") {
        fail(number, &request);
        return finish(Err("The site wants something sent to it for the file, which Drift doesn't do.".into()));
    }
    let hops = job(|job| {
        job.hops += 1;
        (job.url, job.space, job.moved) = (url.clone(), None, Instant::now());
        job.hops
    });
    let why = if hops > Some(HOPS) {
        Some("The file led through too many addresses.".to_string())
    } else if secure::let_past(&url) {
        Some("Drift didn't fetch the file: the connection can't be trusted. The owner only let that past to look at the site.".to_string())
    } else {
        refused(&site, &url, job(|job| !job.unsure) == Some(true))
    };
    if let Some(why) = why {
        fail(number, &request);
        return finish(Err(why));
    }
    // Where the name leads, before anything is sent there. The engine looks it up again for itself, so
    // what counts is where it says it got to: see `whence`. A name that can't be found here
    // may still be found by the engine's own secure lookup, and is judged there.
    let host = address::site(&url).trim_start_matches("https://").to_string();
    job(|job| job.pending = Some(request));
    std::thread::spawn(move || {
        let home = (host.as_str(), 443).to_socket_addrs().is_ok_and(|mut found| found.any(|at| home(at.ip())));
        from_worker(move || {
            if home {
                return end(number, Err(HOME.into()));
            }
            // If the file is over by now, this was called off with it.
            if let Some(request) = job(|job| if job.number == number { job.pending.take() } else { None }).flatten() {
                page::tool(&view_of(number), "Fetch.continueRequest", &json!({ "requestId": request }), |_| {});
            }
        });
    });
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

/// There's an answer, which waits until the engine has said where it really came from: nothing of it is
/// read before that, and it's only heeded if it came from the internet. It has to have had a certificate
/// that holds good for the site's name as well, which nothing at home has for a name that isn't its own.
fn whence(number: u64, since: Instant, status: u64, headers: Value) {
    let Some(space) = job(|job| (job.number == number).then(|| job.space.take())).flatten() else { return };
    match space.as_deref() {
        Some("Public") => {
            if let Some(request) = job(|job| job.pending.take()).flatten() {
                reply(number, request, status, &headers);
            }
        }
        Some("Loopback" | "Local" | "Private") => end(number, Err(HOME.into())),
        None if since.elapsed() < REAL_WAIT => {
            after(20, move || whence(number, since, status, headers));
        }
        _ => end(number, Err("Drift didn't fetch the file: it couldn't tell which address it really came from.".into())),
    }
}

/// The site has answered: only a file is let through.
fn reply(number: u64, request: Value, status: u64, headers: &Value) {
    let header = |wanted: &str| headers.as_array().into_iter().flatten().find(|each| each["name"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(wanted))).map(|each| word(&each["value"]));
    if (300..400).contains(&status)
        && let Some(to) = header("location")
    {
        // Where it leads is looked at when it's gone to. One that isn't to a website never comes that
        // far: it would be handed to whatever program on this PC takes it.
        let to: String = to.chars().filter(|each| !each.is_whitespace() && !each.is_control()).collect();
        let odd = address::scheme(&to).is_some_and(|scheme| scheme != "https");
        if let Some(why) = odd.then(|| job(|job| job.site.clone())).flatten().and_then(|site| refused(&site, &to, job(|job| !job.unsure) == Some(true))) {
            fail(number, &request);
            return finish(Err(why));
        }
        return page::tool(&view_of(number), "Fetch.continueRequest", &json!({ "requestId": request }), |_| {});
    }
    let kind = header("content-type").unwrap_or_default().split(';').next().unwrap_or("").trim().to_lowercase();
    let given = header("content-disposition").unwrap_or_default();
    let attached = given.trim_start().to_lowercase().starts_with("attachment");
    let length = header("content-length").and_then(|length| length.trim().parse::<u64>().ok()).filter(|_| header("content-encoding").is_none_or(|how| how.trim().eq_ignore_ascii_case("identity")));
    let why = if status != 200 {
        Some(turned_down(status))
    } else if !attached && matches!(kind.as_str(), "" | "text/html" | "application/xhtml+xml") {
        Some("That leads to a page, not a file. Use click to go there, and look for the download on it.".to_string())
    } else if length > Some(MOST) {
        Some(TOO_LARGE.to_string())
    } else {
        None
    };
    if let Some(why) = why {
        fail(number, &request);
        return finish(Err(why));
    }
    // One the engine would show, such as a picture or plain text, is saved as well.
    let url = job(|job| job.url.clone()).unwrap_or_default();
    let ready = drift_mcp::downloads::name(&drift_mcp::downloads::called(&given, &url, &kind)).map_err(str::to_string).and_then(|name| {
        job(|job| {
            let part = part(&job.folder);
            let file = std::fs::create_dir_all(job.folder.join(ARRIVING)).and_then(|()| std::fs::OpenOptions::new().write(true).create_new(true).share_mode(FILE_SHARE_READ.0).open(&part)).map_err(|_| "Drift couldn't write the file in the owner's download folder.")?;
            (job.stage, job.name, job.kind, job.part, job.file) = (Stage::Coming, name, kind, part, Some(file));
            (job.total, job.moved) = (length.unwrap_or(0) as i64, Instant::now());
            tell(job, "going", &job.folder.join(&job.name));
            Ok(())
        })
        .unwrap_or(Ok(()))
    });
    if let Err(why) = ready {
        fail(number, &request);
        return finish(Err(why));
    }
    job(|job| job.pending = Some(request.clone()));
    page::tool(&view_of(number), "Fetch.takeResponseBodyAsStream", &json!({ "requestId": request }), move |stream| match stream {
        Ok(stream) => read(number, stream["stream"].clone(), Instant::now()),
        Err(_) => end(number, Err("Drift couldn't take the file in.".into())),
    });
}

/// Where a file is while it isn't whole.
fn part(folder: &Path) -> PathBuf {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    folder.join(ARRIVING).join(format!("drift-{now:x}.part"))
}

/// Takes the next piece of the file from the engine, until there's no more of it. `said` is when the
/// interface was last told how far it is.
fn read(number: u64, stream: Value, said: Instant) {
    if !still(number) {
        return;
    }
    page::tool(&view_of(number), "IO.read", &json!({ "handle": stream, "size": PIECE }), move |piece| {
        let bytes = piece.ok().and_then(|piece| {
            let data = piece["data"].as_str()?;
            let bytes = if piece["base64Encoded"] == json!(true) && !data.is_empty() { page::from_base64(data).ok()? } else { data.as_bytes().to_vec() };
            Some((bytes, piece["eof"] == json!(true)))
        });
        let Some((bytes, over)) = bytes else { return end(number, Err(BROKE_OFF.into())) };
        let mut said = said;
        let Some(written) = job(|job| {
            if job.number != number {
                return None;
            }
            let written = job.file.as_mut().is_some_and(|file| std::io::Write::write_all(file, &bytes).is_ok());
            job.came(job.got + bytes.len() as i64);
            if said.elapsed() >= Duration::from_millis(300) {
                said = Instant::now();
                tell(job, "going", &job.folder.join(&job.name));
            }
            Some((written, job.got, job.total))
        })
        .flatten() else {
            return;
        };
        match written {
            (false, ..) => end(number, Err("Drift couldn't write the file. The disk may be full.".into())),
            (_, got, _) if got > MOST as i64 => end(number, Err(TOO_LARGE.into())),
            // The engine doesn't say that it broke off, only that there's no more.
            (_, got, total) if over && total > 0 && got != total => end(number, Err(BROKE_OFF.into())),
            _ if over => arrived(number),
            _ => read(number, stream, said),
        }
    });
}

const BROKE_OFF: &str = "The file broke off on the way. Call download again to start over.";

/// The engine says who sent it on to somewhere else: that has to have been somewhere on the internet too,
/// over a connection with a certificate that holds good.
fn answered(number: u64, response: &Value) {
    // The engine's own page about something that went wrong has pictures in it, from nowhere.
    if !response["url"].as_str().is_some_and(address::web) || !still(number) {
        return;
    }
    let from = word(&response["remoteIPAddress"]);
    let from = from.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>();
    finish(Err(match from {
        Ok(from) if home(from) => HOME.to_string(),
        Ok(_) if response["securityState"] != json!("secure") => "Drift didn't fetch the file: the connection can't be trusted.".to_string(),
        Ok(_) => return,
        Err(_) => "Drift didn't fetch the file: it couldn't tell which address it really came from.".to_string(),
    }));
}

// ---------------------------------------------------------------------------------------------
// Taking it in
// ---------------------------------------------------------------------------------------------

/// The folder files are put in, made if it isn't there: a real one, not a link to somewhere else.
fn folder() -> Result<PathBuf, String> {
    let chosen = app(|app| app.settings.get("downloads").and_then(Value::as_str).filter(|path| Path::new(path).is_absolute()).map(PathBuf::from));
    let folder = chosen.or_else(crate::util::downloads_dir).ok_or("Drift couldn't find the owner's download folder.")?.join(FOLDER);
    for each in [folder.clone(), folder.join(ARRIVING)] {
        let _ = std::fs::create_dir(&each);
        if !std::fs::symlink_metadata(&each).is_ok_and(|about| about.is_dir() && !about.file_type().is_symlink()) {
            return Err("Drift couldn't make a folder for the file in the owner's download folder.".into());
        }
    }
    // What an earlier run left half done.
    sweep(&folder);
    Ok(folder)
}

/// Clears away files of Drift's own that never became whole. One that another Drift is still taking in
/// can't be taken from it, and the engine may have hold of one it has just been told to stop: that goes
/// the next time.
fn sweep(folder: &Path) {
    for each in std::fs::read_dir(folder.join(ARRIVING)).into_iter().flatten().flatten() {
        if each.file_name().to_string_lossy().starts_with("drift-") {
            let _ = std::fs::remove_file(each.path());
        }
    }
    let _ = std::fs::remove_dir(folder.join(ARRIVING));
}

/// What a file goes by between Drift and its list of downloads.
fn called(number: u64) -> String {
    format!("{MARK}{number}-{:x}", std::process::id())
}

/// Tells the interface how it stands, for the owner's list of downloads.
fn tell(job: &Job, state: &str, path: &Path) {
    emit(json!({ "e": "download", "name": called(job.number), "tab": "", "state": state, "got": job.got, "total": job.total.max(0), "why": 0, "url": job.url, "path": path.to_string_lossy(), "by": job.by }));
}

/// Takes in a file that the page made by itself.
fn take_in(number: u64, arguments: &ICoreWebView2DownloadStartingEventArgs, download: &ICoreWebView2DownloadOperation) -> windows::core::Result<()> {
    taken(number, arguments, download).or_else(|_| {
        let stopped = unsafe { arguments.SetCancel(true) };
        end(number, Err("Drift couldn't take the file in.".into()));
        stopped
    })
}

fn taken(number: u64, arguments: &ICoreWebView2DownloadStartingEventArgs, download: &ICoreWebView2DownloadOperation) -> windows::core::Result<()> {
    unsafe { arguments.SetHandled(true)? };
    let stop = |why: String| {
        let stopped = unsafe { arguments.SetCancel(true) };
        end(number, Err(why));
        stopped
    };
    let given = text(|value| unsafe { arguments.ResultFilePath(value) });
    // The engine has given a shortcut another ending by now.
    if given.to_lowercase().ends_with(".download") {
        return stop(SHORTCUT.into());
    }
    let name = match drift_mcp::downloads::name(&given) {
        Ok(name) => name,
        Err(why) => return stop(why.into()),
    };
    // The engine holds on to one of these until a question is answered that nobody is shown.
    if drift_mcp::downloads::program(&name) {
        return stop("The page made a program by itself, which Drift doesn't take from a page. Ask the person you're working for to download it.".into());
    }
    let mut total = 0i64;
    let _ = unsafe { download.TotalBytesToReceive(&mut total) };
    if total > MOST as i64 {
        return stop(TOO_LARGE.into());
    }
    let Some(part) = job(|job| {
        (job.stage, job.name, job.total, job.moved) = (Stage::Coming, name, total, Instant::now());
        (job.part, job.download) = (part(&job.folder), Some(download.clone()));
        job.part.clone()
    }) else {
        return unsafe { arguments.SetCancel(true) };
    };
    if std::fs::create_dir_all(part.parent().unwrap_or(&part)).is_err() || !follow(number, download) {
        return stop("Drift couldn't write the file in the owner's download folder.".into());
    }
    unsafe { arguments.SetResultFilePath(PCWSTR(wide(&part.to_string_lossy()).as_ptr()))? };
    job(|job| tell(job, "going", &job.folder.join(&job.name)));
    Ok(())
}

const TOO_LARGE: &str = "The file is larger than 1 GB, the most Drift fetches for an AI tool. Ask the person you're working for to download it.";

/// Watches a file that the page made come in.
fn follow(number: u64, download: &ICoreWebView2DownloadOperation) -> bool {
    let mut token = 0i64;
    let said = Cell::new(Instant::now());
    let came = BytesReceivedChangedEventHandler::create(Box::new(move |download, _| {
        let Some(download) = download else { return Ok(()) };
        let mut got = 0i64;
        unsafe { download.BytesReceived(&mut got)? };
        job(|job| {
            if job.number == number {
                job.came(got);
                if said.get().elapsed() >= Duration::from_millis(300) {
                    said.set(Instant::now());
                    tell(job, "going", &job.folder.join(&job.name));
                }
            }
        });
        if got > MOST as i64 {
            later(move || end(number, Err(TOO_LARGE.into())));
        }
        Ok(())
    }));
    let changed = StateChangedEventHandler::create(Box::new(move |download, _| {
        let Some(download) = download else { return Ok(()) };
        let (mut state, mut why) = (COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE);
        unsafe {
            download.State(&mut state)?;
            download.InterruptReason(&mut why)?;
        }
        // Once this has returned: the engine is still in the middle of it.
        later(move || match state {
            COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => arrived(number),
            COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => end(number, Err(format!("The page's file didn't come through (reason {}).", why.0))),
            _ => {}
        });
        Ok(())
    }));
    unsafe { download.add_BytesReceivedChanged(&came, &mut token).is_ok() && download.add_StateChanged(&changed, &mut token).is_ok() }
}

/// The whole file is here: it's marked, given its name beside the others and told of.
fn arrived(number: u64) {
    let Some((part, folder, name)) = job(|job| (job.number == number).then(|| (job.part.clone(), job.folder.clone(), job.name.clone()))).flatten() else { return };
    // Let go of, so that it can be given its name.
    job(|job| job.file = None);
    let size = std::fs::symlink_metadata(&part).ok().filter(|about| about.is_file()).map(|about| about.len());
    let saved = match size {
        Some(size) if size > MOST => Err(TOO_LARGE.to_string()),
        Some(size) => mark(&part).and_then(|()| place(&part, &folder, &name)).map(|path| (path, size)).map_err(|error| {
            log!("ai downloads: {number} can't be put in place: {error}");
            "The file came, but Drift couldn't put it in the download folder.".to_string()
        }),
        None => Err("The file was taken away as it arrived. The virus scanner may have stopped it.".into()),
    };
    let (path, size) = match saved {
        Ok(saved) => saved,
        Err(why) => return finish(Err(why)),
    };
    let mut first = [0u8; 16];
    let read = std::fs::File::open(&path).and_then(|mut file| std::io::Read::read(&mut file, &mut first)).unwrap_or(0);
    let warning = if drift_mcp::downloads::disguised(&name, &first[..read]) { " Careful: it's a program, although its name says it's something else. Tell the person you're working for, and don't use it." } else { "" };
    let answer = job(|job| {
        job.got = size as i64;
        // The engine only says that there's no more, which is also what it says when it broke off.
        let cut = if !job.url.is_empty() && job.total == 0 && size > 0 { " The site didn't say how large it is, so Drift couldn't check that all of it came." } else { "" };
        let unsure = if job.unsure { " The page didn't say that it started this file, and an advertisement in it or another page could have: check that it's the one you meant." } else { "" };
        tell(job, "done", &path);
        // The page made a `blob:` itself. Otherwise the last address on the way is where it was.
        let from = if job.url.is_empty() { format!("{}, made by the page itself", address::site(&job.page)) } else { address::site(&job.url) };
        json!({
            "text": format!("The file from {} is saved. What it's called and what it's said to be come from the site.{unsure}{cut}{warning}", job.short),
            "page": { "name": path.file_name().map(|name| name.to_string_lossy().into_owned()), "bytes": size, "type": job.kind, "path": path.to_string_lossy(), "page_site": address::site(&job.page), "came_from": from },
        })
    });
    let _ = std::fs::remove_dir(folder.join(ARRIVING));
    finish(Ok(answer.unwrap_or_default()));
}

/// Marks a file as from the internet, which Windows and other programs go by, if the engine hasn't.
fn mark(path: &Path) -> std::io::Result<()> {
    let mark = PathBuf::from(format!("{}:Zone.Identifier", path.to_string_lossy()));
    if std::fs::read_to_string(&mark).is_ok_and(|text| text.contains("ZoneId=3") || text.contains("ZoneId=4")) {
        return Ok(());
    }
    std::fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n")
}

/// Gives a file its name, or the next one that's free. It never takes the place of another: Windows
/// refuses that itself, however close together two come.
fn place(part: &Path, folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let (stem, ending) = name.rfind('.').filter(|dot| *dot > 0).map_or((name, ""), |dot| name.split_at(dot));
    let from = wide(&part.to_string_lossy());
    let mut last = Ok(());
    for number in 1..1000 {
        let path = folder.join(if number == 1 { name.to_string() } else { format!("{stem} ({number}){ending}") });
        last = unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(wide(&path.to_string_lossy()).as_ptr()), MOVE_FILE_FLAGS(0)) };
        if last.is_ok() {
            return Ok(path);
        }
        if std::fs::symlink_metadata(&path).is_err() {
            break;
        }
    }
    Err(last.map_or_else(Into::into, |()| std::io::ErrorKind::AlreadyExists.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pages_own_frames() {
        let tree = json!({
            "frame": { "id": "top", "url": "https://example.com/model" },
            "childFrames": [
                { "frame": { "id": "empty", "url": "" } },
                { "frame": { "id": "blank", "url": "about:blank" } },
                { "frame": { "id": "same", "url": "https://example.com/x" }, "childFrames": [{ "frame": { "id": "inner", "url": "about:blank" } }] },
                { "frame": { "id": "advert", "url": "https://evil.net/" }, "childFrames": [{ "frame": { "id": "hidden", "url": "about:blank" } }, { "frame": { "id": "back", "url": "https://example.com/y" } }] },
                { "frame": { "id": "port", "url": "https://example.com:8443/" } },
                { "frame": { "id": "plain", "url": "http://example.com/" } },
            ]
        });
        for ours in ["top", "empty", "blank", "same", "inner"] {
            assert!(own_frame(&tree, ours), "{ours}");
        }
        for other in ["advert", "hidden", "back", "port", "plain", "elsewhere", ""] {
            assert!(!own_frame(&tree, other), "{other}");
        }
    }

    #[test]
    fn a_file_never_takes_anothers_place() {
        let folder = std::env::temp_dir().join(format!("drift-place-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("model.stl"), "the owner's").unwrap();
        let mut names = Vec::new();
        for turn in ["one", "two"] {
            let part = folder.join("drift-x.part");
            std::fs::write(&part, turn).unwrap();
            mark(&part).unwrap();
            let path = place(&part, &folder, "model.stl").unwrap();
            assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", path.display())).unwrap().contains("ZoneId=3"));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), turn);
            names.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
        assert_eq!(names, ["model (2).stl", "model (3).stl"]);
        assert_eq!(std::fs::read_to_string(folder.join("model.stl")).unwrap(), "the owner's");
        assert!(place(&folder.join("not there"), &folder, "x.stl").is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
