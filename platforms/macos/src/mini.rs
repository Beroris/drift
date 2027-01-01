//! Mini windows: the small window a website gets when it asks for one of its own.
//!
//! A sign-in pop-up, a player popped out of its page, a link opened with Shift held. Drift has one
//! full window, so these open in a small one with the page, where it is, and a way to make it a
//! tab.
//!
//! Two web views are in each. The page is an ordinary one, kept with the tabs' in
//! [`crate::app::App::views`] and set up the same way, so it can be moved to the main window as it
//! is. Under it, as large as the window, is the frame: a page of the interface's own, which the
//! interface opens with `window.open`, so it runs in the process the interface already has. The
//! window's three buttons are the Mac's, in the frame's bar.

use crate::app::{app, emit, later};
use crate::layout::Rect;
use crate::util::{self, ns};
use crate::web::{self, SITE, WebView};
use crate::{ext, window};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSBackingStoreType, NSScreen, NSView, NSWindow, NSWindowDelegate, NSWindowOrderingMode, NSWindowStyleMask, NSWindowTabbingMode, NSWindowTitleVisibility};
use objc2_foundation::{NSNotification, NSObject, NSPoint, NSRect, NSSize};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWindowFeatures};
use serde_json::{Value, json};
use std::cell::RefCell;

/// The height of the bar, and the margin round the rest of the page. The frame's style sheet has
/// the same numbers (`ui/chrome/mini.css`).
const BAR: f64 = 40.0;
const GAP: f64 = 6.0;
const ROUND: f64 = 9.0;
/// The page's size when the website doesn't say, and the least a window may be.
const USUAL: (f64, f64) = (520.0, 640.0);
const LEAST: (f64, f64) = (300.0, 200.0);

struct Mini {
    window: Retained<NSWindow>,
    /// The page in it, by the name a tab would have.
    id: String,
    /// The page that asked for it.
    opener: String,
    frame: Option<Retained<WebView>>,
    /// The page extensions were told was in front before this window was.
    before: Option<Option<String>>,
}

thread_local! {
    static MINIS: RefCell<Vec<Mini>> = const { RefCell::new(Vec::new()) };
    static DELEGATE: RefCell<Option<Retained<Keeper>>> = const { RefCell::new(None) };
}

/// As [`app`]: keep it short, and never call WebKit or AppKit from inside.
fn minis<T>(act: impl FnOnce(&mut Vec<Mini>) -> T) -> T {
    MINIS.with(|minis| act(&mut minis.borrow_mut()))
}

define_class!(
    /// Hears from the mini windows.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftMiniKeeper"]
    struct Keeper;

    unsafe impl NSObjectProtocol for Keeper {}

    unsafe impl NSWindowDelegate for Keeper {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, sender: &NSWindow) -> bool {
            if let Some(id) = page_in(sender) {
                later(move || web::close(&id));
            }
            false
        }

        #[unsafe(method(windowDidResize:))]
        fn did_resize(&self, notification: &NSNotification) {
            let Some(id) = named(notification) else { return };
            arrange(&id);
            let maximised = window_of(&id).is_some_and(|window| window.isZoomed());
            later(move || emit(json!({ "e": "mini", "id": id, "maximised": maximised })));
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, notification: &NSNotification) {
            if let Some(id) = named(notification) {
                activated(&id, true);
            }
        }

        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, notification: &NSNotification) {
            if let Some(id) = named(notification) {
                activated(&id, false);
            }
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn did_exit_full_screen(&self, notification: &NSNotification) {
            if let Some(id) = named(notification) {
                arrange(&id);
            }
        }
    }
);

fn keeper(mtm: MainThreadMarker) -> Retained<Keeper> {
    DELEGATE.with(|kept| kept.borrow_mut().get_or_insert_with(|| unsafe { msg_send![Keeper::alloc(mtm), init] }).clone())
}

fn named(notification: &NSNotification) -> Option<String> {
    let window = notification.object()?.downcast::<NSWindow>().ok()?;
    page_in(&window)
}

/// The page in a window, if it's a mini one.
pub fn page_in(window: &NSWindow) -> Option<String> {
    minis(|minis| minis.iter().find(|mini| std::ptr::eq(Retained::as_ptr(&mini.window), window)).map(|mini| mini.id.clone()))
}

/// The mini window a page is in, if it's in one.
pub fn window_of(id: &str) -> Option<Retained<NSWindow>> {
    minis(|minis| minis.iter().find(|mini| mini.id == id).map(|mini| mini.window.clone()))
}

