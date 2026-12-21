//! Going back and forward with two fingers on a touchpad.
//!
//! The engine does this by itself in a window of its own, but not drawn into another window's
//! picture, as Drift's pages are: there it only answers a touch screen. So Drift does it. Windows
//! says how far the fingers have gone sideways, as a wheel that tilts (see touchpad.rs). As that
//! begins, the page is asked whether it has a use for it (see swipe.js). If it has, it keeps it.
//! If not, the page stops being told, and the interface is told instead, which shows an arrow and
//! goes back or forward when the fingers have gone far enough.
//!
//! No page holds anything of this until two fingers move sideways over it.

use crate::app::{app, emit};
use crate::touchpad::{self, CLICK};
use crate::page;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;

/// Nothing heard for this long: what comes next is another movement of the fingers.
const GAP: Duration = Duration::from_millis(220);
/// How far sideways, in the wheel's own units, before it's taken for a swipe.
const START: i32 = 10;
/// A wheel's click in the page's measure.
const CLICK_SIZE: f64 = 100.0;

#[derive(Clone, Copy, PartialEq, Default)]
enum Phase {
    /// Not yet clearly sideways.
    #[default]
    Idle,
    /// The page is being asked. It goes on being told meanwhile, in case it's scrolling.
    Asking(u32),
    /// The page has no use for it: it's a swipe.
    Free,
    /// The page's, or a mouse's: nothing is done with it.
    Taken,
}

#[derive(Default)]
struct State {
    phase: Phase,
    id: String,
    last: Option<Instant>,
    across: i32,
    down: i32,
    /// How far the fingers went while the page was being asked.
    held: i32,
    asked: u32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn tell(id: &str, delta: i32) {
    emit(json!({ "e": "swipe", "id": id, "dx": f64::from(delta) * CLICK_SIZE / f64::from(CLICK) }));
}

/// A wheel has turned over the page `id`, at a place inside it: sideways or not, how far, with
/// Ctrl or not, and whether it's a touchpad's. Returns whether the page is to be told, and a word
/// on what was made of it.
pub fn wheel(id: &str, sideways: bool, delta: i32, ctrl: bool, pad: bool, at: POINT) -> (bool, &'static str) {
    if !app(|app| app.settings.get("swipe").and_then(Value::as_bool).unwrap_or(true)) {
        return (true, "the page's: swiping is off");
    }
    let now = Instant::now();
    let (pass, did, ask) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.id != id || state.last.is_none_or(|last| now.duration_since(last) > GAP) {
            *state = State { id: id.to_string(), asked: state.asked, ..State::default() };
        }
        state.last = Some(now);
        if !sideways {
            state.down += delta;
            return (true, "the page's", None);
        }
        match state.phase {
            // Ctrl and the wheel is a zoom, and a mouse's wheel that tilts mustn't leave the page.
            Phase::Idle if ctrl || !pad => {
                state.phase = Phase::Taken;
                (true, if ctrl { "the page's: Ctrl is down" } else { "the page's: not a touchpad" }, None)
            }
            Phase::Idle => {
                state.across += delta;
                if state.across.abs() > START && state.across.abs() * 2 > state.down.abs() * 3 {
                    state.asked += 1;
                    state.phase = Phase::Asking(state.asked);
                    state.held = state.across;
                    return (true, "swipe: asking the page", Some((state.asked, state.across.signum())));
                }
                (true, "swipe: not yet", None)
            }
            Phase::Asking(_) => {
                state.held += delta;
                (true, "swipe: waiting for the page", None)
            }
            Phase::Free => (false, "swipe", None),
            Phase::Taken => (true, "the page's", None),
        }
    });
    if let Some((asked, way)) = ask {
        let name = id.to_string();
        page::run(id, format!("({})({}, {}, {way})", include_str!("swipe.js").trim_end(), at.x, at.y), move |answer| {
            let said = answer.get("value").and_then(Value::as_str).or(answer.get("error").and_then(Value::as_str)).unwrap_or("nothing").to_string();
            let free = said == "free";
            touchpad::say(format!("page: {said}, after {} ms", now.elapsed().as_millis()));
            let held = STATE.with(|state| {
                let mut state = state.borrow_mut();
                if state.phase != Phase::Asking(asked) {
                    return None;
                }
                state.phase = if free { Phase::Free } else { Phase::Taken };
                free.then_some(state.held)
            });
            if let Some(held) = held {
                tell(&name, held);
            }
        });
    } else if !pass {
        tell(id, delta);
    }
    (pass, did)
}
