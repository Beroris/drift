//! The window: one NSWindow with no title bar to speak of, its three buttons moved into the
//! interface's top row, and a content view that hands each click to the view it belongs to.

use crate::app::{App, app, emit, report_window};
use crate::layout::{Rect, Target};
use crate::util;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAppearanceCustomization, NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBackingStoreType, NSColor, NSEvent, NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindow, NSWindowButton, NSWindowStyleMask, NSWindowTabbingMode, NSWindowTitleVisibility};
use objc2_foundation::{NSComparisonResult, NSNumber, NSPoint, NSRect, NSSize};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;

/// The colour behind the interface, until it has drawn and wherever it leaves a gap.
pub const DARK: f64 = 0x1b as f64 / 255.0;
pub const LIGHT: f64 = 0xf3 as f64 / 255.0;

define_class!(
    /// The window's content: flipped, so a point is measured from the top left as the interface
    /// measures it, and the judge of which view a click is for.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftContentView"]
    pub struct ContentView;

    impl ContentView {
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            MOUSE.set(Some(self.convertPoint_fromView(event.locationInWindow(), None)));
            heed(Some(event));
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            MOUSE.set(None);
            heed(None);
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// The view a click at `point` (in the superview's coordinates) goes to: the page showing
        /// there, or the interface, by the rules in layout.rs.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            let inside = self.convertPoint_fromView(point, unsafe { self.superview() }.as_deref());
            let bounds = self.bounds();
            let outside = inside.x < 0.0 || inside.y < 0.0 || inside.x >= bounds.size.width || inside.y >= bounds.size.height;
            if outside { None } else { hit(self, inside) }
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&objc2_app_kit::NSEvent>) -> bool {
            true
        }
    }
);

/// What gets a click at `inside` (in the content view's points): one of the web views, or
/// whatever inside it the web view says.
fn hit(content: &ContentView, inside: NSPoint) -> Option<Retained<NSView>> {
    let (target, web, ui) = app(|app| {
        let target = app.at(inside.x, inside.y);
        let web = app.view(&target).filter(|view| view.shown || target == Target::Ui).map(|view| view.web.clone());
        (target, web, app.ui.as_ref().map(|ui| ui.web.clone()))
    });
    let _ = target;
    // Subviews Drift didn't put there (such as a web view's own full screen placeholder) are
    // asked first.
    for view in content.subviews().to_vec().into_iter().rev() {
        let ours = app(|app| is_ours(app, &view));
        if !ours && !view.isHidden()
            && let Some(found) = view.hitTest(inside) {
                return Some(found);
            }
    }
    let chosen = web.or(ui)?;
    let view: &NSView = &chosen;
    view.hitTest(inside).or_else(|| Some(Retained::from(view)))
}

fn is_ours(app: &App, view: &NSView) -> bool {
    let pointer = view as *const NSView;
    app.ui.iter().chain(app.views.values()).any(|each| std::ptr::eq(Retained::as_ptr(&each.web).cast::<NSView>(), pointer))
}

impl ContentView {
    pub fn new(mtm: MainThreadMarker) -> Retained<ContentView> {
        let this: Retained<ContentView> = unsafe { msg_send![ContentView::alloc(mtm), init] };
        let wanted = NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), NSRect::ZERO, wanted, Some(&this), None) };
        this.addTrackingArea(&area);
        this
    }
}

thread_local! {
    /// Where the mouse last was in the window, from the top left, or None if it left.
    static MOUSE: Cell<Option<NSPoint>> = const { Cell::new(None) };
}

/// Has only the page under the mouse hear of it, of those that are drawn on cards. The rest lie
/// over one another at their full size as far as WebKit knows, and each would light up its links
/// and change the cursor. `event` is the move that may have brought it there.
fn heed(event: Option<&NSEvent>) {
    let mouse = MOUSE.get();
    let cards: Vec<(Retained<crate::web::WebView>, bool)> = app(|app| {
        let over = mouse.map(|at| app.at(at.x, at.y));
        let drawn = app.views.iter().filter(|(_, view)| view.web.ivars().drawn.get().is_some());
        drawn.map(|(id, view)| (view.web.clone(), matches!(&over, Some(Target::Page(page)) if page == id))).collect()
    });
    for (web, on) in cards {
        if web.hear(on) && on && let Some(event) = event {
            web.moved(event);
        }
    }
}

