//! What the interface asks of the host, and the files it's made of.
//!
//! The interface is a web page: it decides what tabs there are and where pages go. The host does
//! what a page can't: makes and places the web views, keeps files, moves the window. The
//! commands are the Windows host's, done the Mac's way.

use crate::app::{self, Closing, app, emit};
use crate::layout::{Layout, Target};
use crate::util::{self, ns};
use crate::web::{self, SITE};
use crate::{ext, log, window};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSModalResponse, NSOpenPanel, NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::{NSDate, NSSet, NSString};
use objc2_web_kit::WKWebsiteDataStore;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::path::PathBuf;

include!(concat!(env!("OUT_DIR"), "/ui_files.rs"));

/// The `ui` folder on disk, when `DRIFT_DEV` names one: files are read from it as they are now,
/// so a change shows on the next reload.
fn dev_folder() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("DRIFT_DEV")?);
    folder.is_dir().then_some(folder)
}

/// One of Drift's own files, and its type. A page in a tab can't have the interface's files.
pub fn asset(address: &str, pages_only: bool) -> Option<(&'static str, Cow<'static, [u8]>)> {
    let path = address.strip_prefix(SITE)?;
    let path = path.split(['?', '#']).next().unwrap_or(path);
    if path.contains("..") || path.contains('\\') || (pages_only && path.starts_with("chrome/")) {
        return None;
    }
    // The picture last taken and the translator's files are the interface's alone.
    if let Some(name) = path.strip_prefix("shot/") {
        return if pages_only { None } else { crate::page::shot(name).map(|picture| ("image/png", Cow::Owned(picture))) };
    }
    if let Some(name) = path.strip_prefix("language/") {
        return if pages_only { None } else { crate::page::language_file(name).map(|file| ("application/octet-stream", Cow::Owned(file))) };
    }
    let kind = match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ttf" => "font/ttf",
        "json" => "application/json",
        _ => "application/octet-stream",
    };
    if let Some(folder) = dev_folder().filter(|_| !path.starts_with("fonts/")) {
        return std::fs::read(folder.join(path)).ok().map(|content| (kind, Cow::Owned(content)));
    }
    FILES.iter().find(|(name, _)| *name == path).map(|(_, content)| (kind, Cow::Borrowed(*content)))
}

fn store_path(key: &str) -> Option<PathBuf> {
    let plain = !key.is_empty() && key.len() <= 40 && key.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    plain.then(|| util::data_dir().join(format!("{key}.json")))
}

/// One of the files Drift keeps, as it is on disk.
pub fn stored(key: &str) -> Value {
    store_path(key).and_then(|path| std::fs::read_to_string(path).ok()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)
}

/// Writes beside the file, then swaps it in, so a crash mid-write leaves the old one. A private
/// window writes nothing down.
pub fn save(key: &str, value: &Value) {
    if crate::private::is() {
        return;
    }
    let Some(path) = store_path(key) else { return };
    if key == "settings" {
        crate::sync::saved(value);
    }
    let beside = path.with_extension("json.new");
    if std::fs::write(&beside, value.to_string()).is_ok() {
        let _ = std::fs::rename(&beside, &path);
    }
}

/// Does away with one of the files Drift keeps.
pub fn discard(key: &str) {
    if let Some(path) = store_path(key).filter(|_| !crate::private::is()) {
        let _ = std::fs::remove_file(path);
    }
}

fn word<'a>(message: &'a Value, name: &str) -> &'a str {
    message.get(name).and_then(Value::as_str).unwrap_or("")
}

fn flag(message: &Value, name: &str, default: bool) -> bool {
    message.get(name).and_then(Value::as_bool).unwrap_or(default)
}

fn count(message: &Value, name: &str) -> u64 {
    message.get(name).and_then(Value::as_u64).unwrap_or(0)
}

