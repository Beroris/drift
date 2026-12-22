//! What a tab is playing, and having it paused, skipped or wound on.
//!
//! The engine says only whether a page can be heard. The rest is the page's to tell, so when
//! something has changed the interface asks, and a script (`media.js`, the Windows host's) runs
//! once in the page, answers, and is gone.
//!
//! The one thing that can't be read after the fact is which skips a page offers. A small script
//! (`offers.js`) notes those, put in a page once it's heard, and from the start on sites that
//! have played before.
//!
//! The engine runs a script only in a page's main frame, so a player in a frame of another site's
//! can be heard and muted, and not paused from here.

use crate::app;
use crate::stage::Sheet;
use crate::{util, view};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::OnceLock;
use webkit::prelude::*;

#[derive(Default)]
struct State {
    /// Sites that have played something, by host name.
    known: HashSet<String>,
    /// Tabs that have the script from the start.
    given: HashSet<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// The event the scripts speak through, made afresh each run so a page can't know it beforehand.
fn word() -> &'static String {
    static WORD: OnceLock<String> = OnceLock::new();
    WORD.get_or_init(|| format!("drift-{}", util::word()))
}

fn offers() -> String {
    include_str!("../../windows/src/offers.js").replace("__WORD__", word())
}

fn script() -> &'static String {
    static SCRIPT: OnceLock<String> = OnceLock::new();
    SCRIPT.get_or_init(|| include_str!("../../windows/src/media.js").replace("__OFFERS__", &offers()).replace("__WORD__", word()).trim_end().trim_end_matches(';').to_string())
}

fn host(address: &str) -> Option<String> {
    crate::secure::host_of(address).map(|host| host.strip_prefix("www.").map(str::to_string).unwrap_or(host))
}

/// The sites the interface remembers having played something.
pub fn known(message: &Value) {
    let hosts = message.get("hosts").and_then(Value::as_array).map(|hosts| hosts.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    state(|state| state.known = hosts);
}

/// Follows where a tab goes.
pub fn watch(id: &str, sheet: &Sheet) {
    let name = id.to_string();
    sheet.connect_load_changed(move |sheet, event| {
        if matches!(event, webkit::LoadEvent::Started | webkit::LoadEvent::Redirected) {
            starting(&name, &sheet.uri().unwrap_or_default());
        }
    });
}

/// A tab is on its way somewhere. If that's a site known to play, the page is given the script
/// that notes its skips before any of its own run; anywhere else the script is taken out again.
pub fn starting(id: &str, address: &str) {
    let wanted = host(address).is_some_and(|host| state(|state| state.known.contains(&host)));
    let had = state(|state| if wanted { !state.given.insert(id.to_string()) } else { state.given.remove(id) });
    if had != wanted {
        view::put_script(id, "offers", wanted.then(offers));
    }
}

/// Forgets a tab whose page is being closed.
pub fn forget(id: &str) {
    state(|state| state.given.remove(id));
}

/// Answers with what a tab is playing. `heard` says it's playing now.
pub fn read(id: &str, message: &Value, answer: impl FnOnce(Value) + 'static) {
    let Some(sheet) = app::sheet(id) else { return answer(Value::Null) };
    let heard = message.get("heard").and_then(Value::as_bool).unwrap_or(false);
    view::run(&sheet, &format!("{}('read', {heard})", script()), None, answer);
}

/// Does something about what a tab is playing, and answers with how it stands after.
pub fn act(id: &str, message: &Value, answer: impl FnOnce(Value) + 'static) {
    let Some(sheet) = app::sheet(id) else { return answer(Value::Null) };
    let what = message.get("do").and_then(Value::as_str).unwrap_or("");
    if !["play", "pause", "next", "prev"].contains(&what) {
        return answer(Value::Null);
    }
    let value = message.get("value").and_then(Value::as_f64).unwrap_or(0.0);
    view::run(&sheet, &format!("{}({}, {value})", script(), json!(what)), None, answer);
}
