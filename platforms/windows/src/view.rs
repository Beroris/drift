//! Making and closing WebView2s, and listening to what they report.

use crate::app::{self, Target, View, app, emit, later};
use crate::util::{self, key_held, wide};
use crate::{bridge, ext, log};
use serde_json::{Value, json};
use std::ffi::c_void;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::HCURSOR;
use windows::core::{BOOL, HRESULT, Interface, PCWSTR, PWSTR};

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

pub fn flag(get: impl FnOnce(*mut BOOL) -> windows::core::Result<()>) -> bool {
    let mut value = BOOL::default();
    get(&mut value).is_ok() && value.as_bool()
}

/// Starts the browser engine, then the interface.
pub fn start() {
    let folder = wide(&util::profile_dir().to_string_lossy());
    let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, environment| {
        let Some(environment) = environment.filter(|_| result.is_ok()) else {
            log!("no environment: {result:?}");
            bridge::fatal("Drift needs the Microsoft Edge WebView2 Runtime, and couldn't start it.");
            return Ok(());
        };
        let _ = util::ENGINE.set(unsafe { text(|value| environment.BrowserVersionString(value)) });
        log!("environment ready: {}", util::engine());
        app(|app| app.environment = Some(environment));
        create(Target::Ui, None, None);
        Ok(())
    }));
    let options = CoreWebView2EnvironmentOptions::default();
    let mut arguments = String::from("--disable-features=msSmartScreenProtection,msWebOOUI,msPdfOOUI");
    if util::dev() {
        // `DRIFT_DEV_PORT` moves it, so two test copies can run side by side.
        let port = std::env::var("DRIFT_DEV_PORT").ok().and_then(|port| port.parse::<u16>().ok()).unwrap_or(9229);
        arguments.push_str(&format!(" --remote-debugging-port={port}"));
    }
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
    let (environment, hwnd) = app(|app| {
        if let Target::Page(id) = &target {
            app.pending.insert(id.clone(), address);
        }
        (app.environment.clone(), app.hwnd)
    });
    let then = Handoff(then);
    let Some(environment) = environment.and_then(|environment| environment.cast::<ICoreWebView2Environment3>().ok()) else { return };
    let made = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(move |result, comp| {
        let Some(comp) = comp.filter(|_| result.is_ok()) else {
            log!("no view for {target:?}: {result:?}");
            if let Target::Page(id) = &target {
                app(|app| app.pending.remove(id));
                emit(json!({ "e": "closed", "id": id }));
            }
            return Ok(());
        };
        if let Err(error) = made(&target, comp, then) {
            log!("view {target:?} failed: {error:?}");
        }
        Ok(())
    }));
    if let Err(error) = unsafe { environment.CreateCoreWebView2CompositionController(hwnd, &made) } {
        log!("create failed: {error:?}");
    }
}