/// Tells the interface, or one of Drift's own pages that's still showing.
fn post(to: &Target, message: &Value) {
    match to {
        Target::Ui => emit(message.clone()),
        Target::Page(id) => web::post_to_page(id, message),
    }
}

/// Tells the interface, and every page of Drift's own.
pub fn tell_all(message: Value) {
    let pages: Vec<String> = app(|app| app.views.keys().filter(|id| !id.starts_with('~')).cloned().collect());
    for id in pages {
        post(&Target::Page(id), &message);
    }
    emit(message);
}

/// The way to answer a question: to whoever asked, under the number they asked with.
fn answer_to(from: &Target, message: &Value) -> impl FnOnce(Value) + 'static + use<> {
    let (from, number) = (from.clone(), message.get("r").cloned());
    move |value| {
        if let Some(number) = number {
            post(&from, &json!({ "e": "reply", "r": number, "value": value }));
        }
    }
}

/// What a page of Drift's own, in a tab, may ask for. The interface may ask for anything.
const FOR_PAGES: &[&str] = &["ext.list", "ext.install", "ext.enable", "ext.remove", "store.get", "ui", "about", "default.open", "theme.get", "data.clear", "folder.pick", "perm.list", "perm.reset",
    "lock.state", "language.list", "language.files", "language.forget", "secure.allow", "secure.back", "update.state", "update.check", "news.allowed", "news.settings",
    "sync.state", "sync.connect", "sync.now", "sync.off", "ai.state", "ai.forget", "ai.stop", "ai.downloads", "ai.from"];
/// The files a page of Drift's own may read.
const PAGE_STORES: &[&str] = &["settings"];
/// What only the Settings page may ask for: which sites AI tools may download from.
const FOR_SETTINGS: &[&str] = &["ai.downloads", "ai.from"];

/// Whether the page of Drift's own at `from` may ask for this. Each other page is only a wrong turn
/// away from one that isn't Drift's, so what lets a tool do more is left to Settings.
pub fn may(from: &str, message: &Value) -> bool {
    let page = from.split(['?', '#']).next().unwrap_or("");
    !FOR_SETTINGS.contains(&word(message, "c")) || page.strip_prefix(web::SITE) == Some("pages/settings.html")
}

/// What people often search for that starts with what's typed, from the search engine at `address`.
/// Every engine Drift knows answers `[typed, [ideas]]`.
fn suggest(address: String, answer: impl FnOnce(Value) + 'static) {
    if !address.starts_with("https://") {
        return answer(json!([]));
    }
    crate::net::get(&address, 64 * 1024, move |body| {
        let ideas = body.and_then(|body| serde_json::from_slice::<Value>(&body).ok()).and_then(|body| body.get(1).cloned()).unwrap_or_else(|| json!([]));
        answer(ideas);
    });
}

/// Puts text on the clipboard. The interface can't do it itself while a page has the keyboard.
fn copy_text(text: &str) -> bool {
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    board.setString_forType(&ns(text), unsafe { NSPasteboardTypeString })
}

