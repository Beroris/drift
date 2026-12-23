//! Pinching on a touchpad to see part of a page larger.
//!
//! Windows tells a window like Drift's about a pinch as a wheel turned with Ctrl down, and the
//! engine takes that for "make this page larger": a step at a time, laid out afresh at each. In a
//! window of its own the engine does better, and enlarges the page as it stands, about the place
//! between the fingers, as a picture would be. So Drift keeps a touchpad's pinch from the page and
//! asks the engine for exactly that. The page is still offered it first, as the engine does, so a
//! map goes on zooming itself.
//!
//! Nothing is held in any page for this.

use crate::app::{Target, app};
use crate::page;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;

/// How much larger for each of the wheel's units: a whole click of it is about a quarter more.
const STEP: f64 = 0.0019;
/// How fast the engine is asked to pinch, in the pixels a second it reckons in. A step is over in
/// a frame or two.
const SPEED: u32 = 2400;
/// How fast for a large step, which some touchpads take a pinch in: slow enough to be seen moving.
const GLIDE: u32 = 700;
/// What counts as one: most of a wheel's click.
const LARGE: f64 = 0.15;
/// The engine not having answered for this long is the engine not going to.
const LOST: Duration = Duration::from_millis(1200);
/// A pinch the engine is asked for that ends with the page less than a twentieth larger, it takes
/// back: the page springs to its own size. So nothing is asked for that would end short of this.
const FIRM: f64 = 1.07;
/// Fingers that have been still for this long have let go, and what they didn't finish is dropped.
const LET_GO: Duration = Duration::from_millis(400);

#[derive(Default)]
struct State {
    id: String,
    /// How much larger the page is still to be made, as a logarithm.
    due: f64,
    at: POINT,
    /// The engine is in the middle of a step, since when.
    busy: Option<Instant>,
    last: Option<Instant>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Fingers have pinched over the page `id`, at a place inside it: by this much of the wheel.
pub fn turn(id: &str, delta: i32, at: POINT) {
    let free = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let now = Instant::now();
        if state.id != id || state.last.is_some_and(|last| now.duration_since(last) > LET_GO) {
            state.id = id.to_string();
            state.due = 0.0;
        }
        state.last = Some(now);
        state.due += f64::from(delta) * STEP;
        state.at = at;
        state.busy.is_none_or(|since| since.elapsed() > LOST)
    });
    if free {
        step();
    }
}

fn done() {
    let more = STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.busy = None;
        state.due != 0.0
    });
    if more {
        step();
    }
}

/// Has the engine make the page as much larger as is due. What comes in meanwhile waits for the
/// step after, so however fast the fingers say it, the engine is only ever asked for one thing.
fn step() {
    let (id, due, at) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.busy = Some(Instant::now());
        (state.id.clone(), std::mem::take(&mut state.due), state.at)
    });
    let size = app(|app| app.view(&Target::Page(id.clone())).map(|view| (view.bounds.right - view.bounds.left, view.bounds.bottom - view.bounds.top)));
    let Some((wide, high)) = size.filter(|(wide, high)| *wide > 0 && *high > 0) else { return done() };
    let name = id.clone();
    page::tool(&id, "Page.getLayoutMetrics", &json!({}), move |metrics| {
        let metrics = match metrics {
            Ok(metrics) => metrics,
            Err(error) => {
                crate::log!("pinch: no measure of the page: {error}");
                return done();
            }
        };
        // How much of the page shows, in the page's own measure. The engine wants the place in
        // that measure too, counted from the corner of what shows.
        let seen = &metrics["cssVisualViewport"];
        let number = |name: &str| seen[name].as_f64().unwrap_or(0.0);
        let (scale, across, down) = (number("scale"), number("clientWidth"), number("clientHeight"));
        let mut by = due.exp();
        // As small as it goes already.
        if across <= 0.0 || down <= 0.0 || (by < 1.0 && scale <= 1.001) {
            return done();
        }
        if scale * by < FIRM {
            if by > 1.0 {
                // Not yet far enough to hold: it's kept until the fingers have gone further.
                return STATE.with(|state| {
                    let mut state = state.borrow_mut();
                    state.due += due;
                    state.busy = None;
                });
            }
            // Nearly back: all the way back, which is where the engine would put it anyway.
            by = 0.9 / scale;
        }
        let place = |at: i32, of: i32, shown: f64| (f64::from(at) * shown / f64::from(of)).clamp(0.0, (shown - 1.0).max(0.0));
        let asked = json!({ "x": place(at.x, wide, across), "y": place(at.y, high, down), "scaleFactor": by, "relativeSpeed": if due.abs() > LARGE { GLIDE } else { SPEED }, "gestureSourceType": "mouse" });
        page::tool(&name, "Input.synthesizePinchGesture", &asked, move |answer| {
            if let Err(error) = answer {
                crate::log!("pinch: refused: {error}");
            }
            done();
        });
    });
}

/// Puts a page back to its own size, if a pinch had made it larger.
pub fn undo(id: &str) {
    page::tool(id, "Emulation.setPageScaleFactor", &json!({ "pageScaleFactor": 1 }), |_: Result<Value, String>| {});
}