/// Makes the window, hidden, where it was last time.
pub fn create(mtm: MainThreadMarker, dark: bool) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable | NSWindowStyleMask::FullSizeContentView;
    let frame = initial_frame(mtm);
    let window = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, style, NSBackingStoreType::Buffered, false) };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&util::ns(crate::private::title()));
    window.setTitlebarAppearsTransparent(true);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTabbingMode(NSWindowTabbingMode::Disallowed);
    window.setMinSize(NSSize::new(480.0, 320.0));
    window.setContentView(Some(&ContentView::new(mtm)));
    set_dark_window(&window, dark);
    app(|app| {
        app.window = Some(window.clone());
        app.dark = dark;
    });
    window
}

/// Where the window was last time if that's still on a screen, or most of the screen, in the
/// middle of it.
fn initial_frame(mtm: MainThreadMarker) -> NSRect {
    let saved = crate::bridge::stored("window");
    let number = |name: &str| saved.get(name).and_then(Value::as_f64).unwrap_or(0.0);
    let screens = objc2_app_kit::NSScreen::screens(mtm);
    let (w, h) = (number("w"), number("h"));
    if w >= 480.0 && h >= 320.0 {
        let rect = NSRect::new(NSPoint::new(number("x"), number("y")), NSSize::new(w, h));
        // At least a corner of it has to be on some screen.
        let seen = screens.iter().any(|screen| {
            let area = screen.visibleFrame();
            rect.origin.x + 100.0 < area.origin.x + area.size.width && rect.origin.x + rect.size.width - 100.0 > area.origin.x && rect.origin.y + 40.0 < area.origin.y + area.size.height && rect.origin.y + rect.size.height > area.origin.y
        });
        if seen {
            return rect;
        }
    }
    let area = objc2_app_kit::NSScreen::mainScreen(mtm).map(|screen| screen.visibleFrame()).unwrap_or(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0)));
    let (w, h) = ((area.size.width * 0.8).round().max(480.0), (area.size.height * 0.85).round().max(320.0));
    NSRect::new(NSPoint::new(area.origin.x + (area.size.width - w) / 2.0, area.origin.y + (area.size.height - h) / 2.0), NSSize::new(w, h))
}

/// Remembers where the window is, for next time.
pub fn save_frame() {
    let Some(window) = app(|app| app.window.clone()) else { return };
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return;
    }
    let frame = window.frame();
    crate::bridge::save("window", &json!({ "x": frame.origin.x, "y": frame.origin.y, "w": frame.size.width, "h": frame.size.height }));
}

/// The window's colour and its frame's (the buttons, any sheet) match the interface.
pub fn set_dark_window(window: &NSWindow, dark: bool) {
    let grey = if dark { DARK } else { LIGHT };
    window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(grey, grey, grey, 1.0)));
    let name = unsafe { if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } };
    window.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
}

pub fn set_dark(dark: bool) {
    let Some(window) = app(|app| {
        app.dark = dark;
        app.window.clone()
    }) else {
        return;
    };
    set_dark_window(&window, dark);
}

/// Whether macOS is set to dark.
pub fn system_dark(mtm: MainThreadMarker) -> bool {
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let appearance = app.effectiveAppearance();
    let choices = unsafe { [NSAppearanceNameAqua, NSAppearanceNameDarkAqua] };
    let names = objc2_foundation::NSArray::from_slice(&choices);
    appearance.bestMatchFromAppearancesWithNames(&names).is_some_and(|name| &*name == unsafe { NSAppearanceNameDarkAqua })
}

/// Puts a window's three buttons at `x` from its left, centred on `middle` from its top.
pub fn place_buttons(window: &NSWindow, x: f64, middle: f64) {
    // Making the bar taller has AppKit put the buttons back where it likes them, during the first
    // pass, so there's a second.
    move_buttons(window, x, middle);
    move_buttons(window, x, middle);
}