/// Asks for a folder, in the Mac's own panel. Null if it was shut without one being chosen.
fn pick_folder(answer: impl FnOnce(Value) + 'static) {
    let (window, mtm) = (app(|app| app.window.clone()), MainThreadMarker::new());
    let (Some(window), Some(mtm)) = (window, mtm) else { return answer(Value::Null) };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setAllowsMultipleSelection(false);
    panel.setCanCreateDirectories(true);
    let chosen = panel.clone();
    let answer = std::cell::RefCell::new(Some(answer));
    let done = RcBlock::new(move |response: NSModalResponse| {
        let path = (response == objc2_app_kit::NSModalResponseOK).then(|| chosen.URL()).flatten().and_then(|url| url.path()).map(|path| path.to_string());
        if let Some(answer) = answer.borrow_mut().take() {
            answer(path.map_or(Value::Null, Value::String));
        }
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &done);
}

/// Lists what websites have been allowed or refused: `[{ kind, name, origin, allowed }]`.
fn permissions() -> Value {
    Value::Array(
        crate::pages::decided()
            .into_iter()
            .map(|entry| {
                let kind = entry.get("kind").and_then(Value::as_i64).unwrap_or(0);
                json!({ "kind": kind, "name": crate::pages::Permission::name(kind), "origin": entry.get("origin").cloned().unwrap_or(Value::Null), "allowed": entry.get("allowed").cloned().unwrap_or(json!(false)) })
            })
            .collect(),
    )
}

/// Clears what the engine has kept: `kinds` names what, `since` is how many seconds back, 0 for
/// everything. Answers true once it's done.
pub fn clear_data(message: &Value, answer: impl FnOnce(Value) + 'static) {
    let Some(mtm) = MainThreadMarker::new() else { return answer(json!(false)) };
    let kinds: Vec<String> = message.get("kinds").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let mut types: Vec<Retained<NSString>> = Vec::new();
    for kind in &kinds {
        match kind.as_str() {
            "cookies" => {
                let all = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
                types.extend(all.iter());
            }
            "cache" => {
                for name in ["WKWebsiteDataTypeDiskCache", "WKWebsiteDataTypeMemoryCache", "WKWebsiteDataTypeFetchCache", "WKWebsiteDataTypeOfflineWebApplicationCache"] {
                    types.push(ns(name));
                }
            }
            "permissions" => save("permissions", &json!([])),
            // History and the list of downloads are the interface's own, which it clears itself;
            // autofill isn't kept.
            _ => {}
        }
    }
    if types.is_empty() {
        return answer(json!(!kinds.is_empty()));
    }
    let set = NSSet::from_retained_slice(&types);
    let since = message.get("since").and_then(Value::as_f64).unwrap_or(0.0);
    let date = if since > 0.0 { NSDate::dateWithTimeIntervalSinceNow(-since) } else { NSDate::distantPast() };
    // The workspaces with sign-ins of their own are cleared with the rest.
    let stores = [vec![web::data_store(mtm)], crate::jars::all(mtm)].concat();
    let left = std::cell::Cell::new(stores.len());
    let answer = std::cell::RefCell::new(Some(answer));
    let done = RcBlock::new(move || {
        left.set(left.get().saturating_sub(1));
        if left.get() == 0
            && let Some(answer) = answer.borrow_mut().take()
        {
            answer(json!(true));
        }
    });
    for store in stores {
        unsafe { store.removeDataOfTypes_modifiedSince_completionHandler(&set, &date, &done) };
    }
}

/// Asks macOS to make Drift the browser for links. macOS asks the person to confirm. A test run
/// or a copy that isn't an app bundle never asks.
fn make_default(answer: impl FnOnce(Value) + 'static) {
    let bundle = objc2_foundation::NSBundle::mainBundle();
    let is_app = bundle.bundlePath().to_string().ends_with(".app");
    if util::quiet() || util::own_profile() || !is_app {
        log!("default.open ignored (test run or not an app)");
        return answer(json!(false));
    }
    let url = bundle.bundleURL();
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    let answer = std::cell::RefCell::new(Some(answer));
    let done = RcBlock::new(move |error: *mut objc2_foundation::NSError| {
        let ok = error.is_null();
        if let Some(answer) = answer.borrow_mut().take() {
            // The answer comes on a queue of its own: the interface is told on the main thread.
            let parcel = app::Parcel::new(answer);
            app::from_worker(move || parcel.open()(json!(ok)));
        }
    });
    workspace.setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(&url, &ns("http"), Some(&done));
}

/// Whether Drift is the browser links open in, and whether macOS could be asked to make it so.
fn default_state() -> Value {
    let bundle = objc2_foundation::NSBundle::mainBundle();
    let is_app = bundle.bundlePath().to_string().ends_with(".app");
    let is = util::url("https://example.com/").and_then(|url| objc2_app_kit::NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&url)).and_then(|at| at.path()).is_some_and(|at| at.to_string().trim_end_matches('/') == bundle.bundlePath().to_string());
    json!({ "can": is_app && !util::own_profile() && !util::quiet(), "is": is })
}

