//! What a touchpad says, and telling it from a mouse.
//!
//! Windows tells a window like Drift's about two fingers on a touchpad as a wheel. Fingers that
//! move are the wheel turning, sideways too, and fingers that pinch are the wheel turning with
//! Ctrl down. A mouse says the same things and means something else. So every turn of the wheel
//! over a page comes through here first: a pinch goes to pinch.rs, fingers going sideways are
//! offered to swipe.rs, and the rest is the page's.
//!
//! The last few hundred turns are kept, with what was made of each, so that a touchpad that isn't
//! doing what it should can be asked about. The `/touchpad` command copies them.

use crate::{pinch, swipe, util};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt::Write;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState, VK_CONTROL};
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMDT_KEYBOARD, IMDT_MOUSE, IMDT_PEN, IMDT_TOUCH, IMDT_TOUCHPAD, IMO_HARDWARE, IMO_INJECTED, IMO_SYSTEM, INPUT_MESSAGE_SOURCE};

/// A wheel's click, in its own units. A mouse's wheel turns by whole clicks.
pub const CLICK: i32 = 120;
/// A touchpad that has just been heard from is still the one being heard from.
const SAME: Duration = Duration::from_millis(300);
const KEPT: usize = 400;

enum Heard {
    Wheel { at: Instant, sideways: bool, delta: i32, source: INPUT_MESSAGE_SOURCE, ctrl: [bool; 3], did: &'static str },
    Said(String),
}

#[derive(Default)]
struct State {
    heard: VecDeque<Heard>,
    /// When a touchpad was last heard from.
    pad: Option<Instant>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn keep(heard: Heard) {
    STATE.with(|state| {
        let heard_so_far = &mut state.borrow_mut().heard;
        if heard_so_far.len() == KEPT {
            heard_so_far.pop_front();
        }
        heard_so_far.push_back(heard);
    });
}

/// Adds a line to what's kept: what a page answered, say.
pub fn say(line: String) {
    keep(Heard::Said(line));
}

/// Whether a turn of the wheel is a touchpad's. Windows says so of most. Where it doesn't, a
/// touchpad is known by its small steps.
fn pad(source: INPUT_MESSAGE_SOURCE, delta: i32) -> bool {
    source.deviceType == IMDT_TOUCHPAD || delta % CLICK != 0
}

/// A wheel has turned over the page `id`, at a place inside it in pixels: sideways or not, how
/// far, and whether Windows says Ctrl is down. `known` says it's a touchpad without asking
/// Windows, for tests. Returns whether the page is to be told.
pub fn wheel(id: &str, sideways: bool, delta: i32, ctrl: bool, at: POINT, known: bool) -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    let _ = unsafe { GetCurrentInputMessageSource(&mut source) };
    let now = Instant::now();
    let pad = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let pad = known || pad(source, delta) || state.pad.is_some_and(|last| now.duration_since(last) < SAME);
        state.pad = pad.then_some(now);
        pad
    });
    let (pass, did) = if ctrl && !sideways && pad {
        pinch::turn(id, delta, at);
        (false, "pinch")
    } else {
        swipe::wheel(id, sideways, delta, ctrl, pad, at)
    };
    let held = unsafe { [ctrl, GetKeyState(VK_CONTROL.0.into()) < 0, GetAsyncKeyState(VK_CONTROL.0.into()) < 0] };
    keep(Heard::Wheel { at: now, sideways, delta, source, ctrl: held, did });
    pass
}

/// What has been heard lately, a line for each turn of the wheel, for somebody to read.
pub fn report(scale: u32) -> String {
    let mut text = format!("Drift {}, touchpad report\nengine {}, screen at {scale}%\n", env!("CARGO_PKG_VERSION"), util::engine());
    text.push_str("ms since the last, across or down, how far, what from, Ctrl (m in the message, k the key, h held), what Drift did\n");
    STATE.with(|state| {
        let state = state.borrow();
        if state.heard.is_empty() {
            text.push_str("nothing heard yet: use two fingers on a page first\n");
        }
        let mut last: Option<Instant> = None;
        for heard in &state.heard {
            match heard {
                Heard::Said(line) => {
                    let _ = writeln!(text, "       {line}");
                }
                Heard::Wheel { at, sideways, delta, source, ctrl, did } => {
                    let gap = last.map_or(0, |last| at.duration_since(last).as_millis().min(99_999));
                    last = Some(*at);
                    let device = match source.deviceType {
                        IMDT_TOUCHPAD => "touchpad",
                        IMDT_MOUSE => "mouse",
                        IMDT_TOUCH => "touch",
                        IMDT_PEN => "pen",
                        IMDT_KEYBOARD => "keyboard",
                        _ => "unsaid",
                    };
                    let origin = match source.originId {
                        IMO_HARDWARE => "",
                        IMO_INJECTED => "/injected",
                        IMO_SYSTEM => "/system",
                        _ => "/?",
                    };
                    let keys: String = ["m", "k", "h"].iter().zip(ctrl).map(|(letter, on)| if *on { letter } else { "-" }).collect();
                    let _ = writeln!(text, "{gap:>5} {} {delta:>5} {device}{origin} {keys} {did}", if *sideways { "across" } else { "down  " });
                }
            }
        }
    });
    text
}
