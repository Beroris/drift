//! Making and closing WebView2s, and listening to what they report.

use crate::app::{self, Context, Target, View, app, emit, later};
use crate::util::{self, key_held, wide};
use crate::{bridge, ext, jars, links, log, mini, private, secure};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, HCURSOR, SM_SHUTTINGDOWN};
use windows::core::{BOOL, HRESULT, IUnknown, Interface, PCWSTR, PWSTR};

// The loader is built into the exe, so there's no WebView2Loader.dll to ship beside it.
#[link(name = "WebView2LoaderStatic", kind = "static")]
unsafe extern "system" {
    fn CreateCoreWebView2EnvironmentWithOptions(browser_folder: PCWSTR, data_folder: PCWSTR, options: *mut c_void, handler: *mut c_void) -> HRESULT;
}

/// Reads a string a WebView2 getter hands back.
pub fn text(get: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut value = PWSTR::null();
    if get(&mut value).is_ok() { take_pwstr(value) } else { String::new() }
}

/// What a page asks for.
pub fn wanted(arguments: &ICoreWebView2PermissionRequestedEventArgs) -> COREWEBVIEW2_PERMISSION_KIND {
    let mut kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
    let _ = unsafe { arguments.PermissionKind(&mut kind) };
    kind
}

/// Says no to what a page asks for, here and this once: the engine would keep the no for the site, and the
/// owner's own tabs there would be refused as well, for good and without a word.
pub fn refuse(arguments: &ICoreWebView2PermissionRequestedEventArgs) -> windows::core::Result<()> {
    unsafe {
        arguments.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
        arguments.cast::<ICoreWebView2PermissionRequestedEventArgs3>()?.SetSavesInProfile(false)
    }
}

pub fn flag(get: impl FnOnce(*mut BOOL) -> windows::core::Result<()>) -> bool {
    let mut value = BOOL::default();
    get(&mut value).is_ok() && value.as_bool()
}

/// The switches the browser engine starts with, and the settings they came from. Those settings
/// can be given nowhere else, so changing one takes a restart. `extra` adds the switches typed
/// into the settings by hand.
fn switches(kept: &Value, extra: bool) -> (String, Value) {
    let on = |name: &str, default: bool| kept.get(name).and_then(Value::as_bool).unwrap_or(default);
    let (media, screen, gpu, autoplay, secure, keep) = (on("mediaKeys", true), on("smartScreen", false), on("gpu", true), on("autoplay", false), on("secureDns", false), on("keepPages", false));
    let typed = kept.get("flags").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let mut off: Vec<String> = ["msWebOOUI", "msPdfOOUI"].map(String::from).to_vec();
    if !screen {
        off.push("msSmartScreenProtection".into());
    }
    // Without it the engine leaves the keyboard's play, pause and skip keys to other apps.
    if !media {
        off.push("HardwareMediaKeyHandling".into());
    }
    // Left on, the engine looks names up over HTTPS whenever one of Windows' DNS servers is a
    // provider it knows, and takes that answer over the others'. A name the router answers for
    // the home network then gets its public address instead, which may not be reachable.
    if !secure {
        off.push("DnsOverHttpsUpgrade".into());
    }
    // The pages a tab has just left are kept whole, so Back and Forward show them at once.
    let mut extras: Vec<String> = if keep { vec!["BackForwardCache".into()] } else { Vec::new() };
    let mut rest: Vec<String> = Vec::new();
    // A video with sound waits for a click on its page. Without the feature, sites the engine
    // counts as "often played" would start anyway.
    if !autoplay {
        off.push("MediaEngagementBypassAutoplayPolicies".into());
        rest.push("--autoplay-policy=document-user-activation-required".into());
    } else {
        // Said outright: left to itself, the engine lets only sites that are "often played" start.
        rest.push("--autoplay-policy=no-user-gesture-required".into());
    }
    if !gpu {
        rest.push("--disable-gpu".into());
    }
    if extra {
        for switch in typed.split_whitespace() {
            // The engine heeds only the last list of features to turn on, and the last to turn
            // off, so the lists are joined.
            let named = |list: &str| list.split(',').filter(|feature| !feature.is_empty()).map(String::from).collect::<Vec<_>>();
            if let Some(list) = switch.strip_prefix("--disable-features=") {
                off.extend(named(list));
            } else if let Some(list) = switch.strip_prefix("--enable-features=") {
                extras.extend(named(list));
            } else {
                rest.push(switch.to_string());
            }
        }
    }
    if !extras.is_empty() {
        rest.push(format!("--enable-features={}", extras.join(",")));
    }
    if util::dev() {
        // `DRIFT_DEV_PORT` moves it, so two test copies can run side by side.
        let port = std::env::var("DRIFT_DEV_PORT").ok().and_then(|port| port.parse::<u16>().ok()).unwrap_or(9229);
        rest.push(format!("--remote-debugging-port={port}"));
    }
    let started = json!({ "mediaKeys": media, "smartScreen": screen, "gpu": gpu, "autoplay": autoplay, "secureDns": secure, "keepPages": keep, "flags": if extra { typed.as_str() } else { "" } });
    (format!("--disable-features={} {}", off.join(","), rest.join(" ")).trim().to_string(), started)
}

/// Starts the browser engine, then the interface.
pub fn start() {
    let kept = bridge::stored("settings");
    crate::agents::settled(&kept);
    app(|app| app.settings = kept);
    if !private::is() {
        ext::tell_blocker();
    }
    attempt(0, true, private::is());
}

/// The engine is already running with other switches: `ERROR_INVALID_STATE`, as an HRESULT.
const RUNNING_OTHERWISE: HRESULT = HRESULT(0x8007139Fu32 as i32);

thread_local! {
    /// The latest [`attempt`]: how many went before it, and what it was given.
    static ATTEMPT: std::cell::Cell<(u32, bool, bool)> = const { std::cell::Cell::new((0, true, false)) };
}

/// Tries again to start the engine, if it's another run's, still closing, that's in the way: as
/// it is just after a restart. Says whether it will.
fn again() -> bool {
    let (tries, extra, join) = ATTEMPT.get();
    if !join && tries >= 8 && private::window().is_some() {
        // It's a private window that holds it open, with the switches of an earlier run.
        later(move || attempt(0, extra, true));
    } else if tries < 60 {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            app::from_worker(move || attempt(tries + 1, extra, join));
        });
    } else {
        return false;
    }
    true
}

/// `join` is for an engine that another run of Drift has started, and keeps its switches.
fn attempt(tries: u32, extra: bool, join: bool) {
    ATTEMPT.set((tries, extra, join));
    let folder = wide(&util::profile_dir().to_string_lossy());
    let kept = app(|app| app.settings.clone());
    let (arguments, started) = switches(&if join { private::with_running(&kept) } else { kept }, extra);
    let typed = !started["flags"].as_str().unwrap_or("").is_empty();
    let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, environment| {
        let Some(environment) = environment.filter(|_| result.is_ok()) else {
            log!("no environment: {result:?}");
            let code = result.err().map(|error| error.code());
            if code == Some(RUNNING_OTHERWISE) && again() {
                // It will have another go.
            } else if typed {
                // A switch typed into the settings may be what stopped it.
                later(move || attempt(0, false, join));
            } else {
                bridge::fatal("Drift needs the Microsoft Edge WebView2 Runtime, and couldn't start it.");
            }
            return Ok(());
        };
        let _ = util::ENGINE.set(unsafe { text(|value| environment.BrowserVersionString(value)) });
        log!("environment ready: {}", util::engine());
        private::note_switches(&started);
        app(|app| {
            app.environment = Some(environment);
            app.started = started;
        });
        create(Target::Ui, None, None);
        Ok(())
    }));
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_additional_browser_arguments(arguments);
        options.set_are_browser_extensions_enabled(true);
        options.set_scroll_bar_style(COREWEBVIEW2_SCROLLBAR_STYLE_FLUENT_OVERLAY);
        let scheme = CoreWebView2CustomSchemeRegistration::new(bridge::SCHEME.to_string());
        scheme.set_treat_as_secure(true);
        scheme.set_has_authority_component(true);
        options.set_scheme_registrations(vec![Some(scheme.into())]);
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let result = unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), PCWSTR(folder.as_ptr()), options.as_raw(), made.as_raw()) };
    if result.is_err() {
        log!("environment failed: {result:?}");
        bridge::fatal("Drift needs the Microsoft Edge WebView2 Runtime, which isn't installed.");
    }
}

/// What to do once a view exists, before it goes anywhere. It's told `None` if the view was never
/// made, or was closed before it was.
pub type Then = Box<dyn FnOnce(Option<&ICoreWebView2>)>;

/// Holds a [`Then`] until the view exists. Let go of without being used, it says there's no view,
/// so whoever is waiting is never left waiting.
struct Handoff(Option<Then>);

impl Handoff {
    fn give(mut self, webview: &ICoreWebView2) {
        if let Some(then) = self.0.take() {
            then(Some(webview));
        }
    }
}

impl Drop for Handoff {
    fn drop(&mut self) {
        if let Some(then) = self.0.take() {
            then(None);
        }
    }
}

/// Makes a WebView2: the interface, or a page that goes to `address` once it exists.
pub fn create(target: Target, address: Option<String>, then: Option<Then>) {
    // Which of a tab's pages this is: it may be closed and have another before this one is there.
    thread_local!(static MADE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    let number = MADE.with(|made| made.replace(made.get() + 1));
    let (environment, hwnd) = app(|app| {
        if let Target::Page(id) = &target {
            app.pending.insert(id.clone(), (number, address));
        }
        (app.environment.clone(), app.hwnd)
    });
    let jar = if let Target::Page(id) = &target { jars::of(id) } else { String::new() };
    // A page in a mini window belongs to that window from the start.
    let hwnd = match &target {
        Target::Page(id) => mini::window(id).unwrap_or(hwnd),
        Target::Ui => hwnd,
    };
    // Whoever waits for a page that another one opened is told by its `then`, and the tab goes. A
    // tab the interface asked for stays, and it's for the interface to say so or to try again.
    let asked_for = then.is_none();
    let then = Handoff(then);
    let Some(environment) = environment.and_then(|environment| environment.cast::<ICoreWebView2Environment3>().ok()) else { return lost(&target, asked_for) };
    let wanted = target.clone();
    let made = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(move |result, comp| {
        let Some(comp) = comp.filter(|_| result.is_ok()) else {
            log!("no view for {target:?}: {result:?}");
            if let Target::Page(id) = &target {
                // Unless the tab was closed meanwhile, and may have another page.
                if app(|app| app.pending.get(id).is_none_or(|(each, _)| *each != number)) {
                    return Ok(());
                }
                lost(&target, asked_for);
            } else if result.err().is_some_and(|error| error.code() == RUNNING_OTHERWISE) && !again() {
                // The engine may only find out here that it's running with other switches.
                bridge::fatal("Drift couldn't start its browser engine, because an earlier copy of it is still closing. Try again in a moment.");
            }
            return Ok(());
        };
        if let Err(error) = made(&target, number, comp, then) {
            log!("view {target:?} failed: {error:?}");
            lost(&target, asked_for);
        }
        Ok(())
    }));
    let asked = match jars::options(&environment, &jar) {
        Some((environment, options)) => unsafe { environment.CreateCoreWebView2CompositionControllerWithOptions(hwnd, &options, &made) },
        // A page never ends up among the shared sign-ins when it was to have its own.
        None if !jar.is_empty() => Err(windows::core::Error::from(E_NOTIMPL)),
        None => make(hwnd, &made),
    };
    if let Err(error) = asked {
        log!("create failed: {error:?}");
        lost(&wanted, asked_for);
    }
}

