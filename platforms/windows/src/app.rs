//! The window, and the state of everything in it.
//!
//! Drift's window holds a stack of WebView2s, each drawn into a DirectComposition visual rather
//! than a child window. The pages are at the bottom. The interface is one more WebView2 on top,
//! as large as the window and see-through where a page shows. So anything in the interface (the
//! floating address bar, a menu, the rounded corners of a page) can lie over a page, which child
//! windows can't do.
//!
//! The price is that the mouse arrives here, at the one real window, and is handed on to the
//! WebView2 under it: see [`on_mouse`].
//!
//! Nothing may call into WebView2 while [`APP`] is borrowed: a call can run one of its event
//! handlers before it returns, and they borrow it too. Take what's needed out, then call.

use crate::util::{contains, wide};
use crate::{bridge, log, mini, private, view};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, w};
use windows_numerics::Matrix3x2;

pub const CLASS: PCWSTR = w!("DriftWindow");
/// Posted to the window when [`later`] has queued something to run.
pub const WM_APP_TASKS: u32 = WM_APP + 1;
/// Asks a running Drift to close, for the installer.
pub const WM_APP_QUIT: u32 = WM_APP + 2;
/// `dwData` of a `WM_COPYDATA` carrying addresses to open, one a line.
pub const COPY_OPEN: usize = 0x4452_4654;

/// The colour of the window before the interface has drawn, and behind it after.
pub const WM_MOUSELEAVE: u32 = 0x02A3;

const DARK: u32 = 0x1b1b1b;
const LIGHT: u32 = 0xf3f3f3;
/// A private window's, which is always dark.
const PRIVATE: u32 = 0x090909;

pub fn ground(dark: bool) -> u32 {
    if private::is() {
        PRIVATE
    } else if dark {
        DARK
    } else {
        LIGHT
    }
}

/// Which WebView2 something is meant for.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Target {
    /// The interface.
    Ui,
    /// A page, by the name the interface knows it by.
    Page(String),
}

/// One WebView2 and the visual it draws into.
pub struct View {
    pub controller: ICoreWebView2Controller,
    pub comp: ICoreWebView2CompositionController,
    pub webview: ICoreWebView2,
    pub visual: IDCompositionVisual2,
    /// Where it is in the window, in pixels.
    pub bounds: RECT,
    /// Where the engine was last told it is. While a pane is sliding only its picture is moved.
    pub placed: RECT,
    /// Its picture is cut to the pane it's seen through.
    pub cut: bool,
    /// Its picture is drawn smaller, to fit its pane, and how solid it is: 1 when it hides all
    /// that's under it.
    pub fitted: bool,
    pub fade: f32,
    pub shown: bool,
    /// The pointer it wants shown while the mouse is over it.
    pub cursor: HCURSOR,
    /// The name the browser engine's own tools know it by, which is how extensions are told
    /// which page is in front.
    pub engine_id: String,
    /// Drawn over the interface rather than under it: a pop-up, or a page opened to glance at.
    pub floating: bool,
    /// The name the engine gave the Vim keys script it runs in this page, when it has one.
    pub keys: String,
    /// The name the engine gave the script that turns this page down, when it has one.
    pub sound: String,
    /// The frames inside the page, which are told its volume too.
    pub frames: Vec<ICoreWebView2Frame2>,
    /// In a mini window, which places it: see `mini.rs`.
    pub mini: bool,
    /// It's on its way somewhere, as the interface was last told.
    pub loading: bool,
}

/// A page on the screen: which one, and where in the window, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub id: String,
    pub rect: RECT,
    /// How far its corners are rounded off, for a page that floats over the rest.
    pub round: i32,
    /// How large the page itself is, when that isn't the size of the pane: while the pane slides
    /// to a new size, the page keeps one size and is laid out once.
    pub size: Option<(i32, i32)>,
    /// A page of another size than its pane is drawn smaller, to the pane's width, rather than cut
    /// to it: a glance growing to its place, or going back.
    pub fit: bool,
    /// How solid it is, from 0 to 1.
    pub fade: f32,
    /// Under the interface although its corners are round: a glance at rest, or one another is
    /// opening over.
    pub under: bool,
}

pub struct App {
    pub hwnd: HWND,
    pub environment: Option<ICoreWebView2Environment>,
    pub device: Option<IDCompositionDesktopDevice>,
    /// Kept so the window stays the device's target.
    pub composition: Option<IDCompositionTarget>,
    pub root: Option<IDCompositionVisual2>,
    /// The visual all pages hang from, under the interface's.
    pub pages: Option<IDCompositionVisual2>,
    pub ui: Option<View>,
    pub views: HashMap<String, View>,
    /// Pages being made, and where each is to go once it exists.
    pub pending: HashMap<String, (u64, Option<String>)>,
    /// The ones among them that are to be silent from the start.
    pub silent: std::collections::HashSet<String>,
    /// The pages from the back of the stack to the front.
    pub order: Vec<String>,
    /// The pages the interface has put on the screen, the last on top.
    pub panes: Vec<Pane>,
    /// Where the interface puts a page that has the window to itself, or nowhere yet. A page that has no place
    /// of its own yet is made this size, so it's laid out once, not again when it's first shown.
    pub stage: RECT,
    /// The interface has something open over the pages and gets every click.
    pub overlay: bool,
    /// The page being used in the brain view, which gets its own clicks although the view is open.
    pub using: Option<String>,
    /// Parts of the window where the interface lies over a page, such as the sidebar slid out.
    pub covers: Vec<RECT>,
    /// A page shown over the others: a click anywhere outside it is the interface's.
    pub only: Option<String>,
    /// What the mouse is over, what holds it while a button is down, and what has the keyboard.
    pub hover: Option<Target>,
    pub capture: Option<Target>,
    pub focus: Target,
    pub tracking: bool,
    /// The interface has loaded and is listening.
    pub ui_ready: bool,
    /// What it's to be told once it is.
    pub outbox: Vec<String>,
    pub next_id: u32,
    /// The window's style and place before it went full screen.
    pub restore: Option<(WINDOW_STYLE, RECT)>,
    pub dark: bool,
    /// The page the interface says is in front, for extensions that ask.
    pub front: Option<String>,
    /// The view an extension's pop-up is open in.
    pub popup: Option<String>,
    /// The helper extension's page has loaded and is listening.
    pub bridge_ready: bool,
    /// Shortcuts that belong to extensions, which Drift takes from a page as it does its own.
    pub keys: Vec<String>,
    /// Shortcuts the owner has given something to, and ones Drift knows that they've let go of.
    pub taken: Vec<String>,
    pub freed: Vec<String>,
    /// The Shortcuts page is waiting for a key, so the interface gets them all.
    pub recording: bool,
    /// The settings as the interface last gave them, or as they were on disk at the start.
    pub settings: Value,
    /// The settings the browser engine was started with, which only a restart changes.
    pub started: Value,
    /// What each Vim key does, as pages were last told it, or nothing with the keys off.
    pub vim: Option<String>,
    /// Nobody can see the window, so nothing in it is drawn: see `away.rs`.
    pub away: bool,
    /// How loud each tab that has been turned down plays, from 0 to 1.
    pub volumes: HashMap<String, f64>,
    /// A right click on a page that the interface is showing a menu for.
    pub context: Option<Context>,
    /// How many menus pages have asked for, so an answer can say which one it's for.
    pub menus: u32,
    /// Where the right mouse button last came up, and when: where a page's menu opens.
    pub right_click: Option<(Target, POINT, std::time::Instant)>,
    /// Start again once the window has closed.
    pub restart: bool,
    /// Put the new version in once the window has closed, because somebody asked for it.
    pub update: bool,
    /// The installer is closing this copy to replace it.
    pub replacing: bool,
    tasks: Vec<Box<dyn FnOnce()>>,
}

