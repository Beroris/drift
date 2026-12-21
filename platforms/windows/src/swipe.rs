//! Going back and forward with two fingers on a touchpad.
//!
//! The engine does this by itself in a window of its own, but not drawn into another window's
//! picture, as Drift's pages are: there it only answers a touch screen. So Drift does it. Windows
//! says how far the fingers have gone sideways, as a wheel that tilts. As that begins, the page is
//! asked whether it has a use for it (see swipe.js). If it has, it keeps it. If not, the page
//! stops being told, and the interface is told instead, which shows an arrow and goes back or
//! forward when the fingers have gone far enough.
//!
//! No page holds anything of this until two fingers move sideways over it.

use crate::app::{app, emit};
use crate::page;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMDT_TOUCHPAD, IMDT_UNAVAILABLE, INPUT_MESSAGE_SOURCE};

/// Nothing heard for this long: what comes next is another movement of the fingers.
const GAP: Duration = Duration::from_millis(220);
/// How far sideways, in the wheel's own units, before it's taken for a swipe.
const START: i32 = 10;
/// A wheel's click, in its units and in the page's.
const CLICK: i32 = 120;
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

/// Whether the wheel being heard from is a touchpad. A mouse's wheel that tilts scrolls sideways
/// too, and mustn't leave the page. Where Windows doesn't say, a touchpad is known by its small
/// steps: a mouse's are whole clicks.
fn touchpad(delta: i32) -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    match unsafe { GetCurrentInputMessageSource(&mut source) } {
        Ok(()) if source.deviceType == IMDT_TOUCHPAD => true,
        Ok(()) if source.deviceType != IMDT_UNAVAILABLE && delta % CLICK == 0 => false,
        _ => delta % CLICK != 0,
    }
}

fn tell(id: &str, delta: i32) {
    emit(json!({ "e": "swipe", "id": id, "dx": f64::from(delta) * CLICK_SIZE / f64::from(CLICK) }));
}

/// A wheel has turned over the page `id`: sideways or not, and how far. `known` says it's a
/// touchpad without asking Windows. Returns whether the page is to be told.
pub fn wheel(id: &str, sideways: bool, delta: i32, ctrl: bool, known: bool) -> bool {
    if !app(|app| app.settings.get("swipe").and_then(Value::as_bool).unwrap_or(true)) {
        return true;
    }
    let now = Instant::now();
    let (pass, ask) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.id != id || state.last.is_none_or(|last| now.duration_since(last) > GAP) {
            *state = State { id: id.to_string(), asked: state.asked, ..State::default() };
        }
        state.last = Some(now);
        if !sideways {
            state.down += delta;
            return (true, None);
        }
        match state.phase {
            // Ctrl and the wheel is a zoom.
            Phase::Idle if ctrl || !(known || touchpad(delta)) => state.phase = Phase::Taken,
            Phase::Idle => {
                state.across += delta;
                if state.across.abs() > START && state.across.abs() * 2 > state.down.abs() * 3 {
                    state.asked += 1;
                    state.phase = Phase::Asking(state.asked);
                    state.held = state.across;
                    return (true, Some(state.asked));
                }
            }
            Phase::Asking(_) => state.held += delta,
            Phase::Free => return (false, None),
            Phase::Taken => {}
        }
        (true, None)
    });
    if let Some(asked) = ask {
        let name = id.to_string();
        page::run(id, include_str!("swipe.js").to_string(), move |answer| {
            let free = answer.get("value").and_then(Value::as_bool).unwrap_or(false);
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
    pass
}
