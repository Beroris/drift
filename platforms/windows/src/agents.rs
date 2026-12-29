//! AI tools in the browser: who's connected, which tabs each may use, and what each tool does.
//!
//! A tool works in tabs of its own, which Drift opens behind the owner's and lists apart from
//! them. It reaches one of the owner's tabs only once the owner has shared it, from a card that
//! names the tool and its reason. Every limit is held here, whatever the tool was told:
//!
//! - Nothing happens while AI tools are off in Settings, and turning them off cuts every tool off.
//! - A tool new to this PC is let in only once the owner says yes.
//! - A tool sees its own tabs and the ones shared with it, by names of its own (`t1`), and nothing
//!   of the rest: not even how many there are, nor whether a request matched any of them.
//! - Its tabs only go to web pages: anything else they set off for, redirects included, is
//!   stopped. They don't download, ask for permissions, save passwords or fill in forms by
//!   themselves.
//! - A shared tab is shared on the site it was on. Once it goes to another, whoever took it there,
//!   it's no longer shared: the owner is asked again.
//! - No file from a page a tool has used lands in the owner's folder, whoever presses what: see [`had`]. That
//!   goes for a shared tab too, once a tool has done anything there. fetch.rs has the one way a tool can fetch
//!   a file.
//! - A password field is never read or typed in.
//! - What's in a page's frames is read and used only where they're from the same site as the page, to
//!   the scheme and port, and only while the frame can be seen. The limits above hold in them too.
//! - A click never goes to a frame from another site.
//! - Nothing reaches cookies, saved passwords, history or settings: no tool asks for them, and no
//!   tool runs a script of its own.
//!
//! The tools themselves are listed and described in the `drift-mcp` crate, apart from Windows.

use crate::app::{after, app, call_off, emit, in_time};
use crate::view::{flag, text};
use crate::{bridge, log, page, peek, pipe, private, rest};
use drift_mcp::address;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{DevToolsProtocolEventReceivedEventHandler, PermissionRequestedEventHandler, ScriptDialogOpeningEventHandler};
use windows::Win32::UI::WindowsAndMessaging::{FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx, GetForegroundWindow};
use windows::core::{Interface, PCWSTR};

/// The script world tools' scripts run in, apart from the page's and from Drift's own.
const WORLD: &str = "drift-ai";
/// How long a tool waits for the owner's answer before it's told to ask again.
const ASK_WAIT: u64 = 55_000;
/// How long a page may take to load before a tool is told it's still loading.
const LOAD_WAIT: u64 = 30_000;
/// How long a picture may take.
const SHOT_WAIT: u64 = 20_000;
/// How long a script in a page may take, `wait_for` aside.
const SCRIPT_WAIT: u64 = 15_000;
/// How long a page is given to hear of the mouse before a click. After that nothing is pressed.
const HEARD_WAIT: u64 = 5_000;
/// How long a tool leaves a tab of its own alone before the tab is put to sleep, so that one kept
/// open while the tool thinks costs next to nothing.
const NAP_AFTER: u64 = 30_000;
/// How long a page that was asleep has to catch up before a tool's call goes on: what came for it
/// meanwhile (a page being developed says it has changed, say) is dealt with first.
const WAKE_WAIT: u64 = 400;
/// How many console messages are kept for each tab.
const KEPT_MESSAGES: usize = 300;

type Reply = Box<dyn FnOnce(Value)>;
pub type Done = Box<dyn FnOnce(Result<Value, String>)>;

#[derive(Default)]
struct State {
    on: bool,
    /// The interface has loaded its part of this, so what a tool does can be shown.
    ready: bool,
    clients: HashMap<u64, Client>,
    /// Requests for one of the owner's tabs that the owner hasn't answered, by number.
    asks: HashMap<u64, Ask>,
    asked: u64,
    /// Tabs that were a tool's own and are being closed. Nothing they start is the owner's.
    leaving: HashSet<String>,
    /// Tools the owner stopped while Drift has been running: asked about again if they come back.
    stopped: HashSet<String>,
    /// Waiting for a page to finish loading, by tab.
    loads: HashMap<String, Vec<Box<dyn FnOnce(bool)>>>,
    /// When each tab a tool may use last set off for a page.
    going: HashMap<String, std::time::Instant>,
    /// When each page last finished loading, and whether it loaded.
    arrived: HashMap<String, (std::time::Instant, bool)>,
    /// Tabs whose page was a tool's, and those that a page of theirs opened. No file they start is ever put
    /// among the owner's, whoever presses what: see [`had`].
    had: HashSet<String>,
    /// The tools' own tabs whose page has closed, and those the owner kept whose page has: see [`back`].
    past: HashSet<String>,
    /// Pages that can reach one another, by the number they share: one opened the other, and the engine keeps that.
    kin: HashMap<String, u64>,
    made: u64,
    /// Which page opened a tab, for one of [`had`] that has had no page of its own yet: see [`withheld`].
    empty: HashMap<String, String>,
}

struct Client {
    /// What the owner's yes is kept under: the program that started the tool, and its name.
    key: String,
    name: String,
    program: String,
    allowed: Allowed,
    tabs: Vec<Tab>,
    /// The tab used last, by its short name.
    last: Option<String>,
    next: u32,
    /// The request it has open, if any.
    ask: Option<u64>,
}

enum Allowed {
    Yes,
    No,
    /// The owner hasn't said. Calls made meanwhile wait, and are let go if they wait too long.
    Asking(Vec<(Rc<Cell<bool>>, Box<dyn FnOnce(bool)>)>),
}

struct Tab {
    short: String,
    id: String,
    /// The site a shared tab was shared on; nothing for a tab of the tool's own.
    shared: Option<String>,
    /// The page's console, once a tool has used the tab: the engine's listeners, and what they
    /// heard.
    listening: Vec<(ICoreWebView2DevToolsProtocolEventReceiver, i64)>,
    console: Rc<RefCell<VecDeque<Value>>>,
    /// The tool has changed how the page is shown or added CSS, which comes off when the tab
    /// stops being shared.
    changed: bool,
    /// Calls under way on it, and what will put it to sleep once there have been none for a while.
    calls: u32,
    nap: Option<usize>,
}

