//! The window, and the state of everything in it.
//!
//! Drift's window holds a stack of WKWebViews. The pages are at the bottom. The interface is one
//! more WKWebView on top, as large as the window and see-through wherever a page shows, so
//! anything in the interface (the floating address bar, a menu, the rounded corners of a page)
//! can lie over a page. A page that floats (a glance, an extension's pop-up) goes over the
//! interface.
//!
//! AppKit gives a click to whichever view `hitTest:` names, so the window's content view answers
//! that with the same rules the Windows host uses: see `window.rs` and `layout.rs`.
//!
//! Nothing may call into WebKit while [`APP`] is borrowed: a call can run one of Drift's delegate
//! methods before it returns, and they borrow it too. Take what's needed out, then call.

use crate::layout::{Layout, Rect, Target};
use crate::web::WebView;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSWindow};
use objc2_web_kit::WKFrameInfo;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;

/// One WKWebView and where it is.
pub struct View {
    pub web: Retained<WebView>,
    /// Where it is in the window, in points.
    pub bounds: Rect,
    pub shown: bool,
    /// Drawn over the interface rather than under it: a pop-up, or a page opened to glance at.
    pub floating: bool,
    pub round: f64,
    /// The frames inside the page that play sound, which are told its volume.
    pub frames: Vec<Retained<WKFrameInfo>>,
    /// Its web content process ended while it was out of sight: it loads again when shown.
    pub dead: bool,
    /// When it last crashed in sight, so a page that crashes over and over isn't reloaded for
    /// ever.
    pub crashed: Option<std::time::Instant>,
    /// The next load of one of Drift's own pages is Drift's doing, not a website's.
    pub ours: bool,
    /// The address of the page that came last, once it had.
    pub landed: String,
    /// What's showing is Drift's page for a load that failed, and the load it stands for.
    pub error: Option<(String, i64)>,
    /// That page is on its way.
    pub standing: bool,
    /// A certificate the person chose to trust anyway, by host, and the word that proves the
    /// choice came from Drift's own page.
    pub trust: Option<String>,
    /// The page's zoom, as the interface set it.
    pub zoom: f64,
    /// It's in a mini window of its own, not among the tabs.
    pub mini: bool,
    /// The address its scripts were last set up for, if a site has some of its own.
    pub suited: String,
    /// The size it's held at while its pane slides, if that isn't the pane's.
    pub held: Option<(f64, f64)>,
    /// How much smaller it's drawn than it's laid out, across and down, to fit its pane, if it is.
    pub fitted: Option<(f64, f64)>,
    /// How solid it's drawn.
    pub fade: f64,
    /// The size an AI tool has given it, in the page's own pixels, and the side of its own it's
    /// told to show: true for dark.
    pub sized: Option<(f64, f64)>,
    pub scheme: Option<bool>,
}

impl View {
    pub fn new(web: Retained<WebView>) -> View {
        View { web, bounds: Rect::default(), shown: false, floating: false, round: 0.0, frames: Vec::new(), dead: false, crashed: None, ours: false, landed: String::new(), error: None, standing: false, trust: None, zoom: 1.0, mini: false, suited: String::new(), held: None, fitted: None, fade: 1.0, sized: None, scheme: None }
    }
}