/// The page whose window a web view is the frame of.
pub fn framed_by(web: &WKWebView) -> Option<String> {
    minis(|minis| minis.iter().find(|mini| mini.frame.as_ref().is_some_and(|frame| std::ptr::eq(Retained::as_ptr(frame).cast::<WKWebView>(), web))).map(|mini| mini.id.clone()))
}

/// The frame round a mini window's page, for the test door.
pub fn frame_of(id: &str) -> Option<Retained<WebView>> {
    minis(|minis| minis.iter().find(|mini| mini.id == id).and_then(|mini| mini.frame.clone()))
}

/// The pages in mini windows.
pub fn pages() -> Vec<String> {
    minis(|minis| minis.iter().map(|mini| mini.id.clone()).collect())
}

/// Whether a page has a mini window of its making open. It's kept loaded while it has.
pub fn opened_by(id: &str) -> bool {
    minis(|minis| minis.iter().any(|mini| mini.opener == id))
}

/// What a website asked its window to be like.
#[derive(Default)]
pub struct Shape {
    size: (Option<f64>, Option<f64>),
    at: Option<(f64, f64)>,
}

/// Whether a request for a new window should get a mini one rather than a tab: the website asked
/// for a window by giving it a size, a place or no toolbar, or Shift was held on a link. One
/// nobody clicked for gets a tab, as ever.
pub fn wanted(features: &WKWindowFeatures, by_user: bool, shift: bool) -> Option<Shape> {
    if !by_user {
        return None;
    }
    let (w, h, x, y, bar) = unsafe { (features.width(), features.height(), features.x(), features.y(), features.toolbarsVisibility()) };
    let size = (w.map(|w| w.doubleValue()), h.map(|h| h.doubleValue()));
    let at = x.zip(y).map(|(x, y)| (x.doubleValue(), y.doubleValue()));
    let bare = bar.is_some_and(|bar| !bar.boolValue());
    (size.0.is_some() || size.1.is_some() || at.is_some() || bare || shift).then_some(Shape { size, at })
}

/// Makes a mini window for the page `id`, out of sight until `mini.show` is asked for, and tells
/// the interface. The page's view is made next, by whoever called, and comes by [`fill`].
pub fn open(id: &str, opener: &str, shape: &Shape, mtm: MainThreadMarker) {
    let from = window_of(opener).or_else(|| app(|app| app.window.clone()));
    // What isn't said, or is said as nothing, is as usual.
    let said = |size: Option<f64>, usual: f64| size.filter(|size| *size > 0.0 && size.is_finite()).unwrap_or(usual).min(10_000.0);
    let (w, h) = (said(shape.size.0, USUAL.0) + 2.0 * GAP, said(shape.size.1, USUAL.1) + BAR + GAP);
    let room = from.as_ref().and_then(|window| window.screen()).or_else(|| NSScreen::mainScreen(mtm)).map_or(NSRect::new(NSPoint::ZERO, NSSize::new(1440.0, 900.0)), |screen| screen.visibleFrame());
    let (w, h) = (w.max(LEAST.0).min(room.size.width), h.max(LEAST.1).min(room.size.height));
    let (x, y) = match shape.at {
        Some((x, y)) => {
            // A page counts from the top of the first screen, and AppKit from its bottom.
            let tall = NSScreen::screens(mtm).firstObject().map_or(900.0, |screen| screen.frame().size.height);
            (x, tall - y - h)
        }
        None => {
            let over = from.as_ref().map_or(room, |window| window.frame());
            (over.origin.x + (over.size.width - w) / 2.0, over.origin.y + (over.size.height - h) / 2.0)
        }
    };
    let x = x.min(room.origin.x + room.size.width - w).max(room.origin.x);
    let y = y.min(room.origin.y + room.size.height - h).max(room.origin.y);
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable | NSWindowStyleMask::FullSizeContentView;
    let window = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)), style, NSBackingStoreType::Buffered, false) };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&ns("Drift"));
    window.setTitlebarAppearsTransparent(true);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTabbingMode(NSWindowTabbingMode::Disallowed);
    window.setMinSize(NSSize::new(LEAST.0, LEAST.1));
    window::set_dark_window(&window, app(|app| app.dark));
    window.setDelegate(Some(ProtocolObject::from_ref(&*keeper(mtm))));
    minis(|minis| minis.push(Mini { window, id: id.to_string(), opener: opener.to_string(), frame: None, before: None }));
}

/// The page's view has been made, among the tabs': it goes to its own window.
pub fn fill(id: &str) {
    let Some(page) = app(|app| {
        app.order.retain(|other| other != id);
        let view = app.views.get_mut(id)?;
        view.mini = true;
        view.shown = true;
        Some(view.web.clone())
    }) else {
        return;
    };
    let Some(content) = window_of(id).and_then(|window| window.contentView()) else { return };
    let view: &NSView = &page;
    view.removeFromSuperview();
    content.addSubview(view);
    round(view, ROUND);
    view.setHidden(false);
    arrange(id);
}

