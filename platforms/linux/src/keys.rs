//! The keyboard. Drift's own shortcuts are taken before the page with the keyboard sees them; the
//! ones every browser has, such as Ctrl+R, only once the page has had no use for them.

use crate::app::{Target, app, emit, later};
use crate::{bridge, mini, view};
use gtk::gdk;
use gtk::gdk::{Key, ModifierType};
use gtk::glib;
use gtk::prelude::*;
use serde_json::json;

/// The shortcuts Drift begins with, by the names the interface has for them.
const OURS: &[&str] = &[
    "f11", "f6", "ctrl+tab", "ctrl+shift+tab", "ctrl+,", "ctrl+alt+left", "ctrl+alt+right", "ctrl+alt+shift+left", "ctrl+alt+shift+right", "ctrl+pagedown", "ctrl+pageup", "ctrl+shift+pagedown",
    "ctrl+shift+pageup", "ctrl+f4", "ctrl+shift+delete", "shift+f11", "shift+f6",
    "ctrl+t", "ctrl+w", "ctrl+shift+t", "ctrl+l", "alt+d", "ctrl+k", "ctrl+b", "ctrl+shift+c", "ctrl+h", "ctrl+j", "ctrl+d", "ctrl+shift+d", "ctrl+alt+c", "ctrl+alt+v", "ctrl+alt+h",
    "ctrl+alt+u", "ctrl+alt+e", "ctrl+alt+q", "ctrl+1", "ctrl+2", "ctrl+3", "ctrl+4", "ctrl+5", "ctrl+6", "ctrl+7", "ctrl+8", "ctrl+9", "ctrl+n", "ctrl+shift+n",
    "ctrl+shift+b", "ctrl+shift+m", "ctrl+m", "ctrl+e", "ctrl+alt+shift+c", "ctrl+alt+g", "ctrl+alt+l", "ctrl+alt+o", "ctrl+alt+k",
    "alt+1", "alt+2", "alt+3", "alt+4", "alt+5", "alt+6", "alt+7", "alt+8", "alt+9",
    "alt+shift+l", "ctrl+shift+s", "ctrl+shift+p",
];

/// A shortcut of Drift's, pressed while a page had the keyboard: whether it's one, and whether
/// the page should be kept from seeing the key.
fn shortcut(combo: &str) -> Option<bool> {
    // Keys the owner has changed come before the ones Drift begins with.
    let (taken, freed) = app(|app| (app.recording || app.taken.iter().any(|key| key == combo), app.freed.iter().any(|key| key == combo)));
    if taken {
        return Some(true);
    }
    if freed {
        return None;
    }
    // The page hears of Esc as well.
    if matches!(combo, "escape" | "shift+escape") {
        return Some(false);
    }
    // A site keeps this one until there's something for it to do.
    if combo == "ctrl+shift+x" {
        return crate::onepassword::on().then_some(true);
    }
    OURS.contains(&combo).then_some(true)
}

/// What a key is called, with what's held: "ctrl+shift+x". The interface has the same names, in
/// `comboOf`. Only keys something could be given to have one: with Ctrl or Alt, or F1 and on, and
/// Esc. `key` is what the key types with nothing held.
fn name(key: Key, state: ModifierType) -> Option<String> {
    let (ctrl, shift, alt) = (state.contains(ModifierType::CONTROL_MASK), state.contains(ModifierType::SHIFT_MASK), state.contains(ModifierType::ALT_MASK));
    let word = match key {
        Key::Escape => "escape".to_string(),
        Key::Tab | Key::ISO_Left_Tab | Key::KP_Tab => "tab".to_string(),
        Key::Return | Key::KP_Enter => "enter".to_string(),
        Key::space => "space".to_string(),
        Key::BackSpace => "backspace".to_string(),
        Key::Insert | Key::KP_Insert => "insert".to_string(),
        Key::Delete | Key::KP_Delete => "delete".to_string(),
        Key::Home | Key::KP_Home => "home".to_string(),
        Key::End | Key::KP_End => "end".to_string(),
        Key::Page_Up | Key::KP_Page_Up => "pageup".to_string(),
        Key::Page_Down | Key::KP_Page_Down => "pagedown".to_string(),
        Key::Left | Key::KP_Left => "left".to_string(),
        Key::Right | Key::KP_Right => "right".to_string(),
        Key::Up | Key::KP_Up => "up".to_string(),
        Key::Down | Key::KP_Down => "down".to_string(),
        Key::KP_Add | Key::plus => "=".to_string(),
        Key::KP_Subtract => "-".to_string(),
        _ => match key.name().as_deref().and_then(|name| name.strip_prefix('F')).and_then(|number| number.parse::<u8>().ok()).filter(|number| (1..=24).contains(number)) {
            Some(number) => format!("f{number}"),
            None => key.to_unicode().filter(|letter| !letter.is_control() && !letter.is_whitespace())?.to_lowercase().to_string(),
        },
    };
    let alone = word == "escape" || (word.len() > 1 && word.starts_with('f') && word[1..].bytes().all(|byte| byte.is_ascii_digit()));
    (ctrl || alt || alone).then(|| format!("{}{}{}{word}", if ctrl { "ctrl+" } else { "" }, if alt { "alt+" } else { "" }, if shift { "shift+" } else { "" }))
}