/// A page's request for a menu, held open until something is picked or the menu is shut.
pub struct Context {
    /// The page that was clicked.
    pub id: String,
    pub serial: u32,
    pub arguments: ICoreWebView2ContextMenuRequestedEventArgs,
    pub deferral: ICoreWebView2Deferral,
}

/// Carries something made on the window's thread through a worker thread and back, unopened.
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

thread_local! {
    static APP: RefCell<App> = RefCell::new(App {
        hwnd: HWND(std::ptr::null_mut()),
        environment: None,
        device: None,
        composition: None,
        root: None,
        pages: None,
        ui: None,
        views: HashMap::new(),
        pending: HashMap::new(),
        silent: Default::default(),
        stage: RECT::default(),
        order: Vec::new(),
        panes: Vec::new(),
        overlay: false,
        covers: Vec::new(),
        only: None,
        using: None,
        hover: None,
        capture: None,
        focus: Target::Ui,
        tracking: false,
        ui_ready: false,
        outbox: Vec::new(),
        next_id: 1,
        restore: None,
        dark: true,
        front: None,
        popup: None,
        bridge_ready: false,
        keys: Vec::new(),
        taken: Vec::new(),
        freed: Vec::new(),
        recording: false,
        settings: Value::Null,
        started: Value::Null,
        vim: None,
        away: false,
        volumes: HashMap::new(),
        context: None,
        menus: 0,
        right_click: None,
        restart: false,
        update: false,
        replacing: false,
        tasks: Vec::new(),
    });
}

/// Looks at or changes the state. Keep it short, and never call WebView2 from inside.
pub fn app<T>(act: impl FnOnce(&mut App) -> T) -> T {
    APP.with(|app| act(&mut app.borrow_mut()))
}

/// For tests: a wheel turned over a page, at a place inside it: a touchpad's, or with `pad` unset
/// whatever its steps make it. Returns whether the page was told.
pub fn turn_wheel(id: &str, sideways: bool, turned: i32, ctrl: bool, at: POINT, pad: bool) -> bool {
    let pass = crate::touchpad::wheel(id, sideways, turned, ctrl, at, Some(pad));
    if pass && let Some(comp) = app(|app| app.view(&Target::Page(id.to_string())).map(|view| view.comp.clone())) {
        let kind = COREWEBVIEW2_MOUSE_EVENT_KIND(if sideways { WM_MOUSEHWHEEL } else { WM_MOUSEWHEEL } as i32);
        let keys = if ctrl { COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_CONTROL } else { COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE };
        unsafe {
            let _ = comp.SendMouseInput(kind, keys, turned as u32, at);
        }
    }
    pass
}

thread_local! {
    /// What [`after`] has waiting, by its timer's number.
    static TIMED: RefCell<HashMap<usize, Box<dyn FnOnce()>>> = RefCell::new(HashMap::new());
}

/// Runs `task` on the window's thread once `ms` milliseconds have gone by, unless it's called off
/// first with [`call_off`] and the number this gives. It's one of Windows's own timers, so waiting
/// takes no thread and no processor time.
pub fn after(ms: u64, task: impl FnOnce() + 'static) -> usize {
    let timer = unsafe { SetTimer(None, 0, ms.min(i32::MAX as u64) as u32, Some(timed)) };
    TIMED.with(|timed| timed.borrow_mut().insert(timer, Box::new(task)));
    timer
}

/// Calls off what [`after`] was to run, if it hasn't yet.
pub fn call_off(timer: usize) {
    // Dropped once the list is let go of: what the task holds may call something off itself.
    let task = TIMED.with(|timed| timed.borrow_mut().remove(&timer));
    if task.is_some() {
        unsafe {
            let _ = KillTimer(None, timer);
        }
    }
}