fn round(view: &NSView, round: f64) {
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        unsafe {
            let _: () = msg_send![&*layer, setCornerRadius: round];
            let _: () = msg_send![&*layer, setMasksToBounds: round > 0.0];
        }
    }
}

/// The interface opens the frame of a mini window at `address`: makes the view for it.
pub fn dress(address: &str, config: &WKWebViewConfiguration, mtm: MainThreadMarker) -> Option<Retained<WKWebView>> {
    let id = address.strip_prefix(SITE)?.strip_prefix("chrome/mini.html#")?.to_string();
    let content = window_of(&id)?.contentView()?;
    let frame = web::create_frame(config, mtm);
    let old = minis(|minis| minis.iter_mut().find(|mini| mini.id == id).map(|mini| mini.frame.replace(frame.clone()))).flatten();
    if let Some(old) = old {
        // The interface started afresh and has opened its frames again.
        drop_frame(&old);
    }
    content.addSubview_positioned_relativeTo(&frame, NSWindowOrderingMode::Below, None);
    arrange(&id);
    Some(Retained::into_super(frame))
}

fn drop_frame(frame: &WebView) {
    unsafe {
        frame.setNavigationDelegate(None);
        frame.setUIDelegate(None);
        let _: () = msg_send![&**frame, _close];
    }
    let view: &NSView = frame;
    view.removeFromSuperview();
}

/// Puts the frame, the page and the window's buttons where they belong.
fn arrange(id: &str) {
    let Some((window, frame)) = minis(|minis| minis.iter().find(|mini| mini.id == id).map(|mini| (mini.window.clone(), mini.frame.clone()))) else { return };
    let Some(content) = window.contentView() else { return };
    let size = content.bounds().size;
    if let Some(frame) = frame {
        let view: &NSView = &frame;
        view.setFrame(NSRect::new(NSPoint::ZERO, size));
    }
    // AppKit counts from the bottom here.
    let page = Rect { x: GAP, y: GAP, w: (size.width - 2.0 * GAP).max(1.0), h: (size.height - BAR - GAP).max(1.0) };
    if let Some(web) = app(|app| {
        let view = app.views.get_mut(id)?;
        view.bounds = page;
        Some(view.web.clone())
    }) {
        let view: &NSView = &web;
        view.setFrame(NSRect::new(NSPoint::new(page.x, page.y), NSSize::new(page.w, page.h)));
    }
    window::place_buttons(&window, 13.0, BAR / 2.0);
}

/// Puts a mini window on the screen, in front, with the keyboard in its page.
fn show(id: &str) {
    let Some(window) = window_of(id).filter(|window| !window.isVisible()) else { return };
    // A test run's stays behind every other window and never takes the keyboard.
    if util::quiet() {
        window.orderBack(None);
    } else {
        window.makeKeyAndOrderFront(None);
    }
    if let Some(page) = web::web(id) {
        let view: &NSView = &page;
        window.makeFirstResponder(Some(view));
    }
    arrange(id);
}

/// Takes a mini window apart. Its page is left to whoever called.
fn dismantle(id: &str) {
    let Some(mini) = minis(|minis| minis.iter().position(|mini| mini.id == id).map(|at| minis.remove(at))) else { return };
    if let Some(before) = mini.before {
        ext::set_front(before);
    }
    if let Some(frame) = &mini.frame {
        drop_frame(frame);
    }
    mini.window.setDelegate(None);
    mini.window.orderOut(None);
    mini.window.close();
}

/// The page `id` has been closed, and its window goes with it, if it has one.
pub fn closed(id: &str) {
    if window_of(id).is_some() {
        dismantle(id);
        emit(json!({ "e": "mini", "id": id, "closed": true }));
    }
}

/// Moves the page of a mini window to the main window, as it is, where the interface then lists it
/// as a tab. False if there's no such page.
fn keep(id: &str) -> bool {
    let (Some(content), Some(page), Some(_)) = (window::content_view(), web::web(id), window_of(id)) else { return false };
    let view: &NSView = &page;
    view.setHidden(true);
    view.removeFromSuperview();
    round(view, 0.0);
    match app(|app| app.ui.as_ref().map(|ui| ui.web.clone())) {
        Some(ui) => content.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Below, Some(&ui)),
        None => content.addSubview(view),
    }
    app(|app| {
        if let Some(view) = app.views.get_mut(id) {
            view.mini = false;
            view.shown = false;
            view.bounds = Rect::default();
        }
        app.order.push(id.to_string());
    });
    dismantle(id);
    crate::host::bring_back();
    true
}