/// What a key types with nothing held. On a layout without Latin letters, such as Greek, it's
/// what the same key types on the one beside it that has them, or no letter shortcut would work.
fn plain(key: Key, code: u32, group: u32) -> Key {
    let Some(display) = gdk::Display::default() else { return key };
    let Some(map) = display.map_keycode(code) else { return key };
    let first = |group: i32| map.iter().find(|(at, _)| at.group() == group && at.level() == 0).map(|(_, key)| *key);
    let here = first(group as i32).unwrap_or(key);
    match here.to_unicode() {
        Some(letter) if letter.is_alphabetic() && !letter.is_ascii() => {
            map.iter().filter(|(at, _)| at.level() == 0).map(|(_, key)| *key).find(|key| key.to_unicode().is_some_and(|letter| letter.is_ascii_alphabetic())).unwrap_or(here)
        }
        _ => here,
    }
}

const HELD: ModifierType = ModifierType::CONTROL_MASK.union(ModifierType::SHIFT_MASK).union(ModifierType::ALT_MASK);

/// Listens to a window's keys.
pub fn listen(window: &gtk::Window) {
    let first = gtk::EventControllerKey::new();
    first.set_propagation_phase(gtk::PropagationPhase::Capture);
    let whose = window.downgrade();
    first.connect_key_pressed(move |controller, key, code, state| {
        USED.set(Some(std::time::Instant::now()));
        let Some(window) = whose.upgrade() else { return glib::Propagation::Proceed };
        // The engine sends a key its page has no use for round again. If the interface has taken the
        // keyboard over that very key, it isn't to have it a second time.
        let when = controller.current_event_time();
        if when != 0 && GIVEN.get() == Some((key, when)) {
            let back = crate::stage::target_of(gtk::prelude::GtkWindowExt::focus(&window)) == Some(Target::Ui);
            return if back { glib::Propagation::Stop } else { glib::Propagation::Proceed };
        }
        let Some(Target::Page(id)) = crate::stage::target_of(gtk::prelude::GtkWindowExt::focus(&window)) else { return glib::Propagation::Proceed };
        let combo = name(plain(key, code, controller.group()), state & HELD);
        let held = matches!(key, Key::Control_L | Key::Control_R | Key::Shift_L | Key::Shift_R | Key::Alt_L | Key::Alt_R | Key::Meta_L | Key::Meta_R | Key::Super_L | Key::Super_R);
        if !held && combo.as_deref().is_none_or(|combo| shortcut(combo).is_none()) {
            crate::agents::touched(&id);
        }
        let Some(combo) = combo else { return glib::Propagation::Proceed };
        if mini::has(&id) {
            if mini::shortcut(&combo) {
                emit(json!({ "e": "mini", "id": id, "key": combo }));
                return glib::Propagation::Stop;
            }
            return glib::Propagation::Proceed;
        }
        match shortcut(&combo) {
            Some(take) => {
                emit(json!({ "e": "key", "key": combo, "id": id }));
                if take {
                    return glib::Propagation::Stop;
                }
                GIVEN.set(Some((key, when)));
                glib::Propagation::Proceed
            }
            None => glib::Propagation::Proceed,
        }
    });
    first.connect_key_released(|_, key, _, _| {
        // Ctrl coming up ends a walk through the tabs with Ctrl+Tab.
        if matches!(key, Key::Control_L | Key::Control_R) && WATCHING.replace(false) {
            emit(json!({ "e": "key", "key": "ctrl-up" }));
        }
    });
    first.connect_modifiers(|_, state| {
        app(|app| app.held = state & HELD);
        glib::Propagation::Proceed
    });
    window.add_controller(first);

    // What a page has no use for comes back up to the window.
    let last = gtk::EventControllerKey::new();
    last.set_propagation_phase(gtk::PropagationPhase::Bubble);
    let whose = window.downgrade();
    last.connect_key_pressed(move |controller, key, code, state| {
        let Some(window) = whose.upgrade() else { return glib::Propagation::Proceed };
        let Some(Target::Page(id)) = crate::stage::target_of(gtk::prelude::GtkWindowExt::focus(&window)) else { return glib::Propagation::Proceed };
        let combo = match key {
            Key::Back => Some("alt+left".to_string()),
            Key::Forward => Some("alt+right".to_string()),
            Key::Reload => Some("f5".to_string()),
            _ => name(plain(key, code, controller.group()), state & HELD),
        };
        let Some(combo) = combo.filter(|combo| !app(|app| app.freed.contains(combo))) else { return glib::Propagation::Proceed };
        if usual(&id, &combo) { glib::Propagation::Stop } else { glib::Propagation::Proceed }
    });
    window.add_controller(last);
}