struct Ask {
    client: u64,
    /// What the card says: the tool, its reason and what it's looking for.
    card: Value,
    /// The call waiting on the answer, if one still is.
    waiter: Option<Reply>,
    /// The answer, once there is one and nobody was waiting for it: a tab's short name, or nothing.
    answer: Option<Option<String>>,
    /// Counts the calls that have waited, so a wait that ran out can't end a later one.
    turn: u64,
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

// ---------------------------------------------------------------------------------------------
// Turning it on and off, and who's connected
// ---------------------------------------------------------------------------------------------

/// The settings have changed: opens or closes the way in. Off, every tool is cut off at once,
/// its tabs close and what was shared stops being shared.
pub fn settled(settings: &Value) {
    let wanted = settings.get("aiTools").and_then(Value::as_bool).unwrap_or(false) && !private::is();
    if state(|state| std::mem::replace(&mut state.on, wanted)) == wanted {
        return;
    }
    if wanted {
        // The first time, the interface loads its part when it's told below, and says so: [`told`].
        if state(|state| state.ready) {
            pipe::open();
        }
    } else {
        pipe::close();
        let all: Vec<u64> = state(|state| state.clients.keys().copied().collect());
        for connection in all {
            gone(connection);
        }
    }
    tell();
}

/// Whether a page was only opened to have its picture taken, by ui/chrome/stills.js. Nobody is there
/// to answer for it, so it's held to what a tool's own tab is, and it opens nothing.
pub fn glimpse(id: &str) -> bool {
    id.starts_with("glimpse-")
}

/// Whether a tab is one of a tool's own, or is to be held to the same.
pub fn owns(id: &str) -> bool {
    glimpse(id) || state(|state| state.leaving.contains(id) || state.clients.values().any(|client| client.tabs.iter().any(|tab| tab.id == id && tab.shared.is_none())))
}

/// A tool has connected and said who it is.
pub fn hello(connection: u64, who: Value) {
    if !state(|state| state.on) {
        pipe::cut(connection);
        return;
    }
    let said = |key: &str| who["said"].get(key).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let name = Some(said("title")).filter(|title| !title.is_empty()).unwrap_or_else(|| drift_mcp::client_name(&said("name")));
    let program = who.get("program").and_then(Value::as_str).unwrap_or("").to_string();
    let path = who.get("path").and_then(Value::as_str).unwrap_or("").to_lowercase();
    let key = format!("{path}|{}", name.to_lowercase());
    let known = allowed_list().iter().any(|kept| kept.get("key").and_then(Value::as_str) == Some(key.as_str()));
    let stopped = state(|state| state.stopped.contains(&key));
    log!("ai tools: {name} ({program}) connected as {connection}, known {known}");
    let allowed = if known && !stopped { Allowed::Yes } else { Allowed::Asking(Vec::new()) };
    let asking = matches!(allowed, Allowed::Asking(_));
    state(|state| state.clients.insert(connection, Client { key, name: name.clone(), program: program.clone(), allowed, tabs: Vec::new(), last: None, next: 1, ask: None }));
    if asking {
        nudge();
    }
    tell();
}

/// A tool has gone: its tabs close, unless the owner is looking at one, and what was shared with
/// it stops being shared.
pub fn gone(connection: u64) {
    let Some(client) = state(|state| state.clients.remove(&connection)) else { return };
    log!("ai tools: {} went", client.name);
    if let Allowed::Asking(waiting) = client.allowed {
        drop(waiting);
    }
    if let Some(number) = client.ask
        && let Some(ask) = state(|state| state.asks.remove(&number))
    {
        if let Some(waiter) = ask.waiter {
            waiter(json!({ "error": "The tool went before the owner answered." }));
        }
    }
    crate::fetch::gone(connection);
    for tab in client.tabs {
        let id = tab.id.clone();
        let own = tab.shared.is_none();
        let_go(tab);
        if own {
            leave(&id);
        }
    }
    tell();
}

/// Whether a tab was a tool's own and is only waiting to be closed.
pub fn leaving(id: &str) -> bool {
    state(|state| state.leaving.contains(id))
}

/// A page has closed: nothing more can come from it. Its tab may still be there, and have it again: see
/// [`back`].
pub fn shut(id: &str) {
    let not_theirs = !glimpse(id) && (owns(id) || had(id));
    state(|state| {
        if not_theirs {
            state.past.insert(id.to_string());
        }
        state.leaving.remove(id);
        state.had.remove(id);
        state.kin.remove(id);
        state.arrived.remove(id);
        state.empty.remove(id);
    });
}

/// A tab whose page was put away, or that's pinned and was closed, has its page again. If a tool had a hand
/// in it, that page is one a tool chose, and no more the owner's than it was.
fn back(id: &str) {
    let again = state(|state| state.past.remove(id));
    if again && !owns(id) {
        state(|state| state.had.insert(id.to_string()));
    }
}

/// Whether a tab has a page that was a tool's. What the tool did there may be behind any file it starts, at
/// once or much later, and nothing on the page can tell that from what the owner presses. So the page keeps
/// this for as long as it's there, and what comes of it as well. The owner gets a file by opening the page
/// themselves: a tab they send elsewhere is given a new page, which is theirs. One of the owner's that they
/// shared is the same once the tool has done anything there: see [`touch`].
pub fn had(id: &str) -> bool {
    state(|state| state.had.contains(id))
}

/// A tool is about to do something in a page that the page can notice. In one of the owner's, that makes it a
/// page a tool [`had`], from here on: a script there can wait for as long as it likes before it acts on it. So
/// are the pages it can send somewhere, which are those it opened and those that opened it.
fn touch(id: &str) {
    if owns(id) {
        return;
    }
    let fresh: Vec<String> = state(|state| {
        let group = state.kin.get(id).copied();
        let kin: Vec<String> = state.kin.iter().filter(|(other, number)| Some(**number) == group && *other != id).map(|(other, _)| other.clone()).collect();
        std::iter::once(id.to_string()).chain(kin).filter(|each| state.had.insert(each.clone())).collect()
    });
    for id in fresh {
        emit(json!({ "e": "ai.had", "id": id }));
    }
}

/// Has a page drawn to be looked at. One that was out of sight is told so.
pub fn draw(id: &str) -> bool {
    if !peek::drawn(id) {
        touch(id);
    }
    peek::hold(id)
}

/// A tool has one of the owner's tabs loaded again, which has had no page for a while. What the page does as it
/// loads is the tool's doing.
fn touch_unloaded(id: &str) {
    if owns(id) {
        return;
    }
    state(|state| state.past.insert(id.to_string()));
    emit(json!({ "e": "ai.had", "id": id }));
}

/// The engine has made a page the opener of another, so each can send the other somewhere: see [`touch`]. A
/// link can ask that it doesn't, but the engine doesn't say so.
pub fn linked(id: &str, opener: &str) {
    state(|state| {
        state.made += 1;
        let group = *state.kin.entry(opener.to_string()).or_insert(state.made);
        state.kin.insert(id.to_string(), group);
    });
}

/// The interface is about to have a page made for a tab. Either the owner has sent it somewhere themselves,
/// and the page is theirs, or it's to be marked as the one before it was, which may have been in an earlier
/// run of Drift. See [`had`].
pub fn coming(id: &str, chosen: bool, marked: bool) {
    if chosen {
        crate::fetch::forget(id);
    }
    state(|state| {
        if chosen {
            state.past.remove(id);
            state.had.remove(id);
        } else if marked {
            state.past.insert(id.to_string());
        }
    });
}

/// A page has opened another, which is no more the owner's doing than the first was.
pub fn opened(id: &str, opener: &str) {
    state(|state| {
        // Its opener may have closed since.
        if state.had.contains(opener) || state.past.contains(opener) {
            state.had.insert(id.to_string());
            state.empty.insert(id.to_string(), opener.to_string());
        }
    });
}

/// A tab has a page of its own now, whatever it opened for.
pub fn filled(id: &str) {
    state(|state| state.empty.remove(id));
}

/// A file was kept from the owner's folder, for a tab that a tool [`had`]. They're told how to have it, and a
/// tool that may use the tab is told how it can. The engine closes a tab that only opened for a file, so for
/// one of those it's said of the page that opened it, which is where the owner is.
pub fn withheld(id: &str, address: &str) {
    let opener = state(|state| state.empty.get(id).filter(|opener| state.had.contains(*opener)).cloned());
    let id = opener.as_deref().unwrap_or(id);
    heard(id, json!({ "kind": "drift", "text": "Drift stopped a file from downloading. Use the download tool for the one you want." }));
    emit(json!({ "e": "ai.withheld", "id": id, "url": address }));
}

/// Has the interface close a tab that was a tool's own. Until it has, what the page was up to is still
/// held to what a tool may do.
fn leave(id: &str) {
    state(|state| state.leaving.insert(id.to_string()));
    crate::fetch::closed(id);
    emit(json!({ "e": "ai.close", "id": id }));
}

/// Stops listening to a tab, and takes off what the tool changed about one that was the owner's.
fn let_go(tab: Tab) {
    if let Some(nap) = tab.nap {
        call_off(nap);
    }
    for (receiver, token) in &tab.listening {
        unsafe {
            let _ = receiver.remove_DevToolsProtocolEventReceived(*token);
        }
    }
    if tab.shared.is_some() {
        if tab.changed {
            page::tool(&tab.id, "Emulation.clearDeviceMetricsOverride", &json!({}), |_| {});
            page::redress(&tab.id);
            page::run_in(&tab.id, WORLD, drift_mcp::page_script("removeCss", &json!({})), |_| {});
        }
        // A file it has clicked for there, and that hasn't set off, isn't to come of what the owner does next.
        crate::fetch::given_back(&tab.id);
        emit(json!({ "e": "ai.shared", "id": tab.id, "on": false }));
    }
}

/// The interface has loaded its part and asks how things stand. Tools are let in from now on.
pub fn told() {
    let on = state(|state| {
        state.ready = true;
        state.on
    });
    if on {
        pipe::open();
    }
    tell();
}

/// Tells the interface who's connected and which tabs each has, for the sidebar and Settings.
pub fn tell() {
    let (on, clients, asks) = state(|state| {
        let mut clients: Vec<(u64, Value)> = state
            .clients
            .iter()
            .map(|(number, client)| {
                let own: Vec<&str> = client.tabs.iter().filter(|tab| tab.shared.is_none()).map(|tab| tab.id.as_str()).collect();
                let shared: Vec<&str> = client.tabs.iter().filter(|tab| tab.shared.is_some()).map(|tab| tab.id.as_str()).collect();
                let allowed = match client.allowed {
                    Allowed::Yes => "yes",
                    Allowed::No => "no",
                    Allowed::Asking(_) => "asking",
                };
                (*number, json!({ "client": number, "name": client.name, "program": client.program, "allowed": allowed, "tabs": own, "shared": shared }))
            })
            .collect();
        clients.sort_by_key(|(number, _)| *number);
        let mut asks: Vec<(u64, Value)> = state.asks.iter().filter(|(_, ask)| ask.answer.is_none()).map(|(number, ask)| (*number, ask.card.clone())).collect();
        asks.sort_by_key(|(number, _)| *number);
        (state.on, clients.into_iter().map(|(_, client)| client).collect::<Vec<_>>(), asks.into_iter().map(|(_, ask)| ask).collect::<Vec<_>>())
    });
    let known: Vec<Value> = allowed_list().iter().map(|kept| json!({ "key": kept["key"], "name": kept["name"], "program": kept["program"] })).collect();
    // Settings lists them too.
    // For Settings to say how a tool is pointed at this copy of Drift.
    let exe = std::env::current_exe().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    bridge::tell_all(json!({ "e": "ai", "on": on, "clients": clients, "asks": asks, "known": known, "exe": exe, "downloads": crate::fetch::shown() }));
}

/// The tools the owner has said yes to, on this PC.
fn allowed_list() -> Vec<Value> {
    bridge::stored("agents").get("allowed").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn keep_allowed(list: Vec<Value>) {
    bridge::save("agents", &json!({ "allowed": list }));
}

/// Lets the owner know something is waiting for them, without taking them away from what they're
/// doing: the taskbar button lights up until Drift comes forward.
pub fn nudge() {
    if crate::util::quiet() {
        return;
    }
    let hwnd = app(|app| app.hwnd);
    unsafe {
        if GetForegroundWindow() != hwnd {
            let flash = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd, dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG, uCount: 0, dwTimeout: 0 };
            let _ = FlashWindowEx(&flash);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// What the owner says, from the interface
// ---------------------------------------------------------------------------------------------

/// The owner's yes or no to a tool connecting. With `remember`, a yes holds the next time too.
pub fn allow(connection: u64, yes: bool, remember: bool) {
    let waiting = state(|state| {
        let client = state.clients.get_mut(&connection)?;
        if yes {
            state.stopped.remove(&client.key);
        }
        let before = std::mem::replace(&mut client.allowed, if yes { Allowed::Yes } else { Allowed::No });
        Some((client.key.clone(), client.name.clone(), client.program.clone(), before))
    });
    let Some((key, name, program, before)) = waiting else { return };
    if yes && remember {
        let mut list = allowed_list();
        list.retain(|kept| kept.get("key").and_then(Value::as_str) != Some(key.as_str()));
        list.push(json!({ "key": key, "name": name, "program": program }));
        keep_allowed(list);
    }
    if let Allowed::Asking(waiting) = before {
        for (alive, go) in waiting {
            if alive.get() {
                go(yes);
            }
        }
    }
    tell();
}

/// Forgets the owner's yes to a tool, which is asked about again next time.
pub fn forget(key: &str) {
    let mut list = allowed_list();
    list.retain(|kept| kept.get("key").and_then(Value::as_str) != Some(key));
    keep_allowed(list);
    tell();
}

/// The owner stopped a tool: it's cut off, its tabs close, and if it comes back it's asked about
/// again.
pub fn stop(connection: u64) {
    if let Some(key) = state(|state| state.clients.get(&connection).map(|client| client.key.clone())) {
        state(|state| state.stopped.insert(key));
    }
    pipe::cut(connection);
    gone(connection);
}

/// The owner took a tab back, or it can't be shared any more (its workspace locked): no tool may
/// use it now.
pub fn unshare(id: &str) {
    let taken: Vec<Tab> = state(|state| {
        let mut taken = Vec::new();
        for client in state.clients.values_mut() {
            if let Some(at) = client.tabs.iter().position(|tab| tab.id == id && tab.shared.is_some()) {
                taken.push(client.tabs.remove(at));
            }
        }
        taken
    });
    if !taken.is_empty() {
        for tab in taken {
            let_go(tab);
        }
        tell();
    }
}

/// A tab has closed for good in the interface, or the owner has kept it: no tool has it any more.
pub fn closed(id: &str, kept: bool) {
    crate::fetch::closed(id);
    let mut naps = Vec::new();
    let there = crate::view::webview(id).is_some();
    let had = state(|state| {
        if kept && there {
            state.leaving.remove(id);
            state.had.insert(id.to_string());
        } else if kept {
            // It has no page yet, or no more. The next one it has is marked as it's made: [`back`].
            state.leaving.remove(id);
            state.past.insert(id.to_string());
        } else if state.clients.values().any(|client| client.tabs.iter().any(|tab| tab.id == id && tab.shared.is_none())) {
            // Its page is still there for a moment.
            state.leaving.insert(id.to_string());
        }
        state.loads.remove(id);
        state.going.remove(id);
        state.arrived.remove(id);
        let mut had = false;
        for client in state.clients.values_mut() {
            let before = client.tabs.len();
            client.tabs.retain(|tab| {
                if tab.id == id
                    && let Some(nap) = tab.nap
                {
                    naps.push(nap);
                }
                tab.id != id
            });
            had |= client.tabs.len() != before;
        }
        had
    });
    for nap in naps {
        call_off(nap);
    }
    // One that's still there is the owner's now, and goes by the owner's settings.
    if let Some(webview) = crate::view::webview(id).filter(|_| !leaving(id)) {
        crate::view::apply(&webview);
        unsafe {
            if let Ok(settings) = webview.Settings() {
                let _ = settings.SetAreDefaultScriptDialogsEnabled(true);
            }
        }
    }
    if had {
        tell();
    }
}

/// The owner's answer to a request for a tab: the tab they picked, or nothing for no. `at` is
/// where it was when they picked it.
pub fn answer(number: u64, id: Option<&str>, at: &str) {
    let Some(ask) = state(|state| state.asks.remove(&number)) else { return };
    let given = id.and_then(|id| share(ask.client, id, at));
    state(|state| {
        if let Some(client) = state.clients.get_mut(&ask.client) {
            client.ask = None;
        }
    });
    match ask.waiter {
        Some(waiter) => waiter(given_answer(ask.client, given)),
        // Nobody's waiting now: it's said the next time the tool asks.
        None => state(|state| {
            if let Some(client) = state.clients.get_mut(&ask.client) {
                state.asked += 1;
                let kept = state.asked;
                client.ask = Some(kept);
                state.asks.insert(kept, Ask { client: ask.client, card: Value::Null, waiter: None, answer: Some(given), turn: 0 });
            }
        }),
    }
    tell();
}

/// Shares one of the owner's tabs with a tool, if it may be shared: a tab with a page in it, not
/// a tool's own and not one of Drift's own pages or an extension's. Nor one that has gone to
/// another site since it was picked `at` an address: that's not the page the owner meant. Gives its short name.
fn share(connection: u64, id: &str, at: &str) -> Option<String> {
    let webview = crate::view::webview(id)?;
    if app(|app| app.views.get(id).is_some_and(|view| view.mini)) || owns(id) || id.starts_with('~') {
        return None;
    }
    let address = unsafe { text(|value| webview.Source(value)) };
    let scheme = address::scheme(&address).unwrap_or_default();
    if !matches!(scheme.as_str(), "http" | "https" | "file") || address::site(&address) != address::site(at) {
        return None;
    }
    let short = state(|state| {
        let client = state.clients.get_mut(&connection)?;
        if let Some(tab) = client.tabs.iter().find(|tab| tab.id == id) {
            return Some(tab.short.clone());
        }
        let short = format!("t{}", client.next);
        client.next += 1;
        client.tabs.push(Tab { short: short.clone(), id: id.to_string(), shared: Some(address::site(&address)), listening: Vec::new(), console: Rc::default(), changed: false, calls: 0, nap: None });
        client.last = Some(short.clone());
        Some(short)
    })?;
    let name = state(|state| state.clients.get(&connection).map(|client| client.name.clone())).unwrap_or_default();
    emit(json!({ "e": "ai.shared", "id": id, "on": true, "name": name, "client": connection }));
    log!("ai tools: tab {id} shared with {connection} as {short}");
    Some(short)
}

fn given_answer(connection: u64, given: Option<String>) -> Value {
    match given {
        Some(short) => {
            let (address, title) = describe(&tab_id(connection, &short).unwrap_or_default());
            json!({ "ok": { "text": format!("The owner shared a tab with you: {short}. It's yours to use until they take it back, close it, or it goes to another site."), "page": { "tab": short, "url": address, "title": title } } })
        }
        None => json!({ "ok": { "text": "The owner didn't share a tab." } }),
    }
}

fn tab_id(connection: u64, short: &str) -> Option<String> {
    state(|state| state.clients.get(&connection)?.tabs.iter().find(|tab| tab.short == short).map(|tab| tab.id.clone()))
}

fn describe(id: &str) -> (String, String) {
    match crate::view::webview(id) {
        Some(webview) => unsafe { (text(|value| webview.Source(value)), text(|value| webview.DocumentTitle(value))) },
        None => (String::new(), String::new()),
    }
}

// ---------------------------------------------------------------------------------------------
// What pages do, as the engine says
// ---------------------------------------------------------------------------------------------

/// A page is setting off for `address`. Says whether to stop it: a tool's own tab only goes to
/// web pages. A shared tab that leaves the site it was shared on stops being shared.
pub fn starting(id: &str, address: &str) -> bool {
    let (own, leaving) = state(|state| {
        let mut own = glimpse(id);
        let mut leaving = false;
        let mut used = false;
        for client in state.clients.values() {
            for tab in client.tabs.iter().filter(|tab| tab.id == id) {
                used = true;
                match &tab.shared {
                    None => own = true,
                    Some(site) => leaving |= address::site(address) != *site,
                }
            }
        }
        if used {
            state.going.insert(id.to_string(), std::time::Instant::now());
        }
        (own, leaving)
    });
    if own && !address::web(address) {
        log!("ai tools: stopped {id} going to a page that isn't on the web");
        heard(id, json!({ "kind": "drift", "text": format!("Drift stopped this tab going to {}: tools' tabs only go to web pages.", address.chars().take(80).collect::<String>()) }));
        return true;
    }
    // It may be the file a tool has clicked for, which another site can hold: then the page stays where it is.
    // If it does go, [`committed`] sees to it.
    if leaving && !crate::fetch::awaits(id) {
        unshare(id);
    }
    false
}

/// A page has arrived at `address`. If a tab was shared on another site it isn't shared now: this
/// is where it's certain, should it have set off before it was shared.
pub fn committed(id: &str, address: &str) {
    let left = state(|state| state.clients.values().flat_map(|client| client.tabs.iter()).any(|tab| tab.id == id && tab.shared.as_ref().is_some_and(|site| address::site(address) != *site)));
    if left {
        unshare(id);
    }
}

/// A page has finished loading, or failed to.
pub fn loaded(id: &str, ok: bool) {
    let waiting = state(|state| {
        state.arrived.insert(id.to_string(), (std::time::Instant::now(), ok));
        state.loads.remove(id)
    })
    .unwrap_or_default();
    for then in waiting {
        then(ok);
    }
}

/// A tool's tab opened a new window: it becomes another tab of that tool's. Gives the tool's name,
/// if it was one of a tool's tabs.
pub fn adopt(id: &str, opener: &str) -> Option<String> {
    state(|state| {
        let client = state.clients.values_mut().find(|client| client.tabs.iter().any(|tab| tab.id == opener && tab.shared.is_none()))?;
        let short = format!("t{}", client.next);
        client.next += 1;
        client.tabs.push(Tab { short, id: id.to_string(), shared: None, listening: Vec::new(), console: Rc::default(), changed: false, calls: 0, nap: None });
        Some(client.name.clone())
    })
    .inspect(|_| tell())
}

/// Sets up a tool's own tab as its page is made: it saves no passwords, fills in nothing by
/// itself, asks for no permissions and shows no dialogs.
pub fn dress(id: &str, webview: &ICoreWebView2) {
    back(id);
    if !owns(id) {
        return;
    }
    limit(id, webview);
    unsafe {
        if glimpse(id)
            && let Ok(webview) = webview.cast::<ICoreWebView2_8>()
        {
            let _ = webview.SetIsMuted(true);
        }
        let mut token = 0i64;
        let name = id.to_string();
        // One the owner has kept asks them like any other tab. A second file is answered in `downloads::watch`.
        let refuse = PermissionRequestedEventHandler::create(Box::new(move |_, arguments| {
            let ours = arguments.filter(|arguments| owns(&name) && crate::view::wanted(arguments) != COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS);
            ours.map_or(Ok(()), |arguments| crate::view::refuse(&arguments))
        }));
        let _ = webview.add_PermissionRequested(&refuse, &mut token);
        let name = id.to_string();
        let _ = webview.add_ScriptDialogOpening(
            &ScriptDialogOpeningEventHandler::create(Box::new(move |_, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT;
                let _ = arguments.Kind(&mut kind);
                let message = text(|value| arguments.Message(value));
                // An alert is closed; anything that asks a question is answered no.
                let what = match kind {
                    COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT | COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD => {
                        let _ = arguments.Accept();
                        "alert"
                    }
                    _ => "question, answered no",
                };
                heard(&name, json!({ "kind": "dialog", "text": format!("The page showed a dialog ({what}): {message}") }));
                Ok(())
            })),
            &mut token,
        );
    }
}

/// Holds a tool's own tab to what the owner's settings would otherwise allow. Said again whenever
/// the settings are, which would undo it.
pub fn limit(id: &str, webview: &ICoreWebView2) {
    if !owns(id) {
        return;
    }
    unsafe {
        let Ok(settings) = webview.Settings() else { return };
        let _ = settings.SetAreDefaultScriptDialogsEnabled(false);
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = settings.SetIsPasswordAutosaveEnabled(false);
            let _ = settings.SetIsGeneralAutofillEnabled(false);
        }
    }
}

/// Keeps a console message for the tools using a tab.
fn heard(id: &str, message: Value) {
    let logs: Vec<Rc<RefCell<VecDeque<Value>>>> = state(|state| state.clients.values().flat_map(|client| client.tabs.iter().filter(|tab| tab.id == id).map(|tab| tab.console.clone())).collect());
    for log in logs {
        let mut log = log.borrow_mut();
        if log.len() >= KEPT_MESSAGES {
            log.pop_front();
        }
        log.push_back(message.clone());
    }
}

/// A file started in a tool's own tab without [`crate::fetch`] having caught it, and was stopped.
/// If no tool is at work there it may have been the owner who pressed it: the interface says why
/// nothing came.
pub fn stopped(id: &str) {
    heard(id, json!({ "kind": "drift", "text": "Drift stopped a file from downloading. Use the download tool for the one you want." }));
    if state(|state| state.clients.values().any(|client| client.tabs.iter().any(|tab| tab.id == id && tab.calls == 0))) {
        emit(json!({ "e": "ai.blocked", "id": id }));
    }
}

/// Starts listening to a tab's console, once a tool uses it.
fn listen(connection: u64, short: &str, id: &str) {
    let fresh = state(|state| state.clients.get(&connection).and_then(|client| client.tabs.iter().find(|tab| tab.short == short)).is_some_and(|tab| tab.listening.is_empty()));
    let Some(webview) = crate::view::webview(id).filter(|_| fresh) else { return };
    let mut listening = Vec::new();
    for event in ["Runtime.consoleAPICalled", "Runtime.exceptionThrown"] {
        let name = id.to_string();
        unsafe {
            let Ok(receiver) = webview.GetDevToolsProtocolEventReceiver(PCWSTR(crate::util::wide(event).as_ptr())) else { continue };
            let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, arguments| {
                if let Some(arguments) = arguments
                    && let Ok(about) = serde_json::from_str::<Value>(&text(|value| arguments.ParameterObjectAsJson(value)))
                {
                    heard(&name, console_line(event, &about));
                }
                Ok(())
            }));
            let mut token = 0i64;
            if receiver.add_DevToolsProtocolEventReceived(&handler, &mut token).is_ok() {
                listening.push((receiver, token));
            }
        }
    }
    state(|state| {
        if let Some(tab) = state.clients.get_mut(&connection).and_then(|client| client.tabs.iter_mut().find(|tab| tab.short == short)) {
            tab.listening = listening;
        }
    });
    // The engine tells over what the page said before, too.
    page::tool(id, "Runtime.enable", &json!({}), |_| {});
}