/// A page couldn't be made. Nothing is left of it here, and the interface is told: `unmade` for a
/// tab it asked for, which stays in its list, and `closed` for one that a page opened.
fn lost(target: &Target, asked_for: bool) {
    let Target::Page(id) = target else { return };
    let (id, event) = (id.clone(), if asked_for && !crate::agents::glimpse(id) { "unmade" } else { "closed" });
    // Not from inside the call that asked for it.
    later(move || {
        close(&id);
        emit(json!({ "e": event, "id": id }));
    });
}

/// How a page stands, as the interface keeps it: for one it has asked for that's here already, or
/// all of them when the interface itself has started again and knows of none.
pub fn standing(id: &str) -> Option<Value> {
    let (webview, controller, loading) = app(|app| app.views.get(id).map(|view| (view.webview.clone(), view.controller.clone(), view.loading)))?;
    let mut zoom = 1.0;
    let (sound, icon) = (webview.cast::<ICoreWebView2_8>().ok(), webview.cast::<ICoreWebView2_15>().ok());
    unsafe {
        let _ = controller.ZoomFactor(&mut zoom);
        Some(json!({
            "id": id, "loading": loading, "zoom": zoom,
            "url": text(|value| webview.Source(value)), "title": text(|value| webview.DocumentTitle(value)),
            "icon": icon.map(|icon| text(|value| icon.FaviconUri(value))).unwrap_or_default(),
            "back": flag(|value| webview.CanGoBack(value)), "forward": flag(|value| webview.CanGoForward(value)),
            "audible": sound.is_some_and(|sound| flag(|value| sound.IsDocumentPlayingAudio(value))),
        }))
    }
}

/// Says again how a page stands.
pub fn tell(id: &str) {
    if let Some(Value::Object(mut standing)) = standing(id) {
        standing.insert("e".into(), json!("view"));
        emit(Value::Object(standing));
    }
}

/// How every page stands, for an interface that has started again: with whose sign-ins it has as
/// `jar`, and `stray` on one that's no tab of the owner's, being an AI tool's, a pop-up or a page
/// opened only to be pictured. `had` is on one that an AI tool had.
pub fn standings() -> Vec<Value> {
    let (pages, popup) = app(|app| (app.views.iter().filter(|(id, view)| !id.starts_with('~') && !view.mini).map(|(id, _)| id.clone()).collect::<Vec<String>>(), app.popup.clone()));
    let mut found: Vec<Value> = pages.iter().filter_map(|id| standing(id)).collect();
    for each in &mut found {
        let id = each["id"].as_str().unwrap_or("").to_string();
        each["jar"] = json!(jars::plain(&jars::of(&id)));
        each["had"] = json!(crate::agents::had(&id));
        each["stray"] = json!(crate::agents::owns(&id) || popup.as_deref() == Some(&id));
    }
    found
}

/// The page has begun to load, or has finished.
fn set_loading(id: &str, loading: bool) {
    app(|app| {
        if let Some(view) = app.views.get_mut(id) {
            view.loading = loading;
        }
    });
}

thread_local! {
    /// The engine has gone, and it has been seen to.
    static GONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// When the interface last stopped answering.
    static STUCK: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// How soon after starting the engine may go without Drift starting again for it: one that goes
/// this soon would only go again.
const TOO_SOON: std::time::Duration = std::time::Duration::from_secs(60);

/// The engine's main process has ended, and every page and the interface with it. None of them can
/// be brought back in this run, so Drift starts again, with its tabs as they were last saved.
fn engine_gone() {
    if GONE.replace(true) || bridge::closing() || unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
        return;
    }
    log!("the browser engine has gone");
    later(|| {
        if bridge::closing() {
            return;
        }
        if private::is() {
            bridge::fatal("The browser engine stopped, so this private window has to close.");
        } else if util::running_for() < TOO_SOON {
            bridge::fatal("The browser engine stopped just after it started. Your tabs are saved. Open Drift again to carry on.");
        } else {
            app(|app| (app.restart, app.ui_ready) = (true, false));
            bridge::quit();
        }
    });
}

/// Has the engine make a view for a window. In a private window it's made InPrivate, or not at
/// all.
pub fn make(hwnd: HWND, made: &ICoreWebView2CreateCoreWebView2CompositionControllerCompletedHandler) -> windows::core::Result<()> {
    let environment = app(|app| app.environment.clone()).ok_or(E_FAIL)?;
    unsafe {
        if !private::is() {
            return environment.cast::<ICoreWebView2Environment3>()?.CreateCoreWebView2CompositionController(hwnd, made);
        }
        let environment = environment.cast::<ICoreWebView2Environment10>()?;
        let options = environment.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(true)?;
        environment.CreateCoreWebView2CompositionControllerWithOptions(hwnd, &options, made)
    }
}

fn made(target: &Target, number: u64, comp: ICoreWebView2CompositionController, then: Handoff) -> windows::core::Result<()> {
    unsafe {
        let controller: ICoreWebView2Controller = comp.cast()?;
        // Closed while it was being made, though the tab may be waiting for another by now.
        let mut address = match target {
            Target::Page(id) => match app(|app| if app.pending.get(id).is_some_and(|(each, _)| *each == number) { app.pending.remove(id) } else { None }) {
                Some((_, address)) => address,
                None => {
                    shut(controller);
                    return Ok(());
                }
            },
            Target::Ui => None,
        };
        let webview = controller.CoreWebView2()?;
        let (device, root, pages) = app(|app| (app.device.clone(), app.root.clone(), app.pages.clone()));
        let (Some(device), Some(root), Some(pages)) = (device, root, pages) else { return Ok(()) };
        let visual = device.CreateVisual()?;
        comp.SetRootVisualTarget(&visual)?;
        controller.SetIsVisible(false)?;
        let small = matches!(target, Target::Page(id) if mini::hang(id, &visual));
        match target {
            Target::Ui => root.AddVisual(&visual, true, &pages)?,
            Target::Page(_) if small => {}
            // Below no other, which puts it in front of them all.
            Target::Page(_) => pages.AddVisual(&visual, false, None::<&IDCompositionVisual>)?,
        }
        device.Commit()?;
        let view = View { controller: controller.clone(), comp: comp.clone(), webview: webview.clone(), visual, bounds: RECT::default(), placed: RECT::default(), cut: false, fitted: false, fade: 1.0, shown: false, cursor: HCURSOR::default(), engine_id: String::new(), floating: false, keys: String::new(), sound: String::new(), frames: Vec::new(), mini: small, loading: address.is_some() };

        let mut token = 0i64;
        let cursor_of = target.clone();
        comp.add_CursorChanged(
            &CursorChangedEventHandler::create(Box::new(move |comp, _| {
                let Some(comp) = comp else { return Ok(()) };
                let mut cursor = HCURSOR::default();
                comp.Cursor(&mut cursor)?;
                let over = app(|app| {
                    if let Some(view) = app.view_mut(&cursor_of) {
                        view.cursor = cursor;
                    }
                    app.hover.as_ref() == Some(&cursor_of)
                }) || matches!(&cursor_of, Target::Page(id) if mini::over(id));
                if over && !cursor.is_invalid() {
                    windows::Win32::UI::WindowsAndMessaging::SetCursor(Some(cursor));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let focus_of = target.clone();
        controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |controller, _| {
                if let_go(controller.as_ref()) {
                    return Ok(());
                }
                // What has the keyboard in a mini window is no business of the main one's.
                if matches!(&focus_of, Target::Page(id) if mini::has(id)) {
                    return Ok(());
                }
                app(|app| app.focus = focus_of.clone());
                match &focus_of {
                    Target::Ui => emit(json!({ "e": "focus", "ui": true })),
                    Target::Page(id) => emit(json!({ "e": "focus", "ui": false, "id": id })),
                }
                Ok(())
            })),
            &mut token,
        )?;

        match target {
            Target::Ui => {
                setup_ui(&controller, &webview)?;
                app(|app| app.ui = Some(view));
                app::arrange();
                webview.Navigate(PCWSTR(wide(&format!("{}chrome/index.html", bridge::SITE)).as_ptr()))?;
                app::focus(Target::Ui);
                learn_engine_id(&Target::Ui, &webview);
                later(apply_profile);
                if !private::is() {
                    later(ext::start);
                }
            }
            Target::Page(id) => {
                if id.starts_with('~') {
                    // Outlook's goes to its address as a tab does, once it's listened to.
                    if !crate::outlook::dress(id, &controller, &webview)? && !crate::fetch::dress(id, &webview)? {
                        setup_unseen(id, &webview, address.take())?;
                    }
                } else {
                    setup_page(id, &controller, &webview)?;
                }
                learn_engine_id(target, &webview);
                app(|app| {
                    app.views.insert(id.clone(), view);
                    if !id.starts_with('~') && !small {
                        app.order.push(id.clone());
                    }
                });
                app::arrange();
                mini::filled(id);
                let (page, jar, name) = (webview.clone(), jars::of(id), id.clone());
                // Sent somewhere else from here on, it goes there instead.
                let going = address.map(|address| jars::bound(id, address));
                let go = move || {
                    then.give(&page);
                    if let Some(going) = going {
                        crate::media::starting(&name, &page, &going.borrow());
                        // In a jar that has only now been opened, once its extensions are there.
                        jars::depart(&name, &jar, &page, going);
                    }
                };
                if id.starts_with('~') {
                    go();
                } else {
                    // A tab goes nowhere until what keeps the engine's own pages out of sight is
                    // in place, or its first address, failing, would show one.
                    let ready = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, _| {
                        go();
                        Ok(())
                    }));
                    webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wide(HIDE_ENGINE_PAGE).as_ptr()), &ready)?;
                }
                // The interface asked for the keyboard to go to this page before it existed.
                if app(|app| app.focus == Target::Page(id.clone())) {
                    app::focus(Target::Page(id.clone()));
                }
            }
        }
    }
    Ok(())
}

