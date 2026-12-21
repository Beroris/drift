//! How the window itself looks, and whether the desktop and websites are dark or light.

use crate::app::{app, emit, ground};
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::RefCell;

thread_local! {
    static STYLE: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    static PORTAL: RefCell<Option<gio::DBusProxy>> = const { RefCell::new(None) };
}

/// Colours the window as the interface is, so nothing white shows before it has drawn or as the
/// window grows, and rounds its corners off with the line round it that windows here have.
pub fn paint() {
    let Some(display) = gtk::gdk::Display::default() else { return };
    let dark = app(|app| app.dark);
    let shade = ground(dark);
    let line = if dark { "rgba(255,255,255,0.10)" } else { "rgba(0,0,0,0.12)" };
    // Tooltips and a page's drop-down lists are GTK's own, so they get the interface's colours here.
    let (raised, text, quiet) = if dark { ("#262626", "#ececec", "#3a3a3a") } else { ("#ffffff", "#1c1c1c", "#e8e8e8") };
    let css = format!(
        "window.drift {{ background: rgb({shade},{shade},{shade}); }}
         window.drift.csd:not(.maximized):not(.fullscreen):not(.tiled):not(.tiled-top):not(.tiled-bottom):not(.tiled-left):not(.tiled-right),
         window.drift.csd:not(.maximized):not(.fullscreen):not(.tiled):not(.tiled-top):not(.tiled-bottom):not(.tiled-left):not(.tiled-right) stage {{ border-radius: 12px; outline: none; }}
         window.drift.csd:not(.maximized):not(.fullscreen) {{ box-shadow: 0 3px 9px 1px rgba(0,0,0,0.36), 0 0 0 1px {line}; }}
         window.drift.csd:not(.maximized):not(.fullscreen):backdrop {{ box-shadow: 0 2px 6px 1px rgba(0,0,0,0.22), 0 0 0 1px {line}; }}
         window.drift.solid-csd {{ padding: 0; border-radius: 0; box-shadow: none; }}
         window.drift webview {{ background: transparent; outline: none; }}
         window.drift popover > contents {{ background: {raised}; color: {text}; border: 1px solid {line}; border-radius: 10px; padding: 4px; box-shadow: 0 6px 20px rgba(0,0,0,0.22); font-family: Geist, sans-serif; font-size: 13px; }}
         window.drift popover treeview {{ background: transparent; color: {text}; }}
         window.drift popover treeview:selected, window.drift popover treeview:hover {{ background: {quiet}; color: {text}; }}
         tooltip, tooltip.background {{ background: {raised}; color: {text}; border: 1px solid {line}; border-radius: 7px; padding: 0; box-shadow: none; font-family: Geist, sans-serif; font-size: 12px; }}
         tooltip > box {{ padding: 4px 8px; margin: 0; }}"
    );
    STYLE.with(|style| {
        let mut style = style.borrow_mut();
        let provider = style.get_or_insert_with(|| {
            let provider = gtk::CssProvider::new();
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_USER + 1);
            provider
        });
        provider.load_from_string(&css);
    });
    sites();
}

/// Has websites that have a dark side show the one that matches Drift, or the one the settings ask for.
pub fn sites() {
    let dark = app(|app| match app.settings.get("siteTheme").and_then(Value::as_str).unwrap_or("") {
        "dark" => true,
        "light" => false,
        _ => app.dark,
    });
    if let Some(settings) = gtk::Settings::default() {
        // The engine goes by what GTK is told.
        if settings.is_gtk_application_prefer_dark_theme() != dark {
            settings.set_gtk_application_prefer_dark_theme(dark);
        }
    }
}

/// Reads what the desktop's `color-scheme` came to: 1 asks for dark, 2 for light.
fn said(value: &glib::Variant) -> Option<u32> {
    let mut value = value.clone();
    while value.is_type(glib::VariantTy::VARIANT) {
        value = value.child_value(0);
    }
    value.get::<u32>()
}

/// Whether the desktop is set to dark apps.
pub fn system_dark() -> bool {
    PORTAL.with(|portal| {
        let portal = portal.borrow();
        let Some(portal) = portal.as_ref() else { return None };
        let asked = ("org.freedesktop.appearance", "color-scheme").to_variant();
        portal.call_sync("ReadOne", Some(&asked), gio::DBusCallFlags::NONE, 1_000, gio::Cancellable::NONE).ok().and_then(|answer| said(&answer.child_value(0)))
    })
    .map_or_else(
        || {
            // No portal: GNOME's own setting, if it's there.
            let schema = gio::SettingsSchemaSource::default().and_then(|source| source.lookup("org.gnome.desktop.interface", true)).filter(|schema| schema.has_key("color-scheme"));
            schema.is_some_and(|_| gio::Settings::new("org.gnome.desktop.interface").string("color-scheme") == "prefer-dark")
        },
        |scheme| scheme == 1,
    )
}

/// Tells the interface whenever the desktop changes between dark and light.
pub fn watch() {
    let flags = gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES;
    let Ok(portal) = gio::DBusProxy::for_bus_sync(gio::BusType::Session, flags, None, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings", gio::Cancellable::NONE) else { return };
    portal.connect_local("g-signal", false, |values| {
        let (Ok(name), Ok(parameters)) = (values[2].get::<String>(), values[3].get::<glib::Variant>()) else { return None };
        if name == "SettingChanged" && parameters.try_child_value(1).and_then(|key| key.get::<String>()).as_deref() == Some("color-scheme") {
            let dark = parameters.try_child_value(2).and_then(|value| said(&value)) == Some(1);
            emit(json!({ "e": "system", "dark": dark }));
        }
        None
    });
    PORTAL.with(|kept| kept.replace(Some(portal)));
}
