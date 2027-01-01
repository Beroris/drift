//! Mini windows: the small window a website gets when it asks for one of its own.
//!
//! A sign-in pop-up, a player popped out of its page, a link opened with Shift held. Drift has one
//! full window, so these open in a small one with the page, where it is, and a way to make it a
//! tab. The page is an ordinary one, kept with the tabs' in [`crate::app::App::views`] and set up
//! the same way, so it can be moved to the main window as it is. Under it, as large as the window,
//! is the frame: a page of the interface's own, which the interface opens with `window.open` so
//! that it runs in the process the interface already has.

use crate::app::{self, Target, app, emit, later};
use crate::stage::{Making, Sheet, Stage};
use crate::{jars, util, view};
use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::RefCell;
use webkit::prelude::*;

/// The height of the bar, and the margin round the rest of the page. The frame's style sheet has
/// the same numbers (`ui/chrome/mini.css`).
const BAR: f64 = 40.0;
const GAP: f64 = 6.0;
const ROUND: f64 = 9.0;
const INSET: [f64; 5] = [GAP, BAR, GAP, GAP, ROUND];
/// The page's size when the website doesn't say.
const USUAL: (i32, i32) = (520, 640);

struct Mini {
    window: gtk::Window,
    stage: Stage,
    /// The page in it, by the name a tab would have.
    id: String,
    /// The page that asked for it.
    opener: String,
    frame: Option<Sheet>,
}

thread_local! {
    static MINIS: RefCell<Vec<Mini>> = const { RefCell::new(Vec::new()) };
}

/// As [`app`]: keep it short, and never call GTK or WebKit from inside.
fn minis<T>(act: impl FnOnce(&mut Vec<Mini>) -> T) -> T {
    MINIS.with(|minis| act(&mut minis.borrow_mut()))
}

/// The mini window a page is in, if it's in one.
fn window(id: &str) -> Option<gtk::Window> {
    minis(|minis| minis.iter().find(|mini| mini.id == id).map(|mini| mini.window.clone()))
}

pub fn has(id: &str) -> bool {
    minis(|minis| minis.iter().any(|mini| mini.id == id))
}

/// Whether a page has a mini window of its making open. It's kept loaded while it has.
pub fn opened_by(id: &str) -> bool {
    minis(|minis| minis.iter().any(|mini| mini.opener == id))
}

/// The page in a window, if it's a mini one.
pub fn page_in(window: &gtk::Window) -> Option<String> {
    minis(|minis| minis.iter().find(|mini| mini.window == *window).map(|mini| mini.id.clone()))
}

/// Moves the page `id` into a mini window of its own, out of sight until [`show`] is asked for.
/// `place` is how large the website asked for it to be. Where it goes is the desktop's to say.
pub fn open(id: &str, opener: &str, place: Option<gdk::Rectangle>) -> bool {
    let from = window(opener).or_else(app::window);
    let (Some(sheet), Some(from)) = (app::sheet(id), from) else { return false };
    let Some(application) = from.application() else { return false };
    let (window, stage) = app::new_window(&application, "Drift");
    window.set_size_request(300, 200);
    // What isn't said, or is said as nothing, is as usual.
    let (w, h) = place.map_or(USUAL, |place| (if place.width() > 0 { place.width() } else { USUAL.0 }, if place.height() > 0 { place.height() } else { USUAL.1 }));
    let room = from.surface().and_then(|surface| gdk::Display::default()?.monitor_at_surface(&surface)).map_or((1280, 720), |monitor| (monitor.geometry().width(), monitor.geometry().height()));
    window.set_default_size((w + 2 * GAP as i32).clamp(300, room.0), (h + (BAR + GAP) as i32).clamp(200, room.1));
    minis(|minis| minis.push(Mini { window: window.clone(), stage: stage.clone(), id: id.to_string(), opener: opener.to_string(), frame: None }));
    app(|app| {
        if let Some(view) = app.views.get_mut(id) {
            (view.mini, view.shown, view.floating) = (true, true, false);
        }
        app.panes.retain(|pane| pane.id != id);
    });
    sheet.unparent();
    stage.add_page(&sheet, None);
    sheet.set_alone(true);
    sheet.set_inset(Some(INSET));
    sheet.set_child_visible(true);
    let name = id.to_string();
    window.connect_close_request(move |_| {
        let id = name.clone();
        later(move || view::close(&id));
        glib::Propagation::Stop
    });
    for property in ["maximized", "is-active"] {
        let name = id.to_string();
        window.connect_notify_local(Some(property), move |window, _| {
            let (id, maximised, active) = (name.clone(), window.is_maximized(), window.is_active());
            later(move || emit(json!({ "e": "mini", "id": id, "maximised": maximised, "active": active })));
        });
    }
    let name = id.to_string();
    window.connect_fullscreened_notify(move |window| inset(&name, window.is_fullscreen()));
    app::listen(&window);
    true
}