/// Has a view's requests for Drift's own files come here to be answered, or stops them coming.
///
/// While they do, every request the view makes takes a detour through the host, and a page with
/// hundreds of files loads a fifth slower. So the interface always has it on, and a tab only
/// while it's on one of Drift's own pages.
fn own_files(webview: &ICoreWebView2, on: bool) -> windows::core::Result<()> {
    let filter = wide(&format!("{}*", bridge::SITE));
    unsafe {
        if on {
            webview.AddWebResourceRequestedFilter(PCWSTR(filter.as_ptr()), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
        } else {
            webview.RemoveWebResourceRequestedFilter(PCWSTR(filter.as_ptr()), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
        }
    }
}

/// Whether a tab's page has Drift's own files answered here, and the navigation to one of Drift's
/// pages that's still on its way, if there is one.
#[derive(Default)]
struct Ours {
    on: std::cell::Cell<bool>,
    coming: std::cell::Cell<Option<u64>>,
}

impl Ours {
    /// A change the engine refuses is tried again the next time it's wanted.
    fn set(&self, webview: &ICoreWebView2, on: bool) {
        if self.on.get() != on && own_files(webview, on).is_ok() {
            self.on.set(on);
        }
    }

    /// With nothing of Drift's on its way, the page that's there decides. A page being left
    /// keeps its files until the next one has taken its place, which it may never do.
    fn settle(&self, webview: &ICoreWebView2) {
        let there = unsafe { text(|value| webview.Source(value)) };
        if self.coming.get().is_none() && !there.is_empty() && !there.starts_with(bridge::SITE) {
            self.set(webview, false);
        }
    }
}

/// Answers a request for one of Drift's own files.
fn serve(webview: &ICoreWebView2, pages_only: bool) -> windows::core::Result<()> {
    unsafe {
        let mut token = 0i64;
        if !pages_only {
            own_files(webview, true)?;
        }
        webview.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                let address = text(|value| arguments.Request()?.Uri(value));
                if !address.starts_with(bridge::SITE) {
                    return Ok(());
                }
                let Some(environment) = app(|app| app.environment.clone()) else { return Ok(()) };
                let response = match bridge::asset(&address, pages_only) {
                    Some((kind, content)) => {
                        let headers = format!("Content-Type: {kind}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY");
                        environment.CreateWebResourceResponse(windows::Win32::UI::Shell::SHCreateMemStream(Some(&content)).as_ref(), 200, windows::core::w!("OK"), PCWSTR(wide(&headers).as_ptr()))?
                    }
                    None => environment.CreateWebResourceResponse(None, 404, windows::core::w!("Not Found"), windows::core::w!("Content-Type: text/plain"))?,
                };
                arguments.SetResponse(&response)
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Sets up a view that shows part of the interface: the whole of it, or a mini window's frame.
pub fn setup_frame(controller: &ICoreWebView2Controller, webview: &ICoreWebView2) -> windows::core::Result<()> {
    unsafe {
        let settings = webview.Settings()?;
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetIsZoomControlEnabled(false);
        let _ = settings.SetAreDefaultContextMenusEnabled(util::dev());
        let _ = settings.SetIsBuiltInErrorPageEnabled(false);
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = settings.SetAreBrowserAcceleratorKeysEnabled(false);
        }
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = settings.SetIsGeneralAutofillEnabled(false);
            let _ = settings.SetIsPasswordAutosaveEnabled(false);
        }
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings5>() {
            let _ = settings.SetIsPinchZoomEnabled(false);
        }
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings6>() {
            let _ = settings.SetIsSwipeNavigationEnabled(false);
        }
        // Lets the interface's style sheet say which parts drag the window.
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings9>() {
            let _ = settings.SetIsNonClientRegionSupportEnabled(true);
        }
        serve(webview, false)?;
        // Painted from the first frame, so a new window never flashes white.
        if let Ok(controller) = controller.cast::<ICoreWebView2Controller2>() {
            let shade = app::ground(app(|app| app.dark)) as u8;
            let _ = controller.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: shade, G: shade, B: shade });
        }
    }
    Ok(())
}