/// Lets go of everything that belongs to the browser engine or to Windows's own objects, and of
/// what was still waiting to be done with them. Called once the window has closed and before COM
/// is shut down: what a thread's own variables hold is otherwise dropped as the process ends, when
/// the code those objects live in can no longer be called, and Drift would end in a fault.
///
/// Anything new that keeps such an object in a `thread_local!` has to be let go of here too.
pub fn ending() {
    crate::agents::ending();
    crate::downloads::ending();
    crate::fetch::ending();
    crate::jars::ending();
    crate::leave::ending();
    crate::notify::ending();
    crate::outlook::ending();
    crate::page::ending();
    crate::view::find_forget(None);
    crate::work::ending();
    drop(TIMED.with(|timed| timed.take()));
    // Last, as the others may have left something for later. The rest of the state is plain, and
    // is still asked about: whether to start again, and whether an update goes in.
    let held = app(|app| {
        let views = (app.ui.take(), std::mem::take(&mut app.views), app.context.take());
        let drawing = (app.pages.take(), app.root.take(), app.composition.take(), app.device.take());
        (views, drawing, app.environment.take(), std::mem::take(&mut app.tasks))
    });
    drop(held);
}

extern "system" fn timed(_: HWND, _: u32, timer: usize, _: u32) {
    unsafe {
        let _ = KillTimer(None, timer);
    }
    if let Some(task) = TIMED.with(|timed| timed.borrow_mut().remove(&timer)) {
        task();
    }
}

/// Hands back `answer` to be called once: with whatever comes first, or with `late` if nothing
/// has come within `ms` milliseconds. Anything that comes after that is dropped.
pub fn in_time<T: 'static>(ms: u64, late: T, answer: impl FnOnce(T) + 'static) -> impl FnOnce(T) + 'static {
    let answer: std::rc::Rc<RefCell<Option<Box<dyn FnOnce(T)>>>> = std::rc::Rc::new(RefCell::new(Some(Box::new(answer))));
    let waiting = answer.clone();
    let timer = after(ms, move || {
        let answer = waiting.borrow_mut().take();
        if let Some(answer) = answer {
            answer(late);
        }
    });
    move |value| {
        let answer = answer.borrow_mut().take();
        if let Some(answer) = answer {
            // Not one that has gone off: its number may be another's by now.
            call_off(timer);
            answer(value);
        }
    }
}

/// Runs `task` from the message loop, once whatever is running now has finished.
pub fn later(task: impl FnOnce() + 'static) {
    let hwnd = app(|app| {
        app.tasks.push(Box::new(task));
        app.hwnd
    });
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APP_TASKS, WPARAM(0), LPARAM(0));
    }
}

impl App {
    pub fn view(&self, target: &Target) -> Option<&View> {
        match target {
            Target::Ui => self.ui.as_ref(),
            Target::Page(id) => self.views.get(id),
        }
    }

    pub fn view_mut(&mut self, target: &Target) -> Option<&mut View> {
        match target {
            Target::Ui => self.ui.as_mut(),
            Target::Page(id) => self.views.get_mut(id),
        }
    }

    /// What's at a place in the window: the page showing there, or the interface.
    pub fn at(&self, x: i32, y: i32) -> Target {
        if self.overlay {
            let using = self.using.as_ref().filter(|id| self.only.is_none() && self.views.contains_key(*id) && !self.covers.iter().any(|cover| contains(cover, x, y)));
            let there = using.filter(|id| self.panes.iter().any(|pane| pane.id == **id && contains(&pane.rect, x, y)));
            return there.map_or(Target::Ui, |id| Target::Page(id.clone()));
        }
        // A page shown over everything, such as a pop-up, is over the interface too.
        if let Some(only) = self.only.as_ref() {
            // One on the move isn't there to be clicked yet.
            let pane = self.panes.iter().find(|pane| pane.id == *only && !pane.fit && contains(&pane.rect, x, y));
            // A glance at rest is under the interface, as any page is.
            let covered = pane.is_some_and(|pane| pane.under) && self.covers.iter().any(|cover| contains(cover, x, y));
            let inside = pane.is_some() && !covered && self.views.contains_key(only);
            return if inside { Target::Page(only.clone()) } else { Target::Ui };
        }
        if self.covers.iter().any(|cover| contains(cover, x, y)) {
            return Target::Ui;
        }
        self.panes
            .iter()
            .rev()
            .find(|pane| !pane.fit && contains(&pane.rect, x, y) && self.views.contains_key(&pane.id) && self.only.as_ref().is_none_or(|only| *only == pane.id))
            .map_or(Target::Ui, |pane| Target::Page(pane.id.clone()))
    }

    /// How large a page is drawn, against its own size: less than 1 for one on a card in the brain view.
    pub fn drawn_at(&self, id: &str) -> f32 {
        let pane = self.panes.iter().find(|pane| pane.id == id && pane.fit);
        pane.and_then(|pane| pane.size.map(|size| scale(&pane.rect, size))).unwrap_or(1.0)
    }

    /// A place in the window, as the page that's there counts it.
    pub fn inside(&self, target: &Target, at: POINT) -> POINT {
        let Some(view) = self.view(target) else { return at };
        let by = if let Target::Page(id) = target { self.drawn_at(id) } else { 1.0 };
        within(&view.bounds, by, at)
    }
}

/// How much smaller a page of a size is drawn, to be as wide as its pane.
fn scale(rect: &RECT, size: (i32, i32)) -> f32 {
    if size.0 > 0 && rect.right > rect.left { ((rect.right - rect.left) as f32 / size.0 as f32).max(0.001) } else { 1.0 }
}

fn within(bounds: &RECT, by: f32, at: POINT) -> POINT {
    let part = |place: i32, from: i32| if by == 1.0 { place - from } else { ((place - from) as f32 / by).floor() as i32 };
    POINT { x: part(at.x, bounds.left), y: part(at.y, bounds.top) }
}

/// The window, for threads that aren't the window's own.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// What worker threads have asked the window's thread to run.
static FROM_WORKERS: Mutex<Vec<Box<dyn FnOnce() + Send>>> = Mutex::new(Vec::new());

/// Runs `task` on the window's thread. For a worker thread with a result to hand back.
pub fn from_worker(task: impl FnOnce() + Send + 'static) {
    if let Ok(mut tasks) = FROM_WORKERS.lock() {
        tasks.push(Box::new(task));
    }
    let hwnd = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APP_TASKS, WPARAM(0), LPARAM(0));
    }
}

