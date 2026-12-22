//! Making and closing web views, and listening to what they report.

use crate::app::{self, Scripts, Target, View, app, emit, later};
use crate::stage::{Making, Sheet};
use crate::{bridge, jars, links, log, mini, permit, secure, util};
use gtk::gdk;
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;
use webkit::prelude::*;
use webkit::{LoadEvent, UserContentInjectedFrames as Frames, UserScript, UserScriptInjectionTime as When};

/// The scripts of Drift's that a page mustn't see or get in the way of run in a world of their
/// own: the same document, but none of the page's script.
pub const WORLD: &str = "drift";

/// The page Drift shows in place of one that wouldn't load.
#[derive(Clone, Default)]
pub struct Failed {
    /// Where the page that wouldn't load is.
    pub address: String,
    /// It's on its way into the view, so what the view says about loading is about it.
    pub coming: bool,
    /// The certificate that wasn't trusted, for a person who goes on anyway.
    pub certificate: Option<gio::TlsCertificate>,
}

/// Starts the browser engine, then the interface.
pub fn start() {
    let kept = bridge::stored("settings");
    let on = |name: &str, default: bool| kept.get(name).and_then(Value::as_bool).unwrap_or(default);
    let started = json!({ "mediaKeys": on("mediaKeys", true), "smartScreen": false, "gpu": on("gpu", true), "autoplay": on("autoplay", false), "secureDns": false, "flags": "" });
    app(|app| (app.settings, app.started) = (kept, started));
    let context = webkit::WebContext::new();
    if let Some(rules) = crate::fonts::file() {
        context.add_path_to_sandbox(rules, true);
    }
    context.set_cache_model(webkit::CacheModel::WebBrowser);
    let languages: Vec<String> = glib::language_names().iter().filter(|name| !name.contains('.') && !name.contains('@') && *name != "C").map(|name| name.replace('_', "-")).collect();
    if !languages.is_empty() {
        context.set_preferred_languages(&languages.iter().map(String::as_str).collect::<Vec<_>>());
        let spelled: Vec<String> = languages.iter().filter(|name| name.contains('-')).map(|name| name.replace('-', "_")).collect();
        context.set_spell_checking_languages(&spelled.iter().map(String::as_str).collect::<Vec<_>>());
        context.set_spell_checking_enabled(!spelled.is_empty());
    }
    if let Some(security) = context.security_manager() {
        security.register_uri_scheme_as_secure(bridge::SCHEME);
        // No page but Drift's own can show, frame or fetch what's there.
        security.register_uri_scheme_as_display_isolated(bridge::SCHEME);
        security.register_uri_scheme_as_cors_enabled(bridge::SCHEME);
    }
    context.register_uri_scheme(bridge::SCHEME, serve);
    app(|app| app.context = Some(context));
    log!("engine {}", util::engine());
    make_ui();
    crate::block::apply();
}

/// Answers a request for one of Drift's own files.
fn serve(request: &webkit::URISchemeRequest) {
    let address = request.uri().unwrap_or_default();
    // Only the interface, and the frames of mini windows it's part of, can have every file. A view
    // that can't be told isn't one of them.
    let whole = request.web_view().and_downcast::<Sheet>().and_then(|sheet| sheet.target()).is_some_and(|target| !matches!(target, Target::Page(_)));
    let headers = webkit::soup::MessageHeaders::new(webkit::soup::MessageHeadersType::Response);
    headers.append("Cache-Control", "no-store");
    headers.append("X-Content-Type-Options", "nosniff");
    headers.append("X-Frame-Options", "DENY");
    let (status, reason, kind, content) = match bridge::asset(&address, !whole) {
        // Said in the page itself, or it would be drawn dark until it had asked.
        Some((kind, content)) if !whole && kind.starts_with("text/html") => {
            let theme = if app(|app| app.dark) { "<html data-theme=\"dark\"" } else { "<html data-theme=\"light\"" };
            (200, "OK", kind, glib::Bytes::from_owned(String::from_utf8_lossy(&content).replacen("<html", theme, 1).into_bytes()))
        }
        Some((kind, std::borrow::Cow::Borrowed(content))) => (200, "OK", kind, glib::Bytes::from_static(content)),
        Some((kind, std::borrow::Cow::Owned(content))) => (200, "OK", kind, glib::Bytes::from_owned(content)),
        None => {
            log!("not served: {address}");
            (404, "Not Found", "text/plain", glib::Bytes::from_static(b""))
        }
    };
    let length = content.len() as i64;
    let response = webkit::URISchemeResponse::new(&gio::MemoryInputStream::from_bytes(&content), length);
    response.set_status(status, Some(reason));
    // The engine takes a style sheet only from this, spelled as the bare type.
    response.set_content_type(kind.split(";").next().unwrap_or(kind));
    headers.append("Content-Type", kind);
    response.set_http_headers(headers);
    request.finish_with_response(&response);
}

/// What gives Drift's own pages their line to the host, by the name the interface knows it by.
/// The half in the page only passes text on; the half that can reach the host is out of any
/// page's reach, in a world of its own.
const LINE: &str = r#"(() => {
  if (top !== window || !location.href.startsWith('drift://app/')) return;
  const hear = new Set();
  const webview = {
    postMessage: (message) => dispatchEvent(new CustomEvent('drift-say', { detail: JSON.stringify(message) })),
    addEventListener: (kind, listener) => kind === 'message' && hear.add(listener),
    removeEventListener: (kind, listener) => hear.delete(listener),
  };
  Object.defineProperty(window, 'chrome', { value: Object.freeze({ webview: Object.freeze(webview) }) });
  Object.defineProperty(window, 'driftHear', { value: (data) => { for (const listener of hear) listener({ data }); } });
})();"#;
const LINE_HOST: &str = r#"(() => {
  if (top !== window || !location.href.startsWith('drift://app/')) return;
  addEventListener('drift-say', (event) => webkit.messageHandlers.drift.postMessage(String(event.detail)));
})();"#;