/// Every mini window there is, for an interface that has started afresh.
pub fn tell() {
    let open: Vec<(String, String)> = minis(|minis| minis.iter().map(|mini| (mini.id.clone(), mini.opener.clone())).collect());
    for (id, opener) in open {
        let Some(page) = web::web(&id) else { continue };
        let (url, title) = (crate::pages::arrived_at(&id, &page), unsafe { page.title() }.map(|title| title.to_string()).unwrap_or_default());
        emit(json!({ "e": "mini", "id": id, "opener": opener, "url": url, "title": title, "opened": true, "there": true, "had": crate::agents::had(&id) }));
    }
}

/// Closes them all, as the main window goes.
pub fn close_all() {
    for id in minis(|minis| minis.iter().map(|mini| mini.id.clone()).collect::<Vec<_>>()) {
        web::close(&id);
        dismantle(&id);
    }
}

/// Drift has gone dark or light.
pub fn set_dark(dark: bool) {
    for window in minis(|minis| minis.iter().map(|mini| mini.window.clone()).collect::<Vec<_>>()) {
        window::set_dark_window(&window, dark);
    }
}

/// The shortcuts of Drift's own that mean something in a mini window. The interface does what
/// they stand for, as it does for a tab.
const KEYS: &[&str] = &["ctrl+w", "ctrl+f4", "ctrl+shift+c", "ctrl+t", "ctrl+n", "ctrl+o"];

/// A shortcut pressed, or picked from the menu bar, while the mini window of the page `id` is in
/// front. The ones about a page are for this one, not the tab behind.
pub fn key(id: &str, name: &str) {
    if KEYS.contains(&name) {
        return emit(json!({ "e": "mini", "id": id, "key": name }));
    }
    let Some(page) = web::web(id) else { return };
    unsafe {
        match name {
            "alt+left" => drop(page.goBack()),
            "alt+right" => drop(page.goForward()),
            "ctrl+r" => drop(page.reload()),
            "ctrl+p" => web::print(id),
            "ctrl+=" => web::step_zoom(id, 1),
            "ctrl+-" => web::step_zoom(id, -1),
            "ctrl+0" => web::set_zoom(id, 1.0),
            "ctrl+shift+i" => web::inspect(&page),
            _ => {}
        }
    }
}

/// Does what the interface asks of a mini window. Gives back an answer if there's one to give.
pub fn command(name: &str, id: &str, message: &Value) -> Value {
    let window = window_of(id);
    match (name, window) {
        ("mini.show", _) => show(id),
        ("mini.title", Some(window)) => {
            let title = message.get("title").and_then(Value::as_str).unwrap_or("");
            window.setTitle(&ns(if title.is_empty() { "Drift" } else { title }));
        }
        ("mini.min", Some(window)) => window.miniaturize(None),
        ("mini.max" | "mini.zoom", Some(window)) => window.zoom(None),
        ("mini.full", Some(window)) => window.toggleFullScreen(None),
        ("mini.drag", Some(window)) => {
            let pressed = app(|app| app.pressed.clone());
            let held = objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 1;
            if let (Some(pressed), true) = (pressed, held) {
                window.performWindowDragWithEvent(&pressed);
            }
        }
        ("mini.keep", _) => return json!(keep(id)),
        _ => {}
    }
    Value::Null
}

/// What a frame itself may ask: only for its own window to move.
pub fn asked(id: &str, said: &Value) {
    let name = said.get("c").and_then(Value::as_str).unwrap_or("");
    if name == "mini.drag" || name == "mini.zoom" {
        command(name, id, said);
    }
}

/// The window has come to the front, or left it. Extensions that ask which page is in front are
/// told of this one for as long as it is.
fn activated(id: &str, active: bool) {
    let Some(before) = minis(|minis| minis.iter_mut().find(|mini| mini.id == id).map(|mini| mini.before.take())) else { return };
    if active {
        let front = before.unwrap_or_else(|| app(|app| app.front.clone()));
        minis(|minis| {
            if let Some(mini) = minis.iter_mut().find(|mini| mini.id == id) {
                mini.before = Some(front);
            }
        });
        let name = id.to_string();
        later(move || {
            if window_of(&name).is_some() {
                ext::set_front(Some(name));
            }
        });
    } else if let Some(front) = before {
        later(move || ext::set_front(front));
    }
    let id = id.to_string();
    later(move || emit(json!({ "e": "mini", "id": id, "active": active })));
}