/// Tells the interface something. Before it has loaded, the message waits.
pub fn emit(message: Value) {
    let text = message.to_string();
    let webview = app(|app| {
        if app.ui_ready {
            app.ui.as_ref().map(|ui| ui.webview.clone())
        } else {
            app.outbox.push(text.clone());
            None
        }
    });
    if let Some(webview) = webview {
        unsafe {
            let _ = webview.PostWebMessageAsJson(PCWSTR(wide(&text).as_ptr()));
        }
    }
}

pub fn create_window(dark: bool) -> windows::core::Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let colour = ground(dark);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: CreateSolidBrush(colorref(colour)),
            lpszClassName: private::class(),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            private::class(),
            PCWSTR(private::title().as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(instance),
            None,
        )?;
        app(|app| {
            app.hwnd = hwnd;
            app.dark = dark;
        });
        WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
        private::marked(hwnd);
        tint_frame(hwnd, dark);
        // One pixel of frame, so Windows still draws the window's shadow and rounds its corners.
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 1, cyBottomHeight: 0 });
        // The window's size changed in a way only WM_NCCALCSIZE can say.
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);

        let device: IDCompositionDesktopDevice = DCompositionCreateDevice2(None)?;
        let composition = device.CreateTargetForHwnd(hwnd, true)?;
        let root = device.CreateVisual()?;
        let pages = device.CreateVisual()?;
        root.AddVisual(&pages, false, None::<&IDCompositionVisual>)?;
        composition.SetRoot(&root)?;
        device.Commit()?;
        app(|app| {
            app.device = Some(device);
            app.composition = Some(composition);
            app.root = Some(root);
            app.pages = Some(pages);
        });
        Ok(hwnd)
    }
}

pub fn colorref(rgb: u32) -> COLORREF {
    COLORREF(((rgb & 0xff) << 16) | (rgb & 0xff00) | (rgb >> 16))
}

/// Makes the frame Windows draws (the border line, and the title bar it shows for a moment)
/// match the window.
pub fn tint_frame(hwnd: HWND, dark: bool) {
    unsafe {
        let on = windows::core::BOOL::from(dark);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as _, 4);
        let border = colorref(if dark { 0x2c2c2c } else { 0xd0d0d0 });
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
    }
}

/// Changes between the dark and the light window.
pub fn set_dark(dark: bool) {
    let hwnd = app(|app| {
        app.dark = dark;
        app.hwnd
    });
    unsafe {
        let brush = CreateSolidBrush(colorref(ground(dark)));
        let old = SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush.0 as isize);
        if old != 0 {
            let _ = DeleteObject(HGDIOBJ(old as _));
        }
        tint_frame(hwnd, dark);
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
    mini::set_dark(dark);
}

pub fn client(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rect);
    }
    rect
}

/// Tells everything on the screen that it can or can't be seen, when the window is covered or
/// uncovered. Which pages are in the window's panes stays as it was.
pub fn set_away(away: bool) {
    crate::sync::seen(!away);
    let controllers: Vec<_> = app(|app| {
        app.away = away;
        // One drawn out of sight for a moment goes on being drawn: `peek.rs` puts it back.
        let pages = app.views.iter().filter(|(id, view)| view.shown && !view.mini && !crate::peek::held(id)).map(|(_, view)| view);
        app.ui.iter().chain(pages).map(|view| view.controller.clone()).collect()
    });
    for controller in controllers {
        unsafe {
            let _ = controller.SetIsVisible(!away);
        }
    }
}