/// A content manager for one view, with Drift's line in it. Each view has its own, those made for
/// a page's own windows included, so nothing meant for one is ever in another.
fn manager_for(target: &Target) -> webkit::UserContentManager {
    let manager = webkit::UserContentManager::new();
    let own = [&format!("{}*", bridge::SITE)[..]];
    manager.add_script(&UserScript::new(LINE, Frames::TopFrame, When::Start, &own, &[]));
    manager.add_script(&UserScript::for_world(LINE_HOST, Frames::TopFrame, When::Start, WORLD, &own, &[]));
    let from = target.clone();
    manager.connect_script_message_received(Some("drift"), move |_, message| {
        // Only Drift's own pages get to ask for anything.
        if !is_own(&from) {
            return log!("a message from somewhere else dropped");
        }
        if let Ok(message) = serde_json::from_str(&message.to_str()) {
            let from = from.clone();
            later(move || bridge::command(&from, message));
        }
    });
    manager.register_script_message_handler("drift", Some(WORLD));
    // Where a sign-in box is, from Drift's script in a page: see onepassword.rs. The page's own
    // scripts can't reach this either, and there's nothing here to ask for.
    if let Target::Page(id) = target {
        let id = id.clone();
        manager.connect_script_message_received(Some("pass"), move |_, message| {
            let (id, message) = (id.clone(), message.to_str());
            later(move || crate::onepassword::heard(&id, &message));
        });
        manager.register_script_message_handler("pass", Some(WORLD));
    }
    manager
}

/// Whether a view is showing one of Drift's own pages.
pub fn is_own(target: &Target) -> bool {
    match target {
        Target::Page(id) => app(|app| app.views.get(id).is_some_and(|view| view.address.starts_with(bridge::SITE))),
        _ => true,
    }
}

/// The settings every page shares.
fn settings() -> webkit::Settings {
    thread_local! {
        static SETTINGS: webkit::Settings = webkit::Settings::new();
    }
    SETTINGS.with(Clone::clone)
}

fn dress(settings: &webkit::Settings) {
    let kept = app(|app| app.settings.clone());
    let on = |name: &str, default: bool| kept.get(name).and_then(Value::as_bool).unwrap_or(default);
    settings.set_enable_developer_extras(true);
    settings.set_enable_back_forward_navigation_gestures(on("swipe", true));
    settings.set_enable_fullscreen(true);
    settings.set_enable_media_stream(true);
    settings.set_enable_webrtc(true);
    settings.set_enable_mediasource(true);
    settings.set_enable_encrypted_media(true);
    settings.set_enable_smooth_scrolling(true);
    // A pop-up nobody clicked for isn't opened.
    settings.set_javascript_can_open_windows_automatically(false);
    settings.set_javascript_can_access_clipboard(false);
    settings.set_hardware_acceleration_policy(acceleration());
}

fn acceleration() -> webkit::HardwareAccelerationPolicy {
    if app(|app| app.started.get("gpu").and_then(Value::as_bool).unwrap_or(true)) { webkit::HardwareAccelerationPolicy::Always } else { webkit::HardwareAccelerationPolicy::Never }
}

/// Applies the settings to every page, and to every jar.
pub fn apply_everywhere() {
    dress(&settings());
    jars::apply();
    crate::look::sites();
    crate::block::apply();
}

/// Settings for a view that shows part of the interface.
pub fn frame_settings() -> webkit::Settings {
    let settings = webkit::Settings::new();
    settings.set_enable_developer_extras(util::dev());
    settings.set_enable_page_cache(false);
    settings.set_enable_back_forward_navigation_gestures(false);
    settings.set_enable_smooth_scrolling(true);
    settings.set_enable_write_console_messages_to_stdout(util::dev());
    // The frames of mini windows are the only ones it opens, and it opens them unasked.
    settings.set_javascript_can_open_windows_automatically(true);
    settings.set_hardware_acceleration_policy(acceleration());
    settings
}

/// Makes the web view the interface is in.
fn make_ui() {
    let (Some(context), Some(stage)) = app(|app| (app.context.clone(), app.stage.clone())) else { return };
    let session = jars::session("");
    let manager = manager_for(&Target::Ui);
    let sheet = Sheet::new(Target::Ui, Making { session: &session, context: &context, manager: &manager, settings: &frame_settings(), policies: None, related: None });
    // See-through wherever the interface draws nothing, so the pages under it show.
    sheet.set_background_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
    stage.add_over(&sheet);
    sheet.connect_context_menu(|_, _, hit| !hit.context_is_editable() && !util::dev());
    sheet.connect_decide_policy(|_, decision, kind| {
        use webkit::PolicyDecisionType::{NavigationAction, NewWindowAction};
        if !matches!(kind, NavigationAction | NewWindowAction) {
            return false;
        }
        // The interface stays where it is, and the only windows it opens are its own frames.
        let address = decision.downcast_ref::<webkit::NavigationPolicyDecision>().and_then(|decision| decision.navigation_action()).and_then(|action| action.request()).and_then(|request| request.uri()).unwrap_or_default();
        if !address.starts_with(&format!("{}chrome/", bridge::SITE)) && address != "about:blank" {
            decision.ignore();
            return true;
        }
        false
    });
    sheet.connect_create(|_, action| mini::dress(action));
    sheet.connect_web_process_terminated(|sheet, reason| {
        log!("the interface's process went: {reason:?}");
        app(|app| app.ui_ready = false);
        let sheet = sheet.clone();
        later(move || sheet.load_uri(&format!("{}chrome/index.html", bridge::SITE)));
    });
    app(|app| app.ui = Some(View::new(sheet.clone(), manager, bridge::SITE.to_string())));
    app::arrange();
    sheet.load_uri(&format!("{}chrome/index.html", bridge::SITE));
    app::focus(Target::Ui);
}

impl View {
    pub fn new(sheet: Sheet, manager: webkit::UserContentManager, address: String) -> Self {
        Self { sheet, manager, shown: false, floating: false, mini: false, scripts: Scripts::default(), link: String::new(), address, failed: None, going: None, sent: false, popup: false }
    }
}

