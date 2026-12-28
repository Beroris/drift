//! The web views: the interface's, and one for each page.
//!
//! Every page has a script world of Drift's own ("drift") that the page can't see into: the one
//! way a page in a tab can reach Drift is a message from there, and Drift only listens to what it
//! expects (see `pages.rs`). Drift's own pages (settings, history, extensions) talk to it through
//! that world too, and only they may.

use crate::app::{View, app, emit, flush_outbox, later};
use crate::layout::Target;
use crate::util::{self, ns};
use crate::{log, pages};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::NSAppearanceCustomization;
use objc2_foundation::NSObjectNSKeyValueObserverRegistration;
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSEvent, NSEventModifierFlags, NSEventPhase, NSEventType, NSMenu, NSMenuItem, NSView};
use objc2_foundation::{NSNumber, NSObject, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest};
use objc2_web_kit::{WKAudiovisualMediaTypes, WKContentWorld, WKFrameInfo, WKPreferences, WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};

/// Where Drift's own files are served from: a scheme of its own, which websites can't load from.
pub const SCHEME: &str = "drift";
pub const SITE: &str = "drift://app/";

const UI_PORT: &str = include_str!("js/ui-port.js");
const PAGE_PORT: &str = include_str!("js/drift-page-port.js");
const PAGE_SCRIPT: &str = include_str!("js/page.js");
const POPUP_SCRIPT: &str = include_str!("js/popup.js");
const MINI_SCRIPT: &str = include_str!("js/mini.js");
const CONSENT_SCRIPT: &str = include_str!("js/consent.js");
const TOOLS_GUARD: &str = include_str!("js/tools-guard.js");
const CONSOLE: &str = include_str!("js/console.js");
const CONSOLE_HEARD: &str = include_str!("js/console-heard.js");
const VOLUME: &str = include_str!("../../windows/src/volume.js");
const VIM: &str = include_str!("../../windows/src/vim.js");

/// The keys of a web view that Drift watches.
pub const WATCHED: &[&str] = &["title", "URL", "canGoBack", "canGoForward", "loading", "_isPlayingAudio", "fullscreenState", "themeColor"];

pub struct WebIvars {
    /// It's the interface's.
    pub ui: bool,
    /// It's being watched (see WATCHED), so must be let go of before it goes.
    pub watched: Cell<bool>,
    /// Drift's items for the menu a right click is about to open: what was under the mouse.
    pub clicked: RefCell<Option<Value>>,
    /// How much smaller it's drawn than it is, across and down, when it's on a card in the brain view.
    pub drawn: Cell<Option<(f64, f64)>>,
    /// It isn't told when the mouse moves: see [`WebView::hear`].
    pub deaf: Cell<bool>,
    /// It's being told that the mouse has gone.
    pub leaving: Cell<bool>,
}

define_class!(
    /// A WKWebView that tells Drift when it's clicked and when it gets the keyboard.
    #[unsafe(super(WKWebView, NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftWebView"]
    #[ivars = WebIvars]
    pub struct WebView;

    impl WebView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if self.ivars().ui {
                app(|app| app.pressed = Some(event.retain()));
            }
            self.pressed();
            unsafe {
                let _: () = msg_send![super(self), mouseDown: event];
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.pressed();
            unsafe {
                let _: () = msg_send![super(self), rightMouseDown: event];
            }
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.pressed();
            unsafe {
                let _: () = msg_send![super(self), otherMouseDown: event];
            }
        }

        /// WebKit doesn't tell a page whether a mouse's wheel or a touchpad is turning, so the
        /// interface is told as each turn starts, ahead of the turn itself.
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            // Over a page on a card, it zooms the canvas the card is on.
            if self.ivars().drawn.get().is_some() && event.modifierFlags().intersects(NSEventModifierFlags::Control | NSEventModifierFlags::Command) {
                if let Some(ui) = app(|app| app.ui.as_ref().map(|ui| ui.web.clone())) {
                    let _: () = unsafe { msg_send![&*ui, scrollWheel: event] };
                }
                return;
            }
            let starts = event.momentumPhase().is_empty() && (event.phase().is_empty() || event.phase().contains(NSEventPhase::Began));
            if self.ivars().ui && starts {
                emit(json!({ "e": "wheel", "mouse": !event.hasPreciseScrollingDeltas() }));
                flush_outbox();
            }
            unsafe {
                let _: () = msg_send![super(self), scrollWheel: event];
            }
        }

        /// And so does a pinch.
        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            if self.ivars().drawn.get().is_none() {
                return unsafe { msg_send![super(self), magnifyWithEvent: event] };
            }
            if let Some(ui) = app(|app| app.ui.as_ref().map(|ui| ui.web.clone())) {
                let _: () = unsafe { msg_send![&*ui, magnifyWithEvent: event] };
            }
        }

        #[unsafe(method(smartMagnifyWithEvent:))]
        fn smart_magnify(&self, event: &NSEvent) {
            if self.ivars().drawn.get().is_none() {
                unsafe { msg_send![super(self), smartMagnifyWithEvent: event] }
            }
        }

        // Only a page's layer is made smaller when it's drawn on a card, which AppKit's sums know
        // nothing of. WebKit asks these four where the mouse is in the page, and where in the window
        // a list or a word being typed is.
        #[unsafe(method(convertPoint:fromView:))]
        fn point_from(&self, point: NSPoint, view: Option<&NSView>) -> NSPoint {
            let point: NSPoint = unsafe { msg_send![super(self), convertPoint: point, fromView: view] };
            let (across, down) = self.drawn_from(view);
            NSPoint::new(point.x / across, point.y / down)
        }

        #[unsafe(method(convertPoint:toView:))]
        fn point_to(&self, point: NSPoint, view: Option<&NSView>) -> NSPoint {
            let (across, down) = self.drawn_from(view);
            unsafe { msg_send![super(self), convertPoint: NSPoint::new(point.x * across, point.y * down), toView: view] }
        }

        #[unsafe(method(convertRect:fromView:))]
        fn rect_from(&self, rect: NSRect, view: Option<&NSView>) -> NSRect {
            let rect: NSRect = unsafe { msg_send![super(self), convertRect: rect, fromView: view] };
            let (across, down) = self.drawn_from(view);
            NSRect::new(NSPoint::new(rect.origin.x / across, rect.origin.y / down), NSSize::new(rect.size.width / across, rect.size.height / down))
        }

        #[unsafe(method(convertRect:toView:))]
        fn rect_to(&self, rect: NSRect, view: Option<&NSView>) -> NSRect {
            let (across, down) = self.drawn_from(view);
            let rect = NSRect::new(NSPoint::new(rect.origin.x * across, rect.origin.y * down), NSSize::new(rect.size.width * across, rect.size.height * down));
            unsafe { msg_send![super(self), convertRect: rect, toView: view] }
        }

        /// WebKit opens a page's list from a bare view that it puts in the page's for the while.
        #[unsafe(method(addSubview:))]
        fn add_subview(&self, view: &NSView) {
            let _: () = unsafe { msg_send![super(self), addSubview: view] };
            if self.ivars().drawn.get().is_some() && view.class() == NSView::class() {
                // ListSpot adds nothing to what an NSView holds, so one can be made into the other.
                unsafe { AnyObject::set_class(view, ListSpot::class()) };
            }
        }

        /// WebKit pays no heed to a mouse outside this while the page has the keyboard. On a card
        /// AppKit would work it out from the page's full size, most of which can be off the window.
        #[unsafe(method(visibleRect))]
        fn visible_rect(&self) -> NSRect {
            if self.ivars().leaving.get() {
                return NSRect::new(NSPoint::new(-1e6, -1e6), NSSize::new(2e6, 2e6));
            }
            let around = unsafe { self.superview() }.filter(|_| self.ivars().drawn.get().is_some() && !self.isHidden());
            let Some(around) = around else { return unsafe { msg_send![super(self), visibleRect] } };
            let (page, seen) = (self.bounds(), self.convertRect_fromView(around.bounds(), Some(&around)));
            let (left, top) = (page.origin.x.max(seen.origin.x), page.origin.y.max(seen.origin.y));
            let right = (page.origin.x + page.size.width).min(seen.origin.x + seen.size.width);
            let bottom = (page.origin.y + page.size.height).min(seen.origin.y + seen.size.height);
            NSRect::new(NSPoint::new(left, top), NSSize::new((right - left).max(0.0), (bottom - top).max(0.0)))
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> Bool {
            let took: Bool = unsafe { msg_send![super(self), becomeFirstResponder] };
            if took.as_bool() {
                let pointer = (self as *const WebView).cast::<WKWebView>();
                // One in a mini window has the keyboard of that window, not of the main one.
                let target = app(|app| if app.is_ui(pointer) { Some(Target::Ui) } else { app.id_of(pointer).filter(|id| !app.views[id].mini).map(Target::Page) });
                if let Some(target) = target {
                    let changed = app(|app| std::mem::replace(&mut app.focus, target.clone()) != target);
                    if changed {
                        emit(match &target {
                            Target::Ui => json!({ "e": "focus", "ui": true }),
                            Target::Page(id) => json!({ "e": "focus", "ui": false, "id": id }),
                        });
                    }
                }
            }
            took
        }

        /// The interface takes no drops: a file or link dragged over it goes to the page below,
        /// or nowhere.
        #[unsafe(method(registerForDraggedTypes:))]
        fn register_dragged(&self, types: &objc2_foundation::NSArray<NSString>) {
            if !self.ivars().ui {
                unsafe {
                    let _: () = msg_send![super(self), registerForDraggedTypes: types];
                }
            }
        }

        /// The engine's menu for a right click, with Drift's items for links and images.
        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, event: &NSEvent) {
            pages::fill_menu(self, menu);
            unsafe {
                let _: () = msg_send![super(self), willOpenMenu: menu, withEvent: event];
            }
        }
    }
);

