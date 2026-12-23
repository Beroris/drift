//! Wiping what's been kept as Drift closes, for those who have asked for it.
//!
//! A run that was cut short (a crash, the Mac switched off) never gets to wipe anything. A file
//! says one is owed, and the next start does it before any tab loads.

use crate::app::{after, app, later};
use crate::{bridge, jars, log, web};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::NSArray;
use objc2_web_kit::{WKWebsiteDataRecord, WKWebsiteDataStore};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ptr::NonNull;

/// The longest the wiping may hold Drift up, in milliseconds: closing, with its windows already
/// gone, and starting.
const CLOSING: u64 = 10_000;
const STARTING: u64 = 5_000;
/// The file that says a wipe is owed.
const OWED: &str = "owed";

type Then = Box<dyn FnOnce()>;

#[derive(Default)]
struct State {
    then: Option<Then>,
    /// How many answers are still to come, and whether all so far were good.
    left: usize,
    failed: bool,
    turn: u32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

fn words(settings: &Value, name: &str) -> Vec<String> {
    settings.get(name).and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

fn wanted(settings: &Value) -> bool {
    !crate::private::is() && settings.get("clearOnExit").and_then(Value::as_bool).unwrap_or(false)
}

/// Whether what WebKit keeps under `name` (a site's own name, such as example.com) belongs to one
/// of the sites to keep. WebKit keeps everything of a site together, so keeping
/// mail.example.com keeps example.com.
fn belongs(name: &str, sites: &[String]) -> bool {
    let name = name.to_ascii_lowercase();
    let within = |inner: &str, outer: &str| inner == outer || inner.strip_suffix(outer).is_some_and(|rest| rest.ends_with('.'));
    sites.iter().any(|site| within(site, &name) || within(&name, site))
}

/// Wipes every site from a store but the ones to keep.
fn wipe_sites(store: Retained<WKWebsiteDataStore>, sites: Vec<String>, mtm: MainThreadMarker) {
    let types = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
    let (kinds, from) = (types.clone(), store.clone());
    let found = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
        let gone: Vec<Retained<WKWebsiteDataRecord>> = unsafe { records.as_ref() }.iter().filter(|record| !belongs(&unsafe { record.displayName() }.to_string(), &sites)).collect();
        log!("leaving: {} sites to wipe", gone.len());
        let done = RcBlock::new(|| answered(true));
        unsafe { from.removeDataOfTypes_forDataRecords_completionHandler(&kinds, &NSArray::from_retained_slice(&gone), &done) };
    });
    unsafe { store.fetchDataRecordsOfTypes_completionHandler(&types, &found) };
}

/// Wipes what the settings say to, then runs `then`, whether or not all of it could be.
fn wipe(settings: &Value, patience: u64, then: Then) {
    let Some(mtm) = MainThreadMarker::new() else { return then() };
    let kinds = words(settings, "clearKinds");
    let sites: Vec<String> = words(settings, "keepSites").iter().map(|site| site.trim().trim_start_matches("www.").to_ascii_lowercase()).filter(|site| !site.is_empty()).collect();
    let apart = !sites.is_empty() && kinds.iter().any(|kind| kind == "cookies");
    let rest: Vec<&String> = kinds.iter().filter(|kind| !(apart && *kind == "cookies")).collect();
    log!("leaving: wiping {kinds:?}, keeping {} sites", sites.len());
    if kinds.iter().any(|kind| kind == "history") {
        bridge::save("history", &json!({ "v": 1, "visits": [] }));
        // The last picture of each tab goes with it.
        for id in words(&bridge::stored("stills"), "tabs") {
            bridge::discard(&format!("still-{id}"));
        }
        bridge::discard("stills");
    }
    let stores = if apart { [vec![web::data_store(mtm)], jars::all(mtm)].concat() } else { Vec::new() };
    let turn = state(|state| {
        state.left = 1 + stores.len() + usize::from(!rest.is_empty());
        state.failed = false;
        state.then = Some(then);
        state.turn += 1;
        state.turn
    });
    after(patience, move || {
        if state(|state| state.turn == turn && state.then.is_some()) {
            state(|state| state.failed = true);
            log!("leaving: not everything answered in time");
            end();
        }
    });
    if !rest.is_empty() {
        bridge::clear_data(&json!({ "kinds": rest, "since": 0 }), |done| answered(done == json!(true)));
    }
    for store in stores {
        wipe_sites(store, sites.clone(), mtm);
    }
    // The one counted for the asking itself, so nothing can end it before all has been asked.
    answered(true);
}

/// One of those asked is done.
fn answered(ok: bool) {
    let over = state(|state| {
        state.failed |= !ok;
        state.left = state.left.saturating_sub(1);
        state.left == 0 && state.then.is_some()
    });
    if over {
        end();
    }
}

fn end() {
    let (then, failed) = state(|state| (state.then.take(), state.failed));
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
        if !crate::private::is() {
            bridge::discard(OWED);
        }
        return then();
    }
    if bridge::stored(OWED).is_null() {
        bridge::save(OWED, &json!(true));
        return then();
    }
    wipe(&settings, STARTING, Box::new(move || {
        bridge::save(OWED, &json!(true));
        then();
    }));
}

/// The settings have changed: whether a wipe is owed may have too.
pub fn changed() {
    if wanted(&app(|app| app.settings.clone())) {
        bridge::save(OWED, &json!(true));
    } else if !crate::private::is() {
        bridge::discard(OWED);
    }
}

/// Drift is closing: wipes what it's to wipe, then runs `then`. The windows go at once; the
/// wiping is done behind them.
pub fn finish(then: impl FnOnce() + 'static) {
    let (settings, restart) = app(|app| (app.settings.clone(), app.restart));
    if !wanted(&settings) {
        return then();
    }
    // A restart picks up where it left off, so what's kept stays.
    if restart {
        bridge::discard(OWED);
        return then();
    }
    if state(|state| state.then.is_some()) {
        return;
    }
    crate::mini::close_all();
    if let Some(window) = app(|app| app.window.clone()) {
        window.orderOut(None);
    }
    // A page still open could write back what has just been wiped.
    let pages: Vec<String> = app(|app| app.views.keys().filter(|id| !id.starts_with('~')).cloned().collect());
    for id in pages {
        web::close(&id);
    }
    wipe(&settings, CLOSING, Box::new(then));
}

#[cfg(test)]
mod tests {
    use super::belongs;

    #[test]
    fn sites_to_keep() {
        let sites = ["example.com".to_string(), "mail.other.org".to_string()];
        assert!(belongs("example.com", &sites));
        assert!(belongs("other.org", &sites));
        assert!(!belongs("notexample.com", &sites));
        assert!(!belongs("example.org", &sites));
    }
}
