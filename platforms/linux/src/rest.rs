//! Closing a page that's been left alone, to give its memory back: only after a look at it finds
//! nothing that would be lost. The interface decides when to ask, see the timer in
//! `ui/chrome/app.js`, and `view.unload` in bridge.rs.
//!
//! The look takes two minutes, as on the other systems. What's still on its way in or out is
//! counted, and how much the page has fetched, from the page's own record of it. Nothing of what
//! passes is kept. Every document of the page also says whether somebody has put something in it.
//!
//! WebKitGTK has no way to stop a page's scripts and start them again where they were, so tabs
//! don't sleep here as they do elsewhere. The engine slows the timers of pages out of sight.

use crate::app::{self, after, app, emit};
use crate::view::{self, WORLD};
use crate::{downloads, log, mini, util};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use webkit::MediaCaptureState;
use webkit::prelude::*;

/// How long a page is watched before it's judged: in a test run, `DRIFT_REST_WATCH` seconds.
fn watch() -> Duration {
    let asked = std::env::var("DRIFT_REST_WATCH").ok().filter(|_| util::quiet()).and_then(|seconds| seconds.parse().ok());
    Duration::from_secs(asked.unwrap_or(120))
}
/// How often it's looked at meanwhile.
const STEP: u64 = 3000;
/// A page that was found in the middle of something isn't looked at again for this long.
const SPARED: Duration = Duration::from_secs(10 * 60);
/// This much fetched while watched is a page being sent something, and not keeping in touch.
const FETCHED: f64 = 1024.0 * 1024.0;
/// How long the page is waited for when it's asked.
const ANSWER: u64 = 15_000;

/// What the documents of a page said is in them.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Said {
    typed: bool,
    files: bool,
}

#[derive(Default)]
struct Page {
    /// What's on its way in or out of it.
    going: u32,
    /// What the documents inside it have said since it was loaded. They can only be listened to,
    /// not asked, so something typed there and taken out again still counts.
    inside: Said,
    watching: bool,
    /// When it was last found in the middle of something, and left as it was.
    spared: Option<Instant>,
    /// The interface has been told what kept it.
    said: bool,
}

thread_local! {
    static PAGES: RefCell<HashMap<String, Page>> = RefCell::new(HashMap::new());
}

fn with<T>(id: &str, act: impl FnOnce(&mut Page) -> T) -> Option<T> {
    PAGES.with(|pages| pages.borrow_mut().get_mut(id).map(act))
}

/// The name of the event that asks a document what's in it. No page can know it.
fn word() -> &'static str {
    static WORD: OnceLock<String> = OnceLock::new();
    WORD.get_or_init(util::word)
}

/// The script every document of a page gets: it remembers the boxes somebody has put something in.
fn script() -> String {
    include_str!("../../windows/src/typed.js").replace("__WORD__", word()) + include_str!("inside.js")
}

/// A page has been made.
pub fn made(id: &str, sheet: &crate::stage::Sheet) {
    PAGES.with(|pages| pages.borrow_mut().insert(id.to_string(), Page::default()));
    view::put_script(id, "typed", Some(script()));
    let name = id.to_string();
    sheet.connect_resource_load_started(move |_, resource, _| {
        with(&name, |page| page.going += 1);
        let name = name.clone();
        // Said once for each, whether it came or not.
        resource.connect_finished(move |_| {
            with(&name, |page| page.going = page.going.saturating_sub(1));
        });
    });
}

/// Another page has taken the place of the one that was there.
pub fn turned(id: &str) {
    with(id, |page| page.inside = Said::default());
}

/// A document inside a page has something in it.
pub fn told(id: &str, what: &str) {
    with(id, |page| match what {
        "files" => page.inside.files = true,
        _ => page.inside.typed = true,
    });
}

/// A page has been shown.
pub fn shown(id: &str) {
    let said = with(id, |page| {
        page.spared = None;
        std::mem::take(&mut page.said)
    });
    if said == Some(true) {
        let id = id.to_string();
        app::later(move || emit(json!({ "e": "view", "id": id, "rest": "" })));
    }
}

/// A page has gone.
pub fn forget(id: &str) {
    PAGES.with(|pages| pages.borrow_mut().remove(id));
}

/// Whether a page is in use, though nobody may be looking at it.
pub fn busy(id: &str) -> bool {
    if app(|app| app.views.get(id).is_some_and(|view| view.shown || view.going.is_some() || view.mini)) || mini::opened_by(id) || crate::peek::held(id) || crate::agents::busy(id) {
        return true;
    }
    let Some(sheet) = app::sheet(id) else { return false };
    // A call, or something being recorded.
    let on = |state: MediaCaptureState| state != MediaCaptureState::None;
    sheet.is_playing_audio() || on(sheet.camera_capture_state()) || on(sheet.microphone_capture_state()) || on(sheet.display_capture_state()) || downloads::from(id)
}