/// Puts every WebView2 where it belongs: the interface over the whole window, each page on the
/// screen in its pane, and the rest out of sight.
pub fn arrange() {
    struct Move {
        controller: ICoreWebView2Controller,
        visual: IDCompositionVisual2,
        bounds: Option<RECT>,
        /// Where the engine is to be told it is, when that has changed.
        place: Option<RECT>,
        show: Option<bool>,
        round: i32,
        /// Whether a larger page is cut to its pane, and whether that has changed.
        cut: (bool, bool),
        /// How large a page drawn to fit its pane is, and whether that or the fit has changed.
        fit: (Option<(i32, i32)>, bool),
        /// How solid it is, when that has changed.
        fade: Option<f32>,
        /// Whether to lift it over the interface, or put it back under.
        float: Option<bool>,
        /// Where it is now, moved or not.
        rect: RECT,
        /// Drawn out of sight for a moment: see `peek.rs`.
        held: bool,
    }
    let (moves, raise, device, pages, root) = app(|app| {
        let window = client(app.hwnd);
        let mut moves = Vec::new();
        if let Some(ui) = app.ui.as_mut() {
            let bounds = (ui.bounds != window).then_some(window);
            let show = (!ui.shown).then_some(true);
            ui.bounds = window;
            ui.shown = true;
            if bounds.is_some() || show.is_some() {
                moves.push(Move { controller: ui.controller.clone(), visual: ui.visual.clone(), bounds, place: bounds, show, round: 0, cut: (false, false), fit: (None, false), fade: None, float: None, rect: window, held: false });
            }
        }
        let panes = app.panes.clone();
        let stage = app.stage;
        for (id, view) in app.views.iter_mut().filter(|(_, view)| !view.mini) {
            let pane = panes.iter().find(|pane| &pane.id == id);
            let shown = pane.is_some();
            // A tab's page that has never had a place is the size of the page in front. Left
            // without one, the engine gives it a size of its own choosing, and the page is laid
            // out for that and then again for the real one when it's first shown.
            let unplaced = pane.is_none() && view.bounds == RECT::default() && stage != RECT::default() && !id.starts_with('~');
            let bounds = pane.map(|pane| pane.rect).or(unplaced.then_some(stage)).filter(|rect| *rect != view.bounds);
            let show = (shown != view.shown).then_some(shown);
            if let Some(bounds) = bounds {
                view.bounds = bounds;
            }
            // The page's own place: the pane's, or a larger one that the pane shows part of.
            let sized = |rect: &RECT| (rect.right - rect.left, rect.bottom - rect.top);
            let size = pane.and_then(|pane| pane.size);
            let place = pane
                .map(|pane| match size {
                    Some((w, h)) => RECT { left: pane.rect.left, top: pane.rect.top, right: pane.rect.left + w, bottom: pane.rect.top + h },
                    None => pane.rect,
                })
                .or(unplaced.then_some(stage));
            let place = place.filter(|place| if size.is_some() { sized(place) != sized(&view.placed) } else { *place != view.placed });
            if let Some(place) = place {
                view.placed = place;
            }
            let fit = size.filter(|size| pane.is_some_and(|pane| pane.fit) && size.0 > 0 && size.1 > 0);
            let refit = fit.is_some() != view.fitted || (fit.is_some() && bounds.is_some());
            view.fitted = fit.is_some();
            let held = crate::peek::held(id);
            // One drawn out of sight is wholly clear, which it mustn't stay once it's shown.
            let fade = Some(pane.map_or(1.0, |pane| pane.fade)).filter(|fade| *fade != view.fade || (held && show == Some(true)));
            view.fade = fade.unwrap_or(view.fade);
            let cut = fit.is_none() && size.is_some_and(|size| sized(&view.bounds) != size);
            let recut = (cut && bounds.is_some()) || cut != view.cut;
            view.cut = cut;
            view.shown = shown;
            let round = pane.map_or(0, |pane| pane.round);
            let over = round > 0 && !pane.is_some_and(|pane| pane.under);
            let float = (shown && over != view.floating).then_some(over);
            if let Some(float) = float {
                view.floating = float;
            }
            if bounds.is_some() || place.is_some() || show.is_some() || float.is_some() || recut || refit || fade.is_some() {
                moves.push(Move { controller: view.controller.clone(), visual: view.visual.clone(), bounds, place, show, round, cut: (cut, recut), fit: (fit, refit), fade, float, rect: view.bounds, held });
            }
        }
        // The panes say which page is in front: bring each forward in turn.
        let mut raise = Vec::new();
        let wanted: Vec<String> = panes.iter().filter(|pane| (pane.round == 0 || pane.under) && app.order.contains(&pane.id) && app.views.contains_key(&pane.id)).map(|pane| pane.id.clone()).collect();
        let tail: Vec<String> = app.order.iter().rev().take(wanted.len()).rev().cloned().collect();
        if wanted.len() > 1 && tail != wanted {
            for id in &wanted {
                app.order.retain(|other| other != id);
            }
            for id in wanted {
                if let Some(view) = app.views.get(&id) {
                    raise.push(view.visual.clone());
                }
                app.order.push(id);
            }
        }
        (moves, raise, app.device.clone(), app.pages.clone(), app.root.clone())
    });
    let away = app(|app| app.away);
    unsafe {
        // A page lifted over the interface hangs from the root, above the interface's visual.
        if let (Some(pages), Some(root)) = (&pages, &root) {
            for change in &moves {
                match change.float {
                    Some(true) => {
                        let _ = pages.RemoveVisual(&change.visual);
                        // In front of any that float already: a glance opens over another.
                        let _ = root.AddVisual(&change.visual, false, None::<&IDCompositionVisual>);
                    }
                    Some(false) => {
                        let _ = root.RemoveVisual(&change.visual);
                        let _ = change.visual.SetClip(None::<&IDCompositionClip>);
                        // Below no other, which puts it in front of them all.
                        let _ = pages.AddVisual(&change.visual, false, None::<&IDCompositionVisual>);
                    }
                    None => {}
                }
            }
        }
        for change in &moves {
            if let Some(place) = change.place {
                let _ = change.controller.SetBounds(place);
            }
            if let Some(bounds) = change.bounds {
                let _ = change.visual.SetOffsetX2(bounds.left as f32);
                let _ = change.visual.SetOffsetY2(bounds.top as f32);
            }
            if change.cut.1 {
                match device.as_ref().filter(|_| change.cut.0).and_then(|device| device.CreateRectangleClip().ok()) {
                    Some(clip) => {
                        let _ = clip.SetLeft2(0.0);
                        let _ = clip.SetTop2(0.0);
                        let _ = clip.SetRight2((change.rect.right - change.rect.left) as f32);
                        let _ = clip.SetBottom2((change.rect.bottom - change.rect.top) as f32);
                        let _ = change.visual.SetClip(&clip);
                    }
                    None => {
                        let _ = change.visual.SetClip(None::<&IDCompositionClip>);
                    }
                }
            }
            let (wide, high) = ((change.rect.right - change.rect.left) as f32, (change.rect.bottom - change.rect.top) as f32);
            let scale = change.fit.0.map_or(1.0, |size| (wide / size.0 as f32).max(0.001));
            if change.fit.1 {
                let _ = change.visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR);
                let _ = change.visual.SetTransform2(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 });
            }
            // One drawn out of sight keeps its clear look until it's shown.
            if let Some(fade) = change.fade.filter(|_| !change.held || change.show == Some(true)) {
                let group = device.as_ref().filter(|_| fade < 1.0).and_then(|device| device.CreateEffectGroup().ok());
                match group {
                    Some(group) => {
                        let _ = group.SetOpacity2(fade.max(0.0));
                        let _ = change.visual.SetEffect(&group);
                    }
                    None => {
                        let _ = change.visual.SetEffect(None::<&IDCompositionEffect>);
                    }
                }
            }
            // A floating page has its corners cut round, since nothing is drawn over them. The cut
            // is made in the page's own measure, before it's drawn smaller.
            if (change.bounds.is_some() || change.float.is_some() || change.fit.1 || change.cut.1)
                && let Some(device) = device.as_ref().filter(|_| change.round > 0)
            {
                round_to(device, &change.visual, (wide / scale, high / scale), change.round as f32 / scale);
            }
        }
        // Shown after it has moved, hidden whenever: a page never flashes up in its old place.
        for change in &moves {
            if let Some(show) = change.show {
                // With the window out of sight, a page that takes its place in it isn't seen yet.
                // One drawn out of sight goes on being drawn: `peek.rs` puts it back.
                let _ = change.controller.SetIsVisible((show && !away) || change.held);
            }
        }
        if let Some(pages) = &pages {
            // Each goes in front of all the others in turn. None is placed against another by
            // name: a page lifted over the interface isn't among these, and asking for a place
            // beside it fails, which used to lose the visual and every page made after it.
            for visual in &raise {
                let _ = pages.RemoveVisual(visual);
                let _ = pages.AddVisual(visual, false, None::<&IDCompositionVisual>);
            }
        }
        if let Some(device) = device {
            let _ = device.Commit();
        }
    }
    crate::rest::sync();
}