/// Makes a page's view. `opener` is the page that asked for it, if it's to stay in touch with it.
fn make_page(id: &str, opener: Option<&Sheet>) -> Option<Sheet> {
    let (context, stage, ui, autoplay) = app(|app| (app.context.clone(), app.stage.clone(), app.ui.as_ref().map(|ui| ui.sheet.clone()), app.started.get("autoplay").and_then(Value::as_bool).unwrap_or(false)));
    let (context, stage) = context.zip(stage)?;
    let target = Target::Page(id.to_string());
    let session = jars::session(&jars::of(id));
    let manager = manager_for(&target);
    // A video with sound waits for a click on its page.
    let policies = webkit::WebsitePolicies::builder().autoplay(if autoplay { webkit::AutoplayPolicy::Allow } else { webkit::AutoplayPolicy::AllowWithoutSound }).build();
    let settings = settings();
    dress(&settings);
    let sheet = Sheet::new(target, Making { session: &session, context: &context, manager: &manager, settings: &settings, policies: Some(&policies), related: opener });
    if opener.is_none() {
        // The interface's grey until something has come, so an opening tab doesn't glare in the dark.
        let shade = f32::from(crate::app::ground(app(|app| app.dark))) / 255.0;
        sheet.set_background_color(&gdk::RGBA::new(shade, shade, shade, 1.0));
    }
    stage.add_page(&sheet, ui.as_ref());
    app(|app| app.views.insert(id.to_string(), View::new(sheet.clone(), manager, String::new())));
    listen(id, &sheet);
    crate::block::going(id, "");
    put_script(id, "tongues", Some(crate::fonts::TONGUES.to_string()));
    if let Some(binds) = vim_wanted() {
        put_script(id, "vim", Some(keys_script(&binds)));
        app(|app| app.vim = Some(binds));
    }
    crate::onepassword::made(id);
    // A tab that was turned down before its page was made.
    if let Some(level) = app(|app| app.volumes.get(id).copied()) {
        put_script(id, "volume", Some(sound_script(level)));
    }
    app::arrange();
    Some(sheet)
}

/// Makes a page that goes to `address`.
pub fn create(id: &str, address: Option<&str>) {
    if app(|app| app.leaving) {
        return;
    }
    if let Some(sheet) = app::sheet(id) {
        // An interface that had to start over asks for pages that are still here.
        emit(json!({ "e": "view", "id": id, "url": sheet.uri().unwrap_or_default().as_str(), "title": sheet.title().unwrap_or_default().as_str(), "loading": sheet.is_loading() }));
        return tell_history(id);
    }
    if make_page(id, None).is_none() {
        return emit(json!({ "e": "closed", "id": id }));
    }
    if let Some(address) = address {
        crate::media::starting(id, address);
        navigate(id, address);
    }
    // The interface asked for the keyboard to go to this page before it existed.
    if app(|app| app.focus == Target::Page(id.to_string())) {
        app::focus(Target::Page(id.to_string()));
    }
}

/// Puts a script in every document a page loads from now on, in place of the one it had under
/// this name, or takes that one out.
pub fn put_script(id: &str, name: &'static str, source: Option<String>) {
    let (frames, world) = match name {
        // These change what the page's own scripts get.
        "volume" => (Frames::AllFrames, None),
        "offers" => (Frames::TopFrame, None),
        "vim" | "tongues" => (Frames::AllFrames, Some(WORLD)),
        _ => (Frames::TopFrame, Some(WORLD)),
    };
    let script = source.map(|source| match world {
        Some(world) => UserScript::for_world(&source, frames, When::Start, world, &[], &["drift://*/*"]),
        None => UserScript::new(&source, frames, When::Start, &[], &["drift://*/*"]),
    });
    let Some((manager, old)) = app(|app| {
        app.views.get_mut(id).map(|view| {
            let old = match &script {
                Some(script) => view.scripts.insert(name, script.clone()),
                None => view.scripts.remove(name),
            };
            (view.manager.clone(), old)
        })
    }) else {
        return;
    };
    if let Some(old) = old {
        manager.remove_script(&old);
    }
    if let Some(script) = script {
        manager.add_script(&script);
    }
}

/// Runs a script in a page's own frame and hands over what it comes to, as JSON.
pub fn run(sheet: &Sheet, script: &str, world: Option<&str>, then: impl FnOnce(Value) + 'static) {
    sheet.evaluate_javascript(script, world, None, gio::Cancellable::NONE, move |result| {
        let value = match result {
            Ok(value) => value.to_json(0).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null),
            Err(error) => {
                log!("script: {error}");
                Value::Null
            }
        };
        then(value);
    });
}

/// Where a view is: the page it's showing, or none before the first.
pub fn address(sheet: &Sheet) -> String {
    match sheet.target() {
        Some(target) => app(|app| app.view(&target).map(|view| view.address.clone())).unwrap_or_default(),
        None => String::new(),
    }
}

/// Changes what's kept about a page.
fn with<T>(id: &str, act: impl FnOnce(&mut View) -> T) -> Option<T> {
    app(|app| app.views.get_mut(id).map(act))
}

