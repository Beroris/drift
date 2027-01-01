//! The window, and the state of everything in it.
//!
//! Drift's window holds a stack of web views on a [`Stage`]. The pages are at the bottom. The
//! interface is one more web view on top, as large as the window and see-through where a page
//! shows, so anything in it can lie over a page. A page that floats over the interface, such as
//! one opened to glance at, is moved above it.
//!
//! Nothing may call into GTK or WebKit while [`APP`] is borrowed: a call can run one of their
//! handlers before it returns, and they borrow it too. Take what's needed out, then call.

use crate::stage::{Sheet, Spot, Stage};
use crate::util::Rect;
use crate::{bridge, log, private};
use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;

/// The colour of the window before the interface has drawn, and behind it after.
const DARK: u8 = 0x1b;
const LIGHT: u8 = 0xf3;
/// A private window's, which is always dark.
const PRIVATE: u8 = 0x09;

pub fn ground(dark: bool) -> u8 {
    if private::is() {
        PRIVATE
    } else if dark {
        DARK
    } else {
        LIGHT
    }
}

/// Which web view something is meant for.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Target {
    /// The interface.
    Ui,
    /// The interface's part of the mini window a page is in.
    Frame(String),
    /// A page, by the name the interface knows it by.
    Page(String),
}

/// The scripts of Drift's that a page is given in every document it loads, by what they're for.
pub type Scripts = HashMap<&'static str, webkit::UserScript>;

/// One web view.
pub struct View {
    pub sheet: Sheet,
    pub manager: webkit::UserContentManager,
    pub shown: bool,
    /// Drawn over the interface rather than under it.
    pub floating: bool,
    /// In a mini window, which places it: see `mini.rs`.
    pub mini: bool,
    pub scripts: Scripts,
    /// The link under the mouse, as the engine last said.
    pub link: String,
    /// The address of the page that's there, which isn't one it's still on its way to.
    pub address: String,
    /// The page Drift shows in place of one that wouldn't load, while it's there.
    pub failed: Option<crate::view::Failed>,
    /// When the process that drew it last went.
    pub ended: Option<std::time::Instant>,
    /// Where it's on its way to, until it has arrived.
    pub going: Option<String>,
    /// Whether the engine has set off for that. When a page goes somewhere by itself, `going` is still the
    /// address of that page until the site has answered.
    pub begun: bool,
    /// Whether that has come, and what the engine says next is about it rather than the page before it.
    pub came: bool,
    /// Where it was going has just come to nothing. The engine then says it has finished as well, of the
    /// page that's still there.
    pub broke: bool,
    /// Drift sent it where it's going, rather than the page that was there.
    pub sent: bool,
    /// A website opened it, and it has only gone where that website sent it.
    pub popup: bool,
    /// The size an AI tool has it laid out at, in the window's units, whatever its pane's is.
    pub laid: Option<(f64, f64)>,
}

/// A page on the screen: which one, and where in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub id: String,
    pub rect: Rect,
    /// How far its corners are rounded off, for a page that floats over the rest.
    pub round: f64,
    /// How large the page itself is, when that isn't the size of the pane: while the pane slides
    /// to a new size, the page keeps one size and is laid out once.
    pub size: Option<(f64, f64)>,
    /// A page of another size than its pane is drawn smaller, to the pane's width, rather than cut
    /// to it: a glance growing to its place, or going back.
    pub fit: bool,
    /// How solid it is, from 0 to 1.
    pub fade: f64,
    /// Under the interface although its corners are round: a glance at rest, or one another is
    /// opening over.
    pub under: bool,
}