fn setup_ui(controller: &ICoreWebView2Controller, webview: &ICoreWebView2) -> windows::core::Result<()> {
    unsafe {
        setup_frame(controller, webview)?;
        // See-through wherever the interface draws nothing, so the pages under it show.
        if let Ok(controller) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = controller.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 0, R: 0, G: 0, B: 0 });
        }
        let mut token = 0i64;
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(|_, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                let from = text(|value| arguments.Source(value));
                if !from.starts_with(bridge::SITE) {
                    return Ok(());
                }
                let message = text(|value| arguments.WebMessageAsJson(value));
                if let Ok(message) = serde_json::from_str(&message) {
                    later(move || bridge::command(&Target::Ui, message));
                }
                Ok(())
            })),
            &mut token,
        )?;
        // The only windows the interface opens are the frames of mini windows.
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, arguments| {
                if let Some(arguments) = arguments {
                    arguments.SetHandled(true)?;
                    let named = arguments.cast::<ICoreWebView2NewWindowRequestedEventArgs2>().map(|named| text(|value| named.Name(value))).unwrap_or_default();
                    if named.starts_with(mini::FRAME) && text(|value| arguments.Uri(value)).starts_with(bridge::SITE) {
                        mini::dress(&named, &arguments)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        webview.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(|webview, arguments| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
                if let Some(arguments) = arguments {
                    let _ = arguments.ProcessFailedKind(&mut kind);
                }
                log!("the interface: process failed, kind {}", kind.0);
                // Every view is told when any of the engine's processes ends. The engine brings
                // back the ones that draw, play sound and fetch by itself, and the interface goes
                // on through that. It only starts again when it's its own page that has gone, or
                // that's still stuck when the engine says so for a second time.
                let again = match kind {
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                        engine_gone();
                        false
                    }
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => true,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => STUCK.replace(Some(std::time::Instant::now())).is_some_and(|last| last.elapsed() < std::time::Duration::from_secs(30)),
                    _ => false,
                };
                if let Some(webview) = webview.filter(|_| again) {
                    STUCK.set(None);
                    app(|app| app.ui_ready = false);
                    let _ = webview.Reload();
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Runs in every page as it starts: one that is the engine's own, shown for an address that
/// couldn't be opened, is kept from showing. It is the only kind with such an address. What's
/// seen meanwhile is the ground of Drift's own pages.
const HIDE_ENGINE_PAGE: &str = "if (location.protocol === 'chrome-error:') { try { const sheet = new CSSStyleSheet(); sheet.replaceSync(':root { visibility: hidden !important; background: #f3f3f3 !important; } @media (prefers-color-scheme: dark) { :root { background: #1b1b1b !important; } }'); document.adoptedStyleSheets = [sheet]; } catch {} }";

/// A page whose process ended, loaded again so that Drift can say so.
struct Crash {
    /// What the engine told of it.
    what: Value,
    /// Whether its network is held off still.
    held: bool,
    /// When it came back by itself, having loaded without the network.
    back: Option<std::time::Instant>,
}

thread_local! {
    static CRASHED: RefCell<HashMap<String, Crash>> = RefCell::new(HashMap::new());
}

/// Holds a page's network off, or lets it go again and then does `then`.
fn offline(id: &str, offline: bool, then: impl FnOnce() + 'static) {
    crate::page::tool(id, "Network.emulateNetworkConditions", &json!({ "offline": offline, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1 }), move |_| then());
}

/// A page's process has ended. What the engine shows then isn't a page, and can't be written on.
/// So the page is loaded again with its network held off, which fails at once into a page that
/// can be: the interface says there what happened (`ui/chrome/failed.js`), and the address and
/// the way back stay as they were. The network stays off until the person does something with
/// the page (`ready`), or the engine, which tries a failed page again by itself, would bring it
/// straight back. A page that can load without the network does come back.
fn recover(id: &str, what: Value) {
    // One that ends again while it's held, or just after coming back, is left to the engine:
    // bringing it back once more could go on for ever.
    if let Some(earlier) = CRASHED.with(|crashed| crashed.borrow_mut().remove(id)) {
        if earlier.held {
            offline(id, false, || {});
            return;
        }
        if earlier.back.is_some_and(|back| back.elapsed() < std::time::Duration::from_secs(10)) {
            return;
        }
    }
    let Some(webview) = webview(id) else { return };
    CRASHED.with(|crashed| crashed.borrow_mut().insert(id.to_string(), Crash { what, held: true, back: None }));
    offline(id, true, || {});
    later(move || unsafe {
        let _ = webview.Reload();
    });
}

/// A page has finished loading, or failed to. If it's one brought back from a crash, with its
/// network held off still, gives what the engine told of the crash. One that loaded all the same
/// gets its network back.
fn recovered(id: &str, ok: bool) -> Option<Value> {
    let what = CRASHED.with(|crashed| {
        let mut crashed = crashed.borrow_mut();
        let crash = crashed.get_mut(id).filter(|crash| crash.held)?;
        if ok {
            crash.held = false;
            crash.back = Some(std::time::Instant::now());
        }
        Some(crash.what.clone())
    })?;
    if ok {
        offline(id, false, || {});
    }
    Some(what)
}

/// Does something that takes a page somewhere, such as loading it again. One brought back from a
/// crash gets its network back first.
pub fn ready(id: &str, act: impl FnOnce() + 'static) {
    if CRASHED.with(|crashed| crashed.borrow_mut().remove(id)).is_some_and(|crash| crash.held) {
        offline(id, false, act);
    } else {
        act();
    }
}

fn setup_page(id: &str, controller: &ICoreWebView2Controller, webview: &ICoreWebView2) -> windows::core::Result<()> {
    unsafe {
        apply(webview);
        crate::agents::dress(id, webview);
        // A page that can't be opened is told about in Drift's own words, written over the
        // engine's page for it (`HIDE_ENGINE_PAGE`, `ui/chrome/failed.js`). That goes for a
        // certificate that can't be trusted too. The engine's page would have let the person
        // past, so Drift's does, and remembers it here.
        if let Ok(webview) = webview.cast::<ICoreWebView2_14>() {
            let mut token = 0i64;
            webview.add_ServerCertificateErrorDetected(
                &ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, arguments| {
                    let Some(arguments) = arguments else { return Ok(()) };
                    let address = text(|value| arguments.RequestUri(value));
                    let certificate = arguments.ServerCertificate().map(|certificate| text(|value| certificate.ToPemEncoding(value))).unwrap_or_default();
                    if secure::doubted(&address, certificate) {
                        let _ = arguments.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        page_menus(id, webview);
        serve(webview, true)?;
        crate::work::setup(webview);
        if let Some(binds) = vim_wanted() {
            app(|app| app.vim = Some(binds.clone()));
            give_keys(id, webview, binds);
        }
        // Every tab has this, at the level it was turned down to before its page was made, or full.
        if !id.starts_with('~') {
            sound_keep(id, webview, app(|app| app.volumes.get(id).copied()).unwrap_or(1.0));
        }
        if app(|app| app.silent.remove(id))
            && let Ok(webview) = webview.cast::<ICoreWebView2_8>()
        {
            let _ = webview.SetIsMuted(true);
        }
        let mut token = 0i64;
        // Heard when somebody zooms with the engine's own keys or the wheel, and not when Drift
        // sets it, which says so itself.
        let name = id.to_string();
        controller.add_ZoomFactorChanged(
            &ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
                let Some(controller) = controller.filter(|controller| !let_go(Some(controller))) else { return Ok(()) };
                let mut zoom = 1.0;
                let _ = controller.ZoomFactor(&mut zoom);
                emit(json!({ "e": "view", "id": name, "zoom": zoom }));
                Ok(())
            })),
            &mut token,
        )?;
        if let Ok(webview) = webview.cast::<ICoreWebView2_4>() {
            let name = id.to_string();
            webview.add_FrameCreated(
                &FrameCreatedEventHandler::create(Box::new(move |webview, arguments| {
                    if let Some(frame) = arguments.filter(|_| !gone(webview.as_ref())).and_then(|arguments| arguments.Frame().ok()) {
                        frame_made(&name, frame);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        let name = id.to_string();
        let ours = std::rc::Rc::new(Ours::default());
        let files = ours.clone();
        webview.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |webview, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                let address = text(|value| arguments.Uri(value));
                // It's being emptied, and goes nowhere else.
                if gone(webview.as_ref()) {
                    return arguments.SetCancel(address != "about:blank");
                }
                if links::starting(&name, &arguments, &address) {
                    return arguments.SetCancel(true);
                }
                // An AI tool's tab goes only to web pages, whatever sent it.
                if crate::agents::starting(&name, &address) {
                    return arguments.SetCancel(true);
                }
                // Only Drift's own pages can talk to Drift. Set here, it holds for the page
                // that's about to load.
                if let Some(settings) = webview.as_ref().and_then(|webview| webview.Settings().ok()) {
                    let _ = settings.SetIsWebMessageEnabled(address.starts_with(bridge::SITE));
                }
                // And only they are made of Drift's own files, which have to be there before
                // the page asks for the first of them.
                let mut number = 0u64;
                let _ = arguments.NavigationId(&mut number);
                if secure::starting(&name, &arguments, &address, number) {
                    return Ok(());
                }
                crate::rest::going(&name, number);
                files.coming.set(address.starts_with(bridge::SITE).then_some(number));
                if let Some(webview) = webview.as_ref() {
                    crate::page::going(&name, webview, &address);
                    crate::outlook::going(&name, webview, &address);
                }
                if let Some(webview) = webview.as_ref().filter(|_| files.coming.get().is_some()) {
                    files.set(webview, true);
                }
                set_loading(&name, true);
                emit(json!({ "e": "view", "id": name, "loading": true, "pending": address, "crashed": false }));
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        let files = ours.clone();
        webview.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |webview, arguments| {
                if gone(webview.as_ref()) {
                    return Ok(());
                }
                let Some(webview) = webview else { return Ok(()) };
                files.settle(&webview);
                if arguments.is_some_and(|arguments| !flag(|value| arguments.IsNewDocument(value))) {
                    links::swapped(&name, &webview);
                }
                let address = text(|value| webview.Source(value));
                crate::agents::committed(&name, &address);
                crate::page::arrived(&name, &webview, &address);
                emit(json!({ "e": "view", "id": name, "url": address }));
                Ok(())
            })),
            &mut token,
        )?;
        // The first of a page to arrive says its site has answered.
        let name = id.to_string();
        webview.add_ContentLoading(
            &ContentLoadingEventHandler::create(Box::new(move |webview, arguments| {
                if gone(webview.as_ref()) {
                    return Ok(());
                }
                if webview.is_some_and(|webview| !matches!(text(|value| webview.Source(value)).as_str(), "" | "about:blank")) {
                    crate::agents::filled(&name);
                }
                PAPERS.with(|papers| papers.borrow_mut().remove(&name));
                emit(json!({ "e": "find", "id": name, "fresh": true }));
                if let Some(arguments) = arguments.filter(|arguments| !flag(|value| arguments.IsErrorPage(value))) {
                    let mut number = 0u64;
                    let _ = arguments.NavigationId(&mut number);
                    secure::answered(&name, number);
                }
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |webview, _| {
                if gone(webview.as_ref()) {
                    return Ok(());
                }
                let Some(webview) = webview else { return Ok(()) };
                crate::rest::titled(&name);
                emit(json!({ "e": "view", "id": name, "title": text(|value| webview.DocumentTitle(value)) }));
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |webview, _| {
                if gone(webview.as_ref()) {
                    return Ok(());
                }
                let Some(webview) = webview else { return Ok(()) };
                emit(json!({ "e": "view", "id": name, "back": flag(|value| webview.CanGoBack(value)), "forward": flag(|value| webview.CanGoForward(value)) }));
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |webview, arguments| {
                if gone(webview.as_ref()) {
                    return Ok(());
                }
                let (Some(webview), Some(arguments)) = (webview, arguments) else { return Ok(()) };
                let mut number = 0u64;
                let _ = arguments.NavigationId(&mut number);
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                let ok = flag(|value| arguments.IsSuccess(value));
                let _ = arguments.WebErrorStatus(&mut status);
                let crash = recovered(&name, ok);
                if secure::ended(&name, number, ok, status) {
                    return Ok(());
                }
                set_loading(&name, false);
                crate::rest::arrived(&name, number);
                crate::agents::loaded(&name, ok);
                paper_look(&name, &webview);
                if ours.coming.get() == Some(number) {
                    ours.coming.set(None);
                }
                ours.settle(&webview);
                let mut zoom = 1.0;
                if let Some(controller) = app(|app| app.views.get(&name).map(|view| view.controller.clone())) {
                    let _ = controller.ZoomFactor(&mut zoom);
                }
                // What the site answered with, when it answered at all.
                let mut answered = 0i32;
                if let Ok(arguments) = arguments.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                    let _ = arguments.HttpStatusCode(&mut answered);
                }
                emit(json!({
                    "e": "view", "id": name, "loading": false, "done": true, "ok": ok, "error": status.0, "status": answered, "crash": crash, "zoom": zoom,
                    "url": text(|value| webview.Source(value)), "title": text(|value| webview.DocumentTitle(value)),
                }));
                Ok(())
            })),
            &mut token,
        )?;
        if let Ok(webview) = webview.cast::<ICoreWebView2_15>() {
            let name = id.to_string();
            let _ = webview.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |webview, _| {
                    if gone(webview.as_ref()) {
                        return Ok(());
                    }
                    let Some(webview) = webview.and_then(|webview| webview.cast::<ICoreWebView2_15>().ok()) else { return Ok(()) };
                    emit(json!({ "e": "view", "id": name, "icon": text(|value| webview.FaviconUri(value)) }));
                    Ok(())
                })),
                &mut token,
            );
        }
        if let Ok(webview) = webview.cast::<ICoreWebView2_8>() {
            let name = id.to_string();
            let _ = webview.add_IsDocumentPlayingAudioChanged(
                &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |webview, _| {
                    if gone(webview.as_ref()) {
                        return Ok(());
                    }
                    let Some(webview) = webview.and_then(|webview| webview.cast::<ICoreWebView2_8>().ok()) else { return Ok(()) };
                    emit(json!({ "e": "view", "id": name, "audible": flag(|value| webview.IsDocumentPlayingAudio(value)) }));
                    Ok(())
                })),
                &mut token,
            );
            let name = id.to_string();
            let _ = webview.add_IsMutedChanged(
                &IsMutedChangedEventHandler::create(Box::new(move |webview, _| {
                    if gone(webview.as_ref()) {
                        return Ok(());
                    }
                    let Some(webview) = webview.and_then(|webview| webview.cast::<ICoreWebView2_8>().ok()) else { return Ok(()) };
                    emit(json!({ "e": "view", "id": name, "muted": flag(|value| webview.IsMuted(value)) }));
                    Ok(())
                })),
                &mut token,
            );
        }
        let name = id.to_string();
        webview.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |webview, _| {
                if gone(webview.as_ref()) {
                    return Ok(());
                }
                let Some(webview) = webview else { return Ok(()) };
                let full = flag(|value| webview.ContainsFullScreenElement(value));
                let name = name.clone();
                later(move || {
                    emit(json!({ "e": "view", "id": &name, "fullscreen": full }));
                    if mini::has(&name) {
                        mini::set_fullscreen(&name, full);
                    } else {
                        app::set_fullscreen(full);
                    }
                });
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |webview, _| {
                if gone(webview.as_ref()) {
                    return Ok(());
                }
                emit(json!({ "e": "closed", "id": name }));
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |webview, arguments| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
                let (mut reason, mut exit) = (COREWEBVIEW2_PROCESS_FAILED_REASON_UNEXPECTED, 0i32);
                if let Some(arguments) = arguments {
                    let _ = arguments.ProcessFailedKind(&mut kind);
                    if let Ok(arguments) = arguments.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                        let _ = arguments.Reason(&mut reason);
                        let _ = arguments.ExitCode(&mut exit);
                    }
                }
                log!("page {name}: process failed, kind {}, reason {}, exit {exit:#x}", kind.0, reason.0);
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    engine_gone();
                }
                if gone(webview.as_ref()) {
                    return Ok(());
                }
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                    crate::rest::stopped(&name);
                    recover(&name, json!({ "why": reason.0, "exit": exit as u32 }));
                }
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE {
                    emit(json!({ "e": "view", "id": name, "crashed": true, "loading": false }));
                }
                Ok(())
            })),
            &mut token,
        )?;
        new_windows_become_tabs(id, webview)?;
        crate::rest::watch(id, webview);
        crate::downloads::watch(id, webview);
        crate::media::watch(id, webview);
        let name = id.to_string();
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                // Only Drift's own pages get to ask for anything.
                let from = text(|value| arguments.Source(value));
                if !from.starts_with(bridge::SITE) {
                    return Ok(());
                }
                let message = text(|value| arguments.WebMessageAsJson(value));
                if let Some(message) = serde_json::from_str(&message).ok().filter(|message| bridge::may(&from, message)) {
                    let target = Target::Page(name.clone());
                    later(move || bridge::command(&target, message));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |controller, arguments| {
                let Some(arguments) = arguments.filter(|_| !let_go(controller.as_ref())) else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                arguments.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                    return Ok(());
                }
                let mut key = 0u32;
                arguments.VirtualKey(&mut key)?;
                let (ctrl, shift, alt) = (key_held(VK_CONTROL), key_held(VK_SHIFT), key_held(VK_MENU));
                if mini::has(&name) {
                    if let Some(shortcut) = mini::shortcut(key as u16, ctrl, shift, alt) {
                        arguments.SetHandled(true)?;
                        emit(json!({ "e": "mini", "id": name, "key": shortcut }));
                    }
                    return Ok(());
                }
                if let Some((shortcut, take)) = bridge::shortcut(key as u16, ctrl, shift, alt) {
                    if paper_key(&name, &shortcut) {
                        return Ok(());
                    }
                    if take {
                        arguments.SetHandled(true)?;
                    }
                    emit(json!({ "e": "key", "key": shortcut, "id": name }));
                } else if bridge::freed(key as u16, ctrl, shift, alt)
                    && let Ok(arguments) = arguments.cast::<ICoreWebView2AcceleratorKeyPressedEventArgs2>()
                {
                    arguments.SetIsBrowserAcceleratorKeyEnabled(false)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Sets a page up the way the settings say. A change shows from the page's next load.
pub fn apply(webview: &ICoreWebView2) {
    let kept = app(|app| app.settings.clone());
    let on = |name: &str, default: bool| kept.get(name).and_then(Value::as_bool).unwrap_or(default);
    unsafe {
        let Ok(settings) = webview.Settings() else { return };
        let _ = settings.SetIsStatusBarEnabled(on("statusBar", true));
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = settings.SetIsPasswordAutosaveEnabled(on("savePasswords", false));
            let _ = settings.SetIsGeneralAutofillEnabled(on("autofill", true));
        }
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings6>() {
            let _ = settings.SetIsSwipeNavigationEnabled(on("swipe", true));
        }
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings8>() {
            let _ = settings.SetIsReputationCheckingRequired(on("smartScreen", false));
        }
    }
}

/// The browser profile the interface is in, and every page that isn't in a jar of its own, as whichever of its interfaces is asked for.
pub fn profile<T: Interface>() -> Option<T> {
    let webview = app(|app| app.ui.as_ref().map(|ui| ui.webview.clone()))?;
    unsafe { webview.cast::<ICoreWebView2_13>().ok()?.Profile().ok()?.cast().ok() }
}

/// Applies the settings that belong to the profile: how websites are coloured, how hard trackers
/// are blocked, and where downloads go.
pub fn apply_profile() {
    for profile in profile::<ICoreWebView2Profile>().into_iter().chain(jars::open().into_iter().map(|(_, profile)| profile)) {
        apply_profile_to(&profile);
    }
}

pub fn apply_profile_to(profile: &ICoreWebView2Profile) {
    let (kept, dark) = app(|app| (app.settings.clone(), app.dark));
    let word = |name: &str| kept.get(name).and_then(Value::as_str).unwrap_or("");
    unsafe {
        let scheme = match word("siteTheme") {
            "dark" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
            "light" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
            // Websites that have a dark side show the one that matches Drift.
            _ if dark => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
            _ => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
        };
        let _ = profile.SetPreferredColorScheme(scheme);
        let folder = match word("downloads") {
            "" => util::downloads_dir(),
            chosen => Some(std::path::PathBuf::from(chosen)),
        };
        if let Some(folder) = folder.filter(|folder| folder.is_dir()) {
            let _ = profile.SetDefaultDownloadFolderPath(PCWSTR(wide(&folder.to_string_lossy()).as_ptr()));
        }
        if let Ok(profile) = profile.cast::<ICoreWebView2Profile3>() {
            let level = match word("tracking") {
                "none" => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE,
                "basic" => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BASIC,
                "strict" => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT,
                _ => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED,
            };
            let _ = profile.SetPreferredTrackingPreventionLevel(level);
        }
    }
}

/// Applies the settings to every page, and to the profile they share.
pub fn apply_everywhere() {
    let pages: Vec<(String, ICoreWebView2)> = app(|app| app.views.iter().filter(|(id, _)| !id.starts_with('~')).map(|(id, view)| (id.clone(), view.webview.clone())).collect());
    for (id, page) in &pages {
        apply(page);
        crate::agents::limit(id, page);
    }
    apply_profile();
}

/// The engine's own menu for a right click, as a list the interface can draw.
fn menu_items(list: &ICoreWebView2ContextMenuItemCollection, depth: u8) -> Vec<Value> {
    let mut count = 0u32;
    unsafe {
        let _ = list.Count(&mut count);
    }
    (0..count)
        .filter_map(|index| unsafe {
            let item = list.GetValueAtIndex(index).ok()?;
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND;
            item.Kind(&mut kind).ok()?;
            let mut command = 0i32;
            let _ = item.CommandId(&mut command);
            let kind = match kind {
                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR => "rule",
                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU => "menu",
                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_CHECK_BOX => "check",
                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_RADIO => "radio",
                _ => "command",
            };
            let inside = if kind == "menu" && depth < 3 { item.Children().map(|inside| menu_items(&inside, depth + 1)).unwrap_or_default() } else { Vec::new() };
            Some(json!({
                "name": text(|value| item.Name(value)), "label": text(|value| item.Label(value)), "keys": text(|value| item.ShortcutKeyDescription(value)),
                "kind": kind, "command": command, "enabled": flag(|value| item.IsEnabled(value)), "checked": flag(|value| item.IsChecked(value)), "items": inside,
            }))
        })
        .collect()
}

/// A right click on a page is answered by the interface, with a menu of its own that has the
/// engine's items in it. The page waits until something is picked: see [`menu_done`].
fn page_menus(id: &str, webview: &ICoreWebView2) {
    let Ok(webview) = webview.cast::<ICoreWebView2_11>() else { return };
    let name = id.to_string();
    let mut token = 0i64;
    let asked = ContextMenuRequestedEventHandler::create(Box::new(move |_, arguments| {
        let Some(arguments) = arguments else { return Ok(()) };
        // A page lying over the interface would hide a menu drawn by it: it keeps the engine's.
        let place = app(|app| app.views.get(&name).filter(|view| !view.floating && !view.mini && app.ui_ready).map(|view| (POINT { x: view.bounds.left, y: view.bounds.top }, app.drawn_at(&name))));
        let Some((origin, by)) = place else { return Ok(()) };
        // The menu opens where the mouse was let go, which the window knows to the pixel. Asked
        // for from the keyboard, it opens where the engine says.
        let clicked = app(|app| app.right_click.take()).filter(|(on, _, when)| *on == Target::Page(name.clone()) && when.elapsed().as_millis() < 700).map(|(_, at, _)| at);
        unsafe {
            let target = arguments.ContextMenuTarget()?;
            let mut at = POINT::default();
            arguments.Location(&mut at)?;
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE;
            target.Kind(&mut kind)?;
            let kind = match kind {
                COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE => "image",
                COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_SELECTED_TEXT => "text",
                COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_AUDIO => "audio",
                COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO => "video",
                _ => "page",
            };
            let items = menu_items(&arguments.MenuItems()?, 0);
            // Each is empty when there's no such thing under the mouse.
            let (link, source, selection) = (text(|value| target.LinkUri(value)), text(|value| target.SourceUri(value)), text(|value| target.SelectionText(value)));
            let page = text(|value| target.PageUri(value));
            let editable = flag(|value| target.IsEditable(value));
            arguments.SetHandled(true)?;
            let deferral = arguments.GetDeferral()?;
            let (serial, old) = app(|app| {
                app.menus += 1;
                let serial = app.menus;
                (serial, app.context.replace(Context { id: name.clone(), serial, arguments: arguments.clone(), deferral }))
            });
            if let Some(old) = old {
                let _ = old.deferral.Complete();
            }
            emit(json!({
                "e": "context", "id": name, "serial": serial, "x": clicked.map_or(origin.x + (at.x as f32 * by) as i32, |at| at.x), "y": clicked.map_or(origin.y + (at.y as f32 * by) as i32, |at| at.y), "kind": kind, "editable": editable,
                "page": page, "link": link, "source": source, "selection": selection, "items": items,
            }));
        }
        Ok(())
    }));
    unsafe {
        let _ = webview.add_ContextMenuRequested(&asked, &mut token);
    }
}

/// Ends a page's wait for its menu: with what was picked from it, or with nothing.
pub fn menu_done(serial: u32, command: Option<i32>) {
    let Some(context) = app(|app| if app.context.as_ref().is_some_and(|context| context.serial == serial) { app.context.take() } else { None }) else { return };
    // The page has the keyboard again first: what was picked may act on whatever has it.
    if app(|app| app.views.contains_key(&context.id)) {
        app::focus(Target::Page(context.id.clone()));
    }
    unsafe {
        if let Some(command) = command {
            let _ = context.arguments.SetSelectedCommandId(command);
        }
        let _ = context.deferral.Complete();
    }
}

// ---------- Finding words ----------

/// Looking for words on one page.
struct Finding {
    find: ICoreWebView2Find,
    /// The interface's number for the search, which it's told with everything that's said of it.
    n: i64,
    /// The engine was given words to look for, and hasn't been stopped since.
    begun: bool,
    /// It has said it's done, and the page has its marks.
    on: bool,
}

thread_local! {
    /// By page. Only this program's memory has the words, and the engine's.
    static FINDING: RefCell<HashMap<String, Finding>> = RefCell::new(HashMap::new());
}

/// Drift is ending, or the page has closed: nothing of the engine's is held on to.
pub fn find_forget(id: Option<&str>) {
    PAPERS.with(|papers| match id {
        Some(id) => drop(papers.borrow_mut().remove(id)),
        None => papers.borrow_mut().clear(),
    });
    let gone: Vec<Finding> = FINDING.with(|finding| {
        let mut finding = finding.borrow_mut();
        match id {
            Some(id) => finding.remove(id).into_iter().collect(),
            None => finding.drain().map(|(_, each)| each).collect(),
        }
    });
    drop(gone);
}

/// Tells the interface how many there are and which of them the page is at.
fn find_said(id: &str) {
    let Some((find, n)) = FINDING.with(|finding| finding.borrow().get(id).filter(|each| each.on).map(|each| (each.find.clone(), each.n))) else { return };
    let (mut count, mut at) = (0, -1);
    unsafe {
        let _ = find.MatchCount(&mut count);
        let _ = find.ActiveMatchIndex(&mut at);
    }
    emit(json!({ "e": "find", "id": id, "n": n, "count": count.max(0), "at": at.max(0) }));
}

/// What the engine looks for words on a page with, listened to from the first time it's asked for.
fn finder(id: &str) -> Option<ICoreWebView2Find> {
    if let Some(find) = FINDING.with(|finding| finding.borrow().get(id).map(|each| each.find.clone())) {
        return Some(find);
    }
    let find = unsafe { webview(id)?.cast::<ICoreWebView2_28>().ok()?.Find().ok()? };
    let mut token = 0;
    let (counted, moved) = (id.to_string(), id.to_string());
    unsafe {
        let _ = find.add_MatchCountChanged(&FindMatchCountChangedEventHandler::create(Box::new(move |_, _| {
            find_said(&counted);
            Ok(())
        })), &mut token);
        let _ = find.add_ActiveMatchIndexChanged(&FindActiveMatchIndexChangedEventHandler::create(Box::new(move |_, _| {
            find_said(&moved);
            Ok(())
        })), &mut token);
    }
    FINDING.with(|finding| finding.borrow_mut().insert(id.to_string(), Finding { find: find.clone(), n: 0, begun: false, on: false }));
    Some(find)
}

/// Looks for `words` on a page and marks them all, with the engine's own bar kept away.
pub fn find(id: &str, n: i64, words: &str, exact: bool, whole: bool) {
    if words.is_empty() {
        return find_stop(id);
    }
    let environment = app(|app| app.environment.clone()).and_then(|environment| environment.cast::<ICoreWebView2Environment15>().ok());
    let Some((environment, find)) = environment.zip(finder(id)) else { return };
    let was = FINDING.with(|finding| finding.borrow_mut().get_mut(id).is_some_and(|each| {
        each.n = n;
        each.on = false;
        std::mem::replace(&mut each.begun, true)
    }));
    let name = id.to_string();
    let done = FindStartCompletedHandler::create(Box::new(move |result| {
        if let Err(error) = result {
            log!("find: {error:?}");
        }
        // Another may have been asked for since, whose own answer is on its way.
        let mine = FINDING.with(|finding| finding.borrow_mut().get_mut(&name).filter(|each| each.n == n).map(|each| each.on = true));
        if mine.is_some() {
            find_said(&name);
        }
        Ok(())
    }));
    unsafe {
        // Given the same words again, a search under way would only go on from where it is.
        if was {
            let _ = find.Stop();
        }
        let Ok(options) = environment.CreateFindOptions() else { return };
        let _ = options.SetFindTerm(PCWSTR(wide(words).as_ptr()));
        let _ = options.SetIsCaseSensitive(exact);
        let _ = options.SetShouldMatchWord(whole);
        let _ = options.SetShouldHighlightAllMatches(true);
        let _ = options.SetSuppressDefaultFindDialog(true);
        let _ = find.Start(&options, &done);
    }
}

thread_local! {
    /// The pages that are PDFs. The engine says how many it finds in one, but only its own bar can go
    /// from one to the next, so that's the bar they have.
    static PAPERS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// Whether a key is for the engine's own bar, on a page that's a PDF.
fn paper_key(id: &str, key: &str) -> bool {
    matches!(key, "ctrl+f" | "f3" | "shift+f3" | "ctrl+g" | "ctrl+shift+g")
        && PAPERS.with(|papers| papers.borrow().contains(id))
        && app(|app| !app.recording && !app.taken.iter().any(|each| each == key))
}

/// A page has arrived: whether it's a PDF is only known from the page itself.
fn paper_look(id: &str, webview: &ICoreWebView2) {
    let id = id.to_string();
    let done = ExecuteScriptCompletedHandler::create(Box::new(move |_, kind| {
        if kind == "\"application/pdf\"" && app(|app| app.views.contains_key(&id)) {
            PAPERS.with(|papers| papers.borrow_mut().insert(id.clone()));
            emit(json!({ "e": "find", "id": id, "paper": true }));
        }
        Ok(())
    }));
    unsafe {
        let _ = webview.ExecuteScript(windows::core::w!("document.contentType"), &done);
    }
}

/// Opens the engine's own bar on a page.
pub fn find_own(id: &str) {
    let environment = app(|app| app.environment.clone()).and_then(|environment| environment.cast::<ICoreWebView2Environment15>().ok());
    let Some((environment, find)) = environment.zip(finder(id)) else { return };
    let done = FindStartCompletedHandler::create(Box::new(|_| Ok(())));
    unsafe {
        let Ok(options) = environment.CreateFindOptions() else { return };
        let _ = options.SetSuppressDefaultFindDialog(false);
        let _ = find.Start(&options, &done);
    }
}

/// Goes to the next one, or the one before.
pub fn find_step(id: &str, on: bool) {
    let Some(find) = FINDING.with(|finding| finding.borrow().get(id).filter(|each| each.on).map(|each| each.find.clone())) else { return };
    unsafe {
        let _ = if on { find.FindNext() } else { find.FindPrevious() };
    }
}

/// Ends the search, and takes its marks off the page.
pub fn find_stop(id: &str) {
    let find = FINDING.with(|finding| finding.borrow_mut().get_mut(id).map(|each| {
        // What's still on its way is of a search nobody waits for.
        each.n = -1;
        each.begun = false;
        each.on = false;
        each.find.clone()
    }));
    if let Some(find) = find {
        unsafe {
            let _ = find.Stop();
        }
    }
}

/// The name the Vim keys script gives the window it asks for when it wants something of Drift.
const KEYS: &str = "drift-keys";

/// Two words made afresh each run. The first proves a request came from the Vim keys script and
/// not from the page it runs in. The second names the event that script is spoken to with.
fn keys_words() -> &'static (String, String) {
    use std::hash::{BuildHasher, Hasher};
    static WORDS: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    WORDS.get_or_init(|| {
        let word = || (0..2).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect::<String>();
        (word(), format!("drift-{}", word()))
    })
}

fn keys_script(binds: &str) -> String {
    let (key, switch) = keys_words();
    include_str!("vim.js").replace("__KEY__", key).replace("__SWITCH__", switch).replace("__BINDS__", &json!(binds).to_string())
}

/// Every Vim key there is, which the interface reads too: see ui/shared/vim.js.
fn vim_list() -> &'static [Value] {
    static LIST: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str(include_str!("../../../ui/shared/vim.json")).unwrap_or_default())
}

/// What each Vim key does with these settings, as `{ "j": "down" }`, or nothing with them off. The
/// same as `vimBinds` in ui/shared/vim.js.
fn vim_binds(settings: &Value) -> Option<String> {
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

fn vim_wanted() -> Option<String> {
    app(|app| vim_binds(&app.settings))
}

/// Runs a script in what a page is showing, the frames inside it included.
fn run_everywhere(id: &str, webview: &ICoreWebView2, script: &str) {
    let (said, script) = (script.to_string(), wide(script));
    let done = || ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
    let frames = app(|app| {
        app.views.get_mut(id).map(|view| {
            view.frames.retain(|frame| !flag(|value| unsafe { frame.IsDestroyed(value) }));
            view.frames.clone()
        })
    });
    unsafe {
        crate::media::quietly(webview, &said, |_| {});
        for frame in frames.unwrap_or_default() {
            let _ = frame.ExecuteScript(PCWSTR(script.as_ptr()), &done());
        }
    }
}

/// What says `detail` to the Vim keys script, in a document that has it.
fn keys_saying(detail: &str) -> String {
    format!("dispatchEvent(new CustomEvent({}, {{ cancelable: true, detail: {} }}))", json!(keys_words().1), json!(detail))
}

/// Gives a page the Vim keys in every document it loads from now on.
fn give_keys(id: &str, webview: &ICoreWebView2, binds: String) {
    let script = keys_script(&binds);
    let name = id.to_string();
    let page = webview.clone();
    let added = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, script| {
        // Changed again before the engine answered: this one comes straight back out.
        let kept = app(|app| {
            let still = app.vim.as_deref() == Some(binds.as_str());
            match app.views.get_mut(&name) {
                Some(view) if still && view.keys.is_empty() => {
                    view.keys = script.clone();
                    true
                }
                _ => false,
            }
        });
        if !kept {
            unsafe {
                let _ = page.RemoveScriptToExecuteOnDocumentCreated(PCWSTR(wide(&script).as_ptr()));
            }
        }
        Ok(())
    }));
    unsafe {
        let _ = webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wide(&script).as_ptr()), &added);
    }
}