pub struct App {
    pub window: Option<Retained<NSWindow>>,
    pub ui: Option<View>,
    pub views: HashMap<String, View>,
    /// The pages, from the back of the stack to the front.
    pub order: Vec<String>,
    /// What the interface last said about the window.
    pub layout: Layout,
    /// Where the interface puts a page that has the window to itself. A page that has no place of its own yet is
    /// made this size, so it's laid out once, not again when it's first shown.
    pub stage: Rect,
    /// What has the keyboard.
    pub focus: Target,
    /// The interface has loaded and is listening.
    pub ui_ready: bool,
    /// What it's to be told once it is, or at the end of this turn.
    pub outbox: Vec<String>,
    pub flushing: bool,
    pub next_id: u32,
    pub dark: bool,
    /// The page the interface says is in front, for extensions that ask.
    pub front: Option<String>,
    /// The view an extension's pop-up is open in.
    pub popup: Option<String>,
    /// The keys the person has given to something, which are taken from a page too, and the ones
    /// they've let go of, which aren't.
    pub taken: Vec<String>,
    pub freed: Vec<String>,
    /// The Shortcuts page is waiting for a key: every one goes to the interface.
    pub recording: bool,
    /// The workspace with sign-ins of its own each tab belongs to, if it's in one: see `jars.rs`.
    pub jars: HashMap<String, String>,
    /// Shortcuts that belong to extensions, which Drift takes from a page as it does its own.
    pub keys: Vec<String>,
    /// The settings as the interface last gave them, or as they were on disk at the start.
    pub settings: Value,
    /// How loud each tab that has been turned down plays, from 0 to 1.
    pub volumes: HashMap<String, f64>,
    /// Muted tabs.
    pub muted: HashMap<String, bool>,
    /// Control+Tab is being held to walk the tabs.
    pub switching: bool,
    /// What was under the mouse at the last right click in each page, from the page's script.
    pub clicked: HashMap<String, Value>,
    /// The last time the left button went down on the interface: what a window drag starts from.
    pub pressed: Option<Retained<NSEvent>>,
    /// Closing: the window, or the whole app.
    pub closing: Option<Closing>,
    /// Start again once Drift has quit.
    pub restart: bool,
    /// Somebody asked for the new version, so it goes in as Drift quits.
    pub update: bool,
    /// Addresses asked for before the interface was ready.
    pub waiting: Vec<String>,
    tasks: Vec<Box<dyn FnOnce()>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Closing {
    /// The red button: the window goes, Drift stays.
    Window,
    /// Command+Q, or the Dock's Quit.
    App,
}

thread_local! {
    static APP: RefCell<App> = RefCell::new(App {
        window: None,
        ui: None,
        views: HashMap::new(),
        order: Vec::new(),
        layout: Layout::default(),
        stage: Rect::default(),
        focus: Target::Ui,
        ui_ready: false,
        outbox: Vec::new(),
        flushing: false,
        next_id: 1,
        dark: true,
        front: None,
        popup: None,
        keys: Vec::new(),
        taken: Vec::new(),
        freed: Vec::new(),
        recording: false,
        jars: HashMap::new(),
        settings: Value::Null,
        volumes: HashMap::new(),
        muted: HashMap::new(),
        switching: false,
        clicked: HashMap::new(),
        pressed: None,
        closing: None,
        restart: false,
        update: false,
        waiting: Vec::new(),
        tasks: Vec::new(),
    });
}

/// Looks at or changes the state. Keep it short, and never call WebKit from inside.
pub fn app<T>(act: impl FnOnce(&mut App) -> T) -> T {
    APP.with(|app| act(&mut app.borrow_mut()))
}

impl App {
    pub fn view(&self, target: &Target) -> Option<&View> {
        match target {
            Target::Ui => self.ui.as_ref(),
            Target::Page(id) => self.views.get(id),
        }
    }

    /// What's at a place in the window, in points from the top left.
    pub fn at(&self, x: f64, y: f64) -> Target {
        self.layout.at(x, y, |id| self.views.contains_key(id))
    }

    /// The name of the page a web view shows, or None for the interface and views Drift doesn't
    /// know.
    pub fn id_of(&self, web: *const objc2_web_kit::WKWebView) -> Option<String> {
        self.views.iter().find(|(_, view)| std::ptr::eq(Retained::as_ptr(&view.web).cast(), web)).map(|(id, _)| id.clone())
    }

    pub fn is_ui(&self, web: *const objc2_web_kit::WKWebView) -> bool {
        self.ui.as_ref().is_some_and(|ui| std::ptr::eq(Retained::as_ptr(&ui.web).cast(), web))
    }

    pub fn fresh_id(&mut self) -> String {
        self.next_id += 1;
        // Tabs outlive the run that made them, so the name has to be one no earlier run handed
        // out: the time comes first.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis()).unwrap_or(0);
        format!("h{now:x}{}", self.next_id)
    }
}

/// Runs `task` from the run loop, once whatever is running now has finished.
pub fn later(task: impl FnOnce() + 'static) {
    let first = app(|app| {
        app.tasks.push(Box::new(task));
        app.tasks.len() == 1
    });
    if first {
        dispatch2::DispatchQueue::main().exec_async(run_tasks);
    }
}

fn run_tasks() {
    loop {
        let tasks = app(|app| std::mem::take(&mut app.tasks));
        if tasks.is_empty() {
            return;
        }
        for task in tasks {
            task();
        }
    }
}

/// Carries something made on the main thread through a worker thread and back, unopened.
pub struct Parcel<T>(T);

// Sound as long as it's only opened, and only dropped, on the thread that made it.
unsafe impl<T> Send for Parcel<T> {}

impl<T> Parcel<T> {
    pub fn new(inside: T) -> Self {
        Parcel(inside)
    }

