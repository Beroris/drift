//! Asking Outlook what's new, for the cards and the live folders: see `ui/chrome/live.js`.
//!
//! Outlook has no feed that cookies open, as Gmail has. Its page signs what it asks its own
//! service (`service.svc`) with a pass in a header, and nothing is answered without one. So the
//! pass is taken from a request the page makes: in an Outlook tab that's open or, if none has one
//! to give, in a page opened out of sight and closed again as soon as it has asked for something.
//!
//! The pass is kept in memory, for as long as Outlook takes it, and goes to the Outlook address
//! it was made for and to nobody else. It's never handed to the interface, logged or written
//! down. And only two things are ever asked with it, both written here: the unread mail in the
//! inbox, and what's in the calendar between two moments. Neither changes anything.
//!
//! What came of it all is kept for the `/outlook` command to copy, as status codes and the shape
//! of the answers, so that an account it doesn't work with can be asked about. No mail, no names,
//! no addresses and no part of a pass are in it.

use crate::app::{self, Parcel, Target, app, later};
use crate::live::{self, real, unreal};
use crate::util::{self, wide};
use crate::view::{self, flag, text};
use crate::{jars, log, net};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{NavigationCompletedEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler, PermissionRequestedEventHandler, WebResourceRequestedEventHandler};
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation};
use windows::core::{Interface, PCWSTR};

/// Where Outlook is for personal accounts, and for work and school ones.
const PERSONAL: &str = "outlook.live.com";
const WORK: &[&str] = &["outlook.office.com", "outlook.office365.com", "outlook.cloud.microsoft"];
/// Where Microsoft sends somebody who isn't signed in.
const SIGN_IN: &[&str] = &["login.live.com", "login.microsoftonline.com", "login.microsoft.com", "account.live.com", "www.microsoft.com", "microsoft.com"];
/// What's repeated of the page's own request: the pass, and the mailbox it's for.
const COPIED: &[&str] = &["authorization", "x-anchormailbox", "x-owa-canary", "x-owa-sessionid"];

/// What a page opened out of sight is called, before the account it's for.
const PAGE: &str = "~outlook:";
/// How long a tab that's already open is given to ask for something, and a page out of sight.
const IN_TAB: Duration = Duration::from_millis(1_500);
const IN_PAGE: Duration = Duration::from_secs(30);
/// How long a page has to have stayed at Microsoft's sign-in to be waiting for somebody.
const AT_SIGN_IN: Duration = Duration::from_secs(4);
/// After an account came to nothing, how long before pointing at a tab opens a page again. The
/// "Try again" button doesn't wait.
const AFTER_FAILING: Duration = Duration::from_secs(5 * 60);
/// How often a folder's timer may open one.
const BY_TIMER: Duration = Duration::from_secs(55 * 60);
const LIMIT: usize = 4 * 1024 * 1024;
/// How much is kept for the report.
const LINES: usize = 120;
const SHAPE: usize = 5_000;