define_class!(
    /// Where a page's list opens from while the page is on a card. AppKit works out where this view
    /// is without asking the page's, so it's moved to where the list's field is drawn, once WebKit
    /// has asked where in it to open the list.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftListSpot"]
    struct ListSpot;

    impl ListSpot {
        #[unsafe(method(convertPoint:fromView:))]
        fn point_from(&self, point: NSPoint, view: Option<&NSView>) -> NSPoint {
            let at: NSPoint = unsafe { msg_send![super(self), convertPoint: point, fromView: view] };
            let page = view.filter(|view| self.isDescendantOf(view)).and_then(|view| view.downcast_ref::<WebView>());
            let Some((across, down)) = page.and_then(|page| page.ivars().drawn.get()) else { return at };
            let NSRect { origin, size } = self.frame();
            let small = NSSize::new(size.width * across, size.height * down);
            self.setFrame(NSRect::new(NSPoint::new(origin.x * across, origin.y * down), small));
            // What's measured from the field's far edge still is.
            let along = |at: f64, full: f64, small: f64| if at >= full { at - full + small } else { at };
            NSPoint::new(along(at.x, size.width, small.width), along(at.y, size.height, small.height))
        }
    }
);

impl WebView {
    /// The mouse has gone down in it.
    fn pressed(&self) {
        if let Some(id) = app(|app| app.id_of((self as *const WebView).cast())) {
            crate::agents::touched(&id);
        }
    }

    /// Says how much smaller it's drawn than it is, or that it isn't.
    pub fn draw_at(&self, by: Option<(f64, f64)>) {
        let by = by.filter(|(across, down)| *across > 0.0 && *down > 0.0);
        let was = self.ivars().drawn.replace(by);
        if was.is_some() != by.is_some() && !self.ivars().ui {
            self.apply_swipe();
            self.hear(by.is_none());
        }
    }

    /// Whether a swipe goes back and forward: as the setting says, but never on a card, where WebKit
    /// would slide the whole page about over the other cards. A page that's asleep is told once it's
    /// woken.
    fn apply_swipe(&self) {
        if !crate::rest::resting(self) {
            unsafe { self.setAllowsBackForwardNavigationGestures(self.ivars().drawn.get().is_none() && setting_bool("swipe", true)) };
        }
    }

    /// Says whether the page is to be told when the mouse moves. WebKit goes by the view's frame,
    /// which for a page on a card lies over other cards too, so such a page is told only while the
    /// mouse is on it: see `window::heed`. Answers whether that's a change.
    pub fn hear(&self, on: bool) -> bool {
        if self.ivars().deaf.replace(!on) != on {
            return false;
        }
        if !on && !self.isHidden() && !crate::rest::resting(self) {
            self.mouse_gone();
        }
        self.ignore_moves(!on);
        true
    }

    fn ignore_moves(&self, on: bool) {
        if responds(self, sel!(_setIgnoresMouseMoveEvents:)) {
            let _: () = unsafe { msg_send![self, _setIgnoresMouseMoveEvents: on] };
        }
    }

    /// Tells the page of the mouse having moved to where `event` says, also one that isn't to be
    /// told of others.
    pub fn moved(&self, event: &NSEvent) {
        if responds(self, sel!(_simulateMouseMove:)) {
            self.ignore_moves(false);
            let _: () = unsafe { msg_send![self, _simulateMouseMove: event] };
            self.ignore_moves(self.ivars().deaf.get());
        }
    }

    /// Tells the page that the mouse isn't over it any more, so nothing in it stays lit up.
    fn mouse_gone(&self) {
        let Some(window) = self.window() else { return };
        let far = NSPoint::new(-1e5, -1e5);
        let now = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(NSEventType::MouseMoved, far, NSEventModifierFlags::empty(), now, window.windowNumber(), None, 0, 0, 0.0);
        if let Some(event) = event {
            self.ivars().leaving.set(true);
            self.moved(&event);
            self.ivars().leaving.set(false);
        }
    }

    /// How much smaller it's drawn, as `view` has it. What's inside the page's view is made smaller
    /// along with it, so to that it isn't.
    fn drawn_from(&self, view: Option<&NSView>) -> (f64, f64) {
        let inside = |view: &NSView| view.isDescendantOf(self);
        self.ivars().drawn.get().filter(|_| !view.is_some_and(inside)).unwrap_or((1.0, 1.0))
    }

    fn make(mtm: MainThreadMarker, config: &WKWebViewConfiguration, ui: bool) -> Retained<WebView> {
        let this = WebView::alloc(mtm).set_ivars(WebIvars { ui, watched: Cell::new(false), clicked: RefCell::new(None), drawn: Cell::new(None), deaf: Cell::new(false), leaving: Cell::new(false) });
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, 600.0));
        unsafe { msg_send![super(this), initWithFrame: frame, configuration: config] }
    }
}

thread_local! {
    static STORE: RefCell<Option<Retained<WKWebsiteDataStore>>> = const { RefCell::new(None) };
    static SAFARI: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Where websites keep their cookies and caches: the Mac's usual place, or for a copy with a data
/// folder of its own, a store of its own named after that folder.
pub fn data_store(mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    if let Some(store) = STORE.with(|store| store.borrow().clone()) {
        return store;
    }
    let store = if crate::private::is() {
        log!("website data kept in memory only");
        unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) }
    } else if util::own_profile() {
        let uuid = profile_uuid();
        let id = objc2_foundation::NSUUID::initWithUUIDString(objc2_foundation::NSUUID::alloc(), &ns(&uuid)).unwrap_or_default();
        log!("own website data store {uuid}");
        unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&id, mtm) }
    } else {
        unsafe { WKWebsiteDataStore::defaultDataStore(mtm) }
    };
    #[cfg(feature = "trial")]
    crate::trial::furnish(&store);
    STORE.with(|kept| *kept.borrow_mut() = Some(store.clone()));
    store
}

/// A UUID that stands for the data folder: the same folder, the same store.
pub fn profile_uuid() -> String {
    uuid_of(&util::data_dir().to_string_lossy())
}