/// The word the volume script knows Drift by, made afresh each run so a page can't say it.
fn sound_word() -> &'static String {
    use std::hash::{BuildHasher, Hasher};
    static WORD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    WORD.get_or_init(|| format!("drift-{}", (0..2).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect::<String>()))
}

fn sound_script(level: f64) -> String {
    include_str!("volume.js").replace("__SWITCH__", sound_word()).replace("__LEVEL__", &format!("{level:.3}"))
}

/// Remembers a frame inside a page, and listens for the frames inside it in turn.
fn frame_made(id: &str, frame: ICoreWebView2Frame) {
    if let Ok(outer) = frame.cast::<ICoreWebView2Frame7>() {
        let name = id.to_string();
        let mut token = 0i64;
        unsafe {
            let _ = outer.add_FrameCreated(
                &FrameChildFrameCreatedEventHandler::create(Box::new(move |_, arguments| {
                    if let Some(frame) = arguments.and_then(|arguments| arguments.Frame().ok()) {
                        frame_made(&name, frame);
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
    }
    let Ok(frame) = frame.cast::<ICoreWebView2Frame2>() else { return };
    app(|app| {
        if let Some(view) = app.views.get_mut(id) {
            // The ones that have gone are dropped now and then, not on every new frame.
            if view.frames.len() % 16 == 15 {
                view.frames.retain(|frame| !flag(|value| unsafe { frame.IsDestroyed(value) }));
            }
            view.frames.push(frame);
        }
    });
}

/// Sets how loud a tab plays, from 0 to 1. The documents it's showing are told at once. With
/// `settled`, the ones it loads from now on start at that level too; a slider that is still
/// being dragged leaves that for when it's let go.
pub fn set_volume(id: &str, level: f64, settled: bool) {
    let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 1.0 };
    let was = app(|app| if level < 1.0 { app.volumes.insert(id.to_string(), level) } else { app.volumes.remove(id) }).unwrap_or(1.0);
    let found = app(|app| {
        app.views.get_mut(id).map(|view| {
            view.frames.retain(|frame| !flag(|value| unsafe { frame.IsDestroyed(value) }));
            (view.webview.clone(), view.frames.clone())
        })
    });
    let Some((webview, frames)) = found else { return };
    if was < 1.0 || level < 1.0 {
        // Thrown, and not said with any function, since a page can put its own in the place of
        // every one there is: see volume.js.
        let thrown = format!("void (async () => {{ throw {} }})()", json!(format!("{}{level:.3}", sound_word())));
        // The engine tells a frame nothing of what was thrown there from outside, so a frame gets
        // an event. One that put its own function in the way could learn the word from it, and
        // with it do no more than play itself louder again.
        let told = wide(&format!("void dispatchEvent(new CustomEvent({}, {{ detail: '{level:.3}' }}))", json!(sound_word())));
        let done = || ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            crate::media::quietly(&webview, &thrown, |_| {});
            for frame in &frames {
                let _ = frame.ExecuteScript(PCWSTR(told.as_ptr()), &done());
            }
        }
    }
    if settled {
        sound_keep(id, &webview, level);
    }
}

/// Has every document a page loads from now on start at `level`, in place of the level it was
/// last given.
fn sound_keep(id: &str, webview: &ICoreWebView2, level: f64) {
    let old = app(|app| app.views.get_mut(id).map(|view| std::mem::take(&mut view.sound)).unwrap_or_default());
    if !old.is_empty() {
        unsafe {
            let _ = webview.RemoveScriptToExecuteOnDocumentCreated(PCWSTR(wide(&old).as_ptr()));
        }
    }
    let name = id.to_string();
    let page = webview.clone();
    let added = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, script| {
        // Changed again before the engine answered: this one comes straight back out.
        let kept = app(|app| {
            let still = (app.volumes.get(&name).copied().unwrap_or(1.0) - level).abs() < 0.0005;
            match app.views.get_mut(&name) {
                Some(view) if still && view.sound.is_empty() => {
                    view.sound = script.clone();
                    true
                }
                _ => false,
            }
        });
        if !kept {
            unsafe {
                let _ = page.RemoveScriptToExecuteOnDocumentCreated(PCWSTR(wide(&script).as_ptr()));
            }
        }
        Ok(())
    }));
    unsafe {
        let _ = webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wide(&sound_script(level)).as_ptr()), &added);
    }
}

