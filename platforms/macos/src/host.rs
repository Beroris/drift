//! The app as macOS sees it: starting, the window's buttons, Command+Q, the Dock, links opened
//! from other apps, and the keyboard.
//!
//! Closing the window (the red button) closes every page but leaves Drift running, as Mac
//! browsers do; clicking Drift in the Dock opens the window again with the tabs it had.

use crate::app::{Closing, View, after, app, emit};
use crate::keys::{self, Press, State};
use crate::layout::Target;
use crate::util::{self, ns};
use crate::{bridge, log, web, window};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::NSObjectNSKeyValueObserverRegistration;
use objc2_app_kit::{NSAlert, NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSView, NSWindowDelegate};
use objc2_foundation::{NSArray, NSDictionary, NSNotification, NSObject, NSString, NSURL};
use serde_json::json;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;

thread_local! {
    /// The last key that Drift heard and a page was given too, and which page.
    static SHARED: RefCell<Option<(Retained<NSEvent>, Target)>> = const { RefCell::new(None) };
    static DELEGATE: RefCell<Option<Retained<Host>>> = const { RefCell::new(None) };
    static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    /// Command+Q is waiting for the interface to write down its tabs.
    static QUITTING: RefCell<bool> = const { RefCell::new(false) };
    /// It has: the next request to quit goes through.
    static FINISHED: RefCell<bool> = const { RefCell::new(false) };
}