/// Cuts the corners of a view round. With `round` at 0 it's cut square.
pub fn round_off(device: &IDCompositionDesktopDevice, visual: &IDCompositionVisual2, bounds: RECT, round: i32) {
    round_to(device, visual, ((bounds.right - bounds.left) as f32, (bounds.bottom - bounds.top) as f32), round as f32);
}

fn round_to(device: &IDCompositionDesktopDevice, visual: &IDCompositionVisual2, (wide, high): (f32, f32), round: f32) {
    unsafe {
        let Ok(clip) = device.CreateRectangleClip() else { return };
        let _ = clip.SetLeft2(0.0);
        let _ = clip.SetTop2(0.0);
        let _ = clip.SetRight2(wide);
        let _ = clip.SetBottom2(high);
        let _ = clip.SetTopLeftRadiusX2(round);
        let _ = clip.SetTopLeftRadiusY2(round);
        let _ = clip.SetTopRightRadiusX2(round);
        let _ = clip.SetTopRightRadiusY2(round);
        let _ = clip.SetBottomLeftRadiusX2(round);
        let _ = clip.SetBottomLeftRadiusY2(round);
        let _ = clip.SetBottomRightRadiusX2(round);
        let _ = clip.SetBottomRightRadiusY2(round);
        let _ = visual.SetClip(&clip);
    }
}

/// Gives a WebView2 the keyboard.
pub fn focus(target: Target) {
    let controller = app(|app| {
        let controller = app.view(&target).map(|view| view.controller.clone());
        if controller.is_some() {
            app.focus = target;
        }
        controller
    });
    // Handing a page the keyboard can bring the whole window to the front, when Windows lets
    // this process do that. A test run never does it, unless the test is about the keyboard.
    if crate::util::quiet() && std::env::var_os("DRIFT_TEST_FOCUS").is_none() {
        return;
    }
    if let Some(controller) = controller {
        unsafe {
            let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }
}

/// A test run's window that finds itself in front steps back at once: the window that was in
/// front gets the keyboard again, and this one goes behind every other.
pub fn step_back(hwnd: HWND) {
    unsafe {
        if GetForegroundWindow() != hwnd {
            return;
        }
        // The one that was in front is now the first ordinary window under this one.
        let mut under = GetWindow(hwnd, GW_HWNDNEXT);
        let mut walked = 0;
        while let Ok(window) = under {
            walked += 1;
            if window.is_invalid() || walked > 500 {
                break;
            }
            let style = WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32);
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, size_of::<u32>() as u32);
            let mut size = RECT::default();
            let _ = GetWindowRect(window, &mut size);
            let ordinary = IsWindowVisible(window).as_bool()
                && !IsIconic(window).as_bool()
                && cloaked == 0
                && (style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED)).0 == 0
                && size.right > size.left
                && GetWindowThreadProcessId(window, None) != GetCurrentThreadId()
                && GetWindow(window, GW_OWNER).map_or(true, |owner| owner != hwnd);
            if ordinary {
                let _ = SetForegroundWindow(window);
                break;
            }
            under = GetWindow(window, GW_HWNDNEXT);
        }
        let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        log!("window: was in front, stepped back");
    }
}

/// Tells the interface how the window is: maximised, full screen, in front.
pub fn report_window() {
    let hwnd = app(|app| app.hwnd);
    let (maximised, active, fullscreen) = unsafe { (IsZoomed(hwnd).as_bool(), GetForegroundWindow() == hwnd, app(|app| app.restore.is_some())) };
    emit(json!({ "e": "window", "maximised": maximised, "active": active, "fullscreen": fullscreen }));
}

/// Takes the whole screen, or gives it back.
pub fn set_fullscreen(on: bool) {
    let hwnd = app(|app| app.hwnd);
    unsafe {
        if on {
            if app(|app| app.restore.is_some()) {
                return;
            }
            let style = WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32);
            let mut place = RECT::default();
            let _ = GetWindowRect(hwnd, &mut place);
            let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut monitor);
            app(|app| app.restore = Some((style, place)));
            SetWindowLongW(hwnd, GWL_STYLE, (style & !WS_OVERLAPPEDWINDOW).0 as i32);
            let area = monitor.rcMonitor;
            // A test run fills the screen from behind every other window, as it does everything.
            let (above, quietly) = if crate::util::quiet() { (HWND_BOTTOM, SWP_NOACTIVATE) } else { (HWND_TOP, SET_WINDOW_POS_FLAGS(0)) };
            let _ = SetWindowPos(hwnd, Some(above), area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER | quietly);
        } else if let Some((style, place)) = app(|app| app.restore.take()) {
            SetWindowLongW(hwnd, GWL_STYLE, style.0 as i32);
            // Back to the very place it had. A maximised window stays maximised all through full
            // screen, and Windows wouldn't hang its frame back over the screen's edge by itself.
            let _ = SetWindowPos(hwnd, None, place.left, place.top, place.right - place.left, place.bottom - place.top, SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE);
        }
    }
    report_window();
}

pub fn point(lparam: LPARAM) -> POINT {
    POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 }
}

/// Tells the interface that the page in use on its card is being used: it has the mouse, and the
/// interface sees nothing of it.
fn stirred() {
    thread_local! {
        static SAID: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    }
    if SAID.get().is_none_or(|said| said.elapsed().as_millis() > 400) {
        SAID.set(Some(std::time::Instant::now()));
        emit(json!({ "e": "stir" }));
    }
}