pub struct App {
    pub window: Option<gtk::Window>,
    pub stage: Option<Stage>,
    pub context: Option<webkit::WebContext>,
    pub ui: Option<View>,
    pub views: HashMap<String, View>,
    /// The pages the interface has put on the screen, the last on top.
    pub panes: Vec<Pane>,
    /// Where the interface puts a page that has the window to itself, or nowhere yet. A page that has no place
    /// of its own yet is made this size, so it's laid out once.
    pub usual: Rect,
    /// The interface has something open over the pages and gets every click.
    pub overlay: bool,
    /// The page being used in the brain view, which gets its own clicks although the view is open.
    pub using: Option<String>,
    /// Parts of the window where the interface lies over a page, such as the sidebar slid out.
    pub covers: Vec<Rect>,
    /// A page shown over the others: a click anywhere outside it is the interface's.
    pub only: Option<String>,
    /// What has the keyboard.
    pub focus: Target,
    /// The interface has loaded and is listening.
    pub ui_ready: bool,
    /// What it's to be told once it is.
    pub outbox: Vec<Value>,
    pub next_id: u32,
    pub fullscreen: bool,
    pub dark: bool,
    /// Shortcuts the owner has given something to, and ones Drift knows that they've let go of.
    pub taken: Vec<String>,
    pub freed: Vec<String>,
    /// The Shortcuts page is waiting for a key, so the interface gets them all.
    pub recording: bool,
    /// The settings as the interface last gave them, or as they were on disk at the start.
    pub settings: Value,
    /// The settings the browser engine was started with, which only a restart changes.
    pub started: Value,
    /// What each of the Vim keys pages have been given does, as JSON, while they're on.
    pub vim: Option<String>,
    /// How loud each tab that has been turned down plays, from 0 to 1.
    pub volumes: HashMap<String, f64>,
    /// The last press of a mouse button, for a move of the window that starts with it.
    pub press: Option<Press>,
    /// Where the mouse last was on the stage, while it's over the window.
    pub mouse: Option<(f64, f64)>,
    /// Which keys that change a click are held, as last seen.
    pub held: gdk::ModifierType,
    /// How many of the screen's pixels the interface counts to one of the window's units.
    pub scale: f64,
    /// The window's size when it was last neither maximised nor full screen.
    pub size: (i32, i32),
    /// Drift is on its way out, and nothing more is to be made or written down.
    pub leaving: bool,
    /// Start again once the window has closed.
    pub restart: bool,
}

#[derive(Clone)]
pub struct Press {
    pub device: gdk::Device,
    pub button: u32,
    pub x: f64,
    pub y: f64,
    pub time: u32,
    pub event: gdk::Event,
    /// Where it was on the stage.
    pub at: (f64, f64),
}

/// Carries something made on the window's thread through a worker thread and back, unopened.
pub type Parcel<T> = glib::thread_guard::ThreadGuard<T>;

thread_local! {
    static APP: RefCell<App> = RefCell::new(App {
        window: None,
        stage: None,
        context: None,
        ui: None,
        views: HashMap::new(),
        panes: Vec::new(),
        usual: Rect::default(),
        overlay: false,
        using: None,
        covers: Vec::new(),
        only: None,
        focus: Target::Ui,
        ui_ready: false,
        outbox: Vec::new(),
        next_id: 1,
        fullscreen: false,
        dark: true,
        taken: Vec::new(),
        freed: Vec::new(),
        recording: false,
        settings: Value::Null,
        started: Value::Null,
        vim: None,
        volumes: HashMap::new(),
        press: None,
        mouse: None,
        held: gdk::ModifierType::empty(),
        scale: 1.0,
        size: (0, 0),
        leaving: false,
        restart: false,
    });
}

/// Looks at or changes the state. Keep it short, and never call GTK or WebKit from inside.
pub fn app<T>(act: impl FnOnce(&mut App) -> T) -> T {
    APP.with(|app| act(&mut app.borrow_mut()))
}

/// Runs `task` from the main loop, once whatever is running now has finished.
pub fn later(task: impl FnOnce() + 'static) {
    glib::source::idle_add_local_full(glib::Priority::DEFAULT, once(task));
}

/// Runs `task` after a while.
pub fn after(milliseconds: u64, task: impl FnOnce() + 'static) -> glib::SourceId {
    glib::timeout_add_local_full(std::time::Duration::from_millis(milliseconds), glib::Priority::DEFAULT, once(task))
}

fn once(task: impl FnOnce() + 'static) -> impl FnMut() -> glib::ControlFlow {
    let mut task = Some(task);
    move || {
        if let Some(task) = task.take() {
            task();
        }
        glib::ControlFlow::Break
    }
}

/// `answer`, for something that may never come: after a while it gets `late` instead, and what
/// comes after that is dropped.
pub fn in_time<T: 'static>(milliseconds: u64, late: T, answer: impl FnOnce(T) + 'static) -> impl FnOnce(T) + 'static {
    let answer = std::rc::Rc::new(RefCell::new(Some(answer)));
    let waiting = answer.clone();
    let timer = after(milliseconds, move || {
        let answer = waiting.borrow_mut().take();
        if let Some(answer) = answer {
            answer(late);
        }
    });
    move |value| {
        let answer = answer.borrow_mut().take();
        if let Some(answer) = answer {
            timer.remove();
            answer(value);
        }
    }
}