/// Runs something slow away from the window, then answers with what it found.
fn elsewhere(work: impl FnOnce() -> Value + Send + 'static, answer: impl FnOnce(Value) + 'static) {
    let answer = app::Parcel::new(answer);
    std::thread::spawn(move || {
        let found = work();
        app::from_worker(move || answer.open()(found));
    });
}

fn words(message: &Value, name: &str) -> Vec<String> {
    message.get(name).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

/// What the engine is, for the settings page: WebKit and Safari's version.
pub fn engine() -> String {
    let agent = web::agent_name();
    let version = agent.split_whitespace().next().and_then(|part| part.strip_prefix("Version/")).unwrap_or("").to_string();
    format!("WebKit (Safari {version})")
}

/// Does one thing the interface, or one of Drift's own pages, asked for.
pub fn command(from: &Target, message: Value) {
    let name = word(&message, "c").to_string();
    let id = word(&message, "id").to_string();
    if *from != Target::Ui && !FOR_PAGES.contains(&name.as_str()) {
        log!("page command {name} ignored");
        return;
    }
    let answer = answer_to(from, &message);
    // A page asleep answers nothing: anything asked of it but rest wakes it.
    if !id.is_empty() && (name.starts_with("view.") || name.starts_with("shot.") || name.starts_with("media.") || name.starts_with("page.")) && !matches!(name.as_str(), "view.sleep" | "view.unload" | "view.close" | "view.mute") {
        crate::rest::wake(&id);
    }
    match name.as_str() {
        "ready" => ready(),
        "layout" => {
            let layout = Layout::read(&message, window::backing_scale());
            app(|app| {
                if let Some(area) = layout.area {
                    app.stage = area;
                }
                app.layout = layout;
            });
            window::arrange();
            window::place_lights();
        }
        // The pages are where the last layout put them, on the screen itself: what's asked of the
        // system in one frame is drawn by the end of the next.
        "layout.placed" => app::after(40, move || answer(Value::Null)),
        "view.create" => {
            if !app(|app| app.views.contains_key(&id)) {
                let address = message.get("url").and_then(Value::as_str).map(str::to_string);
                crate::agents::coming(&id, flag(&message, "chosen", false), flag(&message, "had", false));
                crate::jars::put(&id, word(&message, "jar"));
                web::create_page(&id, address.as_deref(), None);
            } else {
                // An interface that had to start over asks for pages that are still here.
                crate::pages::still_here(&id);
            }
        }
        "view.close" => web::close(&id),
        // Closing a page that's been left alone, unless it turns out to be in use: answers
        // whether it was closed.
        // With `look`, the page is watched for a while first, and the answer waits for that.
        "view.unload" if message.get("look").and_then(Value::as_bool).unwrap_or(false) => crate::rest::unload(&id, move |gone| answer(json!(gone))),
        "view.sleep" => crate::rest::sleep(&id),
        "news.notify" => crate::notify::show(word(&message, "key"), word(&message, "title"), word(&message, "body")),
        "news.allowed" => crate::notify::allowed(answer),
        "news.settings" => crate::notify::settings(),
        "news.seen" => crate::notify::seen(word(&message, "key")),
        // What the `/touchpad` and `/outlook` commands copy: on a Mac there's no record to give.
        "touchpad.said" => answer(json!("Drift on a Mac records nothing of the touchpad: macOS and WebKit do the swipe back and forward and the pinch themselves.")),
        "outlook.said" => answer(json!("Drift on a Mac doesn't read Outlook yet: WebKit gives it no way to see the pass Outlook's page signs its questions with.")),
        "view.unload" => {
            let free = !web::busy(&id);
            if free {
                web::close(&id);
            }
            answer(json!(free));
        }
        "view.nav" => web::navigate(&id, word(&message, "url")),
        "view.back" if crate::secure::back(&id) => {}
        "view.back" | "view.forward" | "view.reload" | "view.stop" => {
            if let Some(web) = web::web(&id) {
                // After a crash the page loads again from where it was.
                app(|app| {
                    if let Some(view) = app.views.get_mut(&id) {
                        view.crashed = None;
                    }
                });
                let error = app(|app| app.views.get(&id).and_then(|view| view.error.clone()));
                unsafe {
                    match name.as_str() {
                        "view.back" => drop(web.goBack()),
                        "view.forward" => drop(web.goForward()),
                        "view.reload" => match error {
                            // Drift's page for a failed load stands in for it: try the load again.
                            Some((address, _)) => web::navigate(&id, &address),
                            None => match util::url_text(web.URL().as_deref()) {
                                source if source.starts_with("view-source:") => web::navigate(&id, &source),
                                _ => drop(web.reload()),
                            },
                        },
                        _ => web.stopLoading(),
                    }
                }
            }
        }
        "view.devtools" => {
            if let Some(web) = web::web(&id) {
                web::inspect(&web);
            }
        }
        "view.print" => web::print(&id),
        "view.mute" => {
            if let Some(web) = web::web(&id) {
                let on = flag(&message, "on", false);
                app(|app| app.muted.insert(id.clone(), on));
                web::set_muted(&web, on);
                let muted = if crate::rest::resting(&web) { on } else { web::is_muted(&web) };
                emit(json!({ "e": "view", "id": id, "muted": muted }));
            }
        }
        "view.zoom" => web::set_zoom(&id, message.get("factor").and_then(Value::as_f64).unwrap_or(1.0)),
        "view.zoom.step" => web::step_zoom(&id, message.get("by").and_then(Value::as_i64).unwrap_or(1)),
        // The box that finds in a page is the interface's here. A command may name the words.
        "view.find" if message.get("words").is_some() || message.get("text").is_none() => emit(json!({ "e": "mac", "do": "find", "id": id, "words": word(&message, "words") })),
        "view.find" => web::find(&id, word(&message, "text"), flag(&message, "back", false), answer),
        "view.find.clear" => {
            if let Some(web) = web::web(&id) {
                web::clear_find(&web);
            }
        }
        "view.focus" => web::focus(Target::Page(id)),
        "ui.focus" => web::focus(Target::Ui),
        "ui.devtools" => {
            if let Some(ui) = app(|app| app.ui.as_ref().map(|ui| ui.web.clone())) {
                web::inspect(&ui);
            }
        }
        "win.min" | "win.max" | "win.drag" | "win.title" => {
            if let Some(mtm) = MainThreadMarker::new() {
                window::command(&name, &message, mtm);
            }
        }
        // Full screen on a Mac is the window's own space.
        "win.fullscreen" => {
            let Some(window) = app(|app| app.window.clone()) else { return };
            let full = window.styleMask().contains(objc2_app_kit::NSWindowStyleMask::FullScreen);
            if message.get("on").and_then(Value::as_bool).is_none_or(|on| on != full) {
                window.toggleFullScreen(None);
            }
        }
        "win.close" => crate::host::close_window(),
        "win.menu" => {}
        "theme" => {
            window::set_dark(flag(&message, "dark", true));
            // Websites may be set to follow it.
            let pages: Vec<_> = app(|app| app.views.iter().map(|(id, view)| (id.clone(), view.web.clone())).collect());
            for (id, page) in &pages {
                web::apply_theme(id, page);
            }
            crate::mini::set_dark(flag(&message, "dark", true));
        }
        "theme.get" => answer(json!(app(|app| app.dark))),
        "settings.apply" => {
            let was = app(|app| web::vim_binds(&app.settings));
            app(|app| app.settings = message.get("settings").cloned().unwrap_or(Value::Null));
            web::apply_everywhere();
            web::apply_keys(was);
            crate::agents::settled(&app(|app| app.settings.clone()));
            crate::leave::changed();
            crate::banners::follow();
        }
        "view.key" => web::keys_press(&id, word(&message, "key")),
        "view.volume" => web::set_volume(&id, message.get("level").and_then(Value::as_f64).unwrap_or(1.0), flag(&message, "settled", true)),
        "restart" => {
            app(|app| app.restart = true);
            crate::host::quit_app();
        }
        "data.clear" => clear_data(&message, answer),
        "copy" => answer(json!(copy_text(word(&message, "text")))),
        "folder.pick" => pick_folder(answer),
        "perm.list" => answer(permissions()),
        "perm.reset" => {
            let kind = message.get("kind").and_then(Value::as_i64).unwrap_or(0);
            let origin = word(&message, "origin");
            let mut list = crate::pages::decided();
            let before = list.len();
            list.retain(|entry| !(entry.get("kind").and_then(Value::as_i64) == Some(kind) && entry.get("origin").and_then(Value::as_str) == Some(origin)));
            let changed = list.len() != before;
            save("permissions", &Value::Array(list));
            answer(json!(changed));
        }
        "context.pick" => {}
        "link.under" => crate::links::under(&id, answer),
        "tabs.kept" => crate::links::keep(words(&message, "ids").into_iter().collect()),
        "media.read" => crate::media::read(&id, &message, answer),
        "media.act" => crate::media::act(&id, &message, answer),
        "media.known" => crate::media::known(&message),
        "dl.pause" | "dl.resume" | "dl.cancel" | "dl.there" | "dl.open" | "dl.show" => crate::downloads::command(&name, &message, answer),
        "update.state" => answer(crate::update::state()),
        "update.said" => crate::update::said(),
        // The interface asks whenever its window comes back. Once a day is enough.
        "update.check" if flag(&message, "due", false) && !crate::update::due() => answer(crate::update::state()),
        "update.check" => crate::update::check(answer),
        "update.fetch" => crate::update::fetch(answer),
        "update.install" => {
            app(|app| (app.update, app.restart) = (true, true));
            crate::host::quit_app();
        }
        "import.sources" => elsewhere(crate::import::sources, answer),
        "import.read" => elsewhere(move || crate::import::read(&id), answer),
        "default.state" => answer(default_state()),
        "live.ask" => crate::live::ask(&message, answer),
        "page.run" => crate::page::run(&id, word(&message, "code").to_string(), answer),
        "boosts.set" => crate::page::set_boosts(message.get("value").unwrap_or(&Value::Null)),
        "shot.take" => {
            let clip = message.get("clip").filter(|clip| clip.is_object()).map(|clip| ["x", "y", "w", "h"].map(|name| clip.get(name).and_then(Value::as_f64).unwrap_or(0.0)));
            crate::page::shoot(&id, clip, answer);
        }
        // With `wait`, the page is drawn out of sight for that long first: many put off what's on
        // them until they can be seen.
        "still" if message.get("wait").and_then(Value::as_u64).unwrap_or(0) > 0 => {
            let then = message.clone();
            let wait = then.get("wait").and_then(Value::as_u64).unwrap_or(0).min(10_000);
            crate::peek::hold(&id);
            app::after(wait, move || {
                let side = |name: &str| then.get(name).and_then(Value::as_f64).unwrap_or(320.0).max(1.0);
                crate::page::still(&id, (side("w"), side("h")), answer);
                crate::peek::release(&id);
            });
        }
        "still" => {
            let side = |name: &str| message.get(name).and_then(Value::as_f64).unwrap_or(320.0).max(1.0);
            crate::page::still(&id, (side("w"), side("h")), answer);
        }
        "shot.copy" => crate::page::copy_shot(answer),
        "shot.save" => crate::page::save_shot(word(&message, "name"), answer),
        "shot.drop" => crate::page::forget_shot(),
        "language.list" => crate::page::catalogue(answer),
        "language.of" => answer(crate::page::language_of(word(&message, "text"))),
        "language.fetch" => crate::page::fetch(&message, answer),
        "language.files" => answer(crate::page::language_files()),
        "language.forget" => {
            crate::page::forget_languages(message.get("hashes").unwrap_or(&Value::Null));
            answer(json!(true));
        }
        "private.open" => crate::private::open(words(&message, "urls")),
        "main.open" => crate::private::open_outside(vec![word(&message, "url").to_string()]),
        "win.front" => crate::host::bring_back(),
        "secure.back" => {
            if let Target::Page(page) = from {
                crate::secure::back(page);
            }
        }
        "secure.allow" => answer(json!(crate::secure::allow(word(&message, "url")))),
        "keys.bound" => {
            app(|app| (app.taken, app.freed) = (words(&message, "take"), words(&message, "leave")));
            crate::menu::rebind();
        }
        "keys.record" => app(|app| app.recording = flag(&message, "on", false)),
        "jar.remove" => crate::jars::remove(word(&message, "jar").to_string(), answer),
        "lock.state" => crate::lock::state(answer),
        "lock.set" => crate::lock::set(word(&message, "pin").to_string(), answer),
        "lock.try" => crate::lock::attempt(word(&message, "pin").to_string(), answer),
        "lock.hello" => crate::lock::hello(word(&message, "why").to_string(), answer),
        "lock.clear" => crate::lock::clear(),
        "lock.watch" => crate::lock::watch(flag(&message, "on", false), message.get("minutes").and_then(Value::as_f64).unwrap_or(5.0)),
        // The interface has drawn the lock. The Mac shows the window as it is, so nothing waits.
        "lock.shut" => {}
        _ if name.starts_with("mini.") => answer(crate::mini::command(&name, &id, &message)),
        "sync.known" => crate::sync::known(message.get("settings").unwrap_or(&Value::Null)),
        "sync.state" => answer(crate::sync::state()),
        "sync.connect" => {
            let (server, token) = (word(&message, "server").to_string(), word(&message, "token").to_string());
            elsewhere(move || crate::sync::connect(&server, &token), answer);
        }
        "sync.now" => crate::sync::now_please(),
        "sync.off" => crate::sync::off(),
        "ai.state" => crate::agents::told(),
        "ai.allow" => crate::agents::allow(count(&message, "client"), flag(&message, "yes", false), flag(&message, "remember", false)),
        "ai.answer" => crate::agents::answer(count(&message, "request"), message.get("tab").and_then(Value::as_str), message.get("at").and_then(Value::as_str).unwrap_or_default()),
        "ai.stop" => crate::agents::stop(count(&message, "client")),
        "ai.unshare" => crate::agents::unshare(&id),
        "ai.forget" => crate::agents::forget(word(&message, "key")),
        "ai.gone" => crate::agents::closed(&id, flag(&message, "kept", false)),
        // Only from the Settings page: see [`may`]. The interface passes on what other pages say.
        "ai.downloads" if *from != Target::Ui => answer(crate::fetch::change(&message).err().map_or(Value::Null, Value::from)),
        "ai.from" => crate::fetch::answer(word(&message, "site"), word(&message, "from"), flag(&message, "yes", false)),
        "keys.watch" => crate::host::watch_ctrl(),
        "store.set" => save(word(&message, "key"), message.get("value").unwrap_or(&Value::Null)),
        "store.drop" => discard(word(&message, "key")),
        "store.get" => {
            let key = word(&message, "key");
            // A private window knows the settings, and nothing of where the ordinary one has been.
            let kept = !crate::private::is() || key == "settings";
            answer(if kept && (*from == Target::Ui || PAGE_STORES.contains(&key)) { stored(key) } else { Value::Null });
        }
        // A page of Drift's own with something for the interface, which owns tabs and settings.
        "ui" => {
            let mut passed = message.clone();
            if let (Some(fields), Target::Page(page)) = (passed.as_object_mut(), from) {
                fields.insert("e".into(), json!("page"));
                fields.insert("from".into(), json!(page));
                emit(passed);
            }
        }
        "default.open" => make_default(answer),
        "about" => answer(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "system": util::system(),
            "engine": engine(),
            "platform": "mac",
            "sync": !crate::private::is(),
            "started": {},
            "downloads": util::downloads_dir().map(|folder| folder.to_string_lossy().into_owned()),
        })),
        "suggest" => suggest(word(&message, "url").chars().take(2000).collect(), answer),
        "tell" => tell_all(message.get("message").cloned().unwrap_or(Value::Null)),
        // The interface has written down its tabs: Drift can go now.
        "quit" => crate::host::interface_done(),
        "keys" => {
            let keys = message.get("list").and_then(Value::as_array).map(|keys| keys.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            app(|app| app.keys = keys);
        }
        "front" => ext::set_front(message.get("id").and_then(Value::as_str).map(str::to_string)),
        "ext.list" => ext::list(answer),
        "ext.install" => ext::install(id, word(&message, "store").to_string(), answer),
        "ext.enable" => ext::change(id, Some(flag(&message, "on", true)), answer),
        "ext.remove" => ext::change(id, None, answer),
        "ext.popup" => ext::popup(&id, answer),
        "ext.popup.close" => ext::close_popup(),
        // Which tab an extension's page went to. WebKit doesn't ask.
        "ext.opened" => {}
        "log" => log!("ui: {}", word(&message, "text")),
        _ => {
            log!("unknown command {name}");
            // Whoever asked is waiting for an answer.
            answer(Value::Null);
        }
    }
}