/// Hands a mouse message to the WebView2 it's meant for.
///
/// That's the one under the mouse, or while a button is held, the one it went down on. A
/// WebView2 the mouse has left is told so, or it would keep showing what was under the mouse.
pub fn on_mouse(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) {
    if crate::grab::mouse(hwnd, message, wparam, lparam) || crate::links::mouse(hwnd, message, wparam, lparam) {
        return;
    }
    if message == WM_MOUSELEAVE {
        let left = app(|app| {
            app.tracking = false;
            app.hover.take().and_then(|target| app.view(&target).map(|view| view.comp.clone()))
        });
        if let Some(comp) = left {
            unsafe {
                let _ = comp.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE, 0, POINT::default());
            }
        }
        return;
    }
    crate::rest::used();
    let mut at = point(lparam);
    let wheel = message == WM_MOUSEWHEEL || message == WM_MOUSEHWHEEL;
    if wheel {
        unsafe {
            let _ = ScreenToClient(hwnd, &mut at);
        }
    }
    let down = matches!(message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN);
    let up = matches!(message, WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP);
    const MK_CONTROL: usize = 0x0008;
    let (target, comp, inside, small, left, track, refocus) = app(|app| {
        let mut target = app.capture.clone().unwrap_or_else(|| app.at(at.x, at.y));
        // Over a page on a card, a pinch or the wheel with Ctrl zooms the canvas the card is on.
        if wheel && wparam.0 & MK_CONTROL != 0 && app.overlay && app.capture.is_none() {
            target = Target::Ui;
        }
        let left = match &app.hover {
            Some(old) if *old != target => app.view(old).map(|view| view.comp.clone()),
            _ => None,
        };
        app.hover = Some(target.clone());
        let track = !std::mem::replace(&mut app.tracking, true);
        let view = app.view(&target);
        let comp = view.map(|view| view.comp.clone());
        let inside = app.inside(&target, at);
        let small = matches!(&target, Target::Page(id) if app.drawn_at(id) != 1.0);
        let refocus = down && app.focus != target;
        if message == WM_RBUTTONUP {
            app.right_click = Some((target.clone(), at, std::time::Instant::now()));
        }
        if down && app.capture.is_none() {
            app.capture = Some(target.clone());
        }
        // What a page opens in a window of its own, such as a list to pick from, goes by where the engine
        // thinks the page is. For one drawn small that's told so as to be right where the mouse is.
        let place = if down && small { app.view_mut(&target).map(|view| {
            let (x, y) = (at.x - inside.x, at.y - inside.y);
            view.placed = RECT { left: x, top: y, right: x + view.placed.right - view.placed.left, bottom: y + view.placed.bottom - view.placed.top };
            (view.controller.clone(), view.placed)
        }) } else { None };
        (target, comp, inside, small.then_some(place), left, track, refocus)
    });
    if small.is_some() {
        stirred();
    }
    unsafe {
        if let Some(left) = left {
            let _ = left.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE, 0, POINT::default());
        }
        if track {
            let mut event = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut event);
        }
        if down && GetCapture() != hwnd {
            SetCapture(hwnd);
        }
        if refocus {
            focus(target.clone());
            if let Target::Page(id) = &target {
                emit(json!({ "e": "focus", "ui": false, "id": id }));
            }
        }
        let Some(comp) = comp else { return };
        if let Some(Some((controller, place))) = &small {
            let _ = controller.SetBounds(*place);
        }
        // A touchpad's fingers over a page may be a swipe or a pinch, which the page isn't told of.
        if wheel && small.is_none() && let Target::Page(id) = &target {
            let turned = ((wparam.0 >> 16) & 0xffff) as i16 as i32;
            if !crate::touchpad::wheel(id, message == WM_MOUSEHWHEEL, turned, wparam.0 & MK_CONTROL != 0, inside, None) {
                return;
            }
        }
        let data = match message {
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => ((wparam.0 >> 16) & 0xffff) as i16 as i32 as u32,
            WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK => ((wparam.0 >> 16) & 0xffff) as u32,
            _ => 0,
        };
        let keys = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS((wparam.0 & 0xffff) as i32);
        let _ = comp.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND(message as i32), keys, data, inside);
        // The last button has come up: the mouse is free again.
        // MK_LBUTTON, MK_RBUTTON, MK_MBUTTON and the two extra buttons.
        const BUTTONS: usize = 0x01 | 0x02 | 0x10 | 0x20 | 0x40;
        if up && wparam.0 & BUTTONS == 0 {
            app(|app| app.capture = None);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
    }
}

/// The part of the top edge a place is on, which the window is sized by: Windows only keeps the
/// other three once the title bar has gone.
pub fn top_edge(hwnd: HWND, at: POINT) -> Option<LRESULT> {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let edge = unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
    if at.y >= edge {
        return None;
    }
    let width = client(hwnd).right;
    let corner = edge * 2;
    let part = if at.x < corner {
        HTTOPLEFT
    } else if at.x >= width - corner {
        HTTOPRIGHT
    } else {
        HTTOP
    };
    Some(LRESULT(part as isize))
}

/// Answers `WM_NCCALCSIZE` for a window with no title bar: the client area is the whole window,
/// bar the edges it's sized by.
pub fn no_title_bar(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let sizes = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
        let top = sizes.rgrc[0].top;
        let result = DefWindowProcW(hwnd, WM_NCCALCSIZE, wparam, lparam);
        if result.0 != 0 {
            return result;
        }
        sizes.rgrc[0].top = top;
        // A maximised window hangs over the screen's edge by the width of its frame. In full
        // screen the main window is still maximised but has no frame, and sits right on the edge.
        if IsZoomed(hwnd).as_bool() && !app(|app| app.hwnd == hwnd && app.restore.is_some()) {
            let dpi = GetDpiForWindow(hwnd);
            sizes.rgrc[0].top += GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        }
        LRESULT(0)
    }
}