fn listen(id: &str, sheet: &Sheet) {
    let name = id.to_string();
    sheet.connect_load_changed(move |sheet, event| loading(&name, sheet, event));
    let name = id.to_string();
    sheet.connect_uri_notify(move |sheet| {
        // While a page is on its way, this is where it's going. That's not where the tab is.
        let now = sheet.uri().unwrap_or_default().to_string();
        let swapped = with(&name, |view| if view.going.is_none() && view.failed.is_none() && !view.address.is_empty() && view.address != now { view.address = now.clone(); true } else { false });
        if swapped == Some(true) {
            links::swapped(&name, &now);
            emit(json!({ "e": "view", "id": name, "url": now }));
        }
    });
    let name = id.to_string();
    sheet.connect_title_notify(move |sheet| {
        let title = sheet.title().unwrap_or_default().to_string();
        // The engine clears it as a page goes, and says the new one when it knows it.
        if !title.is_empty() {
            emit(json!({ "e": "view", "id": name, "title": title }));
        }
    });
    if let Some(list) = sheet.back_forward_list() {
        let name = id.to_string();
        list.connect_local("changed", false, move |_| {
            let name = name.clone();
            later(move || tell_history(&name));
            None
        });
    }
    let name = id.to_string();
    sheet.connect_favicon_notify(move |sheet| tell_icon(&name, sheet));
    let name = id.to_string();
    sheet.connect_is_playing_audio_notify(move |sheet| emit(json!({ "e": "view", "id": name, "audible": sheet.is_playing_audio() })));
    let name = id.to_string();
    sheet.connect_is_muted_notify(move |sheet| emit(json!({ "e": "view", "id": name, "muted": sheet.is_muted() })));
    for full in [true, false] {
        let name = id.to_string();
        let changed = move |_: &Sheet| {
            let name = name.clone();
            later(move || {
                emit(json!({ "e": "view", "id": &name, "fullscreen": full }));
                if mini::has(&name) { mini::set_fullscreen(&name, full) } else { app::set_fullscreen(full) }
            });
            true
        };
        if full { sheet.connect_enter_fullscreen(changed) } else { sheet.connect_leave_fullscreen(changed) };
    }
    let name = id.to_string();
    sheet.connect_close(move |_| gone(&name));
    let name = id.to_string();
    sheet.connect_web_process_terminated(move |_, reason| {
        log!("page {name}: process went: {reason:?}");
        let address = with(&name, |view| view.going.take().unwrap_or_else(|| view.address.clone()));
        permit::closed(&name);
        emit(json!({ "e": "view", "id": name, "crashed": true, "loading": false }));
        // The engine leaves the last picture of the page standing, with nothing behind it.
        if let Some(address) = address.filter(|address| !address.is_empty() && reason != webkit::WebProcessTerminationReason::TerminatedByApi) {
            show_failure(&name, &address, Trouble::Crashed);
        }
    });
    let name = id.to_string();
    sheet.connect_mouse_target_changed(move |_, hit, _| {
        let link = hit.link_uri().unwrap_or_default().to_string();
        if with(&name, |view| std::mem::replace(&mut view.link, link.clone()) != link) == Some(true) && app(|app| app.settings.get("statusBar").and_then(Value::as_bool).unwrap_or(true)) {
            emit(json!({ "e": "hover", "id": name, "url": link }));
        }
    });
    let name = id.to_string();
    sheet.connect_decide_policy(move |_, decision, kind| decide(&name, decision, kind));
    let name = id.to_string();
    sheet.connect_create(move |_, action| opened(&name, action).map(|sheet| sheet.upcast()));
    let name = id.to_string();
    sheet.connect_context_menu(move |sheet, menu, hit| crate::menu::asked(&name, sheet, menu, hit));
    let name = id.to_string();
    sheet.connect_load_failed(move |_, _, address, error| failed(&name, address, error));
    let name = id.to_string();
    sheet.connect_load_failed_with_tls_errors(move |_, address, certificate, errors| {
        log!("certificate of {address}: {errors:?}");
        show_failure(&name, address, Trouble::Certificate(certificate.clone()));
        true
    });
    let name = id.to_string();
    sheet.connect_permission_request(move |_, request| permit::asked(&name, request));
    let name = id.to_string();
    sheet.connect_query_permission_state(move |_, query| permit::queried(&name, query));
    crate::media::watch(id, sheet);
    if let Some(finder) = sheet.find_controller() {
        let name = id.to_string();
        finder.connect_counted_matches(move |_, count| emit(json!({ "e": "find", "id": name, "count": count })));
        let name = id.to_string();
        finder.connect_failed_to_find_text(move |_| emit(json!({ "e": "find", "id": name, "count": 0 })));
    }
}

fn tell_history(id: &str) {
    if let Some(sheet) = app::sheet(id) {
        emit(json!({ "e": "view", "id": id, "back": sheet.can_go_back(), "forward": sheet.can_go_forward() }));
    }
}

fn tell_icon(id: &str, sheet: &Sheet) {
    let page = sheet.uri().unwrap_or_default();
    let icons = jars::session(&jars::of(id)).website_data_manager().and_then(|data| data.favicon_database());
    let icon = icons.and_then(|icons| icons.favicon_uri(&page)).unwrap_or_default();
    if icon.starts_with("http") || icon.starts_with("data:") {
        emit(json!({ "e": "view", "id": id, "icon": icon.as_str() }));
    }
}

/// How a page's own frame is getting on.
fn loading(id: &str, sheet: &Sheet, event: LoadEvent) {
    let there = sheet.uri().unwrap_or_default().to_string();
    match event {
        LoadEvent::Started | LoadEvent::Redirected => {
            // The page that says why another didn't load isn't news.
            if with(id, |view| if view.failed.as_ref().is_some_and(|failed| failed.coming) { true } else { view.failed = None; view.going = Some(there.clone()); false }) != Some(false) {
                return;
            }
            if secure::starting(id, &there) {
                return;
            }
            crate::block::going(id, &there);
            crate::page::going(id, &there);
            emit(json!({ "e": "view", "id": id, "loading": true, "pending": there }));
        }
        LoadEvent::Committed => {
            let (coming, linked) = with(id, |view| {
                view.address = there.clone();
                (view.failed.as_ref().is_some_and(|failed| failed.coming), !std::mem::take(&mut view.link).is_empty())
            })
            .unzip();
            // Many pages name no background and count on white.
            if !there.starts_with(bridge::SITE) {
                sheet.set_background_color(&gdk::RGBA::WHITE);
            }
            // What the last page wanted to use went with it.
            permit::closed(id);
            if linked == Some(true) {
                emit(json!({ "e": "hover", "id": id, "url": "" }));
            }
            if coming == Some(false) {
                secure::answered(id);
            }
            emit(json!({ "e": "view", "id": id, "url": there }));
        }
        LoadEvent::Finished => {
            // Not the end of a page that has been overtaken by another.
            let failed = with(id, |view| {
                view.going = None;
                view.failed.as_mut().map(|failed| std::mem::replace(&mut failed.coming, false))
            });
            // The first time it's the page that wouldn't load that has ended, which has been said.
            if failed != Some(None) {
                return;
            }
            let title = sheet.title().unwrap_or_default().to_string();
            emit(json!({ "e": "view", "id": id, "loading": false, "done": true, "ok": true, "error": 0, "url": there, "title": title }));
            tell_icon(id, sheet);
        }
        _ => {}
    }
}

