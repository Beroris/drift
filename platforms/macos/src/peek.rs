//! Letting WebKit draw a page that nobody can see, for a moment, so that a picture can be taken of
//! it or something on it can be clicked.
//!
//! WebKit rests a page that's hidden or wholly covered. So the page is unhidden while it's made
//! wholly clear, and WebKit isn't told what covers it: it draws the page, and nothing changes on
//! the screen, whether the page is behind the one in front or the window is covered. Once nothing
//! needs it any more it goes back to how it was, or stays drawn if it has come in front meanwhile.

use crate::app::app;
use crate::{log, web};
use objc2_app_kit::{NSView, NSWindowOcclusionState};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// How many things need each page drawn that otherwise wouldn't be.
    static HELD: RefCell<HashMap<String, u32>> = RefCell::new(HashMap::new());
}

/// A page's view, whether it's in a pane now, and how solid it's to be there.
fn parts(id: &str) -> Option<(objc2::rc::Retained<web::WebView>, bool, f64)> {
    app(|app| app.views.get(id).filter(|view| !view.mini).map(|view| (view.web.clone(), view.shown, view.fade)))
}

/// Whether [`hold`] would change nothing for a page: it's in a pane, and its window can be seen.
pub fn drawn(id: &str) -> bool {
    parts(id).is_none_or(|(page, shown, _)| shown && page.window().is_some_and(|window| window.occlusionState().contains(NSWindowOcclusionState::Visible)))
}

/// Has page `id` drawn until [`release`] is called as many times as this was. Says whether it
/// will be: false for a page that has gone, or one in a window of its own.
pub fn hold(id: &str) -> bool {
    let Some((page, shown, _)) = parts(id) else { return false };
    let first = HELD.with(|held| {
        let mut held = held.borrow_mut();
        let count = held.entry(id.to_string()).or_insert(0);
        *count += 1;
        *count == 1
    });
    if first {
        web::set_occlusion(&page, false);
        if !shown {
            let view: &NSView = &page;
            view.setAlphaValue(0.0);
            view.setHidden(false);
            log!("page {id}: drawn out of sight");
        }
    }
    true
}

/// Lets go of what [`hold`] took.
pub fn release(id: &str) {
    let last = HELD.with(|held| {
        let mut held = held.borrow_mut();
        match held.get_mut(id) {
            Some(count) if *count > 1 => {
                *count -= 1;
                false
            }
            Some(_) => {
                held.remove(id);
                true
            }
            None => false,
        }
    });
    let Some((page, shown, fade)) = parts(id).filter(|_| last) else { return };
    let view: &NSView = &page;
    view.setHidden(!shown);
    view.setAlphaValue(fade);
    web::rest_covered(&page);
}

/// Whether something holds a page drawn: the window's own arranging leaves it be meanwhile.
pub fn held(id: &str) -> bool {
    HELD.with(|held| held.borrow().contains_key(id))
}