/// A UUID that stands for a name.
pub fn uuid_of(name: &str) -> String {
    let digest = crate::crx::sha256(&[name.as_bytes()]);
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

/// What Drift adds to WebKit's user agent: Safari's own words, so websites treat it as Safari.
pub fn agent_name() -> String {
    SAFARI.with(|kept| {
        if kept.borrow().is_empty() {
            let version = safari_version().unwrap_or_else(|| "18.0".to_string());
            *kept.borrow_mut() = format!("Version/{version} Safari/605.1.15");
        }
        kept.borrow().clone()
    })
}

/// The version of the Safari on this Mac, such as "26.2".
fn safari_version() -> Option<String> {
    let text = std::fs::read("/Applications/Safari.app/Contents/Info.plist").ok()?;
    let data = objc2_foundation::NSData::with_bytes(&text);
    let list: Retained<AnyObject> = unsafe { msg_send![objc2_foundation::NSPropertyListSerialization::class(), propertyListWithData: &*data, options: 0usize, format: std::ptr::null_mut::<usize>(), error: std::ptr::null_mut::<*mut AnyObject>()] };
    let value: Option<Retained<AnyObject>> = unsafe { msg_send![&*list, objectForKey: &*ns("CFBundleShortVersionString")] };
    let value = value?.downcast::<NSString>().ok()?;
    let text = value.to_string();
    // Safari says only major.minor.
    Some(text.split('.').take(2).collect::<Vec<_>>().join("."))
}

fn script(source: &str, page_world: bool, main_only: bool, mtm: MainThreadMarker) -> Retained<WKUserScript> {
    let world = if page_world { unsafe { WKContentWorld::pageWorld(mtm) } } else { drift_world(mtm) };
    unsafe { WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(WKUserScript::alloc(mtm), &ns(source), WKUserScriptInjectionTime::AtDocumentStart, main_only, &world) }
}

/// Drift's own script world in every page.
pub fn drift_world(mtm: MainThreadMarker) -> Retained<WKContentWorld> {
    unsafe { WKContentWorld::worldWithName(&ns("drift"), mtm) }
}

thread_local! {
    static TOOLS: RefCell<Option<(Retained<WKContentWorld>, bool)>> = const { RefCell::new(None) };
}

/// The script world AI tools' calls run in, apart from the page's and from Drift's own, and
/// whether it sees into closed shadow roots, as WebKit lets a world that's set up for it.
fn tools_world(mtm: MainThreadMarker) -> (Retained<WKContentWorld>, bool) {
    if let Some(made) = TOOLS.with(|kept| kept.borrow().clone()) {
        return made;
    }
    let name = ns("drift-ai");
    let seeing = objc2::runtime::AnyClass::get(c"_WKContentWorldConfiguration").and_then(|class| unsafe {
        let world: &AnyObject = WKContentWorld::class().as_ref();
        let config: Retained<AnyObject> = msg_send![class, new];
        if !responds(world, sel!(_worldWithConfiguration:)) || !responds(&config, sel!(setAllowAccessToClosedShadowRoots:)) || !responds(&config, sel!(setName:)) {
            return None;
        }
        let _: () = msg_send![&*config, setName: &*name];
        let _: () = msg_send![&*config, setAllowAccessToClosedShadowRoots: true];
        let made: Option<Retained<WKContentWorld>> = msg_send![WKContentWorld::class(), _worldWithConfiguration: &*config];
        made
    });
    let made = match seeing {
        Some(world) => (world, true),
        None => (unsafe { WKContentWorld::worldWithName(&name, mtm) }, false),
    };
    TOOLS.with(|kept| *kept.borrow_mut() = Some(made.clone()));
    made
}

/// What `then`, a call on it such as `.keyboard()`, comes to in a document, by js/tools-guard.js.
/// Only good in the tools' world.
pub fn guard(then: &str) -> String {
    let open = MainThreadMarker::new().is_some_and(|mtm| tools_world(mtm).1);
    format!("{}{then}", TOOLS_GUARD.replace("__OPEN__", if open { "true" } else { "false" }).trim_end())
}

fn settings() -> Value {
    app(|app| app.settings.clone())
}

fn setting_bool(name: &str, default: bool) -> bool {
    settings().get(name).and_then(Value::as_bool).unwrap_or(default)
}

/// Makes the interface's web view, which loads at once.
pub fn create_ui(mtm: MainThreadMarker) -> Retained<WebView> {
    let config = unsafe { WKWebViewConfiguration::new(mtm) };
    unsafe {
        config.setWebsiteDataStore(&data_store(mtm));
        config.setApplicationNameForUserAgent(Some(&ns(&agent_name())));
        let scheme = pages::scheme_handler(mtm);
        config.setURLSchemeHandler_forURLScheme(Some(ProtocolObject::from_ref(&*scheme)), &ns(SCHEME));
        let content = WKUserContentController::new(mtm);
        content.addUserScript(&script(UI_PORT, true, true, mtm));
        content.addUserScript(&script(MINI_SCRIPT, true, true, mtm));
        content.addScriptMessageHandler_contentWorld_name(ProtocolObject::from_ref(&*pages::delegate(mtm)), &WKContentWorld::pageWorld(mtm), &ns("drift"));
        config.setUserContentController(&content);
        config.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::All);
        // It opens the frames of the mini windows.
        config.preferences().setJavaScriptCanOpenWindowsAutomatically(true);
    }
    let web = create_frame(&config, mtm);
    // See-through wherever the interface draws nothing.
    unsafe {
        let _: () = msg_send![&*web, setValue: &*NSNumber::new_bool(false), forKey: &*ns("drawsBackground")];
    }
    let view: &NSView = &web;
    view.setAutoresizingMask(objc2_app_kit::NSAutoresizingMaskOptions::empty());
    if let Some(address) = util::url(&format!("{SITE}chrome/index.html")) {
        unsafe { web.loadRequest(&NSURLRequest::requestWithURL(&address)) };
    }
    web
}

/// A web view for one of the interface's own pages: the interface itself, or the frame of a mini
/// window, which WebKit loads by itself.
pub fn create_frame(config: &WKWebViewConfiguration, mtm: MainThreadMarker) -> Retained<WebView> {
    let web = WebView::make(mtm, config, true);
    unsafe {
        web.setInspectable(util::dev() || cfg!(debug_assertions));
        web.setAllowsMagnification(false);
        // A test run sits behind other windows: the interface must still draw.
        if util::quiet() {
            set_occlusion(&web, false);
        }
        let delegate = pages::delegate(mtm);
        web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        web.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    }
    web
}

/// The scripts a page has, from what Drift knows of it now: the port for Drift's own pages,
/// Drift's page script, and the volume and Vim keys scripts if they're wanted.
fn give_scripts(id: &str, content: &WKUserContentController, mtm: MainThreadMarker) {
    let (level, vim, address) = app(|app| (app.volumes.get(id).copied(), vim_binds(&app.settings), app.views.get(id).map(|view| view.suited.clone()).unwrap_or_default()));
    let clicks = if id.starts_with('~') { json!({}) } else { crate::links::clicks() };
    unsafe {
        content.removeAllUserScripts();
        content.addUserScript(&script(PAGE_PORT, true, true, mtm));
        content.addUserScript(&script(&PAGE_SCRIPT.replace("__CLICKS__", &clicks.to_string()), false, false, mtm));
        if !id.starts_with('~') {
            content.addUserScript(&script(CONSENT_SCRIPT, true, false, mtm));
            let own = crate::page::script_for(&address);
            if !own.is_empty() {
                content.addUserScript(&script(&own, false, true, mtm));
            }
            if crate::media::plays(&address) {
                content.addUserScript(&script(&crate::media::offers(), true, false, mtm));
            }
        }
        if crate::agents::listening(id) {
            let (page, drift) = console_scripts();
            content.addUserScript(&script(&drift, false, false, mtm));
            content.addUserScript(&script(&page, true, false, mtm));
        }
        if let Some(level) = level.filter(|level| *level < 1.0) {
            content.addUserScript(&script(&sound_script(level), true, false, mtm));
        }
        if let Some(binds) = vim.filter(|_| !id.starts_with('~')) {
            content.addUserScript(&script(&keys_script(&binds), false, false, mtm));
        }
        if id.starts_with("~popup") {
            content.addUserScript(&script(POPUP_SCRIPT, false, true, mtm));
        }
    }
}

/// What tells Drift of a page's console, for the page's world and for Drift's.
fn console_scripts() -> (String, String) {
    static WORD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let word = WORD.get_or_init(|| format!("drift-{}", random_word()));
    (CONSOLE.replace("__NAME__", word), CONSOLE_HEARD.replace("__NAME__", word))
}

