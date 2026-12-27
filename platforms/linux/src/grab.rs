//! Moving the window by a page.
//!
//! A drag that starts on a page with Alt held, or in the top part of the window, moves the window
//! as its title bar would. In the top part a page has things of its own to drag: a scroll bar, a
//! field, a slider. So the page is asked what's under the press, and those stay the page's.
//!
//! GTK can't be handed an event back once it has been kept, so the page hears of the press at
//! once, as it does of a click. It's the movement after it that's kept from the page, until it's
//! known whose it is.

use crate::app::{self, app};
use crate::{log, view};
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::RefCell;
use webkit::prelude::*;

struct Press {
    serial: u32,
    id: String,
    x: f64,
    y: f64,
    /// It's known that the page has no use for a drag from here.
    free: bool,
}

#[derive(Default)]
struct State {
    press: Option<Press>,
    serial: u32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// How long a page that doesn't answer is waited for before the drag is taken to be its own.
const ASK_LIMIT: u64 = 250;
/// The top part is a tenth of the window, and never more than this.
const TOP_MOST: f64 = 120.0;

fn setting(name: &str) -> bool {
    app(|app| app.settings.get(name).and_then(Value::as_bool).unwrap_or(true))
}

fn top_part(height: f64) -> f64 {
    (height / 10.0).min(TOP_MOST)
}

/// The left button went down on the page `id`, at a place on the stage. `alt` is for Alt held and
/// nothing else, `plain` for nothing held at all.
pub fn pressed(window: &gtk::Window, id: &str, (x, y): (f64, f64), alt: bool, plain: bool) {
    let_go();
    // One drawn on a card isn't at the window's top, wherever the card is.
    if app::sheet(id).and_then(|sheet| sheet.spot()).is_some_and(|spot| spot.scale() != 1.0) {
        return;
    }
    // Full screen has nowhere to go.
    if app(|app| app.fullscreen) {
        return;
    }
    let height = window.child().map_or(0.0, |stage| f64::from(stage.height()));
    let top = plain && y < top_part(height) && setting("moveTop");
    if !(top || alt && setting("moveAlt")) {
        return;
    }
    let serial = state(|state| {
        state.serial += 1;
        state.press = Some(Press { serial: state.serial, id: id.to_string(), x, y, free: alt });
        state.serial
    });
    if !top {
        return;
    }
    let Some((sheet, spot)) = app::sheet(id).and_then(|sheet| sheet.spot().map(|spot| (sheet, spot))) else { return let_go() };
    let script = format!("{}({}, {}, {})", include_str!("own.js"), json!(x - spot.rect.x), json!(y - spot.rect.y), json!(sheet.zoom_level()));
    // Anything but a plain no leaves the drag with the page.
    view::run(&sheet, &script, Some(view::WORLD), move |own| answered(serial, own != Value::Bool(false)));
    app::after(ASK_LIMIT, move || answered(serial, true));
}

fn answered(serial: u32, own: bool) {
    state(|state| {
        if let Some(press) = state.press.as_mut().filter(|press| press.serial == serial && !press.free) {
            if own { state.press = None } else { press.free = true }
        }
    });
}

/// The mouse has moved. True if the page isn't to know.
pub fn moved(window: &gtk::Window, (x, y): (f64, f64)) -> bool {
    let far = f64::from(gtk::Settings::default().map_or(8, |settings| settings.gtk_dnd_drag_threshold()));
    let Some(take) = state(|state| state.press.as_ref().map(|press| press.free && ((x - press.x).abs() >= far || (y - press.y).abs() >= far))) else { return false };
    if take && let Some(press) = state(|state| state.press.take()) {
        log!("page {}: the window is moved by it", press.id);
        crate::links::dropped();
        app::drag(window);
        // The button comes up where no page hears it, so the page is told that the press came to nothing.
        if let Some(sheet) = app::sheet(&press.id) {
            view::run(&sheet, "dispatchEvent(new PointerEvent('pointercancel', { bubbles: true })), getSelection()?.isCollapsed || getSelection().empty()", Some(view::WORLD), |_| {});
        }
    }
    true
}

/// The button has come up, or something else has begun.
pub fn let_go() {
    state(|state| state.press = None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_part_is_a_tenth_and_no_more_than_so_much() {
        assert_eq!(top_part(600.0), 60.0);
        assert_eq!(top_part(2000.0), TOP_MOST);
    }
}