/// What part of the window a place is: an edge to size it by, the strip to drag it by, or
/// something to click.
fn hit_test(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        // The left, right and bottom edges are still Windows' own.
        let hit = DefWindowProcW(hwnd, WM_NCHITTEST, wparam, lparam);
        if hit.0 != HTCLIENT as isize {
            return hit;
        }
        let mut at = point(lparam);
        let _ = ScreenToClient(hwnd, &mut at);
        let full = app(|app| app.restore.is_some());
        if !IsZoomed(hwnd).as_bool() && !full {
            if let Some(edge) = top_edge(hwnd, at) {
                return edge;
            }
        }
        // The interface marks what the window is dragged by, in its style sheet.
        let regions = app(|app| if app.capture.is_none() && app.at(at.x, at.y) == Target::Ui { app.ui.as_ref().and_then(|ui| ui.comp.cast::<ICoreWebView2CompositionController4>().ok()) } else { None });
        if let Some(regions) = regions {
            let mut kind = COREWEBVIEW2_NON_CLIENT_REGION_KIND_CLIENT;
            if regions.GetNonClientRegionAtPoint(at, &mut kind).is_ok() && kind == COREWEBVIEW2_NON_CLIENT_REGION_KIND_CAPTION && !full {
                return LRESULT(HTCAPTION as isize);
            }
        }
        LRESULT(HTCLIENT as isize)
    }
}

extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_NCCALCSIZE if wparam.0 != 0 => no_title_bar(hwnd, wparam, lparam),
            WM_NCHITTEST => hit_test(hwnd, wparam, lparam),
            WM_INPUT => {
                crate::mice::heard(lparam);
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_SIZE => {
                arrange();
                report_window();
                crate::away::sized(wparam.0 == SIZE_MINIMIZED as usize);
                LRESULT(0)
            }
            // While the pages rest, the window holds their last picture.
            WM_ERASEBKGND if crate::away::kept() => LRESULT(1),
            // About to come back from the taskbar.
            WM_QUERYOPEN => {
                crate::away::returning();
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_WTSSESSION_CHANGE => {
                crate::away::session(wparam);
                crate::lock::session(wparam);
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_POWERBROADCAST => {
                crate::away::power(wparam, lparam);
                crate::lock::power(wparam);
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_MOVE | WM_MOVING => {
                // So a page's own pop-ups (a list, a tooltip) follow the window.
                let controllers: Vec<_> = app(|app| app.ui.iter().chain(app.views.values()).filter(|view| view.shown && !view.mini).map(|view| view.controller.clone()).collect());
                for controller in controllers {
                    let _ = controller.NotifyParentWindowPositionChanged();
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_GETMINMAXINFO => {
                let limits = &mut *(lparam.0 as *mut MINMAXINFO);
                let scale = GetDpiForWindow(hwnd) as i32;
                limits.ptMinTrackSize = POINT { x: 480 * scale / 96, y: 320 * scale / 96 };
                LRESULT(0)
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MBUTTONDBLCLK | WM_XBUTTONDOWN
            | WM_XBUTTONUP | WM_XBUTTONDBLCLK | WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_MOUSELEAVE => {
                on_mouse(hwnd, message, wparam, lparam);
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                app(|app| app.capture = None);
                crate::grab::lost();
                LRESULT(0)
            }
            WM_SETCURSOR if (lparam.0 & 0xffff) as u32 == HTCLIENT => {
                let cursor = app(|app| app.hover.clone().and_then(|target| app.view(&target).map(|view| view.cursor)));
                match cursor.filter(|cursor| !cursor.is_invalid()) {
                    Some(cursor) => {
                        SetCursor(Some(cursor));
                        LRESULT(1)
                    }
                    None => DefWindowProcW(hwnd, message, wparam, lparam),
                }
            }
            WM_SETFOCUS => {
                let target = app(|app| app.focus.clone());
                focus(target);
                LRESULT(0)
            }
            WM_ACTIVATE => {
                if crate::util::quiet() && (wparam.0 & 0xffff) != 0 {
                    later(move || step_back(hwnd));
                }
                crate::away::activated((wparam.0 & 0xffff) != 0);
                if (wparam.0 & 0xffff) != 0 {
                    crate::rest::used();
                    crate::sync::front();
                }
                later(report_window);
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            // Windows went dark or light, among much else this is sent for.
            WM_SETTINGCHANGE => {
                later(|| emit(json!({ "e": "system", "dark": crate::system_dark() })));
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_DPICHANGED => {
                let to = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, to.left, to.top, to.right - to.left, to.bottom - to.top, SWP_NOZORDER | SWP_NOACTIVATE);
                LRESULT(0)
            }
            WM_APP_TASKS => {
                let tasks = app(|app| std::mem::take(&mut app.tasks));
                for task in tasks {
                    task();
                }
                let tasks = FROM_WORKERS.lock().map(|mut tasks| std::mem::take(&mut *tasks)).unwrap_or_default();
                for task in tasks {
                    task();
                }
                LRESULT(0)
            }
            WM_COPYDATA => {
                let data = &*(lparam.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT);
                if data.dwData == COPY_OPEN && !data.lpData.is_null() {
                    let text = String::from_utf16_lossy(std::slice::from_raw_parts(data.lpData as *const u16, data.cbData as usize / 2));
                    later(move || bridge::open_from_outside(&text));
                }
                LRESULT(1)
            }
            WM_APP_QUIT => {
                app(|app| app.replacing = true);
                later(|| bridge::quit());
                LRESULT(1)
            }
            WM_CLOSE => {
                bridge::quit();
                LRESULT(0)
            }
            WM_DESTROY => {
                log!("window destroyed");
                mini::close_all();
                view::close_all();
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_on_a_small_page_is_where_the_page_has_it() {
        let card = RECT { left: 100, top: 50, right: 900, bottom: 500 };
        let by = scale(&card, (1600, 900));
        assert_eq!(by, 0.5);
        assert_eq!(within(&card, by, POINT { x: 100, y: 50 }), POINT { x: 0, y: 0 });
        assert_eq!(within(&card, by, POINT { x: 500, y: 275 }), POINT { x: 800, y: 450 });
        // Dragged off its edge, it's still counted from the same corner.
        assert_eq!(within(&card, by, POINT { x: 99, y: 49 }), POINT { x: -2, y: -2 });
        assert_eq!(within(&card, 1.0, POINT { x: 101, y: 52 }), POINT { x: 1, y: 2 });
        assert_eq!(scale(&card, (0, 0)), 1.0);
    }
}