type Answer = Box<dyn FnOnce(Value)>;
type Then = Box<dyn FnOnce(Result<Pass, &'static str>)>;

#[derive(Clone)]
struct Pass {
    /// The service it's for, on the host the page asked.
    service: String,
    host: String,
    headers: Vec<(&'static str, String)>,
}

/// A page out of sight.
struct Page {
    serial: u32,
    /// Counts where it goes, to tell whether it has stayed somewhere.
    moves: u32,
}

#[derive(Default)]
struct State {
    passes: HashMap<String, Pass>,
    /// The mailbox each account's pass was for, so an open tab with another one's requests in it
    /// isn't mistaken for it later.
    boxes: HashMap<String, String>,
    /// The pages whose requests are being looked at, with what to stop it by.
    listening: HashMap<String, (ICoreWebView2, i64)>,
    waiting: HashMap<String, Vec<Then>>,
    pages: HashMap<String, Page>,
    serial: u32,
    /// When a page was last opened for an account, and when and how it last came to nothing.
    opened: HashMap<String, Instant>,
    failed: HashMap<String, (Instant, &'static str)>,
    /// Outlook said to slow down.
    slow: HashMap<String, Instant>,
    said: VecDeque<(Instant, String)>,
    shapes: HashMap<String, String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// Drift is ending: see [`crate::app::ending`].
pub fn ending() {
    // Let go of outside `state`, as what's waiting may look at it on its way out.
    let held = state(std::mem::take);
    drop(held);
}

/// Adds a line to the report. Never anything of what a mailbox holds, or whose it is.
fn say(line: String) {
    log!("outlook: {line}");
    state(|state| {
        if state.said.len() >= LINES {
            state.said.pop_front();
        }
        state.said.push_back((Instant::now(), line));
    });
}

/// Runs `then` on the window's thread after a while.
fn after(time: Duration, then: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        std::thread::sleep(time);
        app::from_worker(then);
    });
}

fn is_on() -> bool {
    live::is_on("outlook")
}

// ---------- Addresses ----------

/// An address's host and what follows it, without any query.
fn split(address: &str) -> Option<(&str, &str)> {
    let rest = address.strip_prefix("https://")?.split(['?', '#']).next()?;
    Some(rest.find('/').map_or((rest, "/"), |at| rest.split_at(at)))
}

fn number(slot: &str) -> bool {
    !slot.is_empty() && slot.len() <= 2 && slot.bytes().all(|byte| byte.is_ascii_digit())
}

/// The number of the account in a path such as `/mail/1/inbox`.
fn slot(path: &str) -> Option<&str> {
    path.split('/').nth(2).filter(|slot| number(slot))
}

/// Which account an Outlook address is for: `personal/0`, or `work`. None if it isn't Outlook's.
fn account_of(address: &str) -> Option<String> {
    let (host, path) = split(address)?;
    if host == PERSONAL {
        return Some(format!("personal/{}", slot(path).unwrap_or("0")));
    }
    WORK.contains(&host).then(|| "work".to_string())
}

fn valid(account: &str) -> bool {
    account == "work" || account.strip_prefix("personal/").is_some_and(number)
}

/// The page that's opened out of sight for an account.
fn page_of(account: &str) -> String {
    match account.strip_prefix("personal/") {
        Some(slot) => format!("https://{PERSONAL}/mail/{slot}/"),
        None => format!("https://{}/mail/", WORK[0]),
    }
}

/// The service behind one of the page's requests, its host, and the number of the account if the
/// address has one. None if it isn't the service, or it's asked about somebody else's mailbox.
fn service_of(address: &str) -> Option<(String, String, Option<String>)> {
    let (host, path) = split(address)?;
    if host != PERSONAL && !WORK.contains(&host) {
        return None;
    }
    let path = path.to_ascii_lowercase();
    let folder = path.strip_suffix("/service.svc").or_else(|| path.strip_suffix("/startupdata.ashx"))?;
    let slot = match folder.strip_prefix("/owa")? {
        "" => None,
        rest => Some(rest.strip_prefix('/').filter(|slot| number(slot))?.to_string()),
    };
    Some((format!("https://{host}{folder}/service.svc"), host.to_string(), slot))
}

// ---------- Catching a pass ----------

const FILTERS: &[&str] = &["https://outlook.live.com/owa/*", "https://outlook.office.com/owa/*", "https://outlook.office365.com/owa/*", "https://outlook.cloud.microsoft/owa/*"];

fn filter(webview: &ICoreWebView2, on: bool) {
    unsafe {
        for address in FILTERS {
            let address = wide(&real(address));
            let (address, all) = (PCWSTR(address.as_ptr()), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
            // Outlook asks for some things from workers, which only the newer way hears.
            let _ = match (webview.cast::<ICoreWebView2_22>(), on) {
                (Ok(webview), true) => webview.AddWebResourceRequestedFilterWithRequestSourceKinds(address, all, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL),
                (Ok(webview), false) => webview.RemoveWebResourceRequestedFilterWithRequestSourceKinds(address, all, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL),
                (Err(_), true) => webview.AddWebResourceRequestedFilter(address, all),
                (Err(_), false) => webview.RemoveWebResourceRequestedFilter(address, all),
            };
        }
    }
}

/// Looks at what a page asks Outlook's service, until a pass is had. No longer than that: it
/// slows a page down a little (see `own_files` in view.rs).
fn listen(id: &str, webview: &ICoreWebView2) {
    if state(|state| state.listening.get(id).is_some_and(|(at, _)| at == webview)) {
        return;
    }
    let name = id.to_string();
    let seen = RefCell::new(HashSet::new());
    let mut token = 0i64;
    let heard = WebResourceRequestedEventHandler::create(Box::new(move |webview, arguments| {
        let (Some(webview), Some(arguments)) = (webview, arguments) else { return Ok(()) };
        let request = unsafe { arguments.Request()? };
        let address = unreal(&text(|value| unsafe { request.Uri(value) }));
        let Some((service, host, slot)) = service_of(&address) else { return Ok(()) };
        let carried = unsafe { request.Headers()? };
        let header = |name: &str| {
            let name = wide(name);
            text(|value| unsafe { carried.GetHeader(PCWSTR(name.as_ptr()), value) })
        };
        // Another mailbox that's open beside the account's own.
        if !header("x-owa-explicitlogonuser").is_empty() {
            return Ok(());
        }
        let headers: Vec<(&'static str, String)> = COPIED.iter().map(|name| (*name, header(name))).filter(|(_, value)| !value.is_empty()).collect();
        if !headers.iter().any(|(name, _)| *name == "authorization") {
            // Only the two names `service_of` lets through get here.
            let what = if address.to_ascii_lowercase().contains("/startupdata.ashx") { "startupdata.ashx" } else { "service.svc" };
            if seen.borrow_mut().insert(what) {
                let with: Vec<&str> = headers.iter().map(|(name, _)| *name).collect();
                later(move || say(format!("a page asked {host} for {what} without a pass, with {}", if with.is_empty() { "nothing else either".into() } else { with.join(" ") })));
            }
            return Ok(());
        }
        let there = unreal(&text(|value| unsafe { webview.Source(value) }));
        let name = name.clone();
        later(move || caught(&name, Pass { service, host, headers }, slot, &there));
        Ok(())
    }));
    if unsafe { webview.add_WebResourceRequested(&heard, &mut token) }.is_err() {
        return;
    }
    filter(webview, true);
    if let Some((old, token)) = state(|state| state.listening.insert(id.to_string(), (webview.clone(), token))) {
        unsafe {
            let _ = old.remove_WebResourceRequested(token);
        }
    }
}

fn stop_listening(id: &str) {
    if let Some((webview, token)) = state(|state| state.listening.remove(id)) {
        filter(&webview, false);
        unsafe {
            let _ = webview.remove_WebResourceRequested(token);
        }
    }
}

/// A page has asked for something with a pass.
fn caught(id: &str, pass: Pass, slot: Option<String>, there: &str) {
    if !is_on() || !state(|state| state.listening.contains_key(id)) {
        return;
    }
    let hidden = id.strip_prefix(PAGE);
    let account = match (pass.host == PERSONAL, slot) {
        (true, Some(slot)) => format!("personal/{slot}"),
        (true, None) => hidden.map(str::to_string).or_else(|| account_of(there)).unwrap_or_else(|| "personal/0".into()),
        (false, _) => "work".to_string(),
    };
    // One that was opened for an account and shows another has nothing to give.
    if hidden.is_some_and(|wanted| wanted != account) {
        return;
    }
    let of = |wanted: &str| pass.headers.iter().find(|(name, _)| *name == wanted).map_or("", |(_, value)| value.as_str());
    let mailbox = of("x-anchormailbox").to_ascii_lowercase();
    // An account's own page opens with its own mailbox. An open tab may ask about others.
    if hidden.is_none() && state(|state| state.boxes.get(&account).is_some_and(|known| *known != mailbox)) {
        return;
    }
    stop_listening(id);
    // The kind of pass is the word before it.
    let kind = match of("authorization").split_once(' ') {
        Some(("MSAuth1.0", _)) => "MSAuth1.0",
        Some(("Bearer", _)) => "Bearer",
        _ => "strange",
    };
    let names: Vec<&str> = pass.headers.iter().map(|(name, _)| *name).collect();
    let path = split(&pass.service).map_or("", |(_, path)| path);
    say(format!("{account}: a {kind} pass from {}, for {}{path}, with {}", if hidden.is_some() { "a page out of sight" } else { "an open tab" }, pass.host, names.join(" ")));
    let waiting = state(|state| {
        state.boxes.insert(account.clone(), mailbox);
        state.passes.insert(account.clone(), pass.clone());
        state.failed.remove(&account);
        state.waiting.remove(&account).unwrap_or_default()
    });
    shut(&account);
    for then in waiting {
        then(Ok(pass.clone()));
    }
}

/// Closes the page that was opened for an account.
fn shut(account: &str) {
    if state(|state| state.pages.remove(account)).is_some() {
        let name = format!("{PAGE}{account}");
        stop_listening(&name);
        view::close(&name);
    }
}

/// An account came to nothing: whoever is waiting is told so.
fn fail(account: &str, word: &'static str) {
    shut(account);
    let waiting = state(|state| {
        state.failed.insert(account.to_string(), (Instant::now(), word));
        state.waiting.remove(account).unwrap_or_default()
    });
    for then in waiting {
        then(Err(word));
    }
}

/// Gets a pass for an account: the one there is, or one from a page. `how` says what it's for:
/// the pointer on a tab (`look`), a folder's timer (`timer`), or somebody asking (`asked`).
fn pass_for(account: &str, how: &str, then: Then) {
    if let Some(pass) = state(|state| state.passes.get(account).cloned()) {
        return then(Ok(pass));
    }
    if state(|state| {
        let waiting = state.waiting.entry(account.to_string()).or_default();
        waiting.push(then);
        waiting.len() > 1
    }) {
        return;
    }
    // Tabs with sign-ins of their own are somebody else as far as the cards go.
    let tabs: Vec<(String, ICoreWebView2)> = app(|app| app.views.iter().filter(|(id, _)| !id.starts_with('~')).map(|(id, view)| (id.clone(), view.webview.clone())).collect());
    let shows = |webview: &ICoreWebView2| account_of(&unreal(&text(|value| unsafe { webview.Source(value) })));
    let tabs: Vec<_> = tabs.into_iter().filter(|(id, webview)| jars::of(id).is_empty() && shows(webview).as_deref() == Some(account)).collect();
    for (id, webview) in &tabs {
        listen(id, webview);
    }
    let refused = state(|state| {
        let failed = state.failed.get(account).copied();
        match how {
            "asked" => None,
            // Signed out, nothing changes until somebody does something about it.
            "timer" if matches!(failed, Some((_, "signin"))) => Some("signin"),
            "timer" if state.opened.get(account).is_some_and(|time| time.elapsed() < BY_TIMER) => Some("failed"),
            _ => failed.filter(|(time, _)| time.elapsed() < AFTER_FAILING).map(|(_, word)| word),
        }
    });
    say(format!("{account}: no pass, {} open tabs to take one from ({})", tabs.len(), if matches!(how, "asked" | "timer") { how } else { "look" }));
    let name = account.to_string();
    let go = move || {
        // Caught or given up on meanwhile.
        if !state(|state| state.waiting.contains_key(&name)) {
            return;
        }
        let Some(word) = refused else { return open(&name) };
        // Not a new failure: when the last one was stays as it is.
        say(format!("{name}: a page was opened not long ago, so not again yet"));
        for then in state(|state| state.waiting.remove(&name)).into_iter().flatten() {
            then(Err(word));
        }
    };
    if tabs.is_empty() { go() } else { after(IN_TAB, go) }
}

/// Opens an account's Outlook out of sight, to take a pass from.
fn open(account: &str) {
    let serial = state(|state| {
        state.serial += 1;
        state.pages.insert(account.to_string(), Page { serial: state.serial, moves: 0 });
        state.opened.insert(account.to_string(), Instant::now());
        state.serial
    });
    say(format!("{account}: opening its page out of sight"));
    let name = account.to_string();
    after(IN_PAGE, move || {
        if state(|state| state.pages.get(&name).is_some_and(|page| page.serial == serial)) {
            say(format!("{name}: no pass after {} seconds", IN_PAGE.as_secs()));
            fail(&name, "failed");
        }
    });
    view::create(Target::Page(format!("{PAGE}{account}")), Some(real(&page_of(account))), None);
}

/// Sets up a page that's out of sight, if this is one: silent, asking for nothing, opening
/// nothing. Returns whether it is.
pub fn dress(id: &str, controller: &ICoreWebView2Controller, webview: &ICoreWebView2) -> windows::core::Result<bool> {
    let Some(account) = id.strip_prefix(PAGE) else { return Ok(false) };
    unsafe {
        // Never shown, but a page with no size at all may not bother.
        let _ = controller.SetBounds(RECT { left: 0, top: 0, right: 1280, bottom: 800 });
        if let Ok(webview) = webview.cast::<ICoreWebView2_8>() {
            let _ = webview.SetIsMuted(true);
        }
        let settings = webview.Settings()?;
        let _ = settings.SetAreDefaultScriptDialogsEnabled(false);
        let _ = settings.SetIsWebMessageEnabled(false);
        let mut token = 0i64;
        webview.add_PermissionRequested(&PermissionRequestedEventHandler::create(Box::new(|_, arguments| arguments.map_or(Ok(()), |arguments| arguments.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)))), &mut token)?;
        webview.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(|_, arguments| arguments.map_or(Ok(()), |arguments| arguments.SetHandled(true)))), &mut token)?;
        let name = account.to_string();
        webview.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, _| {
                state(|state| {
                    if let Some(page) = state.pages.get_mut(&name) {
                        page.moves += 1;
                    }
                });
                Ok(())
            })),
            &mut token,
        )?;
        let name = account.to_string();
        webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |webview, arguments| {
                let Some(webview) = webview else { return Ok(()) };
                let worked = arguments.is_some_and(|arguments| flag(|value| arguments.IsSuccess(value)));
                let there = unreal(&text(|value| webview.Source(value)));
                let host = split(&there).map_or("", |(host, _)| host);
                let sign_in = SIGN_IN.contains(&host);
                let named = if sign_in || host == PERSONAL || WORK.contains(&host) { host } else { "another site" };
                let line = format!("{name}: its page {} {named}", if worked { "got to" } else { "couldn't load" });
                later(move || say(line));
                // Microsoft passes through here on its way in as well, for those it knows.
                let at = state(|state| state.pages.get(&name).map(|page| (page.serial, page.moves)));
                if let Some(at) = at.filter(|_| sign_in) {
                    let name = name.clone();
                    after(AT_SIGN_IN, move || {
                        if state(|state| state.pages.get(&name).map(|page| (page.serial, page.moves))) == Some(at) {
                            say(format!("{name}: it stayed there, so nobody is signed in"));
                            fail(&name, "signin");
                        }
                    });
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    listen(id, webview);
    Ok(true)
}

// ---------- What the rest of Drift has to say ----------

/// A tab is going somewhere. One that's off to Outlook will have a pass to give, and one that's
/// signing out takes what there is with it.
pub fn going(id: &str, webview: &ICoreWebView2, address: &str) {
    if !is_on() || !jars::of(id).is_empty() {
        return;
    }
    let address = unreal(address);
    let Some((host, path)) = split(&address) else { return };
    let account = account_of(&address);
    if account.is_none() && !SIGN_IN.contains(&host) {
        return;
    }
    let path = path.to_ascii_lowercase();
    if ["logoff", "logout", "signout"].iter().any(|word| path.contains(word)) {
        say("a tab signed out".into());
        return forget_all();
    }
    if account.is_some_and(|account| !state(|state| state.passes.contains_key(&account))) {
        listen(id, webview);
    }
}

/// A page has been closed.
pub fn closed(id: &str) {
    state(|state| state.listening.remove(id));
}

/// Lets go of every pass, as when the cookies go.
pub fn forget_all() {
    state(|state| {
        state.passes.clear();
        state.boxes.clear();
        state.failed.clear();
        state.opened.clear();
    });
}

/// The settings have changed. Turned off, there's nothing left to know or to listen for.
pub fn changed() {
    if is_on() {
        return;
    }
    let (listening, accounts) = state(|state| {
        state.shapes.clear();
        let accounts: HashSet<String> = state.pages.keys().chain(state.waiting.keys()).cloned().collect();
        (state.listening.keys().cloned().collect::<Vec<_>>(), accounts)
    });
    for account in accounts {
        fail(&account, "off");
    }
    for id in listening {
        stop_listening(&id);
    }
    forget_all();
}

// ---------- Asking ----------

/// What Windows calls the time zone here, which is what Outlook calls it too.
fn zone() -> String {
    let mut known = DYNAMIC_TIME_ZONE_INFORMATION::default();
    unsafe {
        GetDynamicTimeZoneInformation(&mut known);
    }
    let name = String::from_utf16_lossy(&known.TimeZoneKeyName);
    let name = name.split('\0').next().unwrap_or("");
    if name.is_empty() { "UTC".into() } else { name.to_string() }
}

/// The two requests there are, as Outlook's own page writes them: what to do, and the rest.
///
/// They're written out as text because the order counts: Outlook's service has to come upon the
/// `__type` of each part before anything else in it.
fn request(what: &str, from: &str, to: &str) -> Option<(&'static str, String)> {
    let (action, body) = match what {
        "mail" => {
            let field = |name: &str| format!(r#"{{"__type":"PropertyUri:#Exchange","FieldURI":"{name}"}}"#);
            let fields = ["Subject", "From", "DateTimeReceived", "IsRead", "Preview", "ConversationId"].map(field).join(",");
            let newest = field("DateTimeReceived");
            (
                "FindItem",
                format!(
                    r#"{{"__type":"FindItemRequest:#Exchange","ItemShape":{{"__type":"ItemResponseShape:#Exchange","BaseShape":"IdOnly","AdditionalProperties":[{fields}]}},"ParentFolderIds":[{{"__type":"DistinguishedFolderId:#Exchange","Id":"inbox"}}],"Traversal":"Shallow","Paging":{{"__type":"IndexedPageView:#Exchange","BasePoint":"Beginning","Offset":0,"MaxEntriesReturned":30}},"ViewFilter":"Unread","SortOrder":[{{"__type":"SortResults:#Exchange","Order":"Descending","Path":{newest}}}]}}"#
                ),
            )
        }
        "calendar" => (
            "GetCalendarView",
            format!(
                r#"{{"__type":"GetCalendarViewRequest:#Exchange","CalendarId":{{"__type":"TargetFolderId:#Exchange","BaseFolderId":{{"__type":"DistinguishedFolderId:#Exchange","Id":"calendar"}}}},"RangeStart":{},"RangeEnd":{}}}"#,
                json!(from),
                json!(to)
            ),
        ),
        _ => return None,
    };
    let zone = json!(zone());
    let header = format!(
        r#"{{"__type":"JsonRequestHeaders:#Exchange","RequestServerVersion":"V2018_01_08","TimeZoneContext":{{"__type":"TimeZoneContext:#Exchange","TimeZoneDefinition":{{"__type":"TimeZoneDefinitionType:#Exchange","Id":{zone}}}}}}}"#
    );
    Some((action, format!(r#"{{"__type":"{action}JsonRequest:#Exchange","Header":{header},"Body":{body}}}"#)))
}

/// A question the interface has, and what's needed to ask it a second time.
struct Ask {
    account: String,
    what: String,
    how: String,
    action: &'static str,
    body: String,
    again: bool,
}

/// Asks for an account's unread mail, or its calendar between two moments. Answers
/// `{ status, host, text }`, or `{ error }`.
pub fn ask(message: &Value, answer: impl FnOnce(Value) + 'static) {
    let word = |name: &str| message.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let (account, what, how) = (word("account"), word("what"), word("how"));
    let Some((action, body)) = request(&what, &word("from"), &word("to")).filter(|_| valid(&account)) else { return answer(json!({ "error": "failed" })) };
    if how != "asked" && state(|state| state.slow.get(&account).is_some_and(|since| since.elapsed() < AFTER_FAILING)) {
        return answer(json!({ "error": "failed" }));
    }
    go(Ask { account, what, how, action, body, again: false }, Box::new(answer));
}

fn go(ask: Ask, answer: Answer) {
    let (account, how) = (ask.account.clone(), ask.how.clone());
    let then: Then = Box::new(move |pass| match pass {
        Ok(pass) => live::cookies(&pass.service.clone(), move |cookies| send(ask, pass, cookies.unwrap_or_default(), answer)),
        Err(word) => answer(json!({ "error": word })),
    });
    pass_for(&account, &how, then);
}

fn send(ask: Ask, pass: Pass, cookies: Vec<(String, String)>, answer: Answer) {
    let mut headers: Vec<(&str, String)> = pass.headers.clone();
    headers.push(("Action", ask.action.into()));
    headers.push(("Content-Type", "application/json; charset=utf-8".into()));
    headers.push(("Accept", "application/json".into()));
    if !cookies.is_empty() {
        headers.push(("Cookie", live::joined_cookies(&cookies)));
    }
    headers.retain(|(_, value)| !value.contains(['\r', '\n']));
    let address = real(&format!("{}?action={}&app={}", pass.service, ask.action, if ask.what == "mail" { "Mail" } else { "Calendar" }));
    let (agent, body, began) = (live::agent(), ask.body.clone(), Instant::now());
    let carried = Parcel::new((ask, pass, answer));
    std::thread::spawn(move || {
        let got = net::exchange(&address, agent.as_deref(), &headers, Some(body.as_bytes()), LIMIT);
        app::from_worker(move || {
            let (ask, pass, answer) = carried.open();
            finish(ask, pass, got, began.elapsed(), answer);
        });
    });
}

fn finish(ask: Ask, pass: Pass, got: Result<net::Reply, String>, took: Duration, answer: Answer) {
    let (account, what) = (ask.account.clone(), ask.what.clone());
    // Turned off while it was being asked.
    if !is_on() {
        return answer(json!({ "error": "off" }));
    }
    let Ok(reply) = got else {
        say(format!("{account} {what}: no answer after {} ms", took.as_millis()));
        return answer(json!({ "error": "failed" }));
    };
    say(format!("{account} {what}: {} with {} bytes after {} ms", reply.status, reply.body.len(), took.as_millis()));
    let text = String::from_utf8_lossy(&reply.body).into_owned();
    let mut shape = String::new();
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => outline(&value, 0, &mut shape),
        Err(_) => shape.push_str(if text.trim().is_empty() { "nothing" } else if text.trim_start().starts_with('<') { "a page, not data" } else { "not data" }),
    }
    state(|state| state.shapes.insert(format!("{account} {what}, {}", reply.status), shape));
    match reply.status {
        // The pass has run out, or been taken back. Once more with another, and no more than that.
        401 | 403 | 440 | 300..=399 => {
            state(|state| {
                if state.passes.get(&account).is_some_and(|known| known.headers == pass.headers) {
                    state.passes.remove(&account);
                }
            });
            if ask.again {
                say(format!("{account} {what}: a new pass was turned down too"));
                state(|state| state.failed.insert(account, (Instant::now(), "failed")));
                return answer(json!({ "error": "failed" }));
            }
            return go(Ask { again: true, ..ask }, answer);
        }
        429 | 503 => {
            state(|state| state.slow.insert(account, Instant::now()));
            return answer(json!({ "error": "failed" }));
        }
        200 => {
            state(|state| state.slow.remove(&account));
        }
        _ => {}
    }
    answer(json!({ "status": reply.status, "host": pass.host, "text": text }));
}

// ---------- The report ----------

fn plain(text: &str, more: &[u8]) -> bool {
    !text.is_empty() && text.len() <= 80 && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || more.contains(&byte))
}

/// The form a time is written in, if that's what it is.
fn time_form(text: &str) -> Option<&'static str> {
    let bytes = text.as_bytes();
    let time = (19..=36).contains(&bytes.len())
        && bytes[..19].iter().enumerate().all(|(at, byte)| match at {
            4 | 7 => *byte == b'-',
            10 => *byte == b'T',
            13 | 16 => *byte == b':',
            _ => byte.is_ascii_digit(),
        });
    time.then(|| if text.ends_with('Z') { "time in UTC" } else if bytes[19..].iter().any(|byte| matches!(byte, b'+' | b'-')) { "time with offset" } else { "time without zone" })
}

/// Writes the shape of an answer: the names of its parts and the kind of each, never what's in
/// them. Of what's written, only the service's own words for what something is, or what went
/// wrong, are repeated.
fn outline(value: &Value, depth: usize, into: &mut String) {
    if into.len() > SHAPE {
        return;
    }
    match value {
        Value::Null => into.push_str("null"),
        Value::Bool(_) => into.push_str("yes/no"),
        Value::Number(_) => into.push_str("number"),
        Value::String(text) => into.push_str(time_form(text).unwrap_or(if text.is_empty() { "empty text" } else { "text" })),
        Value::Array(items) => {
            let _ = write!(into, "[{}] ", items.len());
            if let Some(first) = items.first() {
                outline(first, depth + 1, into);
            }
        }
        Value::Object(_) if depth > 12 => into.push_str("{...}"),
        Value::Object(parts) => {
            into.push_str("{ ");
            for (at, (name, value)) in parts.iter().enumerate() {
                if at > 0 {
                    into.push_str(", ");
                }
                into.push_str(if plain(name, b"_$.") { name } else { "?" });
                into.push_str(": ");
                match value.as_str() {
                    Some(word) if matches!(name.as_str(), "__type" | "ResponseClass" | "ResponseCode" | "ExceptionName") && plain(word, b"_:#.") => into.push_str(word),
                    _ => outline(value, depth + 1, into),
                }
            }
            into.push_str(" }");
        }
    }
}

/// What has come of asking Outlook, for somebody to read.
pub fn report() -> String {
    let mut told = format!("Drift {}, Outlook report\nengine {}, {}\n", env!("CARGO_PKG_VERSION"), util::engine(), if is_on() { "turned on" } else { "turned off" });
    told.push_str("Status codes and the shape of answers only: no mail, no names, no sign-in.\nseconds ago, what happened\n");
    state(|state| {
        if state.said.is_empty() {
            told.push_str("nothing asked yet: point at a pinned Outlook tab first\n");
        }
        for (at, line) in &state.said {
            let _ = writeln!(told, "{:>6} {line}", at.elapsed().as_secs());
        }
        let mut shapes: Vec<_> = state.shapes.iter().collect();
        shapes.sort();
        for (what, shape) in shapes {
            let _ = writeln!(told, "\nThe last answer, {what}:\n{shape}");
        }
    });
    told
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts() {
        assert_eq!(account_of("https://outlook.live.com/mail/0/inbox").as_deref(), Some("personal/0"));
        assert_eq!(account_of("https://outlook.live.com/calendar/1/view/week?x").as_deref(), Some("personal/1"));
        assert_eq!(account_of("https://outlook.live.com").as_deref(), Some("personal/0"));
        assert_eq!(account_of("https://outlook.cloud.microsoft/mail/").as_deref(), Some("work"));
        assert_eq!(account_of("https://outlook.live.com.example.com/mail/0/"), None);
        assert_eq!(account_of("http://outlook.live.com/mail/0/"), None);
        assert!(valid("personal/0") && valid("work") && !valid("personal/") && !valid("personal/../x"));
    }

    #[test]
    fn services() {
        let of = |address| service_of(address).map(|(service, _, slot)| (service, slot));
        assert_eq!(of("https://outlook.live.com/owa/0/service.svc?action=FindItem"), Some(("https://outlook.live.com/owa/0/service.svc".into(), Some("0".into()))));
        assert_eq!(of("https://outlook.office.com/owa/startupdata.ashx?app=Mail"), Some(("https://outlook.office.com/owa/service.svc".into(), None)));
        assert_eq!(of("https://outlook.office.com/owa/team@example.com/service.svc"), None);
        assert_eq!(of("https://attachment.outlook.live.net/owa/service.svc"), None);
        assert_eq!(of("https://outlook.live.com/owa/0/other.ashx"), None);
    }

    #[test]
    fn only_two_requests() {
        for (what, action) in [("mail", "FindItem"), ("calendar", "GetCalendarView")] {
            let (does, body) = request(what, "2026-12-21T00:00:00Z", "\"} odd").unwrap();
            assert_eq!(does, action);
            assert!(serde_json::from_str::<Value>(&body).is_ok(), "{body}");
            assert!(body.starts_with("{\"__type\""));
        }
        assert!(request("DeleteItem", "", "").is_none());
    }

    #[test]
    fn outlines_hold_no_content() {
        let mut told = String::new();
        outline(&json!({ "ResponseClass": "Success", "ResponseCode": "a secret with spaces", "Subject": "Rent", "At": "2026-12-21T10:00:00Z", "me@example.com": 4, "Items": [{ "Name": "Ann" }, { "Name": "Bo" }] }), 0, &mut told);
        for private in ["Rent", "Ann", "Bo", "secret", "me@", "2026", "example"] {
            assert!(!told.contains(private), "{private} in {told}");
        }
        assert!(told.contains("ResponseClass: Success") && told.contains("[2] { Name: text }") && told.contains("time in UTC"));
    }
}
