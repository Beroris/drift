//! Wiping what's been kept as Drift closes, for those who have asked for it.
//!
//! The engine can wipe a kind of data for every site at once, or leave some sites out, but only
//! an extension may ask for the second. So with sites to keep signed in, Drift's helper extension
//! does the asking (see `ui/helper/bridge.js`).
//!
//! A run that was cut short (a crash, the PC switched off) never gets to wipe anything. A file
//! says one is owed, and the next start does it before any tab loads.

use crate::app::{app, later};
use crate::{bridge, ext, log, view};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeSet;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The longest the wiping may hold Drift up: closing, with its windows already gone, and starting.
const CLOSING: u32 = 10_000;
const STARTING: u32 = 5_000;
const TIMER: usize = 0x4C56;
/// The file that says a wipe is owed.
const OWED: &str = "owed";
/// The addresses seen under each site to keep, which outlive the history they came from.
const SEEN: &str = "kept-sites";

type Then = Box<dyn FnOnce()>;

#[derive(Default)]
struct State {
    then: Option<Then>,
    /// How many answers are still to come, and whether all so far were good.
    left: u32,
    failed: bool,
    /// What the helper is to be asked once it's listening.
    question: Option<Value>,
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

fn words(settings: &Value, name: &str) -> Vec<String> {
    settings.get(name).and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

fn wanted(settings: &Value) -> bool {
    !crate::private::is() && settings.get("clearOnExit").and_then(Value::as_bool).unwrap_or(false)
}

/// `https://mail.example.com` out of a longer address, and the host in it.
fn origin(address: &str) -> Option<(String, String)> {
    let (scheme, rest) = address.split_once("://")?;
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.to_ascii_lowercase();
    let host = authority.split(':').next()?.to_string();
    (!host.is_empty()).then(|| (format!("{scheme}://{authority}"), host))
}

/// Every origin that belongs to one of `sites`. The engine is told of each by its full name, so
/// the parts of a site that were visited have to be found: in the history, in the tabs, and among
/// those found before.
fn origins(sites: &[String]) -> Vec<String> {
    let belongs = |host: &str| sites.iter().any(|site| host == site || host.strip_suffix(site.as_str()).is_some_and(|rest| rest.ends_with('.')));
    let mut found: BTreeSet<String> = sites.iter().flat_map(|site| ["https://", "https://www.", "http://"].map(|start| format!("{start}{site}"))).collect();
    let (history, session, seen) = (bridge::stored("history"), bridge::stored("session"), bridge::stored(SEEN));
    let listed = |value: &Value, list: &str, name: &str| -> Vec<String> {
        value.get(list).and_then(Value::as_array).map(|all| all.iter().filter_map(|each| each.get(name).and_then(Value::as_str)).map(str::to_string).collect()).unwrap_or_default()
    };
    let before = seen.as_array().map(|all| all.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    for address in [listed(&history, "visits", "u"), listed(&session, "tabs", "url"), before].concat() {
        if let Some((origin, host)) = origin(&address)
            && belongs(&host)
        {
            found.insert(origin);
        }
    }
    found.into_iter().collect()
}

/// Wipes what the settings say to, then runs `then`, whether or not all of it could be.
fn wipe(settings: &Value, patience: u32, then: Then) {
    let kinds = words(settings, "clearKinds");
    let sites: Vec<String> = words(settings, "keepSites").iter().map(|site| site.trim().trim_start_matches("www.").to_ascii_lowercase()).filter(|site| !site.is_empty()).collect();
    let kept = if sites.is_empty() { Vec::new() } else { origins(&sites) };
    if !sites.is_empty() {
        bridge::keep(SEEN, &json!(kept));
    }
    // With sites to keep, the helper wipes what belongs to sites and the engine does the rest.
    let cookies = kinds.iter().any(|kind| kind == "cookies");
    let apart = !sites.is_empty() && cookies;
    let rest: Vec<&String> = kinds.iter().filter(|kind| !(apart && *kind == "cookies")).collect();
    log!("leaving: wiping {kinds:?}, keeping {} origins", kept.len());
    if kinds.iter().any(|kind| kind == "history") {
        bridge::keep("history", &json!({ "v": 1, "visits": [] }));
        // The last picture of each tab goes with it.
        for id in words(&bridge::stored("stills"), "tabs") {
            bridge::discard(&format!("still-{id}"));
        }
        bridge::discard("stills");
    }
    state(|state| {
        state.left = 1 + 2 * u32::from(apart) + u32::from(!rest.is_empty());
        state.failed = false;
        state.then = Some(then);
        state.question = apart.then(|| json!({ "drift": "clear", "keep": kept }));
    });
    unsafe {
        SetTimer(Some(app(|app| app.hwnd)), TIMER, patience, Some(give_up));
    }
    if !rest.is_empty() {
        bridge::clear_data(&json!({ "kinds": rest, "since": 0 }), |done| answered(done == json!(true)));
    }
    // The helper leaves sites out of the sign-ins every workspace shares. A workspace with
    // sign-ins of its own has no helper to ask as Drift closes, so its are wiped whole.
    if apart {
        bridge::clear_sites_apart(answered);
    }
    ask();
    // The one counted for the asking itself, so nothing can end it before all has been asked.
    answered(true);
}

/// Puts the question to the helper, if there is one and the helper is listening.
pub fn ask() {
    if !app(|app| app.bridge_ready) {
        return;
    }
    if let Some(question) = state(|state| state.question.take()) {
        ext::say(&question);
    }
}

/// One of those asked is done.
pub fn answered(ok: bool) {
    let over = state(|state| {
        state.failed |= !ok;
        state.left = state.left.saturating_sub(1);
        state.left == 0 && state.then.is_some()
    });
    if over {
        end();
    }
}

extern "system" fn give_up(_: HWND, _: u32, _: usize, _: u32) {
    state(|state| state.failed = true);
    log!("leaving: not everything answered in time");
    end();
}

fn end() {
    unsafe {
        let _ = KillTimer(Some(app(|app| app.hwnd)), TIMER);
    }
    let (then, failed) = state(|state| {
        state.question = None;
        (state.then.take(), state.failed)
    });
    if !failed {
        bridge::discard(OWED);
    }
    log!("leaving: done, {}", if failed { "with something left over" } else { "all wiped" });
    if let Some(then) = then {
        later(then);
    }
}

/// Runs `then` once anything an earlier run left unwiped has been seen to. From now on this run
/// owes a wipe of its own.
pub fn settle(then: impl FnOnce() + 'static) {
    let settings = app(|app| app.settings.clone());
    if !wanted(&settings) {
        bridge::discard(OWED);
        return then();
    }
    let owes = || bridge::keep(OWED, &json!(true));
    if bridge::stored(OWED).is_null() {
        owes();
        return then();
    }
    // The wipe takes the earlier copy of the tabs with it. If that's the one they'd come back from,
    // because the PC lost power with the newer file half written, it's put in that file's place first.
    let tabs = bridge::stored("session");
    if !tabs.is_null() {
        bridge::keep("session", &tabs);
    }
    wipe(&settings, STARTING, Box::new(move || {
        owes();
        then();
    }));
}

/// The settings have changed: whether a wipe is owed may have too.
pub fn changed() {
    if wanted(&app(|app| app.settings.clone())) {
        bridge::keep(OWED, &json!(true));
    } else {
        bridge::discard(OWED);
    }
}

/// Drift is closing: wipes what it's to wipe, then runs `then`. The windows go at once; the
/// wiping is done behind them.
pub fn finish(hwnd: HWND, then: impl FnOnce() + 'static) {
    let (settings, restart) = app(|app| (app.settings.clone(), app.restart));
    if !wanted(&settings) {
        return then();
    }
    // A wipe is under way already: one owed from an earlier run, or another close came first. Drift
    // closes when it's done, whatever was to come after it.
    if state(|state| state.then.is_some()) {
        let before = state(|state| state.then.replace(Box::new(then)));
        return drop(before);
    }
    // A restart picks up where it left off, so what's kept stays.
    if restart {
        bridge::discard(OWED);
        return then();
    }
    crate::mini::close_all();
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    // A page still open could write back what has just been wiped.
    let pages: Vec<String> = app(|app| app.views.keys().filter(|id| !id.starts_with('~')).cloned().collect());
    for id in pages {
        view::close(&id);
    }
    view::retire_all(None);
    view::shut_now();
    wipe(&settings, CLOSING, Box::new(then));
}

#[cfg(test)]
mod tests {
    use super::origin;

    #[test]
    fn origins_are_cut_out() {
        assert_eq!(origin("https://Mail.example.com/in?x").map(|found| found.0).as_deref(), Some("https://mail.example.com"));
        assert_eq!(origin("http://nas.lan:8080/").map(|found| found.1).as_deref(), Some("nas.lan"));
        assert!(origin("drift://app/pages/x").is_none());
    }
}