/// One console message, as a tool is told it.
fn console_line(event: &str, about: &Value) -> Value {
    if event == "Runtime.exceptionThrown" {
        let details = &about["exceptionDetails"];
        let text = details["exception"]["description"].as_str().or(details["text"].as_str()).unwrap_or("error");
        return json!({ "kind": "exception", "text": text.chars().take(2000).collect::<String>(), "at": format!("{}:{}", details["url"].as_str().unwrap_or(""), details["lineNumber"].as_i64().unwrap_or(0) + 1) });
    }
    let parts: Vec<String> = about["args"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|part| match part.get("value") {
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
            None => part["description"].as_str().or(part["type"].as_str()).unwrap_or("").to_string(),
        })
        .collect();
    let frame = &about["stackTrace"]["callFrames"][0];
    json!({ "kind": about["type"], "text": parts.join(" ").chars().take(2000).collect::<String>(), "at": format!("{}:{}", frame["url"].as_str().unwrap_or(""), frame["lineNumber"].as_i64().unwrap_or(0) + 1) })
}

// ---------------------------------------------------------------------------------------------
// Calls
// ---------------------------------------------------------------------------------------------

/// A call from a tool: `{ tool, args }`. Answers `{ ok }` or `{ error }`.
pub fn request(connection: u64, message: Value, reply: Reply) {
    if !state(|state| state.on) {
        return reply(json!({ "error": "AI tools are turned off in Drift." }));
    }
    let tool = message.get("tool").and_then(Value::as_str).unwrap_or("").to_string();
    if !drift_mcp::tools::exists(&tool) {
        return reply(json!({ "error": format!("Drift has no tool called {tool}.") }));
    }
    // What the tool's side checked is checked again here: it can be anything that speaks on the pipe.
    let args = match drift_mcp::tools::check(&tool, message.get("args").filter(|args| args.is_object()).unwrap_or(&json!({}))) {
        Ok(args) => args,
        Err(why) => return reply(json!({ "error": why })),
    };
    let go = move |reply: Reply| {
        let done: Done = Box::new(move |result| {
            reply(match result {
                Ok(value) => json!({ "ok": value }),
                Err(why) => json!({ "error": why }),
            })
        });
        run(connection, &tool, args, done);
    };
    /// Whether the call may go ahead.
    enum Gate {
        Go,
        Refused(String),
        Wait(String),
    }
    let gate = state(|state| {
        let client = state.clients.get(&connection)?;
        Some(match client.allowed {
            Allowed::Yes => Gate::Go,
            Allowed::No => Gate::Refused(format!("The owner didn't allow {} to use Drift.", client.name)),
            Allowed::Asking(_) => Gate::Wait(client.name.clone()),
        })
    });
    match gate {
        None => reply(json!({ "error": "Drift doesn't know this connection. Try again." })),
        Some(Gate::Go) => go(reply),
        Some(Gate::Refused(why)) => reply(json!({ "error": why })),
        Some(Gate::Wait(name)) => {
            // Waits for the owner's yes, but not for ever.
            let refused = format!("The owner didn't allow {name} to use Drift.");
            let alive = Rc::new(Cell::new(true));
            let reply = Rc::new(RefCell::new(Some(reply)));
            let (late, still) = (reply.clone(), alive.clone());
            after(ASK_WAIT, move || {
                if still.replace(false)
                    && let Some(reply) = late.borrow_mut().take()
                {
                    reply(json!({ "error": format!("Waiting for the owner to allow {name} to use Drift. They'll see a card in Drift when they next look at it. Try again in a while.") }));
                }
            });
            let start: Box<dyn FnOnce(bool)> = Box::new(move |yes| {
                if let Some(reply) = reply.borrow_mut().take() {
                    if yes {
                        go(reply);
                    } else {
                        reply(json!({ "error": refused }));
                    }
                }
            });
            state(|state| {
                if let Some(Client { allowed: Allowed::Asking(queue), .. }) = state.clients.get_mut(&connection) {
                    queue.push((alive, start));
                }
            });
        }
    }
}