define_class!(
    /// The app's delegate and the window's.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftHost"]
    pub struct Host;

    unsafe impl NSObjectProtocol for Host {}

    unsafe impl NSApplicationDelegate for Host {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            let Some(mtm) = MainThreadMarker::new() else { return };
            started(mtm);
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _sender: &NSApplication) -> NSApplicationTerminateReply {
            should_terminate()
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _sender: &NSApplication, _visible: bool) -> bool {
            bring_back();
            true
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _application: &NSApplication, urls: &NSArray<NSURL>) {
            let addresses: Vec<String> = urls.iter().map(|url| util::url_text(Some(&url))).filter(|address| !address.is_empty()).collect();
            log!("asked to open {} address(es)", addresses.len());
            bridge::open_from_outside(addresses);
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            window::save_frame();
            crate::pipe::close();
            crate::private::leave();
            let (asked, settings) = app(|app| (app.update, app.settings.clone()));
            if !crate::private::is() && crate::update::wanted(asked, &settings) {
                // It takes a moment, and nothing in the window would answer.
                if let Some(window) = app(|app| app.window.clone()) {
                    window.orderOut(None);
                }
                crate::update::put_in();
            }
            if app(|app| app.restart) {
                restart();
            }
            log!("quit");
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn secure_state(&self, _app: &NSApplication) -> bool {
            true
        }
    }

    unsafe impl NSWindowDelegate for Host {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _sender: &objc2_app_kit::NSWindow) -> bool {
            close_window();
            false
        }

        #[unsafe(method(windowDidResize:))]
        fn did_resize(&self, _notification: &NSNotification) {
            window::resized();
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn did_end_live_resize(&self, _notification: &NSNotification) {
            window::save_frame();
        }

        #[unsafe(method(windowDidMove:))]
        fn did_move(&self, _notification: &NSNotification) {
            window::save_frame();
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _notification: &NSNotification) {
            crate::sync::front();
            crate::app::report_window();
            window::place_lights();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _notification: &NSNotification) {
            crate::app::report_window();
            window::place_lights();
        }

        /// It has been covered, hidden or minimised, or can be seen again.
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn did_change_occlusion(&self, _notification: &NSNotification) {
            let seen = app(|app| app.window.as_ref().is_some_and(|window| window.occlusionState().contains(objc2_app_kit::NSWindowOcclusionState::Visible)));
            // A test run sits behind other windows all along.
            crate::sync::seen(seen || util::quiet());
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn did_enter_full_screen(&self, _notification: &NSNotification) {
            window::resized();
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn did_exit_full_screen(&self, _notification: &NSNotification) {
            window::resized();
        }

        #[unsafe(method(windowDidChangeBackingProperties:))]
        fn did_change_backing(&self, _notification: &NSNotification) {
            window::resized();
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn did_deminiaturize(&self, _notification: &NSNotification) {
            window::place_lights();
        }
    }

    impl Host {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe(&self, _key: Option<&NSString>, _object: Option<&AnyObject>, _change: Option<&NSDictionary>, _context: *mut c_void) {
            if let Some(mtm) = MainThreadMarker::new() {
                window::appearance_changed(mtm);
            }
        }
    }
);

pub fn delegate(mtm: MainThreadMarker) -> Retained<Host> {
    DELEGATE.with(|kept| kept.borrow_mut().get_or_insert_with(|| unsafe { msg_send![Host::alloc(mtm), init] }).clone())
}

/// Drift has started: the menu bar, the window, the interface, the keyboard.
fn started(mtm: MainThreadMarker) {
    log!("started, version {}, user agent adds {}", env!("CARGO_PKG_VERSION"), web::agent_name());
    crate::sync::init();
    crate::menu::build(mtm);
    let settings = bridge::stored("settings");
    let theme = settings.get("theme").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
    let dark = match theme.as_str() {
        "light" => false,
        "dark" => true,
        _ => window::system_dark(mtm),
    };
    app(|app| app.settings = settings);
    let window = window::create(mtm, dark);
    let host = delegate(mtm);
    window.setDelegate(Some(ProtocolObject::from_ref(&*host)));
    let application = NSApplication::sharedApplication(mtm);
    unsafe { application.addObserver_forKeyPath_options_context(&host, &ns("effectiveAppearance"), objc2_foundation::NSKeyValueObservingOptions::New, std::ptr::null_mut()) };
    watch_keys();
    // A private window has no extensions: what they keep would outlive it.
    if !crate::private::is() {
        crate::ext::start(mtm);
        crate::sync::start();
        crate::update::tidy();
    }
    crate::private::listen();
    open_interface(mtm);
    if util::quiet() || util::dev() {
        crate::door::start();
    }
}

/// Puts the interface in the window. The window shows once it has loaded.
fn open_interface(mtm: MainThreadMarker) {
    let Some(content) = window::content_view() else { return };
    let ui = web::create_ui(mtm);
    let view: &NSView = &ui;
    view.setFrame(content.bounds());
    content.addSubview(view);
    app(|app| {
        app.ui = Some(View::new(ui.clone()));
        app.ui_ready = false;
        app.closing = None;
    });
    window::arrange();
    // If the interface doesn't say it's ready, the window is shown anyway, so there's something
    // to look at.
    after(3000, || {
        if !app(|app| app.window.as_ref().is_some_and(|window| window.isVisible())) && app(|app| app.ui.is_some()) {
            log!("interface slow to start; showing the window anyway");
            show_window();
        }
    });
}

/// The interface has loaded and been told how things are.
pub fn interface_ready() {
    show_window();
    window::place_lights();
    let ui = app(|app| app.ui.as_ref().map(|ui| ui.web.clone()));
    if let Some(ui) = ui {
        let _ = ui;
        web::focus(Target::Ui);
    }
}

fn show_window() {
    let Some(window) = app(|app| app.window.clone()) else { return };
    if window.isVisible() {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    if util::quiet() {
        // A test run stays behind every other window and never takes the keyboard.
        window.orderBack(None);
    } else {
        window.makeKeyAndOrderFront(None);
        let application = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)]
        application.activateIgnoringOtherApps(true);
    }
    window::resized();
}

/// Brings the window back: from the Dock, or for a link opened from another app.
pub fn bring_back() {
    let (window, has_ui) = app(|app| (app.window.clone(), app.ui.is_some()));
    let Some(window) = window else { return };
    let Some(mtm) = MainThreadMarker::new() else { return };
    if !has_ui {
        log!("window opened again");
        open_interface(mtm);
        return;
    }
    if util::quiet() {
        return;
    }
    if window.isMiniaturized() {
        window.deminiaturize(None);
    }
    window.makeKeyAndOrderFront(None);
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
}

/// The red button, or Shift+Command+W: the interface writes down its tabs, then the window
/// closes with every page in it. Drift keeps running.
pub fn close_window() {
    let ready = app(|app| {
        if app.closing.is_none() {
            app.closing = Some(Closing::Window);
        }
        app.ui_ready
    });
    if ready {
        emit(json!({ "e": "quit" }));
        after(800, || {
            if app(|app| app.closing == Some(Closing::Window)) {
                log!("interface didn't answer; closing the window");
                interface_done();
            }
        });
    } else {
        interface_done();
    }
}

/// Command+Q, the Dock's Quit, or a restart.
pub fn quit_app() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).terminate(None);
    }
}