/// A page has closed itself, or is one nobody should see.
fn gone(id: &str) {
    // The interface closes a tab. It hasn't heard of what isn't one yet, or is in a window of its own.
    if with(id, |view| view.popup) != Some(true) && !mini::has(id) {
        return emit(json!({ "e": "closed", "id": id }));
    }
    let id = id.to_string();
    later(move || {
        close(&id);
        emit(json!({ "e": "closed", "id": id }));
    });
}

/// Whether a page may go somewhere, or its answer be shown.
fn decide(id: &str, decision: &webkit::PolicyDecision, kind: webkit::PolicyDecisionType) -> bool {
    use webkit::PolicyDecisionType::{NavigationAction, NewWindowAction, Response};
    if kind == Response {
        let Some(response) = decision.downcast_ref::<webkit::ResponsePolicyDecision>() else { return false };
        let attached = response.response().and_then(|response| response.http_headers()).and_then(|headers| headers.one("Content-Disposition")).is_some_and(|how| how.trim_start().to_ascii_lowercase().starts_with("attachment"));
        if response.is_main_frame_main_resource() && (attached || !response.is_mime_type_supported()) {
            decision.download();
            return true;
        }
        return false;
    }
    let Some(action) = decision.downcast_ref::<webkit::NavigationPolicyDecision>().and_then(|decision| decision.navigation_action()) else { return false };
    let Some(request) = action.request() else { return false };
    let address = request.uri().unwrap_or_default().to_string();
    let refuse = || {
        decision.ignore();
        true
    };
    if kind == NewWindowAction {
        // The Vim keys script asking for something: no window is made for it.
        if action.frame_name().as_deref() == Some(KEYS) {
            let from = id.to_string();
            later(move || keys_asked(&from, &address));
            return refuse();
        }
        return false;
    }
    if kind != NavigationAction {
        return false;
    }
    // Drift's own pages are gone to by Drift, or from one another. A site has no business there.
    if address.starts_with(&format!("{}:", bridge::SCHEME)) {
        let sent = with(id, |view| view.going.as_deref() == Some(&address) || view.address.starts_with(bridge::SITE));
        if sent != Some(true) || address.starts_with(&format!("{}chrome/", bridge::SITE)) {
            log!("page {id}: kept from {address}");
            return refuse();
        }
        return false;
    }
    // Going on in spite of a certificate, from the page that warned of it.
    if address == anyway() {
        let failed = with(id, |view| view.failed.clone()).flatten();
        if let Some(Failed { address, certificate: Some(certificate), .. }) = failed {
            if let Some(host) = secure::host_of(&address) {
                jars::session(&jars::of(id)).allow_tls_certificate_for_host(&certificate, &host);
            }
            let id = id.to_string();
            later(move || navigate(&id, &address));
        }
        return refuse();
    }
    if !is_page(&address) {
        // Another program's, such as a mail address. Only ever for a click.
        if action.is_user_gesture() {
            open_outside(&address);
        }
        return refuse();
    }
    if links::starting(id, &action, &address) {
        return refuse();
    }
    let (sent, popup) = with(id, |view| {
        // The page that's there is going somewhere by itself, or somebody is taking it there.
        if !action.is_redirect() && view.going.as_deref() != Some(&address) {
            view.sent = false;
        }
        view.popup &= view.address.is_empty() || !action.is_user_gesture();
        (view.sent, view.popup)
    })
    .unwrap_or_default();
    // Where a pop-up is sent on to, once it's open, is often the advertisement.
    if popup && !sent && crate::block::is_popup(id, &address) {
        log!("page {id}: a pop-up for {address} closed");
        gone(id);
        return refuse();
    }
    // The engine doesn't say whether it's the tab or a frame in it that's going. It's the tab if
    // Drift sent it, or a link was clicked. The rest are caught as the tab sets off.
    let tab = with(id, |view| view.going.as_deref() == Some(&address)) == Some(true) || (action.navigation_type() == webkit::NavigationType::LinkClicked && action.is_user_gesture());
    if tab {
        // Before it's asked for: the rules are gone by from the first request.
        crate::block::going(id, &address);
        if secure::deciding(id, &address) {
            return refuse();
        }
    }
    // With Ctrl, Shift or the middle button, a link opens in a tab of its own.
    let held = gdk::ModifierType::from_bits_truncate(action.modifiers());
    let (ctrl, shift) = (held.contains(gdk::ModifierType::CONTROL_MASK), held.contains(gdk::ModifierType::SHIFT_MASK));
    if action.navigation_type() == webkit::NavigationType::LinkClicked && (ctrl || shift || action.mouse_button() == 2) {
        let (from, request) = (id.to_string(), request.clone());
        later(move || {
            let new = new_id();
            jars::put(&new, &jars::of(&from));
            let Some(sheet) = make_page(&new, None) else { return };
            if shift && !ctrl && mini::open(&new, &from, None) {
                emit(json!({ "e": "mini", "id": new, "opener": from, "url": address, "opened": true }));
            } else {
                emit(json!({ "e": "opened", "id": new, "opener": from, "url": address, "user": true, "behind": !shift, "sized": false }));
            }
            sheet.load_request(&request);
        });
        return refuse();
    }
    false
}

/// Whether an address is one the engine can show, and not another program's.
fn is_page(address: &str) -> bool {
    let scheme = address.split(':').next().unwrap_or("").to_ascii_lowercase();
    matches!(scheme.as_str(), "http" | "https" | "about" | "data" | "blob" | "file" | "javascript" | "webkit" | "view-source" | "ws" | "wss")
}

/// Hands an address to the program that's for it, if there is one, after asking which.
fn open_outside(address: &str) {
    let window = app::window();
    if util::quiet() {
        return log!("would open outside: {}", address.split(':').next().unwrap_or(""));
    }
    let launcher = gtk::UriLauncher::new(address);
    launcher.launch(window.as_ref(), gio::Cancellable::NONE, |result| {
        if let Err(error) = result {
            log!("nothing opens it: {error}");
        }
    });
}

/// A name for a tab the host makes. Tabs outlive the run that made them, so it has to be one no
/// earlier run handed out: the time comes first.
fn new_id() -> String {
    let next = app(|app| {
        app.next_id += 1;
        app.next_id
    });
    format!("h{:x}{next}", util::now())
}