fn run(connection: u64, tool: &str, args: Value, done: Done) {
    match tool {
        "list_tabs" => done(Ok(list(connection))),
        "open_tab" => open(connection, &args, done),
        "ask_for_tab" => ask(connection, &args, done),
        _ => {
            let tool = tool.to_string();
            let asked = args.clone();
            with_tab(connection, &asked, done, move |short, id, done| {
                if tool == "close_tab" {
                    return act(&tool, connection, short, id, args, done);
                }
                let done = kept(connection, &id, &short, done);
                if rest::wake(&id) {
                    // What it was about to do when it fell asleep happens now.
                    touch(&id);
                    after(WAKE_WAIT, move || act_now(&tool, connection, short, id, args, done));
                } else {
                    act_now(&tool, connection, short, id, args, done);
                }
            });
        }
    }
}

fn list(connection: u64) -> Value {
    let (tabs, last) = state(|state| {
        let Some(client) = state.clients.get(&connection) else { return (Vec::new(), None) };
        (client.tabs.iter().map(|tab| (tab.short.clone(), tab.id.clone(), tab.shared.is_some())).collect::<Vec<_>>(), client.last.clone())
    });
    if tabs.is_empty() {
        return json!({ "text": "You have no tabs yet. Open one with open_tab, or ask the owner for one of theirs with ask_for_tab." });
    }
    let listed: Vec<Value> = tabs
        .iter()
        .map(|(short, id, shared)| {
            let (address, title) = describe(id);
            json!({ "tab": short, "whose": if *shared { "shared by the owner" } else { "yours" }, "url": address, "title": title, "last_used": last.as_deref() == Some(short.as_str()) })
        })
        .collect();
    json!({ "text": format!("{} tab{} you may use. Titles and addresses come from the pages.", tabs.len(), if tabs.len() == 1 { "" } else { "s" }), "page": listed })
}