fn move_buttons(window: &NSWindow, x: f64, middle: f64) {
    let buttons: Vec<_> = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton].into_iter().filter_map(|kind| window.standardWindowButton(kind)).collect();
    if buttons.len() < 3 || window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return;
    }
    // The buttons sit in a bar of their own, which is made tall enough for them to be centred.
    let Some(container) = (unsafe { buttons[0].superview().and_then(|bar| bar.superview()) }) else { return };
    let size = buttons[0].frame().size;
    let height = (middle * 2.0).max(size.height);
    let mut frame = container.frame();
    frame.size.height = height;
    frame.origin.y = window.frame().size.height - height;
    container.setFrame(frame);
    let gap = (buttons[1].frame().origin.x - buttons[0].frame().origin.x).max(size.width + 4.0);
    for (index, button) in buttons.iter().enumerate() {
        button.setHidden(false);
        button.setFrameOrigin(NSPoint::new(x + gap * index as f64, ((height - size.height) / 2.0).round()));
    }
}

/// Puts the window's three buttons in the interface's top row: at its left end, centred on its
/// middle. None hides them, as when the sidebar is tucked away.
pub fn place_lights() {
    let (window, lights) = app(|app| (app.window.clone(), app.layout.lights));
    let Some(window) = window else { return };
    let buttons: Vec<_> = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton].into_iter().filter_map(|kind| window.standardWindowButton(kind)).collect();
    if buttons.len() < 3 || window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        // In full screen the buttons are macOS's, in the bar that slides down from the top.
        for button in &buttons {
            button.setHidden(false);
        }
        return;
    }
    let Some((x, middle)) = lights else {
        for button in &buttons {
            button.setHidden(true);
        }
        return;
    };
    place_buttons(&window, x, middle);
}

/// The order the views go in, from the back: pages that don't float, the pages in front last,
/// then the interface, then pages that float over it.
fn wanted_order(app: &App) -> Vec<usize> {
    let pointer = |view: &crate::app::View| Retained::as_ptr(&view.web) as usize;
    let mut order: Vec<usize> = app.order.iter().filter_map(|id| app.views.get(id)).filter(|view| !view.floating).map(pointer).collect();
    // Views that aren't tabs (extension pop-ups) and haven't a place in the order go just under
    // the interface, unless they float.
    for (id, view) in app.views.iter().filter(|(_, view)| !view.mini) {
        if !app.order.contains(id) && !view.floating {
            order.push(pointer(view));
        }
    }
    if let Some(ui) = app.ui.as_ref() {
        order.push(pointer(ui));
    }
    // Floating pages in the order the interface listed them, the last on top.
    for pane in &app.layout.panes {
        if let Some(view) = app.views.get(&pane.id).filter(|view| view.floating) {
            order.push(pointer(view));
        }
    }
    order
}

unsafe extern "C-unwind" fn by_rank(a: NonNull<NSView>, b: NonNull<NSView>, ranks: *mut c_void) -> NSComparisonResult {
    let ranks = unsafe { &*(ranks as *const HashMap<usize, usize>) };
    // Views Drift didn't put there keep to the front.
    let rank = |view: NonNull<NSView>| ranks.get(&(view.as_ptr() as usize)).copied().unwrap_or(usize::MAX);
    rank(a).cmp(&rank(b)).into()
}