/// Starts listening to a page's console for an AI tool, or stops: in the documents it's showing,
/// and in those it loads from now on.
pub fn listen(id: &str, on: bool) {
    let (Some(web), Some(mtm)) = (web(id), MainThreadMarker::new()) else { return };
    let scripts = unsafe { web.configuration().userContentController() };
    give_scripts(id, &scripts, mtm);
    each_frame(&web.clone(), move |frames| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let world = unsafe { WKContentWorld::pageWorld(mtm) };
        let (page, drift) = if on { console_scripts() } else { (String::new(), "globalThis.__driftHeard?.stop()".to_string()) };
        for frame in frames {
            run_quietly(&web, &drift, frame.as_deref(), &drift_world(mtm));
            if on {
                run_quietly(&web, &page, frame.as_deref(), &world);
            }
        }
    });
}

/// A tab is on its way to `address`: it's given the scripts a page there starts with, if they're
/// not the ones it has.
pub fn rescript(id: &str, address: &str) {
    let apart = |address: &str| (crate::page::script_for(address), crate::media::plays(address));
    let Some((web, was)) = app(|app| app.views.get_mut(id).map(|view| (view.web.clone(), std::mem::replace(&mut view.suited, address.to_string())))) else { return };
    let (Some(mtm), true) = (MainThreadMarker::new(), was.is_empty() || apart(&was) != apart(address)) else { return };
    if was.is_empty() && apart(address) == (String::new(), false) {
        return;
    }
    let scripts = unsafe { web.configuration().userContentController() };
    give_scripts(id, &scripts, mtm);
}

/// Sets up a configuration for a page: WebKit's own, for a page a website opened, or a new one.
fn page_config(id: &str, given: Option<&WKWebViewConfiguration>, mtm: MainThreadMarker) -> Retained<WKWebViewConfiguration> {
    let config = match given {
        Some(given) => given.retain(),
        None => {
            let config = unsafe { WKWebViewConfiguration::new(mtm) };
            unsafe {
                config.setWebsiteDataStore(&crate::jars::store_of(id, mtm));
                config.setApplicationNameForUserAgent(Some(&ns(&agent_name())));
                let scheme = pages::scheme_handler(mtm);
                config.setURLSchemeHandler_forURLScheme(Some(ProtocolObject::from_ref(&*scheme)), &ns(SCHEME));
                config.setPreferences(&WKPreferences::new(mtm));
                crate::ext::attach(&config);
            }
            config
        }
    };
    unsafe {
        // Each page has its scripts and its line to Drift to itself.
        let content = WKUserContentController::new(mtm);
        give_scripts(id, &content, mtm);
        content.addScriptMessageHandler_contentWorld_name(ProtocolObject::from_ref(&*pages::delegate(mtm)), &drift_world(mtm), &ns("drift"));
        config.setUserContentController(&content);
        config.setMediaTypesRequiringUserActionForPlayback(if setting_bool("autoplay", false) { WKAudiovisualMediaTypes::None } else { WKAudiovisualMediaTypes::Audio });
        let preferences = config.preferences();
        preferences.setElementFullscreenEnabled(true);
        preferences.setJavaScriptCanOpenWindowsAutomatically(false);
        preferences.setFraudulentWebsiteWarningEnabled(setting_bool("smartScreen", false));
        // A video may be shown in a small window over everything. WebKit has this off for apps,
        // and only a setting it keeps to itself turns it on.
        if responds(&preferences, sel!(_setAllowsPictureInPictureMediaPlayback:)) {
            let _: () = msg_send![&*preferences, _setAllowsPictureInPictureMediaPlayback: true];
        }
        // Web Inspector inside Drift, for ⌥⌘I: being inspectable only lets Safari's Develop menu
        // in, and this setting, also WebKit's own, is what lets the inspector open here.
        set_keep_pages(&preferences);
        if responds(&preferences, sel!(_setDeveloperExtrasEnabled:)) {
            let _: () = msg_send![&*preferences, _setDeveloperExtrasEnabled: true];
        }
        preferences.setTabFocusesLinks(false);
        if crate::agents::owns(id) {
            // One a page opened shares its opener's: what's done to it is done to it alone.
            if given.is_some() {
                let own: Retained<WKPreferences> = msg_send![&*preferences, copy];
                config.setPreferences(&own);
            }
            reach(&config.preferences(), false);
        }
    }
    config
}

/// Whether a page may ask for things that go past its tab: the whole screen, a video in a window
/// of its own, a picture of the screen, notices, what's on the clipboard. An AI tool's own tab
/// mayn't.
pub fn reach(preferences: &WKPreferences, on: bool) {
    // What WebKit has these as when nobody has said.
    let usual = |name: objc2::runtime::Sel| {
        let fresh = MainThreadMarker::new().map(|mtm| unsafe { WKPreferences::new(mtm) });
        fresh.is_some_and(|fresh| responds(&fresh, name) && unsafe { objc2::runtime::MessageReceiver::send_message::<_, Bool>(&*fresh, name, ()) }.as_bool())
    };
    unsafe {
        preferences.setElementFullscreenEnabled(on);
        if responds(preferences, sel!(_setAllowsPictureInPictureMediaPlayback:)) {
            let _: () = msg_send![preferences, _setAllowsPictureInPictureMediaPlayback: on];
        }
        if responds(preferences, sel!(_setScreenCaptureEnabled:)) {
            let _: () = msg_send![preferences, _setScreenCaptureEnabled: on && usual(sel!(_screenCaptureEnabled))];
        }
        if responds(preferences, sel!(_setNotificationsEnabled:)) {
            let _: () = msg_send![preferences, _setNotificationsEnabled: on && usual(sel!(_notificationsEnabled))];
        }
    }
    set_feature(preferences, "DOMPasteAccessRequestsEnabled", on);
}

/// Has a page's own focus leave the window's keyboard alone, or not.
pub fn keep_to_itself(web: &WKWebView, on: bool) {
    if responds(web, sel!(_setShouldSuppressFirstResponderChanges:)) {
        let _: () = unsafe { msg_send![web, _setShouldSuppressFirstResponderChanges: on] };
    }
}

/// Turns one of WebKit's features on or off for a page, by the name WebKit has for it.
fn set_feature(preferences: &WKPreferences, name: &str, on: bool) {
    let class: &AnyObject = WKPreferences::class().as_ref();
    if !responds(class, sel!(_features)) || !responds(preferences, sel!(_setEnabled:forFeature:)) {
        return;
    }
    unsafe {
        let all: Retained<objc2_foundation::NSArray<AnyObject>> = msg_send![WKPreferences::class(), _features];
        for feature in all.iter() {
            let key: Option<Retained<NSString>> = msg_send![&*feature, key];
            if key.is_some_and(|key| key.to_string() == name) {
                let _: () = msg_send![preferences, _setEnabled: on, forFeature: &*feature];
                return;
            }
        }
    }
}

/// Makes a page's web view, out of sight, and keeps it under `id`. With `given`, WebKit's
/// configuration for a page a website opened: the page that opened it stays its opener.
pub fn create_page(id: &str, address: Option<&str>, given: Option<&WKWebViewConfiguration>) -> Option<Retained<WebView>> {
    let mtm = MainThreadMarker::new()?;
    crate::agents::back(id);
    // An extension's own page has to be in a web view the extension set up.
    let extension = if given.is_none() { address.and_then(crate::ext::config_for) } else { None };
    let config = page_config(id, given.or(extension.as_deref()), mtm);
    let web = WebView::make(mtm, &config, false);
    let delegate = pages::delegate(mtm);
    unsafe {
        web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        web.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        web.setInspectable(true);
        web.setAllowsBackForwardNavigationGestures(setting_bool("swipe", true));
        web.setAllowsMagnification(true);
        for key in WATCHED {
            web.addObserver_forKeyPath_options_context(&delegate, &ns(key), objc2_foundation::NSKeyValueObservingOptions::New, std::ptr::null_mut());
        }
    }
    web.ivars().watched.set(true);
    keep_to_itself(&web, crate::agents::owns(id));
    apply_theme(id, &web);
    set_occlusion(&web, setting_bool("restCovered", true));
    let view: &NSView = &web;
    view.setHidden(true);
    let content = crate::window::content_view();
    let ui = app(|app| app.ui.as_ref().map(|ui| ui.web.clone()));
    if let Some(content) = &content {
        // Under the interface; arrange() puts it in its place in the stack.
        match &ui {
            Some(ui) => content.addSubview_positioned_relativeTo(view, objc2_app_kit::NSWindowOrderingMode::Below, Some(ui)),
            None => content.addSubview(view),
        }
    }
    app(|app| {
        app.views.insert(id.to_string(), View::new(web.clone()));
        if !id.starts_with('~') {
            app.order.insert(0, id.to_string());
        }
    });
    if let Some(level) = app(|app| app.muted.get(id).copied()) {
        set_muted(&web, level);
    }
    if !id.starts_with('~') {
        crate::ext::opened(id);
    }
    if let Some(address) = address {
        navigate(id, address);
    }
    later(crate::window::arrange);
    Some(web)
}

