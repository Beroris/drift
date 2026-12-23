//! Wiping what's been kept as Drift closes, for those who have asked for it.
//!
//! A run that was cut short (a crash, the computer switched off) never gets to wipe anything. A
//! file says one is owed, and the next start does it before any tab loads.

use crate::app::{self, app, later};
use crate::{bridge, jars, log, view};
use gtk::glib;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

/// The longest the wiping may hold Drift up: closing, with its windows already gone, and starting.
const CLOSING: u64 = 10_000;
const STARTING: u64 = 5_000;
/// The file that says a wipe is owed.
const OWED: &str = "owed";

type Then = Box<dyn FnOnce()>;

struct State {
    then: Then,
    /// How many answers are still to come, and whether all so far were good.
    left: u32,
    failed: bool,
    timer: glib::SourceId,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn words(settings: &Value, name: &str) -> Vec<String> {
    settings.get(name).and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

fn wanted(settings: &Value) -> bool {
    !crate::private::is() && settings.get("clearOnExit").and_then(Value::as_bool).unwrap_or(false)
}

/// Wipes what the settings say to, then runs `then`, whether or not all of it could be.
fn wipe(settings: &Value, patience: u64, then: Then) {
    let kinds = words(settings, "clearKinds");
    let sites: Vec<String> = words(settings, "keepSites").iter().map(|site| site.trim().trim_start_matches("www.").to_ascii_lowercase()).filter(|site| !site.is_empty()).collect();
    // With sites to keep, what belongs to sites goes one site at a time.
    let apart = !sites.is_empty() && kinds.iter().any(|kind| kind == "cookies");
    let rest: Vec<&String> = kinds.iter().filter(|kind| !(apart && *kind == "cookies")).collect();
    log!("leaving: wiping {kinds:?}, keeping {} sites", sites.len());
    if kinds.iter().any(|kind| kind == "history") {
        bridge::keep("history", &json!({ "v": 1, "visits": [] }));
        // The last picture of each tab goes with it.
        for id in words(&bridge::stored("stills"), "tabs") {
            bridge::discard(&format!("still-{id}"));
        }
        bridge::discard("stills");
    }
    let timer = app::after(patience, || {
        log!("leaving: not everything answered in time");
        if let Some(state) = STATE.take() {
            end(state.then, true);
        }
    });
    STATE.replace(Some(State { then, left: 1 + u32::from(apart) + u32::from(!rest.is_empty()), failed: false, timer }));
    if !rest.is_empty() {
        bridge::clear_data(&json!({ "kinds": rest, "since": 0 }), |done| answered(done == json!(true)));
    }
    if apart {
        jars::clear_except(bridge::sites_keep(), Rc::new(sites), answered);
    }
    // The one counted for the asking itself, so nothing can end it before all has been asked.
    answered(true);
}

/// One of those asked is done.
fn answered(ok: bool) {
    let over = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let now = state.as_mut()?;
        now.failed |= !ok;
        now.left = now.left.saturating_sub(1);
        if now.left == 0 { state.take() } else { None }
    });
    if let Some(state) = over {
        state.timer.remove();
        end(state.then, state.failed);
    }
}

fn end(then: Then, failed: bool) {
    if !failed {
        bridge::discard(OWED);
    }
    log!("leaving: done, {}", if failed { "with something left over" } else { "all wiped" });
    later(then);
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
    wipe(
        &settings,
        STARTING,
        Box::new(move || {
            owes();
            then();
        }),
    );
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
    if STATE.with(|state| state.borrow().is_some()) {
        return;
    }
    crate::mini::close_all();
    if let Some(window) = app::window() {
        window.set_visible(false);
    }
    // A page still open could write back what has just been wiped.
    let pages: Vec<String> = app(|app| app.views.keys().cloned().collect());
    for id in pages {
        view::close(&id);
    }
    wipe(&settings, CLOSING, Box::new(then));
}
