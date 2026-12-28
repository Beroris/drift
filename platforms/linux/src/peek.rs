//! Having the engine draw a page that nobody can see, for a moment, so that a picture can be taken
//! of it or something on it can be clicked.
//!
//! WebKit rests a page that's out of sight. So the page is put where it would be, wholly clear and
//! under everything: the engine draws it, the mouse goes past it, and nothing changes on the
//! screen. `app::arrange` does the placing.

use crate::app::{self, app};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// How many things need each page drawn that otherwise wouldn't be.
    static HELD: RefCell<HashMap<String, u32>> = RefCell::new(HashMap::new());
}

/// Whether [`hold`] would change nothing for a page.
pub fn drawn(id: &str) -> bool {
    app(|app| app.views.get(id).is_none_or(|view| view.shown || view.mini))
}

/// Has page `id` drawn until [`release`] is called as many times as this was.
pub fn hold(id: &str) {
    let first = HELD.with(|held| {
        let mut held = held.borrow_mut();
        let count = held.entry(id.to_string()).or_insert(0);
        *count += 1;
        *count == 1
    });
    if first && app(|app| app.views.get(id).is_some_and(|view| !view.shown && !view.mini)) {
        app::arrange();
    }
}

/// Lets go of what [`hold`] took.
pub fn release(id: &str) {
    let last = HELD.with(|held| {
        let mut held = held.borrow_mut();
        let left = held.get_mut(id).map(|count| {
            *count -= 1;
            *count
        });
        if left == Some(0) {
            held.remove(id);
        }
        left == Some(0)
    });
    if last && app(|app| app.views.get(id).is_some_and(|view| !view.shown && !view.mini)) {
        app::arrange();
    }
}

/// Whether something holds a page drawn. Safe to ask while the state is held.
pub fn held(id: &str) -> bool {
    HELD.with(|held| held.borrow().contains_key(id))
}