fn should_terminate() -> NSApplicationTerminateReply {
    log!("asked to quit");
    // The interface has written down its tabs: now Drift goes.
    if FINISHED.with(|finished| *finished.borrow()) {
        return NSApplicationTerminateReply::TerminateNow;
    }
    if QUITTING.with(|quitting| *quitting.borrow()) {
        return NSApplicationTerminateReply::TerminateCancel;
    }
    let (ready, running) = (app(|app| app.ui_ready), crate::downloads::running());
    // Whoever asked for a new version has been told of the downloads already.
    if running > 0 && !util::quiet() && !app(|app| app.update)
        && let Some(mtm) = MainThreadMarker::new() {
            let alert = NSAlert::new(mtm);
            alert.setMessageText(&ns(if running == 1 { "A download is in progress. Quit anyway?" } else { "Downloads are in progress. Quit anyway?" }));
            alert.setInformativeText(&ns("Quitting stops them, and they won't finish."));
            alert.addButtonWithTitle(&ns("Quit"));
            alert.addButtonWithTitle(&ns("Cancel"));
            if alert.runModal() != objc2_app_kit::NSAlertFirstButtonReturn {
                app(|app| app.restart = false);
                return NSApplicationTerminateReply::TerminateCancel;
            }
        }
    if !ready {
        web::close_all();
        return NSApplicationTerminateReply::TerminateNow;
    }
    QUITTING.with(|quitting| *quitting.borrow_mut() = true);
    app(|app| app.closing = Some(Closing::App));
    emit(json!({ "e": "quit" }));
    after(800, || {
        if QUITTING.with(|quitting| *quitting.borrow()) {
            log!("interface didn't answer; quitting");
            interface_done();
        }
    });
    // Not TerminateLater: while AppKit waits on that, the main queue doesn't run, and neither
    // does the interface's answer. Drift asks again once the interface has answered.
    NSApplicationTerminateReply::TerminateCancel
}

/// The interface has written down its tabs (or took too long): close what's closing.
pub fn interface_done() {
    let closing = app(|app| app.closing.take());
    log!("interface done, closing {closing:?}");
    window::save_frame();
    match closing {
        // What's to be wiped on the way out is wiped first.
        Some(Closing::App) => crate::leave::finish(|| {
            web::close_all();
            QUITTING.with(|quitting| *quitting.borrow_mut() = false);
            FINISHED.with(|finished| *finished.borrow_mut() = true);
            quit_app();
        }),
        // A private window is all there is to its run of Drift.
        _ if crate::private::is() => {
            web::close_all();
            FINISHED.with(|finished| *finished.borrow_mut() = true);
            quit_app();
        }
        _ => {
            crate::agents::interface_gone();
            web::close_all();
            if let Some(window) = app(|app| app.window.clone()) {
                window.orderOut(None);
            }
            log!("window closed; still running");
        }
    }
}

/// Starts Drift again, once this one has gone: the same program, with the same settings.
fn restart() {
    let bundle = objc2_foundation::NSBundle::mainBundle().bundlePath().to_string();
    // A copy with a data folder of its own has been told so by its surroundings, which `open`
    // doesn't pass on.
    let result = if bundle.ends_with(".app") && !util::own_profile() {
        std::process::Command::new("/usr/bin/open").args(["-n", &bundle]).spawn()
    } else {
        match std::env::current_exe() {
            Ok(path) => std::process::Command::new(path).spawn(),
            Err(error) => Err(error),
        }
    };
    if let Err(error) = result {
        log!("restart failed: {error}");
    }
}

// ---------- The keyboard ----------