/// Sends a page somewhere.
pub fn navigate(id: &str, address: &str) {
    if let Some(of) = address.strip_prefix("view-source:") {
        return show_source(id, of);
    }
    let Some(web) = app(|app| {
        let view = app.views.get_mut(id)?;
        if address.starts_with(&format!("{SCHEME}:")) {
            view.ours = true;
        }
        view.error = None;
        Some(view.web.clone())
    }) else {
        return;
    };
    load(&web, address);
}

pub fn load(web: &WKWebView, address: &str) {
    let Some(url) = util::url(address).or_else(|| util::url(&address.replace(' ', "%20"))) else {
        log!("not an address: {address}");
        return;
    };
    unsafe {
        if url.isFileURL() {
            // A file can load the files beside it, as it would in any browser.
            let folder = url.URLByDeletingLastPathComponent().unwrap_or_else(|| url.clone());
            web.loadFileURL_allowingReadAccessToURL(&url, &folder);
        } else {
            web.loadRequest(&NSURLRequest::requestWithURL(&url));
        }
    }
}

/// Shows the source of the page at `of`: what an open tab got from there, or else what the site
/// answers now.
fn show_source(id: &str, of: &str) {
    let (id, of) = (id.to_string(), of.to_string());
    let open: Vec<Retained<WebView>> = app(|app| app.views.values().map(|view| view.web.clone()).collect());
    let from = open.into_iter().find(|web| util::url_text(unsafe { web.URL() }.as_deref()) == of && responds(web, sel!(_getMainResourceDataWithCompletionHandler:)));
    let show = {
        let of = of.clone();
        move |body: Option<Vec<u8>>| {
            let Some((web, url)) = web(&id).zip(util::url(&format!("view-source:{of}"))) else { return };
            app(|app| if let Some(view) = app.views.get_mut(&id) { view.ours = true });
            let text = body.map_or_else(|| "The page's source couldn't be had.".to_string(), |body| String::from_utf8_lossy(&body).into_owned());
            let lines: String = text.lines().map(|line| format!("<li>{}</li>", util::escape_html(line))).collect();
            let page = format!(
                "<!doctype html><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"light dark\"><title>Source of {}</title><style>\
                 body {{ margin: 0; padding: 10px 0; font: 12px/1.5 ui-monospace, Menlo, monospace; }} ol {{ margin: 0; padding-left: 5em; }}\
                 li {{ white-space: pre-wrap; overflow-wrap: anywhere; padding-left: 1em; }} li::marker {{ color: GrayText; }}</style><ol>{lines}</ol>",
                util::escape_html(&of)
            );
            unsafe { web.loadSimulatedRequest_responseHTMLString(&NSURLRequest::requestWithURL(&url), &ns(&page)) };
        }
    };
    let Some(from) = from else { return crate::net::get(&of, 32 * 1024 * 1024, show) };
    let show = RefCell::new(Some(show));
    let got = block2::RcBlock::new(move |data: *mut objc2_foundation::NSData, _error: *mut objc2_foundation::NSError| {
        if let Some(show) = show.borrow_mut().take() {
            show(unsafe { data.as_ref() }.map(|data| data.to_vec()));
        }
    });
    unsafe {
        let _: () = msg_send![&*from, _getMainResourceDataWithCompletionHandler: &*got];
    }
}

/// Which of a page's script worlds something runs in: the page's own, Drift's, or the one AI
/// tools' calls run in.
#[derive(Clone, Copy, PartialEq)]
pub enum World {
    Page,
    Drift,
    Tools,
}

/// Runs `code`, an expression, in a page or a frame of it, waits for what it comes to and hands
/// that over. The page doesn't take it for something the person did.
pub fn ask_frame(web: &WKWebView, frame: Option<&WKFrameInfo>, world: World, code: &str, then: impl FnOnce(Result<Value, String>) + 'static) {
    ask_as(web, frame, world, false, code, then);
}

/// The same. With `touch` the page takes it for a click, which is what lets a video leave the page
/// or start with its sound on, and counts from then on. WebKit's public calls always do that; the
/// ones that don't came with macOS 15.4 and, for [`run_quietly`], 15.0.
pub fn ask_as(web: &WKWebView, frame: Option<&WKFrameInfo>, world: World, touch: bool, code: &str, then: impl FnOnce(Result<Value, String>) + 'static) {
    if crate::rest::sleeping(web) {
        let (page, inside, code) = (web.retain(), frame.map(|frame| frame.retain()), code.to_string());
        return crate::rest::awake(web, move || ask_as(&page, inside.as_deref(), world, touch, &code, then));
    }
    let Some(mtm) = MainThreadMarker::new() else { return then(Err("not now".into())) };
    let body = format!("const it = await (\n{}\n);\nreturn it === undefined ? null : JSON.stringify(it);", code.trim_end().trim_end_matches(';'));
    let then = RefCell::new(Some(then));
    let done = block2::RcBlock::new(move |value: *mut AnyObject, error: *mut objc2_foundation::NSError| {
        let Some(then) = then.borrow_mut().take() else { return };
        if let Some(error) = unsafe { error.as_ref() } {
            let thrown = error.userInfo().objectForKey(&ns("WKJavaScriptExceptionMessage")).and_then(|said| said.downcast::<NSString>().ok()).map(|said| said.to_string());
            return then(Err(thrown.unwrap_or_else(|| util::error_text(error))));
        }
        let text = unsafe { value.as_ref() }.and_then(|value| value.downcast_ref::<NSString>()).map(|text| text.to_string());
        then(Ok(text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)));
    });
    let world = match world {
        World::Page => unsafe { WKContentWorld::pageWorld(mtm) },
        World::Drift => drift_world(mtm),
        World::Tools => tools_world(mtm).0,
    };
    unsafe {
        if !touch && responds(web, sel!(_callAsyncJavaScript:arguments:inFrame:inContentWorld:withUserGesture:completionHandler:)) {
            let _: () = msg_send![web, _callAsyncJavaScript: &*ns(&body), arguments: None::<&AnyObject>, inFrame: frame, inContentWorld: &*world, withUserGesture: false, completionHandler: &*done];
        } else {
            web.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(&ns(&body), None, frame, &world, Some(&done));
        }
    }
}

/// The same in Drift's own world in the main frame, with null for whatever goes wrong.
pub fn ask(web: &WKWebView, code: &str, then: impl FnOnce(Value) + 'static) {
    ask_frame(web, None, World::Drift, code, move |answer| then(answer.unwrap_or(Value::Null)));
}

/// Runs a script in a page that's awake, or in a frame of it, and forgets it. The page doesn't take
/// it for a click.
fn run_quietly(web: &WKWebView, script: &str, frame: Option<&WKFrameInfo>, world: &WKContentWorld) {
    unsafe {
        if responds(web, sel!(_evaluateJavaScript:withSourceURL:inFrame:inContentWorld:withUserGesture:completionHandler:)) {
            let done = None::<&block2::Block<dyn Fn(*mut AnyObject, *mut objc2_foundation::NSError)>>;
            let _: () = msg_send![web, _evaluateJavaScript: &*ns(script), withSourceURL: None::<&NSURL>, inFrame: frame, inContentWorld: world, withUserGesture: false, completionHandler: done];
        } else {
            web.evaluateJavaScript_inFrame_inContentWorld_completionHandler(&ns(script), frame, world, None);
        }
    }
}

/// Runs a script in the interface, or another web view that's no website, in the page's world, and
/// forgets it.
pub fn run_script(web: &WKWebView, script: &str) {
    if crate::rest::sleeping(web) {
        let (page, script) = (web.retain(), script.to_string());
        return crate::rest::awake(web, move || run_script(&page, &script));
    }
    unsafe { web.evaluateJavaScript_completionHandler(&ns(script), None) };
}