/// A page asks for a window: it gets a tab, or a small window if that's what it asked for. The
/// page stays its opener, which sign-in pop-ups rely on.
fn opened(opener: &str, action: &webkit::NavigationAction) -> Option<Sheet> {
    let address = action.request().and_then(|request| request.uri()).unwrap_or_default().to_string();
    let by_user = action.is_user_gesture();
    let held = gdk::ModifierType::from_bits_truncate(action.modifiers());
    let (ctrl, shift) = (held.contains(gdk::ModifierType::CONTROL_MASK), held.contains(gdk::ModifierType::SHIFT_MASK));
    if action.frame_name().as_deref() == Some(KEYS) || address.starts_with(&format!("{}:", bridge::SCHEME)) {
        return None;
    }
    if links::window(opener, &address, by_user, !ctrl && !shift) {
        return None;
    }
    let from = app::sheet(opener)?;
    let id = new_id();
    jars::put(&id, &jars::of(opener));
    let sheet = make_page(&id, Some(&from))?;
    with(&id, |view| view.popup = true);
    // How large it's to be is known once the engine says it's ready to be shown.
    let behind = (ctrl || action.mouse_button() == 2) && !shift;
    let opener = opener.to_string();
    let told = Rc::new(Cell::new(false));
    let tell = move |sheet: &Sheet| {
        // It may have been closed by now, as an advertisement.
        if told.replace(true) || app::sheet(&id).is_none() {
            return;
        }
        // One that asked for nothing about its size is said to be as large as the window it came from.
        let usual: Vec<(i32, i32)> = app::sheet(&opener).and_then(|sheet| sheet.root()).and_downcast::<gtk::Window>().map(|window| vec![(window.width(), window.height()), window.default_size()]).unwrap_or_default();
        let place = sheet.window_properties().map(|properties| properties.geometry());
        let sized = place.is_some_and(|place| place.width() > 0 && place.height() > 0 && !usual.contains(&(place.width(), place.height())));
        let small = by_user && (sized || (shift && !ctrl));
        if small && mini::open(&id, &opener, place.filter(|_| sized)) {
            emit(json!({ "e": "mini", "id": id, "opener": opener, "url": address, "opened": true }));
        } else {
            emit(json!({ "e": "opened", "id": id, "opener": opener, "url": address, "user": by_user, "behind": behind, "sized": sized }));
        }
    };
    let ready = tell.clone();
    sheet.connect_ready_to_show(move |sheet| ready(sheet));
    let late = sheet.downgrade();
    app::after(400, move || {
        if let Some(sheet) = late.upgrade() {
            tell(&sheet);
        }
    });
    Some(sheet)
}

// ---------- A page that won't load ----------

enum Trouble {
    Certificate(gio::TlsCertificate),
    /// It's on the lists of advertisements.
    Refused,
    /// The process that drew it went.
    Crashed,
    Other(String),
}

/// Where the button that goes on in spite of a certificate leads. No page can know it.
fn anyway() -> &'static str {
    static ANYWAY: OnceLock<String> = OnceLock::new();
    ANYWAY.get_or_init(|| format!("https://{}.invalid/", util::word()))
}

fn failed(id: &str, address: &str, error: &glib::Error) -> bool {
    // An advertisement the content rules refused. A pop-up for it goes, and a page that was about
    // to be swapped for it stays. Somebody who asked for it is told.
    let refused = crate::block::refused(error);
    let (first, sent, popup) = with(id, |view| (view.address.is_empty(), view.sent, view.popup)).unwrap_or_default();
    if refused && popup {
        log!("page {id}: a pop-up for {address} closed");
        gone(id);
        return true;
    }
    let stopped = (refused && !sent && !first) || error.matches(webkit::NetworkError::Cancelled) || error.matches(webkit::PolicyError::FrameLoadInterruptedByPolicyChange) || error.matches(webkit::MediaError::Load);
    log!("page {id}: {address}: {error}");
    if stopped {
        with(id, |view| view.going = None);
        secure::ended(id, true);
        // Back to where it was, since nothing came of it.
        let there = with(id, |view| view.address.clone()).unwrap_or_default();
        emit(json!({ "e": "view", "id": id, "loading": false, "done": true, "ok": false, "error": 1, "url": there }));
        return true;
    }
    // With no such name, or no network, a plain version of the page wouldn't load either.
    let lost = error.is::<gio::ResolverError>() || error.matches(gio::IOErrorEnum::NetworkUnreachable);
    if secure::ended(id, lost) {
        return true;
    }
    show_failure(id, address, if refused { Trouble::Refused } else { Trouble::Other(error.message().to_string()) });
    true
}

fn escaped(text: &str) -> String {
    glib::markup_escape_text(text).to_string()
}