/// Runs `task` on the window's thread. For a worker thread with a result to hand back.
pub fn from_worker(task: impl FnOnce() + Send + 'static) {
    glib::MainContext::default().invoke(task);
}

/// Does `work` on a worker thread, and hands what it comes to back to `answer` on this one.
pub fn elsewhere<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, answer: impl FnOnce(T) + 'static) {
    let answer = Parcel::new(answer);
    std::thread::spawn(move || {
        let value = work();
        from_worker(move || answer.into_inner()(value));
    });
}

impl App {
    pub fn view(&self, target: &Target) -> Option<&View> {
        match target {
            Target::Ui => self.ui.as_ref(),
            Target::Page(id) => self.views.get(id),
            Target::Frame(_) => None,
        }
    }

    /// What's at a place in the window: the page showing there, or the interface.
    pub fn at(&self, x: f64, y: f64) -> Target {
        let there = |id: &String| self.views.get(id).is_some_and(|view| !view.mini);
        if self.overlay {
            let using = self.using.as_ref().filter(|id| self.only.is_none() && there(id) && !self.covers.iter().any(|cover| cover.contains(x, y)));
            let here = using.filter(|id| self.panes.iter().any(|pane| pane.id == **id && pane.rect.contains(x, y)));
            return here.map_or(Target::Ui, |id| Target::Page(id.clone()));
        }
        // A page shown over everything is over the interface too.
        if let Some(only) = self.only.as_ref() {
            // One on the move isn't there to be clicked yet.
            let pane = self.panes.iter().find(|pane| pane.id == *only && !pane.fit && pane.rect.contains(x, y));
            // A glance at rest is under the interface, as any page is.
            let covered = pane.is_some_and(|pane| pane.under) && self.covers.iter().any(|cover| cover.contains(x, y));
            let inside = pane.is_some() && !covered && there(only);
            return if inside { Target::Page(only.clone()) } else { Target::Ui };
        }
        if self.covers.iter().any(|cover| cover.contains(x, y)) {
            return Target::Ui;
        }
        self.panes.iter().rev().find(|pane| !pane.fit && pane.rect.contains(x, y) && there(&pane.id)).map_or(Target::Ui, |pane| Target::Page(pane.id.clone()))
    }
}

/// [`App::at`], for a widget that may be asked while the state is held.
pub fn try_at(x: f64, y: f64) -> Option<Target> {
    APP.with(|app| app.try_borrow().ok().map(|app| app.at(x, y)))
}

pub fn window() -> Option<gtk::Window> {
    app(|app| app.window.clone())
}

pub fn sheet(id: &str) -> Option<Sheet> {
    app(|app| app.views.get(id).map(|view| view.sheet.clone()))
}

/// Tells the interface something. Before it has loaded, the message waits.
pub fn emit(message: Value) {
    let ui = app(|app| {
        if app.ui_ready {
            app.ui.as_ref().map(|ui| ui.sheet.clone())
        } else {
            app.outbox.push(message.clone());
            None
        }
    });
    if let Some(ui) = ui {
        bridge::post(&ui, &message);
    }
}