/// Runs a script in Drift's own world in a page's main frame.
pub fn run_in_drift(web: &WKWebView, script: &str) {
    if crate::rest::sleeping(web) {
        let (page, script) = (web.retain(), script.to_string());
        return crate::rest::awake(web, move || run_in_drift(&page, &script));
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    run_quietly(web, script, None, &drift_world(mtm));
}

/// Loads a page whose web content process ended while it was out of sight, now it's shown.
pub fn reload_dead(web: &WebView) {
    // Its address may be gone with the process; WebKit goes by the page's history.
    unsafe {
        if web.URL().is_some() || web.backForwardList().currentItem().is_some() {
            web.reload();
        }
    }
}

/// Tells one of Drift's own pages something, if it's still showing one.
pub fn post_to_page(id: &str, message: &Value) {
    let Some(web) = app(|app| app.views.get(id).map(|view| view.web.clone())) else { return };
    let showing = util::url_text(unsafe { web.URL() }.as_deref());
    if showing.starts_with(SITE) {
        run_in_drift(&web, &format!("window.__driftDown && window.__driftDown({})", json!(message.to_string())));
    }
}

/// Closes a page and frees its part of the browser.
pub fn close(id: &str) {
    crate::rest::forget(id);
    crate::agents::shut(id);
    let view = app(|app| {
        app.volumes.remove(id);
        app.muted.remove(id);
        app.clicked.remove(id);
        app.jars.remove(id);
        app.order.retain(|other| other != id);
        app.layout.panes.retain(|pane| pane.id != id);
        if app.front.as_deref() == Some(id) {
            app.front = None;
        }
        if app.focus == Target::Page(id.to_string()) {
            app.focus = Target::Ui;
        }
        app.views.remove(id)
    });
    if let Some(view) = view {
        crate::ext::closed(id);
        crate::secure::forget(id);
        crate::links::forget(id);
        crate::page::closed(id);
        crate::mini::closed(id);
        retire(&view.web);
    }
}

/// Lets a web view go: stops it, stops watching it and takes it out of the window.
pub fn retire(web: &WebView) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    unsafe {
        if !crate::rest::over(web) {
            web.stopLoading();
        }
        web.setNavigationDelegate(None);
        web.setUIDelegate(None);
        if web.ivars().watched.replace(false) {
            let delegate = pages::delegate(mtm);
            for key in WATCHED {
                web.removeObserver_forKeyPath(&delegate, &ns(key));
            }
        }
        // Its scripts' line to Drift goes with it.
        let content = web.configuration().userContentController();
        content.removeAllScriptMessageHandlers();
        let _: () = msg_send![&**web, _close];
    }
    let view: &NSView = web;
    view.removeFromSuperview();
}

/// Closes everything, as the window goes.
pub fn close_all() {
    crate::fetch::ending();
    crate::mini::close_all();
    let (views, ui) = app(|app| {
        app.ui_ready = false;
        app.order.clear();
        app.layout = Default::default();
        app.focus = Target::Ui;
        (app.views.drain().map(|(_, view)| view.web).collect::<Vec<_>>(), app.ui.take())
    });
    for web in views {
        retire(&web);
    }
    if let Some(ui) = ui {
        unsafe {
            ui.web.setNavigationDelegate(None);
            ui.web.setUIDelegate(None);
            ui.web.configuration().userContentController().removeAllScriptMessageHandlers();
        }
        let view: &NSView = &ui.web;
        view.removeFromSuperview();
    }
}

pub fn web(id: &str) -> Option<Retained<WebView>> {
    app(|app| app.views.get(id).map(|view| view.web.clone()))
}

/// Gives the keyboard to a page, or to the interface.
pub fn focus(target: Target) {
    // A page in a mini window has that window's keyboard already.
    if matches!(&target, Target::Page(id) if app(|app| app.views.get(id).is_some_and(|view| view.mini))) {
        return;
    }
    let (window, web) = app(|app| (app.window.clone(), app.view(&target).map(|view| view.web.clone())));
    if let (Some(window), Some(web)) = (window, web) {
        let view: &NSView = &web;
        window.makeFirstResponder(Some(view));
    }
    app(|app| app.focus = target);
}

/// Websites that follow the system's colours follow Drift's, or what the settings choose. A site that has been made dark or light keeps its own side.
pub fn apply_theme(id: &str, web: &WebView) {
    let (theme, dark) = app(|app| (app.settings.get("siteTheme").and_then(Value::as_str).unwrap_or("").to_string(), app.dark));
    let asked = app(|app| app.views.get(id).and_then(|view| view.scheme));
    let dark = asked.or_else(|| crate::page::side(id)).unwrap_or(match theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => dark,
    });
    let name = unsafe { if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } };
    let view: &NSView = web;
    view.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
}

/// Applies the settings to every page: a change to how scripts start shows from each page's next
/// load, the rest at once.
pub fn apply_everywhere() {
    let pages: Vec<(String, Retained<WebView>)> = app(|app| app.views.iter().map(|(id, view)| (id.clone(), view.web.clone())).collect());
    let Some(mtm) = MainThreadMarker::new() else { return };
    let warn = setting_bool("smartScreen", false);
    let rest = setting_bool("restCovered", true);
    for (id, web) in &pages {
        apply_theme(id, web);
        unsafe {
            web.apply_swipe();
            let config = web.configuration();
            config.preferences().setFraudulentWebsiteWarningEnabled(warn);
            set_keep_pages(&config.preferences());
            set_occlusion(web, rest && !crate::peek::held(id));
        }
        if !id.starts_with('~') {
            let content = unsafe { web.configuration().userContentController() };
            give_scripts(id, &content, mtm);
        }
    }
    crate::links::tell(&pages.iter().filter(|(id, _)| !id.starts_with('~')).map(|(_, web)| web.clone()).collect::<Vec<_>>());
}

/// A page isn't asleep any more: it's told what it couldn't be meanwhile, as WebKit stops Drift if
/// it's said to one that is.
pub fn woken(web: &WKWebView) {
    let Some((web, muted)) = app(|app| app.id_of(web).map(|id| (app.views[&id].web.clone(), app.muted.get(&id).copied()))) else { return };
    web.apply_swipe();
    if let Some(on) = muted {
        set_muted(&web, on);
    }
}

/// Instant back and forward: WebKit keeps the pages a tab has just left, ready to show again.
/// Off unless it's turned on, as on Windows.
fn set_keep_pages(preferences: &objc2_web_kit::WKPreferences) {
    if responds(preferences, sel!(_setUsesPageCache:)) {
        unsafe {
            let _: () = msg_send![preferences, _setUsesPageCache: setting_bool("keepPages", false)];
        }
    }
}

/// Has a page rest while it's covered, or not, as the settings say.
pub fn rest_covered(web: &WKWebView) {
    set_occlusion(web, setting_bool("restCovered", true));
}

/// Whether a page that's covered by other windows is treated as hidden, and so rests.
pub fn set_occlusion(web: &WKWebView, on: bool) {
    let on = on && !util::quiet();
    if responds(web, sel!(_setWindowOcclusionDetectionEnabled:)) {
        unsafe {
            let _: () = msg_send![web, _setWindowOcclusionDetectionEnabled: on];
        }
    }
}

pub fn responds(object: &AnyObject, selector: objc2::runtime::Sel) -> bool {
    unsafe { msg_send![object, respondsToSelector: selector] }
}

// ---------- Sound ----------

/// Mutes a page, or lets it play. One that's asleep is told once it's woken: see [`woken`].
pub fn set_muted(web: &WKWebView, on: bool) {
    if !crate::rest::resting(web) && responds(web, sel!(_setPageMuted:)) {
        unsafe {
            let _: () = msg_send![web, _setPageMuted: if on { 1usize } else { 0usize }];
        }
    }
}

pub fn is_muted(web: &WKWebView) -> bool {
    if !responds(web, sel!(_mediaMutedState)) {
        return false;
    }
    let state: usize = unsafe { msg_send![web, _mediaMutedState] };
    state & 1 == 1
}

pub fn is_playing(web: &WKWebView) -> bool {
    if !responds(web, sel!(_isPlayingAudio)) {
        return false;
    }
    let playing: Bool = unsafe { msg_send![web, _isPlayingAudio] };
    playing.as_bool()
}