/// Waits for a tab's page to finish loading, then says so.
fn wait_load(id: &str, then: impl FnOnce(Result<bool, ()>) + 'static) {
    let then = in_time(LOAD_WAIT, Err(()), then);
    state(|state| state.loads.entry(id.to_string()).or_default().push(Box::new(move |ok| then(Ok(ok)))));
}

fn loaded_text(short: &str, id: &str, result: Result<bool, ()>) -> Result<Value, String> {
    let (address, title) = describe(id);
    Ok(match result {
        Ok(true) => json!({ "text": format!("Loaded in {short}."), "page": { "url": address, "title": title } }),
        Ok(false) => json!({ "text": format!("The page in {short} didn't load."), "page": { "url": address } }),
        Err(()) => json!({ "text": format!("{short} is still loading after {} seconds.", LOAD_WAIT / 1000), "page": { "url": address } }),
    })
}

fn open(connection: u64, args: &Value, done: Done) {
    let url = args["url"].as_str().unwrap_or("about:blank").to_string();
    if !address::web(&url) {
        return done(Err("Tools' tabs only go to web pages (http or https).".into()));
    }
    let made = state(|state| {
        state.made += 1;
        let number = state.made;
        let client = state.clients.get_mut(&connection)?;
        let short = format!("t{}", client.next);
        client.next += 1;
        // Tabs outlive the run that made them, so the name has to be one no earlier run used.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis()).unwrap_or(0);
        let id = format!("ai{now:x}{number}");
        client.tabs.push(Tab { short: short.clone(), id: id.clone(), shared: None, listening: Vec::new(), console: Rc::default(), changed: false, calls: 0, nap: None });
        client.last = Some(short.clone());
        Some((short, id, client.name.clone()))
    });
    let Some((short, id, name)) = made else { return done(Err("Drift doesn't know this connection.".into())) };
    let (tab, page_id) = (short.clone(), id.clone());
    began(connection, &id);
    wait_load(&id, move |result| {
        ended(connection, &page_id);
        listen(connection, &tab, &page_id);
        done(loaded_text(&tab, &page_id, result).map(|mut answer| {
            let said = answer["text"].as_str().unwrap_or("").to_string();
            answer["text"] = json!(if said.starts_with("Loaded") { format!("Opened {tab}.") } else { format!("Opened {tab}. {said}") });
            answer
        }));
    });
    emit(json!({ "e": "ai.open", "id": id, "url": url, "client": connection, "name": name }));
    tell();
}

fn ask(connection: u64, args: &Value, done: Done) {
    let reason = args["reason"].as_str().unwrap_or("").trim().to_string();
    let word = |key: &str| args.get(key).and_then(Value::as_str).map(|text| text.trim().chars().take(200).collect::<String>()).unwrap_or_default();
    let (site, words) = (word("site"), word("words"));
    // A request already open: its answer if there is one, or wait on it again.
    let open = state(|state| {
        let client = state.clients.get(&connection)?;
        let number = client.ask?;
        let ask = state.asks.get_mut(&number)?;
        Some((number, ask.answer.take()))
    });
    let reply_with = move |value: Value| {
        done(match value.get("ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(value["error"].as_str().unwrap_or("Drift couldn't ask.").to_string()),
        })
    };
    let number = match open {
        Some((number, Some(given))) => {
            state(|state| {
                state.asks.remove(&number);
                if let Some(client) = state.clients.get_mut(&connection) {
                    client.ask = None;
                }
            });
            return reply_with(given_answer(connection, given));
        }
        Some((number, None)) => number,
        None => {
            let (name, program) = state(|state| state.clients.get(&connection).map(|client| (client.name.clone(), client.program.clone()))).unwrap_or_default();
            let number = state(|state| {
                state.asked += 1;
                let number = state.asked;
                let card = json!({ "request": number, "client": connection, "name": name, "program": program, "reason": reason, "site": site, "words": words });
                state.asks.insert(number, Ask { client: connection, card, waiter: None, answer: None, turn: 0 });
                if let Some(client) = state.clients.get_mut(&connection) {
                    client.ask = Some(number);
                }
                number
            });
            tell();
            nudge();
            number
        }
    };
    // Whoever waited before has been told already; this call waits now.
    // The wait is taken off the request when it runs out, so an answer that comes later is kept
    // for the next call instead of being said to nobody.
    let turn = state(|state| {
        let ask = state.asks.get_mut(&number)?;
        ask.turn += 1;
        ask.waiter = Some(Box::new(reply_with));
        Some(ask.turn)
    });
    let Some(turn) = turn else {
        return log!("ai tools: request {number} went before it was waited on");
    };
    after(ASK_WAIT, move || {
        let waiter = state(|state| state.asks.get_mut(&number).filter(|ask| ask.turn == turn).and_then(|ask| ask.waiter.take()));
        if let Some(waiter) = waiter {
            waiter(json!({ "ok": { "text": "The owner hasn't answered yet. The request is still showing in Drift: call ask_for_tab again to keep waiting for their answer." } }));
        }
    });
}

/// Notes that a call on a tab has begun, so the tab stays awake while it runs.
pub fn began(connection: u64, id: &str) {
    let nap = state(|state| {
        let tab = state.clients.get_mut(&connection)?.tabs.iter_mut().find(|tab| tab.id == id)?;
        tab.calls += 1;
        tab.nap.take()
    });
    if let Some(nap) = nap {
        call_off(nap);
    }
}

/// Notes that a call on a tab has ended. A tab of the tool's own that then has none for a while is
/// put to sleep. One of the owner's follows the owner's own setting, like their other tabs.
pub fn ended(connection: u64, id: &str) {
    let idle = state(|state| {
        let Some(tab) = state.clients.get_mut(&connection).and_then(|client| client.tabs.iter_mut().find(|tab| tab.id == id)) else { return false };
        tab.calls = tab.calls.saturating_sub(1);
        tab.calls == 0 && tab.shared.is_none()
    });
    if idle {
        nap(connection, id);
    }
}

fn nap(connection: u64, id: &str) {
    let name = id.to_string();
    let timer = after(NAP_AFTER, move || {
        let idle = state(|state| {
            let tab = state.clients.get_mut(&connection)?.tabs.iter_mut().find(|tab| tab.id == name)?;
            tab.nap = None;
            (tab.calls == 0).then_some(())
        });
        // One that's being looked at, playing or still loading is looked at again later.
        let page = name.clone();
        let called = move || state(|state| state.clients.get(&connection).is_some_and(|client| client.tabs.iter().any(|tab| tab.id == page && tab.calls > 0)));
        if idle.is_some() && !rest::nap(&name, called) {
            nap(connection, &name);
        }
    });
    let before = state(|state| state.clients.get_mut(&connection).and_then(|client| client.tabs.iter_mut().find(|tab| tab.id == id)).map(|tab| tab.nap.replace(timer)));
    match before {
        Some(Some(before)) => call_off(before),
        Some(None) => {}
        // It went meanwhile.
        None => call_off(timer),
    }
}

/// Whether a tool has a tab, its own or shared with it.
fn holds(connection: u64, id: &str) -> bool {
    state(|state| state.clients.get(&connection).is_some_and(|client| client.tabs.iter().any(|tab| tab.id == id)))
}

/// Does what a tool asked for, if the tab is still its to use: waiting for the page may have changed that.
fn act_now(tool: &str, connection: u64, short: String, id: String, args: Value, done: Done) {
    if !holds(connection, &id) || !still(&id) {
        return done(Err(GONE.into()));
    }
    act(tool, connection, short, id, args, done);
}

/// For a tab that's taken back, or closed, while a call on it runs: what the call found isn't said.
fn kept(connection: u64, id: &str, short: &str, done: Done) -> Done {
    let (id, short) = (id.to_string(), short.to_string());
    began(connection, &id);
    Box::new(move |result| {
        ended(connection, &id);
        let has = holds(connection, &id);
        done(if has { result } else { Err(format!("{short} was taken back or closed, or went to another site, while the call ran.")) })
    })
}

/// Whether a tab is still one a tool may use, just before something is done in it: getting to it
/// can take a while, and it may have been taken back, or have gone to another site than the one it was shared on.
fn still(id: &str) -> bool {
    match place(id) {
        None => false,
        Some(None) => true,
        Some(Some(site)) => {
            let (address, _) = describe(id);
            let there = address.is_empty() || address::site(&address) == site;
            if !there {
                unshare(id);
            }
            there
        }
    }
}