/// Turns the Vim keys on or off in every page, or changes what they do, when the settings have.
pub fn apply_keys() {
    let wanted = vim_wanted();
    if app(|app| std::mem::replace(&mut app.vim, wanted.clone())) == wanted {
        return;
    }
    let pages: Vec<(String, ICoreWebView2, String)> = app(|app| app.views.iter_mut().filter(|(id, _)| !id.starts_with('~')).map(|(id, view)| (id.clone(), view.webview.clone(), std::mem::take(&mut view.keys))).collect());
    for (id, webview, script) in pages {
        if !script.is_empty() {
            unsafe {
                let _ = webview.RemoveScriptToExecuteOnDocumentCreated(PCWSTR(wide(&script).as_ptr()));
            }
        }
        // The script itself sees to a document that has it already, and only needs telling.
        match &wanted {
            Some(binds) => {
                give_keys(&id, &webview, binds.clone());
                run_everywhere(&id, &webview, &keys_script(binds));
            }
            None => run_everywhere(&id, &webview, &keys_saying("0")),
        }
    }
}

/// Has the Vim keys script in a page's main frame do something, for a key pressed in a frame
/// inside it that had no use for it, or in the interface. Only what's done in a page: scrolling
/// and link hints.
pub fn keys_press(id: &str, what: &str) {
    if app(|app| app.vim.is_none()) || !vim_list().iter().any(|each| each["id"] == what && each["page"] == true) {
        return;
    }
    if let Some(webview) = webview(id) {
        let script = keys_saying(&format!("k{what}"));
        unsafe {
            let _ = webview.ExecuteScript(PCWSTR(wide(&script).as_ptr()), &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))));
        }
    }
}