/// The name of the event the volume script is spoken to with, made afresh each run so a page
/// can't say it.
fn sound_word() -> &'static String {
    static WORD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    WORD.get_or_init(|| format!("drift-{}", random_word()))
}

pub fn random_word() -> String {
    use std::hash::{BuildHasher, Hasher};
    (0..2).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect()
}

fn sound_script(level: f64) -> String {
    VOLUME.replace("__SWITCH__", sound_word()).replace("__LEVEL__", &format!("{level:.3}"))
}

/// Sets how loud a tab plays, from 0 to 1. The documents it's showing are told at once; with
/// `settled`, the ones it loads from now on start at that level too.
pub fn set_volume(id: &str, level: f64, settled: bool) {
    let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 1.0 };
    let was = app(|app| if level < 1.0 { app.volumes.insert(id.to_string(), level) } else { app.volumes.remove(id) }).unwrap_or(1.0);
    let Some((web, frames)) = app(|app| app.views.get(id).map(|view| (view.web.clone(), view.frames.clone()))) else { return };
    let Some(mtm) = MainThreadMarker::new() else { return };
    if crate::rest::sleeping(&web) {
        let id = id.to_string();
        // Put back as it was, for the call once it's awake to see the same change.
        app(|app| if was < 1.0 { app.volumes.insert(id.clone(), was) } else { app.volumes.remove(&id) });
        return crate::rest::awake(&web, move || set_volume(&id, level, settled));
    }
    if was < 1.0 || level < 1.0 {
        let say = format!("dispatchEvent(new CustomEvent({}, {{ cancelable: true, detail: {level:.3} }}))", json!(sound_word()));
        let live = if level < 1.0 { format!("if ({say}) {{ {} }}", sound_script(level)) } else { say };
        let world = unsafe { WKContentWorld::pageWorld(mtm) };
        run_quietly(&web, &live, None, &world);
        for frame in frames.iter().filter(|frame| !unsafe { frame.isMainFrame() }) {
            run_quietly(&web, &live, Some(frame), &world);
        }
    }
    if settled {
        let content = unsafe { web.configuration().userContentController() };
        give_scripts(id, &content, mtm);
    }
}

// ---------- Vim keys ----------

fn keys_words() -> &'static (String, String) {
    static WORDS: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    WORDS.get_or_init(|| (random_word(), format!("drift-{}", random_word())))
}

fn keys_script(binds: &str) -> String {
    let (key, switch) = keys_words();
    VIM.replace("__KEY__", key).replace("__SWITCH__", switch).replace("__BINDS__", &json!(binds).to_string())
}

/// Every Vim key there is, which the interface reads too: see ui/shared/vim.js.
fn vim_list() -> &'static [Value] {
    static LIST: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str(include_str!("../../../ui/shared/vim.json")).unwrap_or_default())
}

/// What each Vim key does with these settings, as `{ "j": "down" }`, or nothing with them off. The
/// same as `vimBinds` in ui/shared/vim.js.
pub fn vim_binds(settings: &Value) -> Option<String> {
    if !settings.get("vimKeys").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let off = settings.get("vimOff").and_then(Value::as_array);
    let mut binds = serde_json::Map::new();
    for each in vim_list() {
        let id = &each["id"];
        if off.is_some_and(|off| off.contains(id)) {
            continue;
        }
        let own = settings.get("vimBinds").and_then(|own| own.get(id.as_str()?)).and_then(Value::as_array);
        for key in own.or(each["keys"].as_array()).into_iter().flatten().filter_map(Value::as_str) {
            binds.entry(key).or_insert_with(|| id.clone());
        }
    }
    Some(Value::Object(binds).to_string())
}

/// What the Vim keys script asked for, by opening a window at `address`: the interface is told,
/// if the request has the word only that script knows. Answers whether it was such a request.
pub fn keys_asked(id: &str, address: &str) -> bool {
    let word = format!("#{}.", keys_words().0);
    let Some((_, asked)) = address.split_once(&word) else { return false };
    let asked = asked.to_string();
    let id = id.to_string();
    later(move || match asked.strip_prefix("key.") {
        Some(key) => keys_press(&id, key),
        None => emit(json!({ "e": "vim", "id": id, "do": asked })),
    });
    true
}

/// What says `detail` to the Vim keys script, in a document that has it.
fn keys_saying(detail: &str) -> String {
    format!("dispatchEvent(new CustomEvent({}, {{ cancelable: true, detail: {} }}))", json!(keys_words().1), json!(detail))
}

/// Has the Vim keys script in a page's main frame do something, for a key pressed in a frame
/// inside it that had no use for it, or in the interface. Only what's done in a page: scrolling
/// and link hints. It's a key the person pressed, so the page may take it for one: a hint has to be
/// able to open a link.
pub fn keys_press(id: &str, what: &str) {
    if !setting_bool("vimKeys", false) || !vim_list().iter().any(|each| each["id"] == what && each["page"] == true) {
        return;
    }
    if let Some(web) = web(id) {
        ask_as(&web, None, World::Drift, true, &keys_saying(&format!("k{what}")), |_| {});
    }
}

/// Turns the Vim keys on, off or to what they've been changed to in the pages that are showing
/// now, the frames inside them included. `was` is what each did before.
pub fn apply_keys(was: Option<String>) {
    let wanted = app(|app| vim_binds(&app.settings));
    if was == wanted {
        return;
    }
    // The script itself sees to a document that has it already, and only needs telling.
    let script = wanted.map_or_else(|| keys_saying("0"), |binds| keys_script(&binds));
    let pages: Vec<Retained<WebView>> = app(|app| app.views.iter().filter(|(id, _)| !id.starts_with('~')).map(|(_, view)| view.web.clone()).collect());
    for web in pages {
        let script = script.clone();
        each_frame(&web.clone(), move |frames| {
            let Some(mtm) = MainThreadMarker::new() else { return };
            for frame in frames {
                run_quietly(&web, &script, frame.as_deref(), &drift_world(mtm));
            }
        });
    }
}

/// Finds the documents a page is showing: none for the page itself, then each frame inside it.
/// They're only good for what's done with them at once.
pub fn each_frame(web: &WKWebView, then: impl FnOnce(Vec<Option<Retained<WKFrameInfo>>>) + 'static) {
    if crate::rest::sleeping(web) {
        let page = web.retain();
        return crate::rest::awake(web, move || each_frame(&page, then));
    }
    if !responds(web, sel!(_frames:)) {
        return then(vec![None]);
    }
    let then = RefCell::new(Some(then));
    let found = block2::RcBlock::new(move |tree: *mut AnyObject| {
        let mut frames = vec![None];
        if let Some(tree) = unsafe { tree.as_ref() } {
            inside(tree, &mut frames);
        }
        let then = then.borrow_mut().take();
        if let Some(then) = then {
            then(frames);
        }
    });
    unsafe {
        let _: () = msg_send![web, _frames: &*found];
    }
}

/// Gathers what's inside one of WebKit's `_WKFrameTreeNode`s.
fn inside(node: &AnyObject, frames: &mut Vec<Option<Retained<WKFrameInfo>>>) {
    let children: Option<Retained<objc2_foundation::NSArray<AnyObject>>> = unsafe { msg_send![node, childFrames] };
    for child in children.iter().flat_map(|children| children.iter()) {
        let info: Option<Retained<WKFrameInfo>> = unsafe { msg_send![&*child, info] };
        if info.is_some() {
            frames.push(info);
        }
        inside(&child, frames);
    }
}

// ---------- Zoom, find, print, the inspector ----------

pub fn set_zoom(id: &str, factor: f64) {
    let factor = if factor.is_finite() { factor.clamp(0.25, 5.0) } else { 1.0 };
    let Some(web) = app(|app| {
        let view = app.views.get_mut(id)?;
        view.zoom = factor;
        Some(view.web.clone())
    }) else {
        return;
    };
    unsafe {
        web.setPageZoom(factor);
        // Back to normal is back from a pinch too.
        if factor == 1.0 && web.magnification() != 1.0 {
            web.setMagnification(1.0);
        }
    }
    emit(json!({ "e": "view", "id": id, "zoom": factor }));
}

/// The sizes zooming goes through, one step at a time.
const ZOOMS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