/// The interface has loaded: once anything an earlier run left to be wiped has gone, it's told
/// how things are, and what's waiting for it.
fn ready() {
    crate::leave::settle(begin);
}

fn begin() {
    let (waiting, open) = app(|app| {
        app.ui_ready = true;
        app.flushing = false;
        (std::mem::take(&mut app.outbox), std::mem::take(&mut app.waiting))
    });
    let mtm = MainThreadMarker::new();
    let settings = stored("settings");
    app(|app| {
        if app.settings.is_null() {
            app.settings = settings.clone();
        }
    });
    crate::agents::settled(&settings);
    crate::banners::follow();
    let private = crate::private::is();
    emit(json!({
        "e": "init",
        "private": private,
        "welcome": !private && (!util::quiet() || std::env::var_os("DRIFT_WELCOME").is_some()),
        "version": env!("CARGO_PKG_VERSION"),
        "platform": "mac",
        "dev": util::dev(),
        "session": if private { Value::Null } else { stored("session") },
        "settings": settings,
        "systemDark": mtm.is_some_and(window::system_dark),
        "doubted": crate::pages::doubtful(),
        "open": open,
    }));
    app::report_window();
    app(|app| app.outbox.extend(waiting));
    app::flush_outbox();
    ext::tell_list();
    crate::mini::tell();
    crate::host::interface_ready();
}

/// Addresses handed over from outside (a link clicked in another app, a file opened with
/// Drift): open them, and come to the front.
pub fn open_from_outside(addresses: Vec<String>) {
    if addresses.is_empty() {
        return;
    }
    let ready = app(|app| {
        if !app.ui_ready {
            app.waiting.extend(addresses.iter().cloned());
        }
        app.ui_ready
    });
    crate::host::bring_back();
    if ready {
        emit(json!({ "e": "open", "urls": addresses }));
    }
}

#[allow(dead_code)]
fn closing() -> Option<Closing> {
    app(|app| app.closing)
}