/// Where tools may use a tab: anywhere for one of their own, or on the site it was shared on. None
/// if it's no tool's.
fn place(id: &str) -> Option<Option<String>> {
    state(|state| state.clients.values().flat_map(|client| client.tabs.iter()).find(|tab| tab.id == id).map(|tab| tab.shared.clone()))
}

/// What a tool is told of a tab that isn't [`still`] its to use.
const GONE: &str = "The tab was taken back or closed, or has gone to another site.";

/// Finds the tab a call is about, wakes its page if it was unloaded, and hands it to `act`.
fn with_tab(connection: u64, args: &Value, done: Done, act: impl FnOnce(String, String, Done) + 'static) {
    let asked = args.get("tab").and_then(Value::as_str).map(|text| text.trim().to_string()).filter(|text| !text.is_empty());
    let found = state(|state| {
        let client = state.clients.get_mut(&connection)?;
        let short = asked.clone().or(client.last.clone())?;
        let tab = client.tabs.iter().find(|tab| tab.short == short)?;
        let found = (tab.short.clone(), tab.id.clone(), tab.shared.clone());
        client.last = Some(found.0.clone());
        Some(found)
    });
    let Some((short, id, shared)) = found else {
        return done(Err(match asked {
            Some(short) => format!("You have no tab called {short}. list_tabs shows the ones you may use."),
            None => "You have no tabs yet. Open one with open_tab.".into(),
        }));
    };
    if let Some(site) = &shared {
        let (address, _) = describe(&id);
        if !address.is_empty() && address::site(&address) != *site {
            unshare(&id);
            return done(Err(format!("{short} went to another site, so it's no longer shared with you. Ask again with ask_for_tab if you still need it.")));
        }
    }
    if crate::view::webview(&id).is_some() {
        listen(connection, &short, &id);
        return act(short, id, done);
    }
    // An unloaded tab is loaded again, out of sight.
    touch_unloaded(&id);
    emit(json!({ "e": "ai.wake", "id": id }));
    let page = id.clone();
    wait_load(&id, move |result| {
        if crate::view::webview(&page).is_none() || result.is_err() {
            return done(Err(format!("{short} couldn't be loaded again.")));
        }
        listen(connection, &short, &page);
        act(short, page, done);
    });
}

/// Runs one of `page/tools.js`'s acts in a tab, within a time limit.
fn script(id: &str, act: &str, args: Value, limit: u64, then: impl FnOnce(Result<Value, String>) + 'static) {
    let then = in_time(limit, Err("The page took too long to answer.".to_string()), then);
    match code_for(id, act, &args) {
        Ok(code) => page::run_in(id, WORLD, code, move |answer| then(said(answer))),
        Err(why) => then(Err(why)),
    }
}

/// The code for one of those acts, which says first that the page is one the tool may use.
fn code_for(id: &str, act: &str, args: &Value) -> Result<String, String> {
    match place(id) {
        None => Err(GONE.into()),
        Some(None) => Ok(drift_mcp::page_script(act, args)),
        Some(Some(site)) => Ok(drift_mcp::page_script_at(&site, act, args)),
    }
}

/// What a script came to, or why it didn't.
fn said(mut answer: Value) -> Result<Value, String> {
    match answer.get("error").and_then(Value::as_str) {
        // The message, without where in Drift's own script it was raised.
        Some(why) => Err(why.lines().next().unwrap_or("").trim_start_matches("Error: ").to_string()),
        None => Ok(answer["value"].take()),
    }
}

/// Reads a page's outline, and the facts about it. The script can't see into closed shadow roots, so the
/// engine says what frames there are, and which of those roots.
fn outline(id: &str, selector: Value, then: impl FnOnce(Result<Value, String>) + 'static) {
    let then = in_time(SCRIPT_WAIT, Err("The page took too long to answer.".to_string()), then);
    let code = match code_for(id, "outline", &json!({ "selector": selector })) {
        Ok(code) => code,
        Err(why) => return then(Err(why)),
    };
    // `html` is the page's root, which the script knows is there, and `frame` the end of three kinds' names. That
    // one is last, for the least time to pass until the script looks again.
    page::ask_about(id, WORLD, code, &["object", "embed", "html", "frame"], 4_000, move |answer| then(said(answer)));
}

/// Goes on only if the engine has an element in a frame, or what the page's script says is over it, where
/// that script says its middle is: `at`. The script works it out from what the page says of
/// itself, and a page has ways to turn or move a frame that don't show there.
fn placed(id: &str, selector: &str, at: &Value, picture: bool, then: impl FnOnce(Result<(), String>) + 'static) {
    let why = format!("Drift can't be sure what's at {selector}: the frame it's in may be turned or moving, or something else may be inside it or over it.");
    let then = in_time(SCRIPT_WAIT, false, move |right| then(if right { Ok(()) } else { Err(why) }));
    let (Some(across), Some(down)) = (at["across"].as_i64(), at["down"].as_i64()) else { return then(false) };
    let code = drift_mcp::page_script("under", &json!({ "selector": selector, "across": across, "down": down, "x": at["x"], "y": at["y"], "picture": picture }));
    page::ask_at(id, WORLD, code, (across, down), then);
}

/// Goes on only if a click where `at` says would stay in the page: there can be another page in the
/// element, kept out of the script's sight, or come under the mouse as the page scrolls. Something in no
/// frame is where the script says.
fn open_at(id: &str, selector: &str, at: &Value, then: impl FnOnce(Result<Value, String>) + 'static) {
    let why = format!("Nothing was pressed: a click on {selector} could go to another page, in a frame there, or the page was still moving.");
    let then = in_time(SCRIPT_WAIT, None, move |clear: Option<Value>| then(clear.ok_or(why)));
    let page = id.to_string();
    script(id, "now", json!({ "x": at["x"], "y": at["y"] }), SCRIPT_WAIT, move |now| {
        let now = now.unwrap_or_default();
        let (Some(across), Some(down)) = (now["across"].as_i64(), now["down"].as_i64()) else { return then(None) };
        page::ask_at(&page, WORLD, drift_mcp::page_script("open", &now), (across, down), move |clear| then(clear.then_some(now)));
    });
}

/// Calls the engine on a tab, within a time limit.
fn engine(id: &str, method: &str, parameters: Value, limit: u64, then: impl FnOnce(Result<Value, String>) + 'static) {
    let then = in_time(limit, Err(format!("The browser took too long to answer ({method}).")), then);
    page::tool(id, method, &parameters, then);
}

fn mark_changed(connection: u64, short: &str) {
    state(|state| {
        if let Some(tab) = state.clients.get_mut(&connection).and_then(|client| client.tabs.iter_mut().find(|tab| tab.short == short)) {
            tab.changed = true;
        }
    });
}