/// Puts every web view where it belongs: the interface over the whole window, each page on the
/// screen in its pane, and the rest out of sight.
pub fn arrange() {
    struct Move {
        sheet: Sheet,
        spot: Option<Spot>,
        show: bool,
        /// Whether to lift it over the interface, or put it back under.
        float: Option<bool>,
    }
    let (mut came, mut left) = (Vec::new(), Vec::new());
    let (moves, stage, ui, raise) = app(|app| {
        let mut moves = Vec::new();
        let usual = app.usual;
        let App { panes, views, .. } = app;
        for (id, view) in views.iter_mut().filter(|(_, view)| !view.mini) {
            let pane = panes.iter().find(|pane| &pane.id == id);
            let show = pane.is_some();
            // One that's only drawn for a tool to see is under everything and wholly clear.
            let held = !show && crate::peek::held(id);
            // A page that has never had a place is the size of the page in front, so it isn't laid
            // out for one size and then again for the real one when it's first shown.
            let spot = match pane {
                Some(pane) => Some(Spot { rect: pane.rect, size: pane.size.unwrap_or((pane.rect.w, pane.rect.h)), round: pane.round, fit: pane.fit && pane.size.is_some(), fade: pane.fade }),
                None if held => Some(Spot { fade: 0.0, ..Spot::new(usual) }),
                None => view.sheet.spot().is_none_or(|spot| spot.rect.w < 1.0).then_some(Spot::new(usual)),
            };
            let spot = match view.laid {
                Some(size) => spot.map(|spot| Spot { size, fit: false, ..spot }),
                None => spot,
            };
            let floats = pane.is_some_and(|pane| pane.round > 0.0 && !pane.under);
            let float = (show && floats != view.floating).then_some(floats);
            if let Some(float) = float {
                view.floating = float;
            }
            if std::mem::replace(&mut view.shown, show) != show {
                if show { came.push(id.clone()) } else { left.push(id.clone()) }
            }
            moves.push(Move { sheet: view.sheet.clone(), spot, show: show || held, float });
        }
        // The panes say which page is in front.
        let raise: Vec<Sheet> = panes.iter().filter(|pane| pane.round == 0.0 || pane.under).filter_map(|pane| views.get(&pane.id)).map(|view| view.sheet.clone()).collect();
        (moves, app.stage.clone(), app.ui.as_ref().map(|ui| ui.sheet.clone()), raise)
    });
    came.iter().for_each(|id| crate::rest::shown(id));
    came.iter().chain(&left).for_each(|id| crate::agents::hush(id));
    let (Some(stage), Some(ui)) = (stage, ui) else { return };
    for change in &moves {
        if let Some(spot) = change.spot {
            change.sheet.set_spot(Some(spot));
        }
        match change.float {
            Some(true) => stage.add_over(&change.sheet),
            Some(false) => change.sheet.insert_before(&stage, Some(&ui)),
            None => {}
        }
    }
    // Shown after it has moved, hidden whenever: a page never flashes up in its old place.
    for change in &moves {
        if change.sheet.is_child_visible() != change.show {
            change.sheet.set_child_visible(change.show);
        }
    }
    // Only panes that lie over one another need an order, and only when it's not the one they have.
    let mut child = ui.prev_sibling();
    for sheet in raise.iter().rev() {
        if child.as_ref() == Some(sheet.upcast_ref()) {
            child = child.and_then(|child| child.prev_sibling());
        } else {
            for sheet in &raise {
                sheet.insert_before(&stage, Some(&ui));
            }
            break;
        }
    }
}

/// Gives a web view the keyboard.
pub fn focus(target: Target) {
    let sheet = app(|app| {
        let sheet = app.view(&target).map(|view| view.sheet.clone());
        if sheet.is_some() {
            app.focus = target;
        }
        sheet
    });
    if let Some(sheet) = sheet {
        sheet.grab_focus();
    }
}

/// Tells the interface how the window is: maximised, full screen, in front.
pub fn report_window() {
    let Some(window) = window() else { return };
    emit(json!({ "e": "window", "maximised": window.is_maximized(), "active": window.is_active(), "fullscreen": app(|app| app.fullscreen) }));
}

/// Takes the whole screen, or gives it back.
pub fn set_fullscreen(on: bool) {
    let Some(window) = window() else { return };
    if app(|app| std::mem::replace(&mut app.fullscreen, on)) == on {
        return;
    }
    if on {
        window.fullscreen();
    } else {
        window.unfullscreen();
    }
    report_window();
}

/// Changes between the dark and the light window.
pub fn set_dark(dark: bool) {
    app(|app| app.dark = dark);
    crate::look::paint();
}

/// A window with a stage in it and no title bar. GTK still gives it its shadow, its round corners
/// and edges to size it by, since it has a bar of its own that isn't there.
pub fn new_window(application: &gtk::Application, title: &str) -> (gtk::Window, Stage) {
    let window = gtk::Window::builder().application(application).title(title).decorated(true).build();
    window.add_css_class("drift");
    let none = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    none.set_visible(false);
    window.set_titlebar(Some(&none));
    window.set_icon_name(Some(crate::ID));
    let stage = Stage::default();
    stage.add_css_class("drift");
    window.set_child(Some(&stage));
    (window, stage)
}