/// Shows why a page didn't load, where the page would have been.
fn show_failure(id: &str, address: &str, trouble: Trouble) {
    let host = secure::host_of(address).unwrap_or_else(|| address.to_string());
    let (title, words, more, certificate) = match trouble {
        Trouble::Certificate(certificate) => (
            format!("{} can’t prove who it is", escaped(&host)),
            "Its certificate is out of date, is for another site, or comes from someone this computer doesn’t trust. That’s often a mistake on the site’s side, but someone may be posing as it to read what you send.",
            format!("<a class=\"quiet\" href=\"{}\">Go on anyway</a>", anyway()),
            Some(certificate),
        ),
        Trouble::Refused => (format!("{} is blocked", escaped(&host)), "It’s on the lists Drift blocks ads and trackers by. To go there anyway, allow ads on this site with the button at the end of the address box.", String::new(), None),
        Trouble::Crashed => (format!("{} stopped working", escaped(&host)), "The process showing this page closed unexpectedly. Anything typed into the page and not sent is gone.", String::new(), None),
        Trouble::Other(why) => (format!("{} didn’t load", escaped(&host)), "Check the address and the connection, then try again.", format!("<p class=\"why\">{}</p>", escaped(&why)), None),
    };
    let page = format!(
        r#"<!doctype html><meta charset="utf-8"><meta name="color-scheme" content="light dark"><title>{host}</title>
<style>
  body {{ margin: 0; min-height: 100vh; display: grid; place-content: center; font: 14px/1.55 Geist, system-ui, sans-serif; background: light-dark(#fff, #1b1b1b); color: light-dark(#1b1b1b, #ededed); }}
  main {{ width: min(440px, 100vw - 48px); padding-bottom: 8vh; }}
  h1 {{ font-size: 20px; font-weight: 600; line-height: 1.3; margin: 0 0 10px; overflow-wrap: anywhere; }}
  p {{ margin: 0 0 10px; color: light-dark(#666, #9b9b9b); }}
  .why {{ font-size: 12px; }}
  div {{ display: flex; gap: 8px; margin-top: 24px; }}
  a {{ color: inherit; text-decoration: none; padding: 6px 14px; border-radius: 8px; background: light-dark(#1b1b1b, #ededed); color: light-dark(#fff, #1b1b1b); }}
  a.quiet {{ background: light-dark(#ececec, #2b2b2b); color: inherit; }}
</style>
<main><h1>{title}</h1><p>{words}</p>{why}<div><a href="{again}">Try again</a>{on}</div></main>"#,
        host = escaped(&host),
        why = if certificate.is_none() { more.as_str() } else { "" },
        on = if certificate.is_some() { more.as_str() } else { "" },
        again = escaped(address),
    );
    let failed = Failed { address: address.to_string(), coming: false, certificate };
    with(id, |view| (view.failed, view.going) = (Some(failed), None));
    let title = host.clone();
    emit(json!({ "e": "view", "id": id, "loading": false, "done": true, "ok": false, "error": 2, "url": address, "title": title }));
    let (id, address) = (id.to_string(), address.to_string());
    // Once the engine has done with the one that failed.
    later(move || {
        let Some(sheet) = app::sheet(&id) else { return };
        let still = with(&id, |view| view.failed.as_mut().filter(|failed| failed.address == address).map(|failed| failed.coming = true).is_some());
        if still == Some(true) {
            sheet.load_alternate_html(&page, &address, None);
        }
    });
}

// ---------- Where pages go ----------

/// Sends a page somewhere.
pub fn navigate(id: &str, address: &str) {
    if let Some(page) = address.strip_prefix("view-source:") {
        return show_source(id, page);
    }
    let Some(sheet) = app::sheet(id) else { return };
    // Said first, since the policy asks at once whether Drift sent it there.
    with(id, |view| (view.going, view.sent, view.popup) = (Some(address.to_string()), true, false));
    crate::block::going(id, address);
    sheet.load_uri(address);
}

/// Loads a page again. One that didn't load is tried again.
pub fn reload(id: &str) {
    let again = with(id, |view| view.failed.as_ref().map(|failed| failed.address.clone())).flatten();
    match again {
        Some(address) => navigate(id, &address),
        None => app::sheet(id).iter().for_each(|sheet| sheet.reload()),
    }
}

/// Shows the text a page is made of, taken from the tab that has it open, so a page that's only
/// there after signing in shows as it is.
fn show_source(id: &str, page: &str) {
    let open: Vec<Sheet> = app(|app| app.views.iter().filter(|(other, view)| *other != id && view.address == page).map(|(_, view)| view.sheet.clone()).collect());
    let id = id.to_string();
    let show = move |bytes: &[u8]| {
        let Some(sheet) = app::sheet(&id) else { return };
        let text = String::from_utf8_lossy(bytes);
        sheet.load_bytes(&glib::Bytes::from(text.as_bytes()), Some("text/plain"), Some("utf-8"), None);
    };
    match open.first().and_then(|sheet| sheet.main_resource()) {
        Some(resource) => resource.data(gio::Cancellable::NONE, move |data| match data {
            Ok(data) => show(&data),
            Err(error) => log!("source: {error}"),
        }),
        None => {
            let page = page.to_string();
            app::elsewhere(move || crate::net::get(&page, 8 * 1024 * 1024).unwrap_or_default(), move |body| show(&body));
        }
    }
}

/// The sizes a page can be zoomed to, a step at a time.
const ZOOMS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

pub fn zoom(id: &str, factor: f64) {
    if let Some(sheet) = app::sheet(id) {
        sheet.set_zoom_level(factor.clamp(0.25, 5.0));
    }
}

pub fn zoom_step(id: &str, by: i32) {
    let Some(sheet) = app::sheet(id) else { return };
    let now = sheet.zoom_level();
    let next = if by > 0 { ZOOMS.iter().find(|step| **step > now + 0.01) } else { ZOOMS.iter().rev().find(|step| **step < now - 0.01) };
    if let Some(next) = next {
        sheet.set_zoom_level(*next);
    }
}

// ---------- Finding words ----------

thread_local! {
    /// What was last looked for, for F3 with the bar closed.
    static WORDS: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Opens the find bar, which the interface draws, or moves to the next place.
pub fn find_key(id: &str, combo: &str) {
    if combo == "ctrl+f" || WORDS.with(|words| words.borrow().is_empty()) {
        // What's selected in the page is what's looked for, as long as it's a few words.
        let id = id.to_string();
        let Some(sheet) = app::sheet(&id) else { return };
        run(&sheet, "String(getSelection()).slice(0, 200)", Some(WORLD), move |chosen| {
            let words = chosen.as_str().map(str::trim).filter(|words| !words.is_empty() && !words.contains('\n')).unwrap_or("").to_string();
            app::focus(Target::Ui);
            emit(json!({ "e": "find", "id": id, "open": true, "words": words }));
        });
    } else {
        find_next(id, !combo.contains("shift"));
    }
}

pub fn find(id: &str, words: &str) {
    WORDS.with(|kept| kept.replace(words.to_string()));
    let Some(finder) = app::sheet(id).and_then(|sheet| sheet.find_controller()) else { return };
    if words.is_empty() {
        mark(id, false);
        finder.search_finish();
        return emit(json!({ "e": "find", "id": id, "count": 0 }));
    }
    mark(id, true);
    let how = (webkit::FindOptions::CASE_INSENSITIVE | webkit::FindOptions::WRAP_AROUND).bits();
    finder.search(words, how, 1000);
    finder.count_matches(words, how, 1000);
}

pub fn find_next(id: &str, on: bool) {
    let Some(finder) = app::sheet(id).and_then(|sheet| sheet.find_controller()) else { return };
    // A page that has been loaded since hasn't been searched yet.
    let words = WORDS.with(|words| words.borrow().clone());
    if finder.search_text().is_none_or(|text| text != words) {
        return find(id, &words);
    }
    if on { finder.search_next() } else { finder.search_previous() }
}

/// Has the words that were found stand out while the keyboard is in the find bar. WebKit marks
/// them as it marks what's selected in a page that isn't in front, which is hard to see.
fn mark(id: &str, on: bool) {
    let Some(sheet) = app::sheet(id) else { return };
    let script = r#"(() => {
  const others = document.adoptedStyleSheets.filter((each) => each !== globalThis.driftFound);
  if (ON === others.length < document.adoptedStyleSheets.length) return;
  if (!globalThis.driftFound) (globalThis.driftFound = new CSSStyleSheet()).replaceSync('::selection { background: #f7c948 !important; color: #111 !important; }');
  document.adoptedStyleSheets = ON ? [...others, globalThis.driftFound] : others;
})()"#;
    run(&sheet, &script.replace("ON", &on.to_string()), Some(WORLD), |_| {});
}

pub fn find_stop(id: &str) {
    mark(id, false);
    if let Some(finder) = app::sheet(id).and_then(|sheet| sheet.find_controller()) {
        finder.search_finish();
    }
}

// ---------- Vim keys and the volume ----------

/// The name the Vim keys script gives the window it asks for when it wants something of Drift.
const KEYS: &str = "drift-keys";

/// Two words made afresh each run. The first proves a request came from the Vim keys script and
/// not from the page it runs in. The second names the event that script is spoken to with.
fn keys_words() -> &'static (String, String) {
    static WORDS: OnceLock<(String, String)> = OnceLock::new();
    WORDS.get_or_init(|| (util::word(), format!("drift-{}", util::word())))
}

fn keys_script(binds: &str) -> String {
    let (key, switch) = keys_words();
    include_str!("../../windows/src/vim.js").replace("__KEY__", key).replace("__SWITCH__", switch).replace("__BINDS__", &json!(binds).to_string())
}

/// Every Vim key there is, which the interface reads too: see ui/shared/vim.js.
fn vim_list() -> &'static [Value] {
    static LIST: OnceLock<Vec<Value>> = OnceLock::new();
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

/// Says `detail` to the Vim keys script in a page's main frame.
fn keys_say(sheet: &Sheet, detail: &str) {
    run(sheet, &format!("dispatchEvent(new CustomEvent({}, {{ cancelable: true, detail: {} }}))", json!(keys_words().1), json!(detail)), Some(WORLD), |_| {});
}

/// Turns the Vim keys on or off in every page, or changes them, when the settings have changed
/// their mind. A frame inside a page hears of it when it's next loaded: the engine has no way in.
pub fn apply_keys() {
    let wanted = vim_wanted();
    if app(|app| std::mem::replace(&mut app.vim, wanted.clone())) == wanted {
        return;
    }
    let pages: Vec<(String, Sheet)> = app(|app| app.views.iter().map(|(id, view)| (id.clone(), view.sheet.clone())).collect());
    for (id, sheet) in pages {
        put_script(&id, "vim", wanted.as_deref().map(keys_script));
        match &wanted {
            // It asks first whether the document has it already, and only says what's new if so.
            Some(binds) => run(&sheet, &format!("if (location.protocol !== 'drift:') {{ {} }}", keys_script(binds)), Some(WORLD), |_| {}),
            None => keys_say(&sheet, "0"),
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
    if let Some(sheet) = app::sheet(id) {
        keys_say(&sheet, &format!("k{what}"));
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

/// The name of the event the volume script is spoken to with, made afresh each run so a page
/// can't say it.
fn sound_word() -> &'static String {
    static WORD: OnceLock<String> = OnceLock::new();
    WORD.get_or_init(|| format!("drift-{}", util::word()))
}

fn sound_script(level: f64) -> String {
    include_str!("../../windows/src/volume.js").replace("__SWITCH__", sound_word()).replace("__LEVEL__", &format!("{level:.3}"))
}

/// Sets how loud a tab plays, from 0 to 1. The document it's showing is told at once. With
/// `settled`, the ones it loads from now on start at that level too, and so does every frame in
/// them; a slider that is still being dragged leaves that for when it's let go.
pub fn set_volume(id: &str, level: f64, settled: bool) {
    let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 1.0 };
    let was = app(|app| if level < 1.0 { app.volumes.insert(id.to_string(), level) } else { app.volumes.remove(id) }).unwrap_or(1.0);
    let Some(sheet) = app::sheet(id) else { return };
    if was < 1.0 || level < 1.0 {
        // A document that has the script is told the level; one that hasn't is given the script,
        // unless the level is back to full, which is how it plays without it.
        let say = format!("dispatchEvent(new CustomEvent({}, {{ cancelable: true, detail: {level:.3} }}))", json!(sound_word()));
        run(&sheet, &if level < 1.0 { format!("if ({say}) {{ {} }}", sound_script(level)) } else { say }, None, |_| {});
    }
    if settled {
        put_script(id, "volume", (level < 1.0).then(|| sound_script(level)));
    }
}

// ---------- Closing ----------

/// Closes a page and frees its part of the browser.
pub fn close(id: &str) {
    crate::media::forget(id);
    crate::page::closed(id);
    crate::menu::closed(id);
    permit::closed(id);
    crate::block::closed(id);
    crate::onepassword::closed(id);
    secure::forget(id);
    let view = app(|app| {
        app.volumes.remove(id);
        app.panes.retain(|pane| pane.id != id);
        app.views.remove(id)
    });
    jars::left(id);
    if let Some(view) = view {
        view.manager.unregister_script_message_handler("drift", Some(WORLD));
        view.manager.unregister_script_message_handler("pass", Some(WORLD));
        view.sheet.stop_loading();
        view.sheet.unparent();
    }
    mini::closed(id);
}

/// Closes everything, as the window goes.
pub fn close_all() {
    let ids: Vec<String> = app(|app| {
        app.ui_ready = false;
        app.views.keys().cloned().collect()
    });
    for id in ids {
        close(&id);
    }
    if let Some(ui) = app(|app| app.ui.take()) {
        ui.sheet.unparent();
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
}