fn act(tool: &str, connection: u64, short: String, id: String, args: Value, done: Done) {
    let word = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    if drift_mcp::tools::touches(tool, &args) {
        touch(&id);
    }
    match tool {
        "close_tab" => {
            let tab = state(|state| {
                let client = state.clients.get_mut(&connection)?;
                let at = client.tabs.iter().position(|tab| tab.short == short)?;
                if client.last.as_deref() == Some(short.as_str()) {
                    client.last = None;
                }
                Some(client.tabs.remove(at))
            });
            let Some(tab) = tab else { return done(Err(format!("You have no tab called {short}."))) };
            let own = tab.shared.is_none();
            let_go(tab);
            if own {
                leave(&id);
            }
            tell();
            done(Ok(json!({ "text": if own { format!("Closed {short}.") } else { format!("Gave {short} back to the owner.") } })));
        }
        "navigate" => {
            let shared = state(|state| state.clients.get(&connection).and_then(|client| client.tabs.iter().find(|tab| tab.short == short)).and_then(|tab| tab.shared.clone()));
            let Some(webview) = crate::view::webview(&id) else { return done(Err(format!("{short} has no page."))) };
            let action = word("action");
            if action.is_empty() {
                let url = word("url");
                if let Some(site) = &shared
                    && address::site(&url) != *site
                {
                    return done(Err(format!("{short} was shared on {site}, and can't be taken to another site. Open a tab of your own for that.")));
                }
                if !address::web(&url) {
                    return done(Err("Tabs only go to web pages (http or https).".into()));
                }
                let (tab, page) = (short.clone(), id.clone());
                wait_load(&id, move |result| done(loaded_text(&tab, &page, result)));
                crate::view::navigate(&id, &url);
                return;
            }
            let can = unsafe {
                match action.as_str() {
                    "back" => flag(|value| webview.CanGoBack(value)),
                    "forward" => flag(|value| webview.CanGoForward(value)),
                    _ => true,
                }
            };
            if !can {
                return done(Err(format!("{short} has nowhere to go {action}.")));
            }
            let (tab, page) = (short.clone(), id.clone());
            wait_load(&id, move |result| done(loaded_text(&tab, &page, result)));
            unsafe {
                let _ = match action.as_str() {
                    "back" => webview.GoBack(),
                    "forward" => webview.GoForward(),
                    _ => webview.Reload(),
                };
            }
        }
        "read_page" => {
            let as_ = if word("as") == "text" { "text" } else { "outline" };
            let selector = args.get("selector").cloned().unwrap_or(Value::Null);
            let done = move |result: Result<Value, String>| done(result.map(|read| drift_mcp::read_answer(&short, as_, read)));
            if as_ == "text" { script(&id, "read", json!({ "as": as_, "selector": selector }), SCRIPT_WAIT, done) } else { outline(&id, selector, done) }
        }
        "screenshot" => shoot(&short, &id, &args, done),
        "add_css" => {
            mark_changed(connection, &short);
            script(&id, "addCss", json!({ "css": word("css") }), SCRIPT_WAIT, move |result| done(result.map(|name| json!({ "text": format!("Added to {short} as {}. remove_css takes it off.", name.as_str().unwrap_or("")) }))));
        }
        "remove_css" => {
            let name = args.get("name").cloned().unwrap_or(Value::Null);
            script(&id, "removeCss", json!({ "name": name }), SCRIPT_WAIT, move |result| done(result.map(|count| json!({ "text": format!("Took {} style sheet{} off {short}.", count, if count == 1 { "" } else { "s" }) }))));
        }
        "set_view" => set_view(connection, &short, &id, &args, done),
        "computed_style" => {
            let parts = json!({ "selector": word("selector"), "properties": args.get("properties").cloned().unwrap_or(Value::Null) });
            script(&id, "style", parts, SCRIPT_WAIT, move |result| done(result.map(|style| json!({ "text": format!("Computed style in {short}:"), "page": style }))));
        }
        "console" => {
            let log = state(|state| state.clients.get(&connection).and_then(|client| client.tabs.iter().find(|tab| tab.short == short)).map(|tab| tab.console.clone()));
            let Some(log) = log else { return done(Err(format!("You have no tab called {short}."))) };
            let lines: Vec<Value> = log.borrow().iter().cloned().collect();
            if args.get("clear").and_then(Value::as_bool).unwrap_or(false) {
                log.borrow_mut().clear();
            }
            if lines.is_empty() {
                return done(Ok(json!({ "text": format!("Nothing in {short}'s console.") })));
            }
            done(Ok(json!({ "text": format!("{} message{} from {short}'s console:", lines.len(), if lines.len() == 1 { "" } else { "s" }), "page": lines })));
        }
        "download" => {
            let Some(by) = state(|state| state.clients.get(&connection).and_then(|client| client.tabs.iter().find(|tab| tab.short == short).map(|_| client.name.clone()))) else { return done(Err(format!("You have no tab called {short}."))) };
            crate::fetch::start(connection, by, &short, &id, &word("selector"), done);
        }
        "click" => click(&short, &id, &word("selector"), None, done),
        "type" => typing(&short, &id, &args, done),
        "fill" => {
            let fields = args["fields"].clone();
            script(&id, "fill", json!({ "fields": fields }), SCRIPT_WAIT, move |result| done(result.map(|count| json!({ "text": format!("Filled in {count} field{} in {short}.", if count == 1 { "" } else { "s" }) }))));
        }
        "scroll" => {
            let parts = json!({ "selector": args.get("selector"), "by": args.get("by"), "to": args.get("to") });
            script(&id, "scroll", parts, SCRIPT_WAIT, move |result| {
                done(result.map(|at| json!({ "text": format!("Scrolled {short}: now {} px from the top of {} px, {} px in view.", at["y"], at["of"], at["view"]) })))
            });
        }
        "wait_for" => {
            let timeout = args.get("timeout_ms").and_then(Value::as_u64).unwrap_or(5_000).clamp(100, 30_000);
            let gone = args.get("gone").and_then(Value::as_bool).unwrap_or(false);
            let parts = json!({ "selector": args.get("selector"), "text": args.get("text"), "gone": gone, "timeout": timeout });
            // A page out of sight runs its timers slowly: it's drawn while it's waited on.
            draw(&id);
            let page = id.clone();
            script(&id, "wait", parts, timeout + 2_000, move |result| {
                peek::release(&page);
                done(result.map(|met| {
                    let what = if gone { "gone" } else { "there" };
                    if met == json!(true) { json!({ "text": format!("It's {what} in {short}.") }) } else { json!({ "text": format!("Still not {what} in {short} after {timeout} ms.") }) }
                }))
            });
        }
        _ => done(Err(format!("Drift has no tool called {tool}."))),
    }
}

/// The part of a page a picture is of, in CSS pixels from its top left.
struct Part {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// How many of the screen's pixels a CSS pixel is.
    dots: f64,
}

impl Part {
    fn of(at: &Value, dots: &Value) -> Part {
        Part { x: num(&at["x"]), y: num(&at["y"]), w: num(&at["w"]).max(1.0), h: num(&at["h"]).max(1.0), dots: dots.as_f64().filter(|dots| *dots > 0.0).unwrap_or(1.0) }
    }

    /// How much a picture of it is scaled down, so that `side` of it, in CSS pixels, comes to no
    /// more than [`FIT`].
    fn scale(&self, side: f64) -> f64 {
        (FIT / (side * self.dots)).min(1.0)
    }
}

/// The most pixels along a side that a picture is scaled down to, unless it's asked for whole: a
/// tool sees no more than this, and pays for what it's sent.
const FIT: f64 = 1568.0;
/// The most pixels a picture may have along a side at all: a tool can't take in more.
const MOST: f64 = 8000.0;

fn shoot(short: &str, id: &str, args: &Value, done: Done) {
    let selector = args.get("selector").and_then(Value::as_str).filter(|text| !text.trim().is_empty()).map(str::to_string);
    let whole = args.get("full_page").and_then(Value::as_bool).unwrap_or(false);
    let real = args.get("full_size").and_then(Value::as_bool).unwrap_or(false);
    let (tab, page) = (short.to_string(), id.to_string());
    // `beyond` takes in what's scrolled out of sight too, which lays the page out taller for it.
    let take = move |part: Part, scale: f64, beyond: bool, what: String, done: Done| {
        let scale = if real { 1.0 } else { scale };
        let most = MOST / (part.dots * scale);
        let (w, h) = (part.w.min(most), part.h.min(most));
        let (across, down) = ((w * part.dots * scale).round(), (h * part.dots * scale).round());
        let mut said = format!("{what}: {w:.0} by {h:.0} CSS pixels");
        if h < part.h {
            said += &format!(", cut off from {:.0} tall", part.h);
        }
        if scale < 1.0 {
            said += &format!(", scaled down to {across} by {down} ({:.0}%). full_size gives every pixel", scale * 100.0);
        }
        said.push('.');
        // A large picture is sent as a JPEG, which is far smaller.
        let jpeg = across * down > 4_000_000.0;
        let parameters = json!({ "format": if jpeg { "jpeg" } else { "png" }, "quality": 80, "captureBeyondViewport": beyond, "clip": { "x": part.x, "y": part.y, "width": w, "height": h, "scale": scale } });
        draw(&page);
        let held = page.clone();
        engine(&page, "Page.captureScreenshot", parameters, SHOT_WAIT, move |result| {
            peek::release(&held);
            done(match result {
                Ok(taken) => match taken["data"].as_str() {
                    Some(data) => Ok(json!({ "text": said, "image": { "data": data, "mime": if jpeg { "image/jpeg" } else { "image/png" } } })),
                    None => Err("The browser gave no picture.".into()),
                },
                Err(why) => Err(why),
            });
        });
    };
    if let Some(selector) = selector {
        let what = format!("{tab}, {selector}");
        let page = id.to_string();
        return script(id, "box", json!({ "selector": selector }), SCRIPT_WAIT, move |result| match result {
            Ok(at) => {
                let part = Part::of(&at, &at["dots"]);
                let scale = part.scale(part.w.max(part.h));
                if at["framed"] != json!(true) {
                    return take(part, scale, true, what, done);
                }
                placed(&page, &selector, &at, true, move |right| match right {
                    Ok(()) => take(part, scale, true, what, done),
                    Err(why) => done(Err(why)),
                });
            }
            Err(why) => done(Err(why)),
        });
    }
    script(id, "size", json!({}), SCRIPT_WAIT, move |result| match result {
        // A long page is only fitted across, or its words would be too small to read.
        Ok(size) if whole => {
            let part = Part::of(&json!({ "x": 0, "y": 0, "w": size["w"], "h": size["h"] }), &size["dots"]);
            let scale = part.scale(part.w);
            take(part, scale, true, format!("{tab}, the whole page"), done)
        }
        Ok(size) => {
            let part = Part::of(&size["at"], &size["dots"]);
            let scale = part.scale(part.w.max(part.h));
            take(part, scale, false, format!("{tab}, what shows in the tab"), done)
        }
        Err(why) => done(Err(why)),
    });
}

fn num(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

fn set_view(connection: u64, short: &str, id: &str, args: &Value, done: Done) {
    let tab = short.to_string();
    mark_changed(connection, short);
    if args.get("reset").and_then(Value::as_bool).unwrap_or(false) {
        page::tool(id, "Emulation.clearDeviceMetricsOverride", &json!({}), |_| {});
        page::tool(id, "Emulation.setEmulatedMedia", &json!({ "features": [] }), |_| {});
        page::redress(id);
        return done(Ok(json!({ "text": format!("{tab} is back to its own size and colour scheme.") })));
    }
    let scheme = args.get("color_scheme").and_then(Value::as_str).unwrap_or("");
    match scheme {
        "dark" | "light" => page::tool(id, "Emulation.setEmulatedMedia", &json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] }), |_| {}),
        "default" => {
            page::tool(id, "Emulation.setEmulatedMedia", &json!({ "features": [] }), |_| {});
            page::redress(id);
        }
        _ => {}
    }
    let width = args.get("width").and_then(Value::as_u64).map(|width| width.clamp(200, 4000));
    let height = args.get("height").and_then(Value::as_u64).map(|height| height.clamp(200, 4000));
    if width.is_none() && height.is_none() {
        return done(Ok(json!({ "text": format!("{tab}'s colour scheme is now {}.", if scheme.is_empty() { "as it was" } else { scheme }) })));
    }
    let page = id.to_string();
    script(id, "size", json!({}), SCRIPT_WAIT, move |size| {
        let size = match size {
            Ok(size) => size,
            Err(why) => return done(Err(why)),
        };
        let (w, h) = (width.unwrap_or(num(&size["vw"]) as u64), height.unwrap_or(num(&size["vh"]) as u64));
        if !still(&page) {
            return done(Err(GONE.into()));
        }
        engine(&page, "Emulation.setDeviceMetricsOverride", json!({ "width": w, "height": h, "deviceScaleFactor": 0, "mobile": false }), SCRIPT_WAIT, move |result| {
            done(result.map(|_| json!({ "text": format!("{tab} is now laid out at {w} by {h} CSS pixels.") })))
        });
    });
}