/// What the Vim keys script asked for, by opening a window at `address`: the interface is told,
/// if the request has the word only that script knows.
fn keys_asked(id: &str, address: &str) {
    if app(|app| app.vim.is_none()) {
        return;
    }
    let asked = address.split_once('#').and_then(|(_, rest)| rest.strip_prefix(keys_words().0.as_str())).and_then(|rest| rest.strip_prefix('.'));
    // Without the word, it's the page itself asking, and it gets nothing.
    let Some(asked) = asked else { return };
    match asked.strip_prefix("key.") {
        Some(key) => keys_press(id, key),
        None => emit(json!({ "e": "vim", "id": id, "do": asked })),
    }
}

/// A link that wants a new window gets a new tab. The page it came from stays its opener, which
/// sign-in pop-ups rely on.
///
/// The engine waits for the new tab's view, and holds the page's request open until it has it.
/// That request dies with the page: handing a view to the request of a page that has since been
/// closed takes the whole browser down. So an extension's pop-up, which is closed the moment it
/// opens a tab, isn't made an opener at all, and any other page is looked for again before its
/// request is touched. The page, that is, and not its tab, which may have another by then.
fn new_windows_become_tabs(id: &str, webview: &ICoreWebView2) -> windows::core::Result<()> {
    let opener = id.to_string();
    let mut token = 0i64;
    unsafe {
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |webview, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                // What's known by the tab, such as that a tool had it, no longer goes for a page that it has
                // let go of. What it opened would be taken for the owner's.
                let Some(webview) = webview.filter(|webview| !closing(webview)) else { return arguments.SetHandled(true) };
                let address = text(|value| arguments.Uri(value));
                let by_user = flag(|value| arguments.IsUserInitiated(value));
                let named = arguments.cast::<ICoreWebView2NewWindowRequestedEventArgs2>().map(|named| text(|value| named.Name(value))).unwrap_or_default();
                // The Vim keys script asking for something: no window is made for it.
                if named == KEYS {
                    arguments.SetHandled(true)?;
                    if !opener.starts_with('~') {
                        let from = opener.clone();
                        later(move || keys_asked(&from, &address));
                    }
                    return Ok(());
                }
                if opener.starts_with('~') {
                    arguments.SetHandled(true)?;
                    emit(json!({ "e": "open", "urls": [address], "popup": true }));
                    return Ok(());
                }
                if crate::agents::glimpse(&opener) || crate::agents::leaving(&opener) {
                    return arguments.SetHandled(true);
                }
                if crate::fetch::window(&opener, &address, &arguments) {
                    return arguments.SetHandled(true);
                }
                if links::window(&opener, &arguments, &address, by_user, !key_held(VK_CONTROL) && !key_held(VK_SHIFT)) {
                    return arguments.SetHandled(true);
                }
                let deferral = arguments.GetDeferral()?;
                // Said now, as there may be no page left to say it to later. The engine makes no window of its own.
                arguments.SetHandled(true)?;
                let id = app(|app| {
                    app.next_id += 1;
                    // Tabs outlive the run that made them, so the name has to be one no earlier
                    // run handed out: the time comes first.
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis()).unwrap_or(0);
                    format!("h{now:x}{}", app.next_id)
                });
                crate::agents::opened(&id, &opener);
                crate::agents::linked(&id, &opener);
                // What an AI tool's tab opens is another of its tabs, behind the owner's.
                let ai = crate::agents::adopt(&id, &opener);
                // Ctrl held: a tab behind, unless Shift is held with it.
                let behind = ai.is_some() || (key_held(VK_CONTROL) && !key_held(VK_SHIFT));
                // Asked for at a size of its own, it's a pop-up that belongs to the page, such as a
                // sign-in, and not a link going somewhere.
                let sized = arguments.WindowFeatures().is_ok_and(|features| flag(|value| features.HasSize(value)) || flag(|value| features.HasPosition(value)));
                // The engine only takes a view from the same jar as the page.
                jars::put(&id, &jars::of(&opener));
                // One that asked for a window rather than a tab gets a mini one.
                let shape = mini::wanted(&arguments, by_user, key_held(VK_SHIFT) && !key_held(VK_CONTROL)).filter(|_| ai.is_none());
                if shape.is_some_and(|shape| mini::open(&id, &opener, &shape).is_ok()) {
                    emit(json!({ "e": "mini", "id": id, "opener": opener, "url": address, "opened": true, "had": crate::agents::had(&id) }));
                } else {
                    emit(json!({ "e": "opened", "id": id, "opener": opener, "url": address, "user": by_user, "behind": behind, "sized": sized, "ai": ai, "had": crate::agents::had(&id) }));
                }
                let arguments = arguments.clone();
                let (from, page) = (opener.clone(), webview);
                create(
                    Target::Page(id),
                    None,
                    Some(Box::new(move |webview| {
                        if !shows(&from, &page) {
                            // Nobody is left to be the opener: the tab just goes where it was sent.
                            if let Some(webview) = webview {
                                let _ = webview.Navigate(PCWSTR(wide(&address).as_ptr()));
                            }
                            return;
                        }
                        if let Some(webview) = webview {
                            let _ = arguments.SetNewWindow(webview);
                        }
                        let _ = deferral.Complete();
                    })),
                );
                Ok(())
            })),
            &mut token,
        )
    }
}

/// Asks the engine what it calls a page, which is the name extensions can be told.
fn learn_engine_id(target: &Target, webview: &ICoreWebView2) {
    let (target, page) = (target.clone(), webview.clone());
    let learnt = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, answer| {
        let found = serde_json::from_str::<Value>(&answer).ok().filter(|_| result.is_ok()).and_then(|answer| answer["targetInfo"]["targetId"].as_str().map(str::to_string));
        if let Some(found) = found {
            // Its tab may have let go of it since, and have another.
            EMPTIED.with(|emptied| {
                if let Some(each) = emptied.borrow_mut().iter_mut().find(|each| each.webview == page) {
                    each.engine_id = found.clone();
                }
            });
            app(|app| {
                if let Some(view) = app.view_mut(&target).filter(|view| view.webview == page) {
                    view.engine_id = found;
                }
            });
            later(|| {
                ext::tell_front();
                ext::named();
            });
        }
        Ok(())
    }));
    unsafe {
        let _ = webview.CallDevToolsProtocolMethod(windows::core::w!("Target.getTargetInfo"), windows::core::w!("{}"), &learnt);
    }
}

/// Sets up a view that isn't a tab: the helper extension's page, or an extension's pop-up.
fn setup_unseen(id: &str, webview: &ICoreWebView2, address: Option<String>) -> windows::core::Result<()> {
    unsafe {
        let mut token = 0i64;
        let name = id.to_string();
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                let from = text(|value| arguments.Source(value));
                let trusted = if name.starts_with(ext::BRIDGE) { from.starts_with(&format!("chrome-extension://{}/", ext::HELPER)) } else { from.starts_with("chrome-extension://") };
                if !trusted {
                    return Ok(());
                }
                let message = text(|value| arguments.WebMessageAsJson(value));
                if let Ok(message) = serde_json::from_str::<Value>(&message) {
                    let name = name.clone();
                    later(move || ext::heard(&name, &message));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let go = {
            let webview = webview.clone();
            move || {
                if let Some(address) = &address {
                    let _ = webview.Navigate(PCWSTR(wide(address).as_ptr()));
                }
            }
        };
        if id.starts_with(ext::BRIDGE) {
            go();
            return Ok(());
        }
        // The pop-up loads once its script is in place, or the script would miss the page.
        webview.AddScriptToExecuteOnDocumentCreated(
            PCWSTR(wide(ext::POPUP_SCRIPT).as_ptr()),
            &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, _| {
                go();
                Ok(())
            })),
        )?;
        // A pop-up that closes itself, as one does once it has done what was asked.
        let name = id.to_string();
        webview.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                emit(json!({ "e": "popup", "id": name, "closed": true }));
                Ok(())
            })),
            &mut token,
        )?;
        new_windows_become_tabs(id, webview)?;
    }
    Ok(())
}

/// Sends a page somewhere. One still being made goes there when it's ready.
pub fn navigate(id: &str, address: &str) {
    let webview = app(|app| match app.views.get(id) {
        Some(view) => Some(view.webview.clone()),
        None => {
            if let Some(pending) = app.pending.get_mut(id) {
                pending.1 = Some(address.to_string());
            }
            None
        }
    });
    if let Some(webview) = webview {
        jars::visit(id, &jars::of(id), &webview, address.to_string());
    }
}

pub fn webview(id: &str) -> Option<ICoreWebView2> {
    app(|app| app.views.get(id).map(|view| view.webview.clone()))
}