/// Puts every web view where it belongs: the interface over the whole window, each page in its
/// pane, and the rest out of sight.
pub fn arrange() {
    struct Move {
        web: Retained<crate::web::WebView>,
        bounds: Option<Rect>,
        show: Option<bool>,
        round: Option<f64>,
        /// What of it shows, when it's held at a size other than its pane's. None shows it all.
        clip: Option<Option<(f64, f64)>>,
        /// How much smaller it's drawn than it's laid out, across and down, or None to draw it as
        /// it is.
        fit: Option<Option<(f64, f64)>>,
        fade: Option<f64>,
        reload: bool,
    }
    let Some(window) = app(|app| app.window.clone()) else { return };
    let Some(content) = window.contentView() else { return };
    let size = content.bounds().size;
    let whole = Rect { x: 0.0, y: 0.0, w: size.width, h: size.height };
    let (moves, ranks) = app(|app| {
        let mut moves = Vec::new();
        if let Some(ui) = app.ui.as_mut() {
            let bounds = (ui.bounds != whole).then_some(whole);
            let show = (!ui.shown).then_some(true);
            ui.bounds = whole;
            ui.shown = true;
            if bounds.is_some() || show.is_some() {
                moves.push(Move { web: ui.web.clone(), bounds, show, round: None, clip: None, fit: None, fade: None, reload: false });
            }
        }
        let panes = app.layout.panes.clone();
        let stage = app.stage;
        for (id, view) in app.views.iter_mut().filter(|(_, view)| !view.mini) {
            let pane = panes.iter().find(|pane| &pane.id == id);
            let shown = pane.is_some();
            // A tab's page that has never had a place is the size of the page in front, so it's
            // laid out once, for the size it will be shown at.
            let unplaced = pane.is_none() && view.bounds == Rect::default() && !stage.is_empty() && !id.starts_with('~');
            // One an AI tool has given a size keeps to it, in sight or not, from its pane's corner.
            let sized = view.sized.map(|(w, h)| (w * view.zoom, h * view.zoom));
            // While a pane slides, its page keeps the size it's going to have, with what doesn't
            // fit cut off, so the page is laid out once.
            let held = sized.or(pane.and_then(|pane| pane.held));
            // On its way out of a link, a glance is laid out at its full size and drawn smaller.
            let fitted = pane.filter(|pane| pane.fit && sized.is_none()).and(held);
            let held = held.filter(|_| fitted.is_none());
            let place = pane.map(|pane| held.or(fitted).map_or(pane.rect, |(w, h)| Rect { w, h, ..pane.rect }));
            let fitted = pane.zip(fitted).map(|(pane, (w, h))| (pane.rect.w / w.max(1.0), pane.rect.h / h.max(1.0)));
            let shows = pane.filter(|_| held.is_some()).map(|pane| (pane.rect.w, pane.rect.h));
            let clip = (view.held != shows).then_some(shows);
            view.held = shows;
            let fit = (view.fitted != fitted || (fitted.is_some() && place.is_some_and(|place| place != view.bounds))).then_some(fitted);
            view.fitted = fitted;
            let fade = pane.map_or(1.0, |pane| pane.fade);
            let faded = (fade != view.fade).then_some(fade);
            view.fade = fade;
            let away = sized.filter(|_| pane.is_none()).map(|(w, h)| Rect { w, h, ..stage });
            let bounds = place.or(away).or(unplaced.then_some(stage)).filter(|rect| *rect != view.bounds);
            let show = (shown != view.shown).then_some(shown);
            if let Some(bounds) = bounds {
                view.bounds = bounds;
            }
            view.shown = shown;
            // The corners are drawn smaller with the page.
            let round = pane.map_or(0.0, |pane| pane.round) / fitted.map_or(1.0, |(across, _)| across.max(0.01));
            // A glance at rest lies under the interface, with the tabs' pages.
            let floating = shown && round > 0.0 && !pane.is_some_and(|pane| pane.under);
            let changed_round = (round != view.round || floating != view.floating).then_some(round);
            view.floating = floating;
            view.round = round;
            let reload = shown && view.dead;
            if reload {
                view.dead = false;
            }
            if bounds.is_some() || show.is_some() || changed_round.is_some() || clip.is_some() || fit.is_some() || faded.is_some() || reload {
                moves.push(Move { web: view.web.clone(), bounds, show, round: changed_round, clip, fit, fade: faded, reload });
            }
        }
        // The panes say which page is in front: bring each forward in turn.
        let wanted: Vec<String> = panes.iter().filter(|pane| (pane.round == 0.0 || pane.under) && app.order.contains(&pane.id)).map(|pane| pane.id.clone()).collect();
        let tail: Vec<String> = app.order.iter().rev().take(wanted.len()).rev().cloned().collect();
        if !wanted.is_empty() && tail != wanted {
            app.order.retain(|other| !wanted.contains(other));
            app.order.extend(wanted);
        }
        let ranks: HashMap<usize, usize> = wanted_order(app).into_iter().enumerate().map(|(rank, pointer)| (pointer, rank)).collect();
        (moves, ranks)
    });
    for change in &moves {
        let view: &NSView = &change.web;
        if let Some(bounds) = change.bounds {
            view.setFrame(NSRect::new(NSPoint::new(bounds.x, bounds.y), NSSize::new(bounds.w.max(0.0), bounds.h.max(0.0))));
        }
        // WebKit lays a page out to its view's frame, whatever its bounds, so the frame keeps the
        // page's full size and only the layer is made smaller. Moving the view undoes that.
        if let Some(fit) = change.fit {
            change.web.draw_at(fit);
            view.setWantsLayer(true);
            if let Some(layer) = view.layer() {
                shrink(&layer, fit.unwrap_or((1.0, 1.0)));
            }
        }
        if let Some(fade) = change.fade {
            view.setAlphaValue(fade);
        }
        if let Some(clip) = change.clip {
            view.setWantsLayer(true);
            if let Some(layer) = view.layer() {
                clip_to(&layer, clip);
            }
        }
        if let Some(round) = change.round {
            view.setWantsLayer(true);
            if let Some(layer) = view.layer() {
                unsafe {
                    let _: () = msg_send![&*layer, setCornerRadius: round];
                    let _: () = msg_send![&*layer, setMasksToBounds: round > 0.0];
                }
            }
        }
    }
    heed(None);
    // The views in the order they're drawn in, if that has changed.
    let current: Vec<usize> = content.subviews().iter().map(|view| Retained::as_ptr(&view) as usize).collect();
    let mut sorted = current.clone();
    sorted.sort_by_key(|pointer| ranks.get(pointer).copied().unwrap_or(usize::MAX));
    if sorted != current {
        unsafe { content.sortSubviewsUsingFunction_context(by_rank, &ranks as *const _ as *mut c_void) };
    }
    // Shown after it has moved, hidden whenever: a page never flashes up in its old place.
    for change in &moves {
        if let Some(show) = change.show {
            let view: &NSView = &change.web;
            let id = app(|app| app.id_of(Retained::as_ptr(&change.web).cast()));
            // One that's drawn out of sight stays drawn, wholly clear, until it's let go of.
            let held = id.as_deref().filter(|id| crate::peek::held(id));
            view.setHidden(!show && held.is_none());
            if let Some(id) = held {
                view.setAlphaValue(if show { app(|app| app.views.get(id).map_or(1.0, |view| view.fade)) } else { 0.0 });
            }
            if let Some(id) = id {
                crate::rest::shown(&id, show);
            }
        }
        if change.reload {
            crate::web::reload_dead(&change.web);
        }
    }
}

