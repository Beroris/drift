//! Notifications from the desktop, for news the interface has found: see `ui/chrome/news.js`.
//!
//! Each list's news replaces the last notification about it, and goes once the list has been
//! looked at in Drift, or Drift closes. Clicking one brings Drift to the front and tells the
//! interface which list it was about.
//!
//! GNOME only shows them for a program it knows, so a copy that isn't installed shows none there.

use crate::app::{self, emit};
use crate::{bridge, fonts, log, mini, private, util};
use gtk::gio;
use gtk::gio::prelude::*;
use gtk::glib;
use gtk::prelude::*;
use serde_json::json;
use std::cell::RefCell;

/// What a click on one asks the application to do, with the name of the list.
const CLICKED: &str = "news";
/// Where GNOME keeps who may show notifications.
const GNOME: &str = "org.gnome.desktop.notifications";

thread_local! {
    /// The lists with a notification about them.
    static SHOWN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// A test's news is nobody's.
fn hushed() -> bool {
    (util::quiet() && std::env::var_os("DRIFT_NOTIFY").is_none()) || private::is()
}

fn application() -> Option<gtk::Application> {
    app::window().and_then(|window| window.application()).filter(|_| !hushed())
}

/// Has the application listen for clicks on them.
fn hear(application: &gtk::Application) {
    if application.lookup_action(CLICKED).is_some() {
        return;
    }
    let clicked = gio::SimpleAction::new(CLICKED, Some(glib::VariantTy::STRING));
    clicked.connect_activate(|_, key| {
        let Some(key) = key.and_then(|key| key.get::<String>()) else { return };
        forget(&key);
        mini::front();
        emit(json!({ "e": "news.open", "key": key }));
    });
    application.add_action(&clicked);
}

fn forget(key: &str) -> bool {
    SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        let before = shown.len();
        shown.retain(|each| each != key);
        shown.len() != before
    })
}

/// Shows a notification about the list `key`, in place of the last one about it.
pub fn show(key: &str, title: &str, body: &str) {
    let Some(application) = application() else { return log!("notification not shown: a test") };
    hear(&application);
    let note = gio::Notification::new(title);
    note.set_body(Some(&body.lines().take(3).collect::<Vec<_>>().join("\n")));
    note.set_default_action_and_target_value(&format!("app.{CLICKED}"), Some(&key.to_variant()));
    application.send_notification(Some(key), &note);
    forget(key);
    SHOWN.with(|shown| shown.borrow_mut().push(key.to_string()));
}

/// The list `key` has been looked at: its notification has nothing left to say.
pub fn seen(key: &str) {
    if forget(key)
        && let Some(application) = application()
    {
        application.withdraw_notification(key);
    }
}

/// Drift is closing, and nobody would hear a click on one any more.
pub fn clear() {
    for key in SHOWN.with(|shown| shown.borrow().clone()) {
        seen(&key);
    }
}

fn gnome() -> Option<gio::SettingsSchemaSource> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    desktop.split(':').any(|name| name.eq_ignore_ascii_case("gnome")).then(gio::SettingsSchemaSource::default).flatten()
}

/// Whether the desktop would show one: "on", "off" if the person has turned them off for
/// everything or for Drift, or "unknown", as on every desktop but GNOME.
pub fn allowed() -> &'static str {
    let Some(source) = gnome().filter(|_| !hushed() && bridge::installed().is_some()) else { return "unknown" };
    let own = format!("{GNOME}.application");
    let on = |name: &str, path: Option<&str>, key: &str| {
        let schema = source.lookup(name, true).filter(|schema| schema.has_key(key))?;
        Some(gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, path).boolean(key))
    };
    let path = format!("/{}/application/{}/", GNOME.replace('.', "/"), crate::ID.to_ascii_lowercase().replace('.', "-"));
    match (on(GNOME, None, "show-banners"), on(&own, Some(&path), "enable")) {
        (Some(false), _) | (_, Some(false)) => "off",
        (Some(true), _) => "on",
        _ => "unknown",
    }
}

/// Opens the desktop's own settings for them. It's only offered where they're known to be off.
pub fn settings() {
    if util::quiet() {
        return log!("would open the desktop's notification settings");
    }
    let mut program = std::process::Command::new("gnome-control-center");
    program.arg("notifications");
    fonts::leave_out(&mut program);
    match program.spawn() {
        // Waited for, or it would stay in the list of programs once it's closed.
        Ok(mut running) => drop(std::thread::spawn(move || running.wait())),
        Err(error) => log!("the desktop's settings: {error}"),
    }
}