/// Closes a page and frees its part of the browser.
pub fn close(id: &str) {
    crate::rest::forget(id);
    crate::media::forget(id);
    crate::page::closed(id);
    crate::outlook::closed(id);
    let marked = crate::agents::owns(id) || crate::agents::had(id);
    let jar = jars::of(id);
    crate::agents::shut(id);
    find_forget(Some(id));
    secure::forget(id);
    CRASHED.with(|crashed| crashed.borrow_mut().remove(id));
    let (view, pages, device) = app(|app| {
        app.pending.remove(id);
        app.volumes.remove(id);
        app.silent.remove(id);
        app.order.retain(|other| other != id);
        app.panes.retain(|pane| pane.id != id);
        let target = Target::Page(id.to_string());
        if app.hover.as_ref() == Some(&target) {
            app.hover = None;
        }
        if app.capture.as_ref() == Some(&target) {
            app.capture = None;
        }
        (app.views.remove(id), app.pages.clone(), app.device.clone())
    });
    jars::left(id);
    let Some(view) = view else { return mini::closed(id) };
    // A menu the page is waiting on is let go of first: see `new_windows_become_tabs`.
    if let Some(context) = app(|app| if app.context.as_ref().is_some_and(|context| context.id == id) { app.context.take() } else { None }) {
        unsafe {
            let _ = context.deferral.Complete();
        }
        emit(json!({ "e": "context", "serial": context.serial, "gone": true }));
    }
    unsafe {
        if let Some(pages) = pages {
            let _ = pages.RemoveVisual(&view.visual);
        }
        // One that floated over the interface hangs from the root instead.
        if let Some(root) = app(|app| app.root.clone()).filter(|_| view.floating) {
            let _ = root.RemoveVisual(&view.visual);
        }
        if let Some(device) = device {
            let _ = device.Commit();
        }
    }
    if marked { empty(id, jar, view) } else { shut(view.controller) }
    mini::closed(id);
}

thread_local! {
    /// The views that are to be closed once whatever is running now has finished, each with its page if
    /// that's one an AI tool had.
    static SHUTTING: RefCell<Vec<(ICoreWebView2Controller, Option<IUnknown>)>> = const { RefCell::new(Vec::new()) };
}

/// How long a page that an AI tool had is kept once its tab has let it go, and how many are at the most.
///
/// A file it has asked for may come as the page is closed, or much later if its site takes its time. The engine
/// asks nobody about a file whose page has closed: it goes straight to the owner's folder. While the page is
/// there, Drift hears of the file and stops it. So the page is emptied, and closed in a while.
///
/// It isn't watertight: a site that takes longer still, or a page that makes way for newer ones, can leave a file there.
/// Each costs about 20 MB.
const EMPTY_FOR: u64 = 5 * 60 * 1000;
const EMPTY_MOST: usize = 30;
/// The same for a page that Drift opened only to picture it, which never takes the place of a tool's.
const GLIMPSE_FOR: u64 = 30 * 1000;
const GLIMPSE_MOST: usize = 3;

/// A page that has been let go of, and is kept with nothing in it.
struct Emptied {
    number: u64,
    glimpse: bool,
    /// Whose sign-ins it has.
    jar: String,
    engine_id: String,
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    page: IUnknown,
}

thread_local! {
    static EMPTIED: RefCell<Vec<Emptied>> = const { RefCell::new(Vec::new()) };
}

/// Takes everything out of a page that an AI tool had, and closes it later: see [`EMPTY_FOR`].
fn empty(id: &str, jar: String, view: View) {
    let View { controller, webview, engine_id, .. } = view;
    let glimpse = crate::agents::glimpse(id);
    let (time, most) = if glimpse { (GLIMPSE_FOR, GLIMPSE_MOST) } else { (EMPTY_FOR, EMPTY_MOST) };
    thread_local!(static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    let Ok(page) = webview.cast::<IUnknown>() else { return shut(controller) };
    let number = NEXT.with(|next| next.replace(next.get() + 1));
    // From here on it's known by itself, and not by its tab.
    let over = EMPTIED.with(|emptied| {
        let mut emptied = emptied.borrow_mut();
        emptied.push(Emptied { number, glimpse, jar, engine_id, controller: controller.clone(), webview: webview.clone(), page });
        let like: Vec<u64> = emptied.iter().filter(|each| each.glimpse == glimpse).map(|each| each.number).collect();
        (like.len() > most).then(|| like[0])
    });
    if let Some(oldest) = over {
        retire(oldest);
    }
    let hwnd = app(|app| app.hwnd);
    // Not at once, for the reason that `shut` doesn't.
    later(move || unsafe {
        // Out of sight first, so that it doesn't keep the keyboard. A mini window goes, and would take it along.
        let _ = controller.SetIsVisible(false);
        let _ = controller.SetParentWindow(hwnd);
        if let Ok(webview) = webview.cast::<ICoreWebView2_3>() {
            let _ = webview.Resume();
        }
        asks_nothing(&webview);
        if let Ok(webview) = webview.cast::<ICoreWebView2_8>() {
            let _ = webview.SetIsMuted(true);
        }
        // Its scripts first, so that it can't object to going.
        let _ = webview.CallDevToolsProtocolMethod(windows::core::w!("Emulation.setScriptExecutionDisabled"), windows::core::w!("{\"value\":true}"), None);
        let _ = webview.Stop();
        let _ = webview.Navigate(windows::core::w!("about:blank"));
        if let Ok(webview) = webview.cast::<ICoreWebView2_19>() {
            let _ = webview.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }
        // Extensions aren't to take it for a tab.
        ext::tell_front();
    });
    app::after(time, move || retire(number));
}

/// Keeps a page that's being emptied from asking the owner anything: whether to leave it, who they are, or whether to
/// open another program.
fn asks_nothing(webview: &ICoreWebView2) {
    let mut token = 0i64;
    unsafe {
        if let Ok(settings) = webview.Settings() {
            let _ = settings.SetAreDefaultScriptDialogsEnabled(false);
        }
        let leave = ScriptDialogOpeningEventHandler::create(Box::new(|_, arguments| {
            let Some(arguments) = arguments else { return Ok(()) };
            let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT;
            arguments.Kind(&mut kind)?;
            if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD { arguments.Accept() } else { Ok(()) }
        }));
        let _ = webview.add_ScriptDialogOpening(&leave, &mut token);
        if let Ok(webview) = webview.cast::<ICoreWebView2_18>() {
            let _ = webview.add_LaunchingExternalUriScheme(&LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, arguments| arguments.map_or(Ok(()), |arguments| arguments.SetCancel(true)))), &mut token);
        }
        if let Ok(webview) = webview.cast::<ICoreWebView2_10>() {
            let _ = webview.add_BasicAuthenticationRequested(&BasicAuthenticationRequestedEventHandler::create(Box::new(|_, arguments| arguments.map_or(Ok(()), |arguments| arguments.SetCancel(true)))), &mut token);
        }
    }
}

/// What the engine calls the emptied pages.
pub fn emptied() -> Vec<String> {
    EMPTIED.with(|emptied| emptied.borrow().iter().map(|each| each.engine_id.clone()).filter(|id| !id.is_empty()).collect())
}

/// Has the emptied pages closed by the next [`shut_now`]: all of them, or those with one jar's sign-ins.
pub fn retire_all(jar: Option<&str>) {
    let found: Vec<Emptied> = EMPTIED.with(|emptied| emptied.borrow_mut().extract_if(.., |each| jar.is_none_or(|jar| each.jar == jar)).collect());
    SHUTTING.with(|shutting| shutting.borrow_mut().extend(found.into_iter().map(|each| (each.controller, Some(each.page)))));
    later(shut_now);
}

/// Closes an emptied page, if it's still there.
fn retire(number: u64) {
    let found = EMPTIED.with(|emptied| {
        let mut emptied = emptied.borrow_mut();
        emptied.iter().position(|each| each.number == number).map(|at| emptied.remove(at))
    });
    if let Some(Emptied { controller, page, .. }) = found {
        SHUTTING.with(|shutting| shutting.borrow_mut().push((controller, Some(page))));
        later(shut_now);
    }
}

/// Closes a view, though not at once: this may have come from the view's own answer to something it was
/// asked. The engine still has that answer to clear away, and faults if its view has gone meanwhile.
pub fn shut(controller: ICoreWebView2Controller) {
    SHUTTING.with(|shutting| shutting.borrow_mut().push((controller, None)));
    app::later(shut_now);
}

/// Closes the views that are waiting to be. Never to be called from an answer of the engine's.
pub fn shut_now() {
    // Each stays on the list until it has closed: see `closing`.
    while let Some((controller, _)) = SHUTTING.with(|shutting| shutting.borrow().first().cloned()) {
        unsafe {
            let _ = controller.Close();
        }
        let closed = SHUTTING.with(|shutting| shutting.borrow_mut().extract_if(.., |(other, _)| *other == controller).collect::<Vec<_>>());
        drop(closed);
    }
}

/// Whether this is a page that an AI tool had, and that its tab has let go of. The tab is gone by then, or has
/// another page, so nothing that's known by the tab says anything about this one.
pub fn closing(webview: &ICoreWebView2) -> bool {
    if EMPTIED.with(|emptied| emptied.borrow().is_empty()) && SHUTTING.with(|shutting| shutting.borrow().is_empty()) {
        return false;
    }
    let Ok(this) = webview.cast::<IUnknown>() else { return true };
    EMPTIED.with(|emptied| emptied.borrow().iter().any(|each| each.page == this)) || SHUTTING.with(|shutting| shutting.borrow().iter().any(|(_, page)| page.as_ref() == Some(&this)))
}

/// The same, by the page's controller.
fn let_go(controller: Option<&ICoreWebView2Controller>) -> bool {
    controller.is_some_and(|controller| unsafe { controller.CoreWebView2() }.map_or(true, |webview| closing(&webview)))
}

/// The same, of whoever tells of something.
fn gone(webview: Option<&ICoreWebView2>) -> bool {
    webview.is_some_and(closing)
}

/// Whether a tab still has this very page. Its view mustn't be asked for anything unless it has.
pub fn shows(id: &str, page: &ICoreWebView2) -> bool {
    let same = |webview: ICoreWebView2| Some(webview.cast::<IUnknown>().ok()? == page.cast::<IUnknown>().ok()?);
    webview(id).and_then(same).unwrap_or(false)
}

/// Closes everything, as the window goes.
pub fn close_all() {
    retire_all(None);
    shut_now();
    if let Some(context) = app(|app| app.context.take()) {
        unsafe {
            let _ = context.deferral.Complete();
        }
    }
    let controllers: Vec<_> = app(|app| {
        app.ui_ready = false;
        app.pending.clear();
        app.views.drain().map(|(_, view)| view.controller).chain(app.ui.take().map(|view| view.controller)).collect()
    });
    for controller in controllers {
        unsafe {
            let _ = controller.Close();
        }
    }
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
    fn every_vim_key_is_its_own() {
        let keys: Vec<&str> = vim_list().iter().flat_map(|each| each["keys"].as_array().unwrap()).filter_map(Value::as_str).collect();
        for (at, key) in keys.iter().enumerate() {
            assert!(keys.iter().enumerate().all(|(other, each)| other == at || !each.starts_with(key)), "{key} gets in the way of another");
        }
    }
}