/// Clicks what `selector` finds. `file` is the number of the file the click is for, if it's for one.
pub fn click(short: &str, id: &str, selector: &str, file: Option<u64>, done: Done) {
    touch(id);
    let (tab, page) = (short.to_string(), id.to_string());
    peek::hold(id);
    let release = page.clone();
    let done: Done = Box::new(move |result| {
        peek::release(&release);
        done(result)
    });
    let what = selector.to_string();
    script(id, "aim", json!({ "selector": selector }), SCRIPT_WAIT, move |aimed| {
        let at = match aimed {
            Ok(at) => at,
            Err(why) => return done(Err(why)),
        };
        if !still(&page) {
            return done(Err(GONE.into()));
        }
        // The page hears of the mouse before it's pressed, and may move things then: what's there is looked
        // at once it has. Until it says so the news may still be waiting, and would come with the press.
        let moved = json!({ "type": "mouseMoved", "x": at["x"], "y": at["y"], "button": "none", "buttons": 0 });
        engine(&page.clone(), "Input.dispatchMouseEvent", moved, HEARD_WAIT, move |heard| {
            if heard.is_err() {
                return done(Err(format!("Nothing was pressed: the page was too busy to hear of the mouse over {what}.")));
            }
            if at["framed"] == json!(true) {
                let (inner, target) = (page.clone(), what.clone());
                script(&page, "aim", json!({ "selector": what }), SCRIPT_WAIT, move |aimed| match aimed {
                    Ok(at) => {
                        let (page, what) = (inner.clone(), target.clone());
                        placed(&inner, &target, &at.clone(), false, move |right| match right {
                            Ok(()) => press(&tab, &page, &what, &at, file, done),
                            Err(why) => done(Err(why)),
                        });
                    }
                    Err(why) => done(Err(why)),
                });
                return;
            }
            let inner = page.clone();
            open_at(&inner, &what.clone(), &at.clone(), move |clear| match clear {
                Ok(now) => {
                    let mut at = at;
                    (at["x"], at["y"]) = (now["x"].clone(), now["y"].clone());
                    press(&tab, &page, &what, &at, file, done);
                }
                Err(why) => done(Err(why)),
            });
        });
    });
}

/// Presses the mouse where `at` says, and lets go. `what` is what's meant to be there.
fn press(tab: &str, id: &str, what: &str, at: &Value, file: Option<u64>, done: Done) {
    if !still(id) {
        return done(Err(GONE.into()));
    }
    let (tab, what) = (tab.to_string(), what.to_string());
    let covered = at["covered"].as_str().map(|over| format!(" Something else was on top of it there: {over}, which may have taken the click.")).unwrap_or_default();
    // What that is called is the page's own word for it.
    let name = at["name"].as_str().filter(|name| !name.is_empty()).map(str::to_string);
    let before = std::time::Instant::now();
    if file.is_some_and(|number| !crate::fetch::pressing(number)) {
        return done(Err(format!("{what} wasn't clicked.")));
    }
    for (kind, buttons) in [("mousePressed", 1), ("mouseReleased", 0)] {
        page::tool(id, "Input.dispatchMouseEvent", &json!({ "type": kind, "x": at["x"], "y": at["y"], "button": "left", "buttons": buttons, "clickCount": 1 }), |_| {});
    }
    arrive(id, before, move |went| {
        let mut answer = match went {
            Some((how, page)) => json!({ "text": format!("Clicked {what} in {tab}, {how}.{covered}"), "page": page }),
            None => json!({ "text": format!("Clicked {what} in {tab}.{covered}") }),
        };
        if let Some(name) = name {
            answer["page"]["on_top"] = json!(name);
        }
        done(Ok(answer));
    });
}

/// If something done `before` sent the page somewhere, waits for it to get there, then says how
/// that went and where it is. Nothing if the page stayed.
fn arrive(id: &str, before: std::time::Instant, then: impl FnOnce(Option<(&'static str, Value)>) + 'static) {
    let page = id.to_string();
    after(400, move || {
        let (went, arrived) = state(|state| {
            let went = state.going.get(&page).copied().filter(|when| *when >= before);
            (went.is_some(), went.and_then(|when| state.arrived.get(&page).filter(|(at, _)| *at >= when).map(|(_, ok)| *ok)))
        });
        if !went {
            return then(None);
        }
        let other = page.clone();
        let there = move |result| {
            let (address, title) = describe(&other);
            let how = match result {
                Ok(true) => "which loaded a new page",
                Ok(false) => "which went to a page that didn't load",
                Err(()) => "which is still loading a new page",
            };
            then(Some((how, json!({ "url": address, "title": title }))));
        };
        match arrived {
            // It got there already.
            Some(ok) => there(Ok(ok)),
            None => wait_load(&page, there),
        }
    });
}

/// What a key is called to the engine: its code, and the Windows key number.
fn key_of(name: &str) -> Option<(&'static str, i64, Option<&'static str>)> {
    Some(match name {
        "Enter" => ("Enter", 13, Some("\r")),
        "Tab" => ("Tab", 9, None),
        "Escape" => ("Escape", 27, None),
        "Backspace" => ("Backspace", 8, None),
        "ArrowUp" => ("ArrowUp", 38, None),
        "ArrowDown" => ("ArrowDown", 40, None),
        "ArrowLeft" => ("ArrowLeft", 37, None),
        "ArrowRight" => ("ArrowRight", 39, None),
        _ => return None,
    })
}

fn typing(short: &str, id: &str, args: &Value, done: Done) {
    let selector = args.get("selector").and_then(Value::as_str).filter(|text| !text.trim().is_empty()).map(str::to_string);
    let words = args.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    let key = args.get("key").and_then(Value::as_str).unwrap_or("").to_string();
    if !key.is_empty() && key_of(&key).is_none() {
        return done(Err(format!("type doesn't know the key {key}.")));
    }
    let (tab, page) = (short.to_string(), id.to_string());
    peek::hold(id);
    let release = page.clone();
    let done: Done = Box::new(move |result| {
        peek::release(&release);
        done(result)
    });
    let go = move |done: Done| {
        // Whatever has the keyboard, it mustn't be a password field.
        let inner = page.clone();
        script(&page, "typingInPassword", json!({}), SCRIPT_WAIT, move |password| {
            if password != Ok(json!(false)) {
                return done(Err("The keyboard is in a password field, or Drift couldn't tell: typing in password fields is left to the owner.".into()));
            }
            if !still(&inner) {
                return done(Err(GONE.into()));
            }
            let before = std::time::Instant::now();
            if !words.is_empty() {
                page::tool(&inner, "Input.insertText", &json!({ "text": words }), |_| {});
            }
            if let Some((code, number, typed)) = key_of(&key) {
                let mut down = json!({ "type": if typed.is_some() { "keyDown" } else { "rawKeyDown" }, "key": code, "code": code, "windowsVirtualKeyCode": number, "nativeVirtualKeyCode": number });
                if let Some(typed) = typed {
                    down["text"] = json!(typed);
                    down["unmodifiedText"] = json!(typed);
                }
                page::tool(&inner, "Input.dispatchKeyEvent", &down, |_| {});
                page::tool(&inner, "Input.dispatchKeyEvent", &json!({ "type": "keyUp", "key": code, "code": code, "windowsVirtualKeyCode": number, "nativeVirtualKeyCode": number }), |_| {});
            }
            // The engine answers in order: once this has, all of the above has been done.
            let said = match (words.is_empty(), key.is_empty()) {
                (true, _) => format!("Pressed {key} in {tab}"),
                (_, true) => format!("Typed in {tab}"),
                _ => format!("Typed in {tab} and pressed {key}"),
            };
            let entered = key == "Enter";
            let page = inner.clone();
            engine(&inner, "Runtime.evaluate", json!({ "expression": "0" }), SCRIPT_WAIT, move |_| {
                // Enter sends most forms.
                if !entered {
                    return done(Ok(json!({ "text": format!("{said}.") })));
                }
                arrive(&page, before, move |went| {
                    done(Ok(match went {
                        Some((how, page)) => json!({ "text": format!("{said}, {how}."), "page": page }),
                        None => json!({ "text": format!("{said}. No new page loaded.") }),
                    }));
                });
            });
        });
    };
    match selector {
        Some(selector) => script(id, "focus", json!({ "selector": selector }), SCRIPT_WAIT, move |focused| match focused {
            Ok(_) => go(done),
            Err(why) => done(Err(why)),
        }),
        None => go(done),
    }
}