/// The interface has opened the frame of a mini window: makes the view for it.
pub fn dress(action: &webkit::NavigationAction) -> Option<gtk::Widget> {
    let address = action.request()?.uri()?;
    let id = address.strip_prefix(&format!("{}chrome/mini.html#", crate::bridge::SITE))?.to_string();
    let stage = minis(|minis| minis.iter().find(|mini| mini.id == id).map(|mini| mini.stage.clone()))?;
    let (context, ui) = app(|app| (app.context.clone(), app.ui.as_ref().map(|ui| ui.sheet.clone())));
    let (context, ui) = context.zip(ui)?;
    let manager = webkit::UserContentManager::new();
    let frame = Sheet::new(Target::Frame(id.clone()), Making { session: &jars::session(""), context: &context, manager: &manager, settings: &view::frame_settings(), policies: None, related: Some(&ui) });
    frame.set_alone(true);
    frame.connect_context_menu(|_, _, _| !util::dev());
    // It stays where it is: nothing in it leads anywhere.
    frame.connect_decide_policy(|_, decision, kind| {
        let to = decision.downcast_ref::<webkit::NavigationPolicyDecision>().and_then(|decision| decision.navigation_action()).and_then(|action| action.request()).and_then(|request| request.uri()).unwrap_or_default();
        let kept = kind != webkit::PolicyDecisionType::Response && !to.starts_with(&format!("{}chrome/mini.html", crate::bridge::SITE)) && to != "about:blank";
        if kept {
            decision.ignore();
        }
        kept
    });
    stage.add_page(&frame, stage.first_child().and_downcast::<Sheet>().as_ref());
    frame.set_child_visible(true);
    let old = minis(|minis| minis.iter_mut().find(|mini| mini.id == id).and_then(|mini| mini.frame.replace(frame.clone())));
    // The interface started afresh and has opened its frames again.
    if let Some(old) = old {
        old.unparent();
    }
    Some(frame.upcast())
}

/// Puts a mini window on the screen, in front, with the keyboard in its page.
fn show(id: &str) {
    let Some(window) = window(id).filter(|window| !window.is_visible()) else { return };
    if util::quiet() {
        window.set_visible(true);
    } else {
        window.present();
    }
    if let Some(sheet) = app::sheet(id) {
        sheet.grab_focus();
    }
}

/// Takes a mini window apart. Its page is left to whoever called.
fn dismantle(id: &str) {
    let Some(mini) = minis(|minis| minis.iter().position(|mini| mini.id == id).map(|at| minis.remove(at))) else { return };
    if let Some(frame) = mini.frame {
        frame.unparent();
    }
    mini.window.destroy();
}

/// The page `id` has been closed, and its window goes with it, if it has one.
pub fn closed(id: &str) {
    if has(id) {
        dismantle(id);
        emit(json!({ "e": "mini", "id": id, "closed": true }));
    }
}

/// Moves the page of a mini window to the main window, as it is, where the interface then lists
/// it as a tab. False if there's no such page.
fn keep(id: &str) -> bool {
    let (stage, ui) = app(|app| (app.stage.clone(), app.ui.as_ref().map(|ui| ui.sheet.clone())));
    let (Some(sheet), Some(stage), true) = (app::sheet(id), stage, has(id)) else { return false };
    if window(id).is_some_and(|window| window.is_fullscreen()) {
        crate::view::run(&sheet, "document.exitFullscreen?.()", Some(crate::view::WORLD), |_| {});
    }
    sheet.unparent();
    sheet.set_alone(false);
    sheet.set_inset(None);
    stage.add_page(&sheet, ui.as_ref());
    app(|app| {
        if let Some(view) = app.views.get_mut(id) {
            (view.mini, view.shown) = (false, false);
        }
    });
    dismantle(id);
    app::arrange();
    front();
    true
}

/// Brings the main window to the front.
pub fn front() {
    if let Some(window) = app::window().filter(|_| !util::quiet()) {
        window.present();
    }
}

/// Every mini window there is, for an interface that has started afresh.
pub fn tell() {
    let open: Vec<(String, String)> = minis(|minis| minis.iter().map(|mini| (mini.id.clone(), mini.opener.clone())).collect());
    for (id, opener) in open {
        let Some(sheet) = app::sheet(&id) else { continue };
        emit(json!({ "e": "mini", "id": id, "opener": opener, "url": view::there(&id), "title": sheet.title().unwrap_or_default().as_str(), "opened": true, "there": true, "had": crate::agents::had(&id) }));
    }
}

/// Closes them all, as the main window goes.
pub fn close_all() {
    for id in minis(|minis| minis.iter().map(|mini| mini.id.clone()).collect::<Vec<_>>()) {
        view::close(&id);
        dismantle(&id);
    }
}

/// The page of a mini window takes the whole screen, or gives it back.
pub fn set_fullscreen(id: &str, on: bool) {
    let Some(window) = window(id) else { return };
    if on { window.fullscreen() } else { window.unfullscreen() }
    inset(id, on);
}

/// The page has all of a window that's full screen, and room for the bar in one that isn't.
fn inset(id: &str, full: bool) {
    if let Some(sheet) = app::sheet(id).filter(|_| has(id)) {
        sheet.set_inset(Some(if full { [0.0; 5] } else { INSET }));
    }
}

/// The shortcuts of Drift's own that mean something in a mini window. The interface does what
/// they stand for, as it does for a tab.
pub fn shortcut(combo: &str) -> bool {
    ["ctrl+w", "ctrl+f4", "ctrl+shift+c", "ctrl+t", "ctrl+n", "f11", "ctrl+o"].contains(&combo)
}

/// Does what the interface asks of a mini window. Gives back an answer if there's one to give.
pub fn command(name: &str, id: &str, message: &Value) -> Value {
    let Some(window) = window(id) else { return Value::Null };
    match name {
        "mini.show" => show(id),
        "mini.title" => window.set_title(Some(message.get("title").and_then(Value::as_str).filter(|title| !title.is_empty()).unwrap_or("Drift"))),
        "mini.min" => window.minimize(),
        "mini.max" => window.set_maximized(!window.is_maximized()),
        "mini.full" => set_fullscreen(id, !window.is_fullscreen()),
        "mini.drag" => app::drag(&window),
        "mini.menu" => app::window_menu(&window),
        "mini.keep" => return json!(keep(id)),
        _ => {}
    }
    Value::Null
}
