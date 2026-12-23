//! What a touchpad says, and telling it from a mouse.
//!
//! Windows tells a window like Drift's about two fingers on a touchpad as a wheel. Fingers that
//! move are the wheel turning, sideways too, and fingers that pinch are the wheel turning with
//! Ctrl down. A mouse says the same things and means something else. So every turn of the wheel
//! over a page comes through here first: a pinch goes to pinch.rs, fingers going sideways are
//! offered to swipe.rs, and the rest is the page's.
//!
//! Windows doesn't always say a turn is a touchpad's, and a touchpad's maker may have Windows told
//! of a pinch in its own way. So a turn with Ctrl is taken for a pinch unless it's plainly a
//! person holding Ctrl and turning a mouse's wheel: see `pinched`. Some touchpads' pinches look like
//! just that, so where there's a touchpad mice.rs is asked whether a mouse's wheel really turned.
//!
//! The last few hundred turns are kept, with what was made of each, so that a touchpad that isn't
//! doing what it should can be asked about. The `/touchpad` command copies them.

use crate::app::app;
use crate::{mice, pinch, swipe, util};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt::Write;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState, VK_CONTROL};
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMDT_KEYBOARD, IMDT_MOUSE, IMDT_PEN, IMDT_TOUCH, IMDT_TOUCHPAD, IMDT_UNAVAILABLE, IMO_HARDWARE, IMO_INJECTED, IMO_SYSTEM, INPUT_MESSAGE_SOURCE};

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
    /// Windows has said what a turn of the wheel came from, at least once since Drift started.
    told: bool,
    /// Whether there's a touchpad, and when that was looked at.
    has: Option<(Instant, bool)>,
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

/// Whether a turn of the wheel with Ctrl is fingers pinching, and not a person holding Ctrl and
/// turning a mouse's wheel. `pad` is set when the turn is known to be a touchpad's, `held` when
/// the Ctrl key is down, and `told` when Windows has named what other turns came from.
fn pinched(source: INPUT_MESSAGE_SOURCE, pad: bool, held: bool, told: bool) -> bool {
    // With nobody holding Ctrl, it was Windows that put it there, which is what it does for a pinch.
    if pad || !held {
        return true;
    }
    match (source.deviceType, source.originId) {
        (IMDT_MOUSE, IMO_HARDWARE) => false,
        // Put in by a program: a touchpad's own software, which presses Ctrl itself as well.
        (_, IMO_INJECTED) => true,
        // Not said. Where Windows does say, a mouse would have been named.
        (IMDT_UNAVAILABLE, _) => told,
        _ => true,
    }
}

fn posed() -> bool {
    util::dev() && std::env::var_os("DRIFT_TOUCHPAD").is_some()
}

/// Whether the computer has a touchpad. One is as good as always there, so it's only looked for
/// again every so often.
fn has_pad() -> bool {
    let kept = STATE.with(|state| state.borrow().has).filter(|(at, _)| at.elapsed() < Duration::from_secs(60));
    if let Some((_, has)) = kept {
        return has;
    }
    let has = mice::has_pad() || posed();
    STATE.with(|state| state.borrow_mut().has = Some((Instant::now(), has)));
    has
}

/// A wheel has turned over the page `id`, at a place inside it in pixels: sideways or not, how
/// far, and whether Windows says Ctrl is down. `known` says whether it's a touchpad's without
/// asking Windows, for tests. Returns whether the page is to be told.
pub fn wheel(id: &str, sideways: bool, delta: i32, ctrl: bool, at: POINT, known: Option<bool>) -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    let _ = unsafe { GetCurrentInputMessageSource(&mut source) };
    // A test's turns pose as a mouse's, with Ctrl held, as some touchpads' do.
    let posed = posed();
    if posed {
        source = INPUT_MESSAGE_SOURCE { deviceType: IMDT_MOUSE, originId: IMO_HARDWARE };
    }
    let now = Instant::now();
    let (pad, told) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let pad = known == Some(true) || pad(source, delta) || state.pad.is_some_and(|last| now.duration_since(last) < SAME);
        state.pad = pad.then_some(now);
        let told = state.told;
        state.told |= source.deviceType != IMDT_UNAVAILABLE;
        (pad, told)
    });
    // Ctrl as the turn says it, as it was when the turn was made, and as it is now.
    let keys = unsafe { [ctrl, GetKeyState(VK_CONTROL.0.into()) < 0, GetAsyncKeyState(VK_CONTROL.0.into()) < 0] };
    // A test's mouse is a mouse with Ctrl held.
    let zoom = !sideways && (ctrl || keys[1]);
    let mut pinch = zoom && if known == Some(false) { pad } else { pinched(source, pad, keys[1] || keys[2] || posed, told) };
    if zoom && !pinch && known.is_none() && has_pad() {
        match mice::turned(app(|app| app.hwnd)) {
            mice::Turn::Pinch => pinch = true,
            mice::Turn::Mouse => {}
            // What it had been taken for is taken back.
            mice::Turn::MouseAfterAll => pinch::undo(id),
        }
    }
    let (pass, did) = if pinch {
        pinch::turn(id, delta, at);
        (false, "pinch")
    } else {
        swipe::wheel(id, sideways, delta, ctrl, pad, at)
    };
    keep(Heard::Wheel { at: now, sideways, delta, source, ctrl: keys, did });
    pass
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::IMO_UNAVAILABLE;

    fn from(device: windows::Win32::UI::Input::INPUT_MESSAGE_DEVICE_TYPE, origin: windows::Win32::UI::Input::INPUT_MESSAGE_ORIGIN_ID) -> INPUT_MESSAGE_SOURCE {
        INPUT_MESSAGE_SOURCE { deviceType: device, originId: origin }
    }

    #[test]
    fn only_a_held_ctrl_and_a_mouse_is_not_a_pinch() {
        // A person holding Ctrl and turning a mouse's wheel.
        assert!(!pinched(from(IMDT_MOUSE, IMO_HARDWARE), false, true, true));
        // The same turn with nobody holding Ctrl: Windows made it up, for a pinch.
        assert!(pinched(from(IMDT_MOUSE, IMO_HARDWARE), false, false, true));
        // A touchpad Windows names, or one known by its steps.
        assert!(pinched(from(IMDT_TOUCHPAD, IMO_HARDWARE), false, true, true));
        assert!(pinched(from(IMDT_MOUSE, IMO_HARDWARE), true, true, true));
        // A touchpad's software pressing Ctrl and turning the wheel itself.
        assert!(pinched(from(IMDT_MOUSE, IMO_INJECTED), false, true, true));
        // Nothing said: a pinch only where Windows does say what a mouse's turns are from.
        assert!(pinched(from(IMDT_UNAVAILABLE, IMO_UNAVAILABLE), false, true, true));
        assert!(!pinched(from(IMDT_UNAVAILABLE, IMO_UNAVAILABLE), false, true, false));
    }
}

/// What has been heard lately, a line for each turn of the wheel, for somebody to read.
pub fn report(scale: u32) -> String {
    let mut text = format!("Drift {}, touchpad report\nengine {}, screen at {scale}%\n", env!("CARGO_PKG_VERSION"), util::engine());
    text.push_str(&mice::list());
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