    pub fn open(self) -> T {
        self.0
    }
}

/// Runs `task` on the main thread after `ms` milliseconds.
pub fn after(ms: u64, task: impl FnOnce() + 'static) {
    let parcel = Parcel::new(task);
    let when = dispatch2::DispatchTime::try_from(std::time::Duration::from_millis(ms)).unwrap_or(dispatch2::DispatchTime::NOW);
    let _ = dispatch2::DispatchQueue::main().after(when, move || parcel.open()());
}

thread_local! {
    /// What's to be done later unless it's called off, by number, and the last number given.
    static TIMERS: RefCell<(usize, HashMap<usize, Box<dyn FnOnce()>>)> = RefCell::new((0, HashMap::new()));
}

/// The same as [`after`], for something that may be called off: gives the number to do that with.
pub fn timer(ms: u64, task: impl FnOnce() + 'static) -> usize {
    let number = TIMERS.with_borrow_mut(|(last, timers)| {
        *last += 1;
        timers.insert(*last, Box::new(task));
        *last
    });
    after(ms, move || {
        let task = TIMERS.with_borrow_mut(|(_, timers)| timers.remove(&number));
        if let Some(task) = task {
            task();
        }
    });
    number
}

/// Calls off what [`timer`] was given, if it hasn't been done.
pub fn call_off(number: usize) {
    // Let go of outside the borrow: dropping it may drop something that has a timer of its own.
    let task = TIMERS.with_borrow_mut(|(_, timers)| timers.remove(&number));
    drop(task);
}

/// Hands back `answer` to be called once: with whatever comes first, or with `late` if nothing
/// has come within `ms` milliseconds. Anything that comes after that is dropped.
pub fn in_time<T: 'static>(ms: u64, late: T, answer: impl FnOnce(T) + 'static) -> impl FnOnce(T) + 'static {
    let answer: std::rc::Rc<RefCell<Option<Box<dyn FnOnce(T)>>>> = std::rc::Rc::new(RefCell::new(Some(Box::new(answer))));
    let waiting = answer.clone();
    let timer = timer(ms, move || {
        let answer = waiting.borrow_mut().take();
        if let Some(answer) = answer {
            answer(late);
        }
    });
    move |value| {
        call_off(timer);
        let answer = answer.borrow_mut().take();
        if let Some(answer) = answer {
            answer(value);
        }
    }
}

/// Runs `task` on the main thread. For a worker thread with a result to hand back.
pub fn from_worker(task: impl FnOnce() + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(task);
}

/// Tells the interface something. Before it has loaded, the message waits; after, messages
/// told in one turn go together at the end of it.
pub fn emit(message: Value) {
    let text = message.to_string();
    let flush = app(|app| {
        app.outbox.push(text);
        let flush = app.ui_ready && !app.flushing;
        if flush {
            app.flushing = true;
        }
        flush
    });
    if flush {
        later(flush_outbox);
    }
}

/// Hands the interface what's waiting for it.
pub fn flush_outbox() {
    let (web, waiting) = app(|app| {
        app.flushing = false;
        if !app.ui_ready {
            return (None, Vec::new());
        }
        (app.ui.as_ref().map(|ui| ui.web.clone()), std::mem::take(&mut app.outbox))
    });
    let Some(web) = web else { return };
    if waiting.is_empty() {
        return;
    }
    let script = format!("window.__driftDeliver && window.__driftDeliver([{}])", waiting.join(","));
    crate::web::run_script(&web, &script);
}

/// Tells the interface how the window is.
pub fn report_window() {
    let state = app(|app| app.window.clone());
    let Some(window) = state else { return };
    let full = window.styleMask().contains(objc2_app_kit::NSWindowStyleMask::FullScreen);
    let scale = window.backingScaleFactor();
    emit(json!({
        "e": "window",
        "maximised": window.isZoomed() && !full,
        "active": window.isKeyWindow(),
        // Full screen on a Mac is the window's own space, sidebar and all: the interface keeps
        // its "full screen" (the page alone) for the page's own, such as a video's.
        "fullscreen": false,
        "native": full,
        "scale": scale,
    }));
}