/// Gives a page a size of an AI tool's choosing, in the page's own pixels, or takes it back.
pub fn set_size(id: &str, size: Option<(f64, f64)>) {
    let back = app(|app| {
        let stage = Some(app.stage).filter(|stage| !stage.is_empty()).unwrap_or(Rect { x: 0.0, y: 0.0, w: 800.0, h: 600.0 });
        let view = app.views.get_mut(id)?;
        let had = std::mem::replace(&mut view.sized, size).is_some();
        // Out of sight it goes back to the size of the page in front, or what a page is made at.
        (had && size.is_none() && !view.shown).then(|| {
            view.bounds = stage;
            view.web.clone()
        }).map(|web| (web, stage))
    });
    if let Some((web, place)) = back {
        let view: &NSView = &web;
        view.setFrame(NSRect::new(NSPoint::new(place.x, place.y), NSSize::new(place.w, place.h)));
    }
    arrange();
}

/// Draws a layer smaller, from its top left corner.
fn shrink(layer: &AnyObject, (across, down): (f64, f64)) {
    for (name, by) in [("transform.scale.x", across), ("transform.scale.y", down)] {
        let _: () = unsafe { msg_send![layer, setValue: &*NSNumber::new_f64(by), forKeyPath: &*util::ns(name)] };
    }
}

/// Core Graphics' colour, which is only passed on.
#[repr(C)]
struct Color {
    _inside: [u8; 0],
}

unsafe impl objc2::encode::RefEncode for Color {
    const ENCODING_REF: objc2::Encoding = objc2::Encoding::Pointer(&objc2::Encoding::Struct("CGColor", &[]));
}

/// Shows only the top left `size` of a layer, or all of it.
fn clip_to(layer: &AnyObject, size: Option<(f64, f64)>) {
    unsafe {
        let mask: Option<Retained<AnyObject>> = match (size, AnyClass::get(c"CALayer")) {
            (Some((w, h)), Some(class)) => {
                let mask: Retained<AnyObject> = msg_send![class, layer];
                // The layer counts from the top if its view does.
                let flipped: bool = msg_send![layer, isGeometryFlipped];
                let whole: NSRect = msg_send![layer, bounds];
                let y = if flipped { 0.0 } else { whole.size.height - h };
                let black = NSColor::blackColor();
                let black: *mut Color = msg_send![&*black, CGColor];
                let _: () = msg_send![&*mask, setBackgroundColor: black];
                let _: () = msg_send![&*mask, setFrame: NSRect::new(NSPoint::new(0.0, y), NSSize::new(w, h))];
                Some(mask)
            }
            _ => None,
        };
        let _: () = msg_send![layer, setMask: mask.as_deref()];
    }
}