/// Makes the window. It's shown once it's known how large: see `bridge::show_window`.
pub fn create_window(application: &gtk::Application) {
    let (window, stage) = new_window(application, private::title());
    window.set_size_request(480, 320);
    app(|app| {
        app.window = Some(window.clone());
        app.stage = Some(stage);
    });
    crate::look::paint();
    listen(&window);
    window.connect_close_request(|_| {
        if app(|app| app.leaving) {
            return glib::Propagation::Proceed;
        }
        bridge::quit();
        glib::Propagation::Stop
    });
    for property in ["maximized", "is-active", "fullscreened"] {
        window.connect_notify_local(Some(property), move |window, _| {
            // The desktop can take a window out of full screen by itself.
            if property == "fullscreened" {
                let full = window.is_fullscreen();
                app(|app| app.fullscreen = full);
            }
            if property == "is-active" && window.is_active() {
                crate::sync::front();
            }
            later(report_window);
        });
    }
    window.connect_notify_local(Some("suspended"), |window, _| crate::sync::seen(!window.is_suspended()));
    let sized = |window: &gtk::Window, _: &glib::ParamSpec| {
        if !window.is_maximized() && !window.is_fullscreen() {
            let size = window.default_size();
            app(|app| app.size = size);
        }
    };
    window.connect_notify_local(Some("default-width"), sized);
    window.connect_notify_local(Some("default-height"), sized);
    window.connect_notify_local(Some("focus-widget"), |window, _| {
        let Some(target) = crate::stage::target_of(gtk::prelude::GtkWindowExt::focus(window)) else { return };
        if app(|app| std::mem::replace(&mut app.focus, target.clone())) == target {
            return;
        }
        match target {
            Target::Page(id) => emit(json!({ "e": "focus", "ui": false, "id": id })),
            _ => emit(json!({ "e": "focus", "ui": true })),
        }
    });
    log!("window made");
}

/// Listens for what the window needs to know of before the web view under the mouse does: which
/// button went down where, Drift's shortcuts, and clicks that open a link over the page.
pub fn listen(window: &gtk::Window) {
    let mouse = gtk::EventControllerLegacy::new();
    mouse.set_propagation_phase(gtk::PropagationPhase::Capture);
    let whose = window.downgrade();
    mouse.connect_event(move |_, event| {
        let Some(window) = whose.upgrade() else { return glib::Propagation::Proceed };
        crate::links::saw(&window, event)
    });
    window.add_controller(mouse);
    crate::keys::listen(window);
}

/// Where an event was, in the units the stage is laid out in.
pub fn place(window: &gtk::Window, event: &gdk::Event) -> Option<(f64, f64)> {
    let (x, y) = event.position()?;
    let (dx, dy) = window.surface_transform();
    let child = window.child()?;
    let at = window.compute_point(&child, &gtk::graphene::Point::new((x - dx) as f32, (y - dy) as f32))?;
    Some((f64::from(at.x()), f64::from(at.y())))
}

/// Starts moving the window with the mouse, from the press that's under way.
pub fn drag(window: &gtk::Window) {
    let press = app(|app| app.press.clone());
    let Some((press, toplevel)) = press.zip(window.surface().and_downcast::<gdk::Toplevel>()) else { return };
    toplevel.begin_move(&press.device, press.button as i32, press.x, press.y, press.time);
}

/// The menu a title bar gives on a right click.
pub fn window_menu(window: &gtk::Window) {
    let press = app(|app| app.press.clone());
    if let Some((press, toplevel)) = press.zip(window.surface().and_downcast::<gdk::Toplevel>()) {
        toplevel.show_window_menu(&press.event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_of_what_shows_gets_the_click() {
        let page = |id: &str, x: f64, round: f64| Pane { id: id.into(), rect: Rect { x, y: 0.0, w: 100.0, h: 100.0 }, round, size: None, fit: false, fade: 1.0, under: false };
        // Without a view, a pane is only a picture in the interface.
        app(|app| {
            app.panes = vec![page("a", 50.0, 0.0)];
            assert_eq!(app.at(60.0, 5.0), Target::Ui);
            app.overlay = true;
            assert_eq!(app.at(60.0, 5.0), Target::Ui);
        });
    }
}