/// Zooms a page in or out by one step.
pub fn step_zoom(id: &str, by: i64) {
    let Some(now) = app(|app| app.views.get(id).map(|view| view.zoom)) else { return };
    let next = if by > 0 { ZOOMS.iter().find(|step| **step > now + 0.01) } else { ZOOMS.iter().rev().find(|step| **step < now - 0.01) };
    if let Some(next) = next {
        set_zoom(id, *next);
    }
}

/// Looks for `text` in a page, forwards or back from the last match, and answers with whether it
/// was found and how many times it's there.
pub fn find(id: &str, text: &str, back: bool, answer: impl FnOnce(Value) + 'static) {
    let Some(web) = web(id) else { return answer(Value::Null) };
    let Some(mtm) = MainThreadMarker::new() else { return answer(Value::Null) };
    if crate::rest::sleeping(&web) {
        let (id, text) = (id.to_string(), text.to_string());
        return crate::rest::awake(&web, move || find(&id, &text, back, answer));
    }
    if text.is_empty() {
        clear_find(&web);
        return answer(json!({ "found": false, "count": 0 }));
    }
    let config = unsafe { objc2_web_kit::WKFindConfiguration::new(mtm) };
    unsafe {
        config.setBackwards(back);
        config.setCaseSensitive(false);
        config.setWraps(true);
    }
    let answer = RefCell::new(Some(answer));
    let page = web.clone();
    let query = text.to_string();
    let done = block2::RcBlock::new(move |result: std::ptr::NonNull<objc2_web_kit::WKFindResult>| {
        let found = unsafe { result.as_ref().matchFound() };
        if let Some(answer) = answer.borrow_mut().take() {
            count_matches(&page, &query, found, answer);
        }
    });
    unsafe { web.findString_withConfiguration_completionHandler(&ns(text), Some(&config), &done) };
}

/// How many times the text is in the page, counted in Drift's own script world.
fn count_matches(web: &WKWebView, text: &str, found: bool, answer: impl FnOnce(Value) + 'static) {
    let script = format!(
        "(() => {{ const q = {}.toLowerCase(); if (!q || !document.body) return 0; let n = 0; const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT); \
         while (walk.nextNode() && n < 1000) {{ const node = walk.currentNode; const parent = node.parentElement; if (parent && (parent.closest('script,style,noscript') || !parent.getClientRects().length)) continue; \
         const t = node.data.toLowerCase(); let i = t.indexOf(q); while (i >= 0 && n < 1000) {{ n++; i = t.indexOf(q, i + q.length); }} }} return n; }})()",
        json!(text)
    );
    ask(web, &script, move |count| answer(json!({ "found": found, "count": count.as_i64().unwrap_or(0).max(i64::from(found)) })));
}

/// Takes away what finding left selected.
pub fn clear_find(web: &WKWebView) {
    run_in_drift(web, "getSelection()?.removeAllRanges()");
}

/// The window a page is in: the main one, or a mini window of its own.
pub fn window_of(id: &str) -> Option<Retained<objc2_app_kit::NSWindow>> {
    crate::mini::window_of(id).or_else(|| app(|app| app.window.clone()))
}

/// Prints a page, in the Mac's own print sheet.
pub fn print(id: &str) {
    print_to(id, None);
}

/// Prints a page: with the print panel, or straight into a PDF at `file`, for the test door.
pub fn print_to(id: &str, file: Option<&str>) {
    let (Some(web), Some(window)) = (web(id), window_of(id)) else { return };
    if crate::rest::sleeping(&web) {
        let (id, file) = (id.to_string(), file.map(str::to_string));
        return crate::rest::awake(&web, move || print_to(&id, file.as_deref()));
    }
    let info = objc2_app_kit::NSPrintInfo::sharedPrintInfo();
    let info = match file {
        Some(file) => {
            let copy: Retained<objc2_app_kit::NSPrintInfo> = unsafe { msg_send![&*info, copy] };
            copy.setJobDisposition(unsafe { objc2_app_kit::NSPrintSaveJob });
            unsafe { copy.dictionary().setObject_forKey(&*objc2_foundation::NSURL::fileURLWithPath(&util::ns(file)), objc2::runtime::ProtocolObject::from_ref(objc2_foundation::ns_string!("NSJobSavingURL"))) };
            copy
        }
        None => info,
    };
    let operation = unsafe { web.printOperationWithPrintInfo(&info) };
    operation.setShowsPrintPanel(file.is_none());
    operation.setShowsProgressPanel(file.is_none());
    // WebKit's print operation needs a view of the right size to lay the page out in.
    if let Some(view) = operation.view() {
        let frame = web.frame();
        view.setFrame(frame);
    }
    unsafe { operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(&window, None, None, std::ptr::null_mut()) };
}

/// Opens Web Inspector for a web view.
pub fn inspect(web: &WKWebView) {
    unsafe {
        web.setInspectable(true);
        if !responds(web, sel!(_inspector)) {
            return;
        }
        let inspector: Option<Retained<AnyObject>> = msg_send![web, _inspector];
        if let Some(inspector) = inspector {
            let _: () = msg_send![&*inspector, show];
            detach(inspector, 30);
        }
    }
}

/// Moves Web Inspector into a window of its own once it has docked: there, it would sit in the
/// pane Drift lays out by itself, and be drawn out of place. Looks every tenth of a second.
fn detach(inspector: Retained<AnyObject>, tries: u32) {
    unsafe {
        if !responds(&inspector, sel!(detach)) || !responds(&inspector, sel!(inspectorWebView)) {
            return;
        }
        let page: Option<Retained<NSView>> = msg_send![&*inspector, inspectorWebView];
        let docked = page.and_then(|page| page.window()).zip(app(|app| app.window.clone())).is_some_and(|(its, ours)| std::ptr::eq(&*its, &*ours));
        if docked {
            let _: () = msg_send![&*inspector, detach];
        } else if tries > 0 {
            crate::app::after(100, move || detach(inspector, tries - 1));
        }
    }
}

/// A page that is busy shouldn't be put to rest: one playing sound, in full screen, or using the
/// camera or microphone, with a file on its way, or with a mini window it opened.
pub fn busy(id: &str) -> bool {
    let Some(web) = web(id) else { return false };
    if crate::downloads::busy(id) || crate::mini::opened_by(id) {
        return true;
    }
    unsafe {
        is_playing(&web)
            || web.fullscreenState() != objc2_web_kit::WKFullscreenState::NotInFullscreen
            || web.cameraCaptureState() != objc2_web_kit::WKMediaCaptureState::None
            || web.microphoneCaptureState() != objc2_web_kit::WKMediaCaptureState::None
    }
}

/// Makes a menu item that does `act` with Drift's menu target.
pub fn menu_item(title: &str, act: Value, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(title), Some(sel!(pick:)), &ns("")) };
    let target = pages::menu_target(mtm);
    unsafe {
        item.setTarget(Some(&target));
        item.setRepresentedObject(Some(&ns(&act.to_string())));
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binds(settings: Value) -> Value {
        vim_binds(&settings).map_or(Value::Null, |binds| serde_json::from_str(&binds).unwrap())
    }

    #[test]
    fn vim_keys_are_off_until_turned_on() {
        assert_eq!(binds(json!({})), Value::Null);
        assert_eq!(binds(json!({ "vimKeys": false, "vimBinds": { "down": ["s"] } })), Value::Null);
        let begun = binds(json!({ "vimKeys": true }));
        assert_eq!((&begun["j"], &begun["gg"], &begun["O"], &begun["?"]), (&json!("down"), &json!("top"), &json!("new"), &json!("help")));
    }

    #[test]
    fn vim_keys_can_be_changed_one_by_one() {
        let changed = binds(json!({ "vimKeys": true, "vimOff": ["close", "gone"], "vimBinds": { "down": ["s", "zj"], "up": [], "next": "nonsense" } }));
        assert_eq!((&changed["s"], &changed["zj"]), (&json!("down"), &json!("down")));
        assert!(["j", "k", "x"].iter().all(|key| changed.get(key).is_none()));
        // What isn't a list of keys is passed over.
        assert_eq!(changed["J"], json!("next"));
    }

    #[test]
    fn the_vim_script_is_whole() {
        let script = keys_script(&vim_binds(&json!({ "vimKeys": true })).unwrap());
        assert!(!script.contains("__BINDS__") && !script.contains("__KEY__") && !script.contains("__SWITCH__"));
    }
}