thread_local! {
    static WATCHING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The last key both the interface and a page were given, and when it was pressed.
    static GIVEN: std::cell::Cell<Option<(Key, u32)>> = const { std::cell::Cell::new(None) };
    /// When a key or the mouse was last used in Drift.
    pub static USED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Says when Ctrl comes up. The key may be let go of in another window, so the window losing the
/// keyboard counts as well.
pub fn watch_ctrl() {
    WATCHING.set(true);
    fn look() {
        if !WATCHING.get() {
            return;
        }
        let held = crate::app::window().is_some_and(|window| window.is_active()) && {
            let keyboard = gdk::Display::default().and_then(|display| display.default_seat()).and_then(|seat| seat.keyboard());
            keyboard.is_none_or(|keyboard| keyboard.modifier_state().contains(ModifierType::CONTROL_MASK))
        };
        if held {
            crate::app::after(50, look);
        } else if WATCHING.replace(false) {
            emit(json!({ "e": "key", "key": "ctrl-up" }));
        }
    }
    crate::app::after(50, look);
}

/// The keys every browser has. True if this was one.
fn usual(id: &str, combo: &str) -> bool {
    let command = |name: &str| {
        let message = json!({ "c": name, "id": id });
        later(move || bridge::command(&Target::Ui, message));
    };
    match combo {
        "ctrl+r" | "f5" => command("view.reload"),
        "ctrl+shift+r" | "ctrl+f5" | "shift+f5" => {
            if let Some(sheet) = crate::app::sheet(id) {
                webkit::prelude::WebViewExt::reload_bypass_cache(&sheet);
            }
        }
        "alt+left" => command("view.back"),
        "alt+right" => command("view.forward"),
        "ctrl+f" | "f3" | "ctrl+g" | "shift+f3" | "ctrl+shift+g" => view::find_key(id, combo),
        "ctrl+p" => command("view.print"),
        "ctrl+=" | "ctrl+shift+=" => view::zoom_step(id, 1),
        "ctrl+-" | "ctrl+shift+-" => view::zoom_step(id, -1),
        "ctrl+0" => view::zoom(id, 1.0),
        "ctrl+u" => {
            let page = crate::app::sheet(id).map(|sheet| view::address(&sheet)).unwrap_or_default();
            if page.starts_with("http") {
                emit(json!({ "e": "open", "urls": [format!("view-source:{page}")] }));
            }
        }
        "f12" | "ctrl+shift+i" => command("view.devtools"),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names have to match the interface's (`comboOf` in ui/shared/actions.js), or a key
    /// given to something would never be taken from a page.
    #[test]
    fn keys_are_named_as_the_interface_names_them() {
        let (c, s, a, n) = (ModifierType::CONTROL_MASK, ModifierType::SHIFT_MASK, ModifierType::ALT_MASK, ModifierType::empty());
        assert_eq!(name(Key::x, c | s).as_deref(), Some("ctrl+shift+x"));
        assert_eq!(name(Key::_3, c | a).as_deref(), Some("ctrl+alt+3"));
        assert_eq!(name(Key::F8, n).as_deref(), Some("f8"));
        assert_eq!(name(Key::F12, s).as_deref(), Some("shift+f12"));
        assert_eq!(name(Key::Page_Down, c | s).as_deref(), Some("ctrl+shift+pagedown"));
        assert_eq!(name(Key::Left, a).as_deref(), Some("alt+left"));
        assert_eq!(name(Key::comma, c).as_deref(), Some("ctrl+,"));
        assert_eq!(name(Key::equal, c).as_deref(), Some("ctrl+="));
        assert_eq!(name(Key::Escape, n).as_deref(), Some("escape"));
        // Ordinary typing, and a Ctrl by itself, are nobody's shortcut.
        assert_eq!(name(Key::x, n), None);
        assert_eq!(name(Key::f, s), None);
        assert_eq!(name(Key::Tab, n), None);
        assert_eq!(name(Key::Control_L, c), None);
    }
}