/// Watches keys pressed anywhere in Drift's window, before any web view sees them: Drift's
/// shortcuts are taken, the rest go where they were going.
fn watch_keys() {
    let handler = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        let event_ref = unsafe { event.as_ref() };
        if handle_key(event_ref) { std::ptr::null_mut() } else { event.as_ptr() }
    });
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown | NSEventMask::FlagsChanged, &handler) };
    MONITOR.with(|kept| *kept.borrow_mut() = monitor);
}

/// Answers whether the key was Drift's and is to be kept from whatever has the keyboard.
pub fn handle_key(event: &NSEvent) -> bool {
    let window = app(|app| app.window.clone());
    let Some(window) = window else { return false };
    // Only keys for Drift's window, and not while a sheet (a dialog, a panel) is over it.
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let Some(over) = event.window(mtm).filter(|over| over.attachedSheet().is_none()) else { return false };
    let mini = crate::mini::page_in(&over);
    if mini.is_none() && !std::ptr::eq(&*over, &*window) {
        return false;
    }
    if event.r#type() == NSEventType::FlagsChanged {
        if app(|app| app.switching) && !event.modifierFlags().contains(NSEventModifierFlags::Control) {
            ctrl_up();
        }
        return false;
    }
    let flags = event.modifierFlags();
    let chars = event.charactersIgnoringModifiers().map(|text| text.to_string()).unwrap_or_default();
    let press = Press {
        code: event.keyCode(),
        chars: &chars,
        cmd: flags.contains(NSEventModifierFlags::Command),
        ctrl: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        shift: flags.contains(NSEventModifierFlags::Shift),
    };
    if let Some(id) = mini {
        // A site's own dialogs and text come first: only what Drift does there is taken.
        let open = press.cmd && !press.ctrl && !press.alt && !press.shift && chars.eq_ignore_ascii_case("o");
        let name = if open { Some("ctrl+o".to_string()) } else { keys::shortcut(press, State::default()).filter(|(_, swallow)| *swallow).map(|(name, _)| name) };
        let Some(name) = name else {
            crate::agents::touched(&id);
            return false;
        };
        crate::mini::key(&id, &name);
        return true;
    }
    let (focus, switching, extensions, taken, freed, recording) = app(|app| (app.focus.clone(), app.switching, app.keys.clone(), app.taken.clone(), app.freed.clone(), app.recording));
    // WebKit gives the app a key its page had no use for once more, the very same event. Drift has
    // heard it already, and if the keyboard has moved since, whatever has it now mustn't.
    if let Some(to) = SHARED.with_borrow(|shared| shared.as_ref().filter(|(was, _)| std::ptr::eq(&**was, event)).map(|(_, to)| to.clone())) {
        return to != focus;
    }
    let page = matches!(focus, Target::Page(_));
    let state = State { page, switching, extensions: &extensions, taken: &taken, freed: &freed, recording };
    let pressed = press.pressed();
    let Some((name, swallow)) = keys::shortcut(press, state) else {
        if let Target::Page(id) = &focus {
            crate::agents::touched(id);
        }
        return false;
    };
    if !swallow {
        SHARED.set(Some((event.retain(), focus.clone())));
    }
    let id = match focus {
        Target::Page(id) => Some(id),
        Target::Ui => None,
    };
    emit(json!({ "e": "key", "key": name, "id": id, "press": pressed }));
    swallow
}

/// Presses a shortcut as if from the keyboard, for the test door.
pub fn press(name: &str) {
    let id = app(|app| match &app.focus {
        Target::Page(id) => Some(id.clone()),
        Target::Ui => None,
    });
    emit(json!({ "e": "key", "key": name, "id": id }));
}

/// The interface is walking the tabs with Control+Tab: it's told when Control comes up, which
/// may be anywhere, so it's looked at as well as listened for.
pub fn watch_ctrl() {
    if app(|app| std::mem::replace(&mut app.switching, true)) {
        return;
    }
    after(30, poll_ctrl);
}

fn poll_ctrl() {
    if !app(|app| app.switching) {
        return;
    }
    if NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Control) {
        after(30, poll_ctrl);
    } else {
        ctrl_up();
    }
}

fn ctrl_up() {
    if app(|app| std::mem::replace(&mut app.switching, false)) {
        emit(json!({ "e": "key", "key": "ctrl-up" }));
    }
}