/// What the mouse is over in the main window.
pub fn mouse_target() -> Option<Target> {
    let window = app(|app| app.window.clone())?;
    let content = window.contentView()?;
    let at = content.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
    let size = content.bounds().size;
    (at.x >= 0.0 && at.y >= 0.0 && at.x < size.width && at.y < size.height).then(|| app(|app| app.at(at.x, at.y)))
}

/// The window's size changed, or the screen it's on.
pub fn resized() {
    arrange();
    place_lights();
    report_window();
}

/// What the interface asks of the window: its buttons, dragging it, full screen.
pub fn command(name: &str, message: &Value, mtm: MainThreadMarker) {
    let Some(window) = app(|app| app.window.clone()) else { return };
    match name {
        "win.min" => window.miniaturize(None),
        "win.max" => window.zoom(None),
        "win.fullscreen" => window.toggleFullScreen(None),
        // The interface's top row and the empty parts of the sidebar move the window, as a title
        // bar does. The interface says so as the button goes down; the drag starts from that press.
        "win.drag" => {
            let pressed = app(|app| app.pressed.clone());
            let held = objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 1;
            if let (Some(pressed), true) = (pressed, held) {
                window.performWindowDragWithEvent(&pressed);
            }
        }
        // A double click there does what the title bar's would, as System Settings has it.
        "win.title" => {
            let defaults = objc2_foundation::NSUserDefaults::standardUserDefaults();
            let action = defaults.stringForKey(&util::ns("AppleActionOnDoubleClick")).map(|text| text.to_string());
            match action.as_deref() {
                Some("Minimize") => window.miniaturize(None),
                Some("None") => {}
                _ => window.zoom(None),
            }
        }
        _ => {}
    }
    let _ = (message, mtm);
}

/// Tells the interface whether macOS is dark, when it changes.
pub fn appearance_changed(mtm: MainThreadMarker) {
    emit(json!({ "e": "system", "dark": system_dark(mtm) }));
}

/// The scale the window's screen draws at: 2 on a Retina screen.
pub fn backing_scale() -> f64 {
    app(|app| app.window.as_ref().map_or(2.0, |window| window.backingScaleFactor()))
}

/// The content view, as the window has it.
pub fn content_view() -> Option<Retained<NSView>> {
    app(|app| app.window.clone()).and_then(|window| window.contentView())
}

/// Asks AppKit which view a point in the window (points from the content's top left) goes to,
/// as a click there would.
pub fn hit_view(x: f64, y: f64) -> Option<Retained<NSView>> {
    let content = content_view()?;
    hit_in(&content, x, y)
}

/// The same, in the window that has `content`.
pub fn hit_in(content: &NSView, x: f64, y: f64) -> Option<Retained<NSView>> {
    let superview = unsafe { content.superview() }?;
    // From the window's frame, as a real click: the window's own buttons are there, over the
    // content.
    let point = content.convertPoint_toView(NSPoint::new(x, y), Some(&superview));
    let frame_view = unsafe { superview.superview() }.unwrap_or(superview.clone());
    let point = superview.convertPoint_toView(point, Some(&frame_view));
    frame_view.hitTest(point)
}

/// Says which of Drift's views a view is, or is inside.
pub fn which(view: &NSView) -> Value {
    let mut current: Option<Retained<NSView>> = Some(Retained::from(view));
    while let Some(each) = current {
        let found = app(|app| {
            let pointer = Retained::as_ptr(&each).cast::<objc2_web_kit::WKWebView>();
            if app.is_ui(pointer) {
                return Some(json!("ui"));
            }
            app.id_of(pointer).map(Value::String)
        });
        if let Some(found) = found {
            return found;
        }
        current = unsafe { each.superview() };
    }
    json!(format!("other:{}", view.class().name().to_string_lossy()))
}