/// Unloads a tab that's been left alone, if a look at it finds nothing that would be lost. Says
/// whether it's gone.
pub fn unload(id: &str, then: impl FnOnce(bool) + 'static) {
    // There's no use in looking at one that's in use, being looked at already, or was found busy
    // not long ago.
    let over = with(id, |page| page.watching || page.spared.is_some_and(|spared| spared.elapsed() < SPARED));
    if over != Some(false) || busy(id) {
        return then(false);
    }
    let name = id.to_string();
    look(id, move |found| {
        let Some(found) = found.filter(|_| !busy(&name)) else { return then(false) };
        if let Some(why) = found {
            log!("page {name}: left as it is: {why}");
            with(&name, |page| (page.spared, page.said) = (Some(Instant::now()), true));
            emit(json!({ "e": "view", "id": name, "rest": why }));
            return then(false);
        }
        view::close(&name);
        then(true);
    });
}

type Then = Box<dyn FnOnce(Option<Option<&'static str>>)>;

/// How much a page says it has fetched.
const FETCHES: &str = "performance.getEntriesByType('resource').reduce((all, each) => all + (each.transferSize || each.encodedBodySize || 0), 0)";

/// Watches a page for a while, and hands `then` what keeps it from being closed: one of the
/// interface's RESTS, if anything. It gets nothing if the page was shown or closed meanwhile.
fn look(id: &str, then: impl FnOnce(Option<Option<&'static str>>) + 'static) {
    let Some(sheet) = app::sheet(id) else { return then(None) };
    with(id, |page| page.watching = true);
    let name = id.to_string();
    ask(&sheet, FETCHES.into(), move |before| step(name, Instant::now(), before.as_f64().unwrap_or(0.0), 0, 0, Box::new(then)));
}

fn step(id: String, since: Instant, before: f64, looks: u32, loading: u32, then: Then) {
    let shown = app(|app| app.views.get(&id).is_none_or(|view| view.shown));
    let (Some(sheet), false) = (app::sheet(&id), shown) else {
        with(&id, |page| page.watching = false);
        return then(None);
    };
    let (looks, loading) = (looks + 1, loading + u32::from(with(&id, |page| page.going > 0).unwrap_or(false)));
    if since.elapsed() < watch() {
        after(STEP, move || step(id, since, before, looks, loading, then));
        return;
    }
    let asked = format!("(() => {{ const event = new CustomEvent({}, {{ detail: {{}} }}); dispatchEvent(event); return {{ ...event.detail, fetched: {FETCHES} }}; }})()", json!(word()));
    ask(&sheet, asked, move |said| {
        let inside = with(&id, |page| {
            page.watching = false;
            page.inside
        });
        let truth = |name: &str| said.get(name).and_then(Value::as_bool);
        // A page that doesn't say counts as one with something in it.
        let main = Said { typed: truth("typed").unwrap_or(true), files: truth("files").unwrap_or(false) };
        let fetched = said.get("fetched").and_then(Value::as_f64).unwrap_or(before) - before;
        let found = inside.map(|inside| judged(main, inside, loading * 2 > looks || fetched > FETCHED));
        log!("page {id}: watched, loading {loading}/{looks}, fetched {fetched:.0}: {found:?}");
        then(found);
    });
}

/// What keeps a page, from what it and the documents inside it said, and whether it's `fetching`:
/// more than half the times it was looked at, or a good deal.
fn judged(main: Said, inside: Said, fetching: bool) -> Option<&'static str> {
    if main.files || inside.files {
        Some("file")
    } else if fetching {
        Some("receiving")
    } else if main.typed || inside.typed {
        Some("typed")
    } else {
        None
    }
}

/// Asks a page something. One that doesn't answer in time has said nothing.
fn ask(sheet: &crate::stage::Sheet, script: String, then: impl FnOnce(Value) + 'static) {
    let then = std::rc::Rc::new(RefCell::new(Some(then)));
    let late = then.clone();
    view::run(sheet, &script, Some(WORLD), move |answer| {
        if let Some(then) = then.borrow_mut().take() {
            app::later(move || then(answer));
        }
    });
    after(ANSWER, move || {
        let then = late.borrow_mut().take();
        if let Some(then) = then {
            then(Value::Null);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_would_be_lost_keeps_a_page() {
        let (none, typed, files) = (Said::default(), Said { typed: true, files: false }, Said { typed: true, files: true });
        assert_eq!(judged(none, none, false), None);
        assert_eq!(judged(typed, none, false), Some("typed"));
        assert_eq!(judged(none, typed, false), Some("typed"));
        assert_eq!(judged(none, files, true), Some("file"));
        assert_eq!(judged(typed, none, true), Some("receiving"));
    }
}