fn made(target: &Target, comp: ICoreWebView2CompositionController, then: Handoff) -> windows::core::Result<()> {
    unsafe {
        let controller: ICoreWebView2Controller = comp.cast()?;
        // Closed while it was being made.
        let mut address = match target {
            Target::Page(id) => match app(|app| app.pending.remove(id)) {
                Some(address) => address,
                None => {
                    let _ = controller.Close();
                    return Ok(());
                }
            },
            Target::Ui => None,
        };
        let webview = controller.CoreWebView2()?;
        let (device, root, pages, top) = app(|app| (app.device.clone(), app.root.clone(), app.pages.clone(), app.order.last().and_then(|id| app.views.get(id)).filter(|view| !view.floating).map(|view| view.visual.clone())));
        let (Some(device), Some(root), Some(pages)) = (device, root, pages) else { return Ok(()) };
        let visual = device.CreateVisual()?;
        comp.SetRootVisualTarget(&visual)?;
        controller.SetIsVisible(false)?;
        match target {
            Target::Ui => root.AddVisual(&visual, true, &pages)?,
            Target::Page(_) => match &top {
                Some(top) => pages.AddVisual(&visual, true, top)?,
                None => pages.AddVisual(&visual, false, None::<&IDCompositionVisual>)?,
            },
        }
        device.Commit()?;
        let view = View { controller: controller.clone(), comp: comp.clone(), webview: webview.clone(), visual, bounds: RECT::default(), shown: false, cursor: HCURSOR::default(), engine_id: String::new(), floating: false };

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
                });
                if over && !cursor.is_invalid() {
                    windows::Win32::UI::WindowsAndMessaging::SetCursor(Some(cursor));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let focus_of = target.clone();
        controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                app(|app| app.focus = focus_of.clone());
                if focus_of == Target::Ui {
                    emit(json!({ "e": "focus", "ui": true }));
                } else {
                    emit(json!({ "e": "focus", "ui": false }));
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
                later(ext::start);
            }
            Target::Page(id) => {
                if id.starts_with('~') {
                    setup_unseen(id, &webview, address.take())?;
                } else {
                    setup_page(id, &controller, &webview)?;
                }
                learn_engine_id(target, &webview);
                app(|app| {
                    app.views.insert(id.clone(), view);
                    if !id.starts_with('~') {
                        app.order.push(id.clone());
                    }
                });
                app::arrange();
                then.give(&webview);
                if let Some(address) = address {
                    let _ = webview.Navigate(PCWSTR(wide(&address).as_ptr()));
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

/// Answers a request for one of Drift's own files.
fn serve(webview: &ICoreWebView2, pages_only: bool) -> windows::core::Result<()> {
    unsafe {
        let mut token = 0i64;
        webview.AddWebResourceRequestedFilter(PCWSTR(wide(&format!("{}*", bridge::SITE)).as_ptr()), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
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

fn setup_ui(controller: &ICoreWebView2Controller, webview: &ICoreWebView2) -> windows::core::Result<()> {
    unsafe {
        // See-through wherever the interface draws nothing, so the pages under it show.
        if let Ok(controller) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = controller.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 0, R: 0, G: 0, B: 0 });
        }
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
        // The interface never opens a window of its own.
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, arguments| {
                if let Some(arguments) = arguments {
                    arguments.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        webview.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(|webview, _| {
                log!("the interface's process failed");
                if let Some(webview) = webview {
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

fn setup_page(id: &str, controller: &ICoreWebView2Controller, webview: &ICoreWebView2) -> windows::core::Result<()> {
    unsafe {
        let settings = webview.Settings()?;
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = settings.SetIsPasswordAutosaveEnabled(false);
        }
        serve(webview, true)?;
        webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wide(PAGE_SCRIPT).as_ptr()), &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))))?;
        let mut token = 0i64;

        let name = id.to_string();
        webview.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |webview, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                let address = text(|value| arguments.Uri(value));
                // Only Drift's own pages can talk to Drift. Set here, it holds for the page
                // that's about to load.
                if let Some(settings) = webview.and_then(|webview| webview.Settings().ok()) {
                    let _ = settings.SetIsWebMessageEnabled(address.starts_with(bridge::SITE));
                }
                emit(json!({ "e": "view", "id": name, "loading": true, "pending": address }));
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |webview, _| {
                let Some(webview) = webview else { return Ok(()) };
                emit(json!({ "e": "view", "id": name, "url": text(|value| webview.Source(value)) }));
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |webview, _| {
                let Some(webview) = webview else { return Ok(()) };
                emit(json!({ "e": "view", "id": name, "title": text(|value| webview.DocumentTitle(value)) }));
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |webview, _| {
                let Some(webview) = webview else { return Ok(()) };
                emit(json!({ "e": "view", "id": name, "back": flag(|value| webview.CanGoBack(value)), "forward": flag(|value| webview.CanGoForward(value)) }));
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |webview, arguments| {
                let (Some(webview), Some(arguments)) = (webview, arguments) else { return Ok(()) };
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                let ok = flag(|value| arguments.IsSuccess(value));
                let _ = arguments.WebErrorStatus(&mut status);
                emit(json!({
                    "e": "view", "id": name, "loading": false, "done": true, "ok": ok, "error": status.0,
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
                    let Some(webview) = webview.and_then(|webview| webview.cast::<ICoreWebView2_8>().ok()) else { return Ok(()) };
                    emit(json!({ "e": "view", "id": name, "audible": flag(|value| webview.IsDocumentPlayingAudio(value)) }));
                    Ok(())
                })),
                &mut token,
            );
            let name = id.to_string();
            let _ = webview.add_IsMutedChanged(
                &IsMutedChangedEventHandler::create(Box::new(move |webview, _| {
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
                let Some(webview) = webview else { return Ok(()) };
                let full = flag(|value| webview.ContainsFullScreenElement(value));
                let name = name.clone();
                later(move || {
                    emit(json!({ "e": "view", "id": name, "fullscreen": full }));
                    app::set_fullscreen(full);
                });
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                emit(json!({ "e": "closed", "id": name }));
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        webview.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, arguments| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
                if let Some(arguments) = arguments {
                    let _ = arguments.ProcessFailedKind(&mut kind);
                }
                log!("page {name}: process failed, kind {}", kind.0);
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE {
                    emit(json!({ "e": "view", "id": name, "crashed": true, "loading": false }));
                }
                Ok(())
            })),
            &mut token,
        )?;
        new_windows_become_tabs(id, webview)?;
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
                if let Ok(message) = serde_json::from_str(&message) {
                    let target = Target::Page(name.clone());
                    later(move || bridge::command(&target, message));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let name = id.to_string();
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                arguments.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                    return Ok(());
                }
                let mut key = 0u32;
                arguments.VirtualKey(&mut key)?;
                let (ctrl, shift, alt) = (key_held(VK_CONTROL), key_held(VK_SHIFT), key_held(VK_MENU));
                if let Some((shortcut, take)) = bridge::shortcut(key as u16, ctrl, shift, alt) {
                    if take {
                        arguments.SetHandled(true)?;
                    }
                    emit(json!({ "e": "key", "key": shortcut, "id": name }));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// The name a page's script gives the window it asks for when a link is clicked with Alt held.
const GLANCE: &str = "drift-glance";

/// Run in every page before its own scripts.
const PAGE_SCRIPT: &str = r#"(() => {
  if (window.top !== window) return;
  addEventListener('click', (event) => {
    if (!event.altKey || event.ctrlKey || event.shiftKey || event.button !== 0) return;
    const link = event.target instanceof Element ? event.target.closest('a[href]') : null;
    if (!link || !/^https?:/.test(link.href)) return;
    event.preventDefault();
    event.stopPropagation();
    window.open(link.href, 'drift-glance');
  }, true);
})();"#;

/// A link that wants a new window gets a new tab. The page it came from stays its opener, which
/// sign-in pop-ups rely on.
///
/// The engine waits for the new tab's view, and holds the page's request open until it has it.
/// That request dies with the page: handing a view to the request of a page that has since been
/// closed takes the whole browser down. So an extension's pop-up, which is closed the moment it
/// opens a tab, isn't made an opener at all, and any other page is looked for again before its
/// request is touched.
fn new_windows_become_tabs(id: &str, webview: &ICoreWebView2) -> windows::core::Result<()> {
    let opener = id.to_string();
    let mut token = 0i64;
    unsafe {
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, arguments| {
                let Some(arguments) = arguments else { return Ok(()) };
                let address = text(|value| arguments.Uri(value));
                let by_user = flag(|value| arguments.IsUserInitiated(value));
                // A link clicked with Alt held is opened over the page, to glance at.
                let named = arguments.cast::<ICoreWebView2NewWindowRequestedEventArgs2>().map(|named| text(|value| named.Name(value))).unwrap_or_default();
                if named == GLANCE {
                    arguments.SetHandled(true)?;
                    if by_user && !opener.starts_with('~') {
                        emit(json!({ "e": "glance", "url": address, "id": opener }));
                    }
                    return Ok(());
                }
                if opener.starts_with('~') {
                    arguments.SetHandled(true)?;
                    emit(json!({ "e": "open", "urls": [address], "popup": true }));
                    return Ok(());
                }
                let deferral = arguments.GetDeferral()?;
                let id = app(|app| {
                    app.next_id += 1;
                    // Tabs outlive the run that made them, so the name has to be one no earlier
                    // run handed out: the time comes first.
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis()).unwrap_or(0);
                    format!("h{now:x}{}", app.next_id)
                });
                // Shift held: the link was asked for in a window of its own, which here is a tab
                // in front. Ctrl held: a tab behind.
                let behind = key_held(VK_CONTROL) && !key_held(VK_SHIFT);
                emit(json!({ "e": "opened", "id": id, "opener": opener, "url": address, "user": by_user, "behind": behind }));
                let arguments = arguments.clone();
                let from = opener.clone();
                create(
                    Target::Page(id),
                    None,
                    Some(Box::new(move |webview| {
                        if !app(|app| app.views.contains_key(&from)) {
                            // Nobody is left to be the opener: the tab just goes where it was sent.
                            if let Some(webview) = webview {
                                let _ = webview.Navigate(PCWSTR(wide(&address).as_ptr()));
                            }
                            return;
                        }
                        if let Some(webview) = webview {
                            let _ = arguments.SetNewWindow(webview);
                        }
                        let _ = arguments.SetHandled(true);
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
    let target = target.clone();
    let learnt = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, answer| {
        let found = serde_json::from_str::<Value>(&answer).ok().filter(|_| result.is_ok()).and_then(|answer| answer["targetInfo"]["targetId"].as_str().map(str::to_string));
        if let Some(found) = found {
            app(|app| {
                if let Some(view) = app.view_mut(&target) {
                    view.engine_id = found;
                }
            });
            later(ext::tell_front);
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
                let trusted = if name == ext::BRIDGE { from.starts_with(&format!("chrome-extension://{}/", ext::HELPER)) } else { from.starts_with("chrome-extension://") };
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
        if id == ext::BRIDGE {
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
                *pending = Some(address.to_string());
            }
            None
        }
    });
    if let Some(webview) = webview {
        unsafe {
            let _ = webview.Navigate(PCWSTR(wide(address).as_ptr()));
        }
    }
}

pub fn webview(id: &str) -> Option<ICoreWebView2> {
    app(|app| app.views.get(id).map(|view| view.webview.clone()))
}

/// Closes a page and frees its part of the browser.
pub fn close(id: &str) {
    let (view, pages, device) = app(|app| {
        app.pending.remove(id);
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
    let Some(view) = view else { return };
    unsafe {
        if let Some(pages) = pages {
            let _ = pages.RemoveVisual(&view.visual);
        }
        // One that floated over the interface hangs from the root instead.
        if let Some(root) = app(|app| app.root.clone()).filter(|_| view.floating) {
            let _ = root.RemoveVisual(&view.visual);
        }
        let _ = view.controller.Close();
        if let Some(device) = device {
            let _ = device.Commit();
        }
    }
}

/// Closes everything, as the window goes.
pub fn close_all() {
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
