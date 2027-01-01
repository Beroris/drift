//! What the interface asks of the host, and the files it's made of.
//!
//! The interface is a web page: it decides what tabs there are and where pages go. The host does
//! what a page can't: makes and places the web views, keeps files, moves the window.

use crate::app::{self, Pane, Target, app, elsewhere, emit};
use crate::stage::Sheet;
use crate::util::{self, Rect};
use crate::{import, jars, leave, lock, log, look, mini, onepassword, permit, private, secure, update, view};
use gtk::gio;
use gtk::gio::prelude::*;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::cell::RefCell;
use std::path::PathBuf;
use webkit::WebsiteDataTypes as Kinds;
use webkit::prelude::*;

/// Where Drift's own files are served from: a scheme of its own, answered from the files built
/// into the program.
pub const SCHEME: &str = "drift";
pub const SITE: &str = "drift://app/";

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
    if path.contains("..") || (pages_only && path.starts_with("chrome/")) {
        return None;
    }
    // A picture of a page, and the translator's files, are the interface's alone.
    if !pages_only && let Some(name) = path.strip_prefix("shot/") {
        return crate::page::shot(name).map(|content| ("image/png", Cow::Owned(content)));
    }
    if !pages_only && let Some(name) = path.strip_prefix("language/") {
        return crate::page::language_file(name).map(|content| ("application/octet-stream", Cow::Owned(content)));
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
    load(key)
}

fn load(key: &str) -> Value {
    store_path(key).and_then(|path| std::fs::read_to_string(path).ok()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)
}

/// Writes beside the file, then swaps it in, so a crash mid-write leaves the old one.
pub fn save(key: &str, value: &Value) {
    // A private window leaves nothing behind.
    if private::is() {
        return;
    }
    let Some(path) = store_path(key) else { return };
    if key == "settings" {
        crate::sync::saved(value);
    }
    let beside = path.with_extension("json.new");
    if util::write(&beside, value.to_string().as_bytes()).is_ok() {
        let _ = std::fs::rename(&beside, &path);
    }
}

/// Writes one of the files Drift keeps.
pub fn keep(key: &str, value: &Value) {
    save(key, value);
}

/// Removes one of them.
pub fn discard(key: &str) {
    if !private::is()
        && let Some(path) = store_path(key)
    {
        let _ = std::fs::remove_file(path);
    }
}

fn word<'a>(message: &'a Value, name: &str) -> &'a str {
    message.get(name).and_then(Value::as_str).unwrap_or("")
}

fn on(message: &Value, name: &str, usual: bool) -> bool {
    message.get(name).and_then(Value::as_bool).unwrap_or(usual)
}

fn count(message: &Value, name: &str) -> u64 {
    message.get(name).and_then(Value::as_u64).unwrap_or(0)
}

fn list(message: &Value, name: &str) -> Vec<String> {
    message.get(name).and_then(Value::as_array).map(|all| all.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

/// A part of the window as the interface gives it, in the screen's pixels, in the window's units.
fn place(message: &Value, scale: f64) -> Rect {
    let side = |name: &str| message.get(name).and_then(Value::as_f64).unwrap_or(0.0) / scale;
    Rect { x: side("x"), y: side("y"), w: side("w"), h: side("h") }
}

/// Says something to a page of Drift's own. One that has gone elsewhere since doesn't hear it,
/// whatever this side still believes: the page's own address is looked at as it arrives.
pub fn post(sheet: &Sheet, message: &Value) {
    let script = format!("if (location.href.startsWith('{SITE}') && window.driftHear) driftHear({message})");
    sheet.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |_| {});
}

/// Answers whoever asked: the interface, or a page of Drift's own that's still showing.
fn reply(to: &Target, message: &Value) {
    match to {
        Target::Page(id) if view::is_own(to) => {
            if let Some(sheet) = app::sheet(id) {
                post(&sheet, message);
            }
        }
        Target::Page(_) => {}
        _ => emit(message.clone()),
    }
}

/// Tells the interface, and every page of Drift's own.
pub fn tell_all(message: Value) {
    let pages: Vec<Target> = app(|app| app.views.keys().cloned().map(Target::Page).collect());
    for page in pages {
        reply(&page, &message);
    }
    emit(message);
}

/// The way to answer a question: to whoever asked, under the number they asked with.
fn answer_to(from: &Target, message: &Value) -> impl FnOnce(Value) + 'static + use<> {
    let (from, number) = (from.clone(), message.get("r").cloned());
    move |value| {
        if let Some(number) = number {
            reply(&from, &json!({ "e": "reply", "r": number, "value": value }));
        }
    }
}

/// What a page of Drift's own, in a tab, may ask for. The interface may ask for anything.
const FOR_PAGES: &[&str] = &["ext.list", "ext.install", "ext.enable", "ext.remove", "store.get", "ui", "about", "default.open", "theme.get", "data.clear", "folder.pick", "perm.list", "perm.reset", "lock.state", "language.list", "language.files", "language.forget", "secure.allow", "secure.back", "update.state", "update.check", "pass.connect", "news.allowed", "news.settings", "sync.state", "sync.connect", "sync.now", "sync.off", "ai.state", "ai.forget", "ai.stop", "ai.downloads", "ai.from"];
/// The files a page of Drift's own may read.
const PAGE_STORES: &[&str] = &["settings"];

/// What only the Settings page may ask for: which sites AI tools may download from.
const FOR_SETTINGS: &[&str] = &["ai.downloads", "ai.from"];

/// Whether the page of Drift's own at `from` may ask for this. Each other page is only a wrong turn
/// away from one that isn't Drift's, so what lets a tool do more is left to Settings.
pub fn may(from: &str, message: &Value) -> bool {
    let page = from.split(['?', '#']).next().unwrap_or("");
    !FOR_SETTINGS.contains(&word(message, "c")) || page.strip_prefix(SITE) == Some("pages/settings.html")
}

/// Text made safe to put in an address's query.
pub fn encoded(text: &str) -> String {
    text.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) { (byte as char).to_string() } else { format!("%{byte:02X}") }).collect()
}

/// What people often search for, from the search engine's `address` for it. Answers with a list of
/// phrases, empty if it can't be had.
fn suggest(address: String, answer: impl FnOnce(Value) + 'static) {
    elsewhere(move || crate::net::get(&address, 64 * 1024).ok().and_then(|body| serde_json::from_slice::<Value>(&body).ok()).and_then(|body| body.get(1).cloned()).unwrap_or_else(|| json!([])), answer);
}

/// What a browser is asked to open, by the desktop's names for them.
const OPENS: &[&str] = &["x-scheme-handler/https", "x-scheme-handler/http", "text/html", "application/xhtml+xml"];

/// Drift as the desktop knows it, if this copy is the one that's installed. It's looked for among
/// every program, as the list by type is a cache that nobody brings up to date after Drift is
/// unpacked into a home folder.
pub fn installed() -> Option<gio::AppInfo> {
    let here = util::exe();
    let name = format!("{}.desktop", crate::ID);
    gio::AppInfo::all().into_iter().find(|entry| {
        let same = || entry.executable().and_then(gtk::glib::find_program_in_path).and_then(|path| path.canonicalize().ok()).is_some_and(|path| path == here);
        entry.id().as_deref() == Some(&name) && same()
    })
}

/// Whether links open in Drift, and whether it can be asked for: only an installed copy has told
/// the desktop that it's a browser. Changes nothing.
fn default_state() -> Value {
    let name = format!("{}.desktop", crate::ID);
    let can = installed().is_some();
    json!({ "can": can, "is": can && gio::AppInfo::default_for_uri_scheme("https").and_then(|entry| entry.id()).as_deref() == Some(&name) })
}

/// Has the desktop open links in Drift. Only ever for a click on the button that says so.
fn make_default() {
    if util::quiet() {
        return log!("would become the default browser");
    }
    let Some(entry) = installed() else { return };
    for kind in OPENS {
        if let Err(error) = entry.set_as_default_for_type(kind) {
            log!("default for {kind}: {error}");
        }
    }
}

/// Asks for a folder, in the desktop's own dialog. Null if it was shut without one being chosen.
fn pick_folder(answer: impl FnOnce(Value) + 'static) {
    let dialog = gtk::FileDialog::builder().title("Choose a folder").modal(true).build();
    if let Some(folder) = util::downloads_chosen() {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
    dialog.select_folder(app::window().as_ref(), gio::Cancellable::NONE, move |chosen| {
        answer(chosen.ok().and_then(|folder| folder.path()).map_or(Value::Null, |path| json!(path.to_string_lossy())));
    });
}

/// Everything a site can leave behind.
pub fn sites_keep() -> Kinds {
    Kinds::COOKIES | Kinds::SESSION_STORAGE | Kinds::LOCAL_STORAGE | Kinds::INDEXEDDB_DATABASES | Kinds::OFFLINE_APPLICATION_CACHE | Kinds::SERVICE_WORKER_REGISTRATIONS | Kinds::DOM_CACHE | Kinds::ITP | Kinds::DEVICE_ID_HASH_SALT | Kinds::HSTS_CACHE
}

/// Clears what the engine has kept: `kinds` names what, `since` is how many seconds back, 0 for
/// everything. Answers true once it's done, in every workspace's sign-ins.
pub fn clear_data(message: &Value, answer: impl FnOnce(Value) + 'static) {
    let kinds = list(message, "kinds");
    let since = message.get("since").and_then(Value::as_f64).unwrap_or(0.0);
    let mut types = Kinds::empty();
    let mut known = false;
    for kind in &kinds {
        known = true;
        match kind.as_str() {
            "cookies" => {
                types |= sites_keep();
                crate::outlook::forget_all();
            }
            "cache" => types |= Kinds::MEMORY_CACHE | Kinds::DISK_CACHE,
            "history" => jars::forget_icons(),
            "permissions" => permit::clear(),
            // The engine keeps no list of these, so there's nothing of its to clear.
            "downloads" | "autofill" => {}
            _ => known = false,
        }
    }
    if !known || types.is_empty() {
        return answer(json!(known));
    }
    jars::clear(types, since, true, move |all| answer(json!(all)));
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
    let window = app::window();
    match name.as_str() {
        "ready" => {
            // What an earlier run was cut short of wiping goes before any tab loads.
            leave::settle(|| {
                let waiting = app(|app| {
                    app.ui_ready = true;
                    std::mem::take(&mut app.outbox)
                });
                let own = |key: &str| if private::is() { Value::Null } else { stored(key) };
                emit(json!({
                    "e": "init",
                    "platform": "linux",
                    "version": env!("CARGO_PKG_VERSION"),
                    "dev": util::dev(),
                    "private": private::is(),
                    "session": own("session"),
                    "settings": stored("settings"),
                    "systemDark": look::system_dark(),
                    "doubted": secure::doubtful(),
                    "open": crate::startup_addresses(),
                    // A test run only shows the welcome when it's the welcome being tested, and a
                    // private window never does.
                    "welcome": !private::is() && (!util::quiet() || std::env::var_os("DRIFT_WELCOME").is_some()),
                }));
                app::report_window();
                mini::tell();
                for message in waiting {
                    emit(message);
                }
            });
        }
        "layout" => {
            let scale = message.get("scale").and_then(Value::as_f64).filter(|scale| *scale > 0.0).unwrap_or(1.0);
            let all = |name: &str| message.get(name).and_then(Value::as_array).cloned().unwrap_or_default();
            let side = |pane: &Value, name: &str| pane.get(name).and_then(Value::as_f64).map(|side| side / scale);
            let panes: Vec<Pane> = all("panes").iter().map(|pane| Pane { id: word(pane, "id").to_string(), rect: place(pane, scale), round: side(pane, "r").unwrap_or(0.0), size: side(pane, "sw").zip(side(pane, "sh")).filter(|(w, h)| *w > 0.0 && *h > 0.0), fit: on(pane, "fit", false), fade: pane.get("fade").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.0, 1.0), under: on(pane, "under", false) }).collect();
            let covers: Vec<Rect> = all("covers").iter().map(|cover| place(cover, scale)).collect();
            app(|app| {
                if let Some(area) = message.get("area").map(|area| place(area, scale)).filter(|area| area.w > 0.0 && area.h > 0.0) {
                    app.usual = area;
                }
                (app.panes, app.covers, app.scale) = (panes, covers, scale);
                app.overlay = on(&message, "overlay", false);
                let named = |name: &str| message.get(name).and_then(Value::as_str).map(str::to_string);
                (app.only, app.using) = (named("only"), named("using"));
            });
            app::arrange();
        }
        // The pages are where the last layout put them, on the screen itself: what's asked of the
        // system in one frame is drawn by the end of the next.
        "layout.placed" => {
            app::after(40, move || answer(Value::Null));
        }
        "view.create" => {
            if !app(|app| app.views.contains_key(&id)) {
                crate::agents::coming(&id, on(&message, "chosen", false), on(&message, "had", false));
                jars::put(&id, word(&message, "jar"));
            }
            view::create(&id, message.get("url").and_then(Value::as_str));
        }
        "view.close" => view::close(&id),
        // Closing a page that's been left alone, unless it turns out to be in use: answers
        // whether it was closed.
        "view.unload" if message.get("look").and_then(Value::as_bool).unwrap_or(false) => crate::rest::unload(&id, move |gone| answer(json!(gone))),
        // Nothing the engine can do: a device where tabs do sleep may have shared that setting.
        "view.sleep" => {}
        "view.unload" => {
            let free = !crate::rest::busy(&id);
            if free {
                view::close(&id);
            }
            answer(json!(free));
        }
        "view.nav" => view::navigate(&id, word(&message, "url")),
        "view.back" if secure::back(&id) => {}
        "view.back" | "view.forward" | "view.reload" | "view.stop" | "view.devtools" | "view.print" => {
            if let Some(sheet) = app::sheet(&id) {
                match name.as_str() {
                    "view.back" => view::back(&id),
                    "view.forward" => sheet.go_forward(),
                    "view.reload" => view::reload(&id),
                    "view.stop" => sheet.stop_loading(),
                    "view.print" => crate::menu::print(&sheet),
                    _ => inspect(&sheet),
                }
            }
        }
        "view.mute" => {
            if let Some(sheet) = app::sheet(&id) {
                sheet.set_is_muted(on(&message, "on", false));
            }
        }
        "view.zoom" => view::zoom(&id, message.get("factor").and_then(Value::as_f64).unwrap_or(1.0)),
        "view.zoom.step" => view::zoom_step(&id, message.get("by").and_then(Value::as_f64).unwrap_or(0.0) as i32),
        "view.find" if message.get("next").is_some() => view::find_next(&id, on(&message, "next", true)),
        "view.find" if on(&message, "stop", false) => view::find_stop(&id),
        "view.find" if on(&message, "type", false) => view::find(&id, word(&message, "words")),
        "view.find" if !word(&message, "words").is_empty() => {
            app::focus(Target::Ui);
            emit(json!({ "e": "find", "id": id, "open": true, "words": word(&message, "words") }));
        }
        "view.find" => view::find_key(&id, "ctrl+f"),
        "view.focus" => {
            // A page still being made gets the keyboard when it's ready.
            if app(|app| app.views.contains_key(&id)) {
                app::focus(Target::Page(id));
            } else {
                app(|app| app.focus = Target::Page(id));
            }
        }
        "ui.focus" => app::focus(Target::Ui),
        "ui.devtools" => {
            if let Some(ui) = app(|app| app.ui.as_ref().map(|ui| ui.sheet.clone())) {
                inspect(&ui);
            }
        }
        "win.min" => window.iter().for_each(|window| window.minimize()),
        "win.max" => window.iter().for_each(|window| window.set_maximized(!window.is_maximized())),
        "win.close" => quit(),
        "win.fullscreen" => app::set_fullscreen(on(&message, "on", false)),
        "win.menu" => window.iter().for_each(app::window_menu),
        "win.drag" => window.iter().for_each(app::drag),
        "win.front" => mini::front(),
        "theme" => app::set_dark(on(&message, "dark", true)),
        "theme.get" => answer(json!(app(|app| app.dark))),
        "settings.apply" => {
            app(|app| app.settings = message.get("settings").cloned().unwrap_or(Value::Null));
            view::apply_everywhere();
            view::apply_keys();
            onepassword::apply();
            leave::changed();
            crate::outlook::changed();
            crate::agents::settled(&app(|app| app.settings.clone()));
        }
        "ai.state" => crate::agents::told(),
        "ai.allow" => crate::agents::allow(count(&message, "client"), on(&message, "yes", false), on(&message, "remember", false)),
        "ai.answer" => crate::agents::answer(count(&message, "request"), message.get("tab").and_then(Value::as_str), message.get("at").and_then(Value::as_str).unwrap_or_default()),
        "ai.stop" => crate::agents::stop(count(&message, "client")),
        "ai.unshare" => crate::agents::unshare(&id),
        "ai.forget" => crate::agents::forget(word(&message, "key")),
        "ai.gone" => crate::agents::closed(&id, on(&message, "kept", false)),
        // Only from the Settings page: see [`may`]. The interface passes on what other pages say.
        "ai.downloads" if *from != Target::Ui => answer(crate::fetch::change(&message).err().map_or(Value::Null, Value::from)),
        "ai.from" => crate::fetch::answer(word(&message, "site"), word(&message, "from"), on(&message, "yes", false)),
        "link.under" => crate::links::under(&id, answer),
        "tabs.kept" => crate::links::keep(list(&message, "ids").into_iter().collect()),
        "view.key" => view::keys_press(&id, word(&message, "key")),
        "view.volume" => view::set_volume(&id, message.get("level").and_then(Value::as_f64).unwrap_or(1.0), on(&message, "settled", true)),
        "media.read" => crate::media::read(&id, &message, answer),
        "media.act" => crate::media::act(&id, &message, answer),
        "media.known" => crate::media::known(&message),
        "dl.pause" | "dl.resume" | "dl.cancel" | "dl.there" | "dl.open" | "dl.show" => crate::downloads::command(&name, &message, answer),
        "update.state" => answer(update::state()),
        "update.said" => update::said(),
        // Looks for a newer version: now, or with `due`, only if it's been a day.
        "update.check" if on(&message, "due", false) && !update::due() => answer(update::state()),
        "update.check" => elsewhere(update::check, answer),
        "update.fetch" => elsewhere(update::fetch, answer),
        // Goes in while the window is open, since the system may ask for a password. It answers
        // only if it didn't go in; otherwise Drift starts again.
        "update.install" => elsewhere(update::put_in, |left| match left {
            Some(state) => answer(state),
            None => {
                app(|app| app.restart = true);
                quit();
            }
        }),
        "import.sources" => elsewhere(import::sources, answer),
        "import.read" => elsewhere(move || import::read(&id), answer),
        "default.state" => answer(default_state()),
        "default.open" => {
            make_default();
            answer(default_state());
        }
        "restart" => {
            app(|app| app.restart = true);
            quit();
        }
        "data.clear" => clear_data(&message, answer),
        "copy" => answer(json!(crate::menu::copy(word(&message, "text")))),
        "folder.pick" => pick_folder(answer),
        "perm.list" => answer(permit::list(&jar_of(from))),
        "perm.reset" => answer(json!(permit::reset(&jar_of(from), word(&message, "origin"), message.get("kind").and_then(Value::as_i64).unwrap_or(-1)))),
        "ask.answer" => permit::answer(&message),
        "context.pick" => crate::menu::picked(message.get("serial").and_then(Value::as_u64).unwrap_or(0) as u32, message.get("command").and_then(Value::as_u64).map(|command| command as usize)),
        "keys.watch" => crate::keys::watch_ctrl(),
        "store.set" => save(word(&message, "key"), message.get("value").unwrap_or(&Value::Null)),
        "store.drop" => discard(word(&message, "key")),
        "sync.known" => crate::sync::known(message.get("settings").unwrap_or(&Value::Null)),
        "sync.state" => answer(crate::sync::state()),
        "sync.connect" => {
            let (server, token) = (word(&message, "server").to_string(), word(&message, "token").to_string());
            // The keyring may ask for its password first.
            elsewhere(move || crate::sync::connect(&server, &token), answer);
        }
        "sync.now" => crate::sync::now_please(),
        "sync.off" => elsewhere(crate::sync::off, |()| {}),
        "store.get" => {
            let key = word(&message, "key");
            // A private window knows the settings, and nothing of where the ordinary one has been.
            let kept = !private::is() || key == "settings";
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
        "about" => answer(json!({
            "platform": "linux",
            "version": env!("CARGO_PKG_VERSION"),
            "system": util::system(),
            "engine": util::engine(),
            "sync": !private::is(),
            "started": app(|app| app.started.clone()),
            "downloads": util::downloads_dir().map(|folder| folder.to_string_lossy().into_owned()),
        })),
        "suggest" => suggest(word(&message, "url").chars().take(2000).collect(), answer),
        "pass.fill" => onepassword::fill(&id, message.get("item").and_then(Value::as_str).map(str::to_string), answer),
        "pass.connect" => onepassword::connect(word(&message, "account"), answer),
        "live.ask" => crate::live::ask(&message, answer),
        "outlook.said" => answer(json!(crate::outlook::report())),
        "news.notify" => crate::notify::show(word(&message, "key"), word(&message, "title"), word(&message, "body")),
        "news.seen" => crate::notify::seen(word(&message, "key")),
        "news.allowed" => answer(json!(crate::notify::allowed())),
        "news.settings" => crate::notify::settings(),
        "tell" => tell_all(message.get("message").cloned().unwrap_or(Value::Null)),
        "secure.trust" => answer(json!(view::trust(word(&message, "url")))),
        "page.run" => crate::page::run(&id, word(&message, "code"), answer),
        "boosts.set" => crate::page::set_boosts(message.get("value").unwrap_or(&Value::Null)),
        "shot.take" => {
            let side = |name: &str| message.get("clip").and_then(|clip| clip.get(name)).and_then(Value::as_f64);
            let clip = side("w").filter(|w| *w > 0.0).zip(side("h").filter(|h| *h > 0.0)).map(|(w, h)| [side("x").unwrap_or(0.0), side("y").unwrap_or(0.0), w, h]);
            crate::page::shoot(&id, clip, answer);
        }
        // With `wait`, the page is drawn out of sight for that long first: many put off what's on
        // them until they can be seen.
        "still" if message.get("wait").and_then(Value::as_u64).unwrap_or(0) > 0 => {
            let then = message.clone();
            let wait = then.get("wait").and_then(Value::as_u64).unwrap_or(0).min(10_000);
            crate::peek::hold(&id);
            app::after(wait, move || {
                let side = |name: &str| then.get(name).and_then(Value::as_f64).unwrap_or(320.0).max(1.0) as i32;
                crate::page::still(&id, (side("w"), side("h")), answer);
                crate::peek::release(&id);
            });
        }
        "still" => {
            let side = |name: &str| message.get(name).and_then(Value::as_f64).unwrap_or(320.0).max(1.0) as i32;
            crate::page::still(&id, (side("w"), side("h")), answer);
        }
        "shot.copy" => answer(json!(crate::page::copy_shot())),
        "shot.save" => crate::page::save_shot(word(&message, "name"), answer),
        "shot.drop" => crate::page::forget_shot(),
        "language.list" => crate::page::catalogue(answer),
        "language.of" => answer(crate::page::language_of(word(&message, "text"))),
        "language.fetch" => crate::page::fetch(&message, answer),
        "language.files" => answer(crate::page::language_files()),
        "language.forget" => {
            crate::page::forget_languages(message.get("hashes").unwrap_or(&Value::Null));
            answer(Value::Null);
        }
        "quit" => finish(),
        "private.open" => private::open(list(&message, "urls")),
        "main.open" => private::open_outside(word(&message, "url").to_string()),
        "secure.back" => {
            if let Target::Page(page) = from {
                secure::back(page);
            }
        }
        "secure.allow" => answer(json!(secure::allow(word(&message, "url")))),
        _ if name.starts_with("mini.") => answer(mini::command(&name, &id, &message)),
        // The keys the owner has changed: ones to take from a page, and ones to leave it.
        "keys.bound" => app(|app| (app.taken, app.freed) = (list(&message, "take"), list(&message, "leave"))),
        "keys.record" => app(|app| app.recording = on(&message, "on", false)),
        // The engine can't run extensions, so there are none to say anything about.
        "ext.list" => answer(json!([])),
        "ext.install" => answer(json!({ "problem": "Extensions can’t run in Drift on Linux: the browser engine has no support for them." })),
        "keys" | "front" | "ext.enable" | "ext.remove" | "ext.popup" | "ext.popup.close" | "view.downloads" => answer(Value::Null),
        "jar.remove" => jars::remove(word(&message, "jar").to_string(), answer),
        "lock.state" => answer(lock::state()),
        "lock.set" => lock::set(word(&message, "pin").to_string(), answer),
        "lock.try" => lock::attempt(word(&message, "pin").to_string(), answer),
        "lock.clear" => lock::clear(),
        "lock.watch" => lock::watch(on(&message, "on", false), message.get("minutes").and_then(Value::as_f64).unwrap_or(5.0)),
        "lock.shut" => {}
        "log" => log!("ui: {}", word(&message, "text")),
        _ => {
            log!("unknown command {name}");
            // Whoever asked is waiting for an answer.
            answer(Value::Null);
        }
    }
}

/// The jar of whoever asks: a page in a workspace with sign-ins of its own has its own.
fn jar_of(from: &Target) -> String {
    match from {
        Target::Page(id) => jars::of(id),
        _ => String::new(),
    }
}

/// Opens the inspector, or closes it if it's open, as F12 does in every browser.
fn inspect(sheet: &Sheet) {
    if let Some(inspector) = sheet.inspector() {
        if inspector.web_view().is_some() { inspector.close() } else { inspector.show() }
    }
}

thread_local! {
    static QUITTING: RefCell<Option<gtk::glib::SourceId>> = const { RefCell::new(None) };
}

/// Closes Drift. The interface is asked first, so it can write down its tabs; a timer closes the
/// window if it doesn't answer.
pub fn quit() {
    if app(|app| app.leaving) || QUITTING.with(|quitting| quitting.borrow().is_some()) {
        return;
    }
    if app(|app| app.ui_ready) {
        emit(json!({ "e": "quit" }));
        QUITTING.replace(Some(app::after(800, || {
            QUITTING.take();
            finish();
        })));
    } else {
        finish();
    }
}

/// Closes the window, and Drift with it, once what's to be wiped on the way out has been.
fn finish() {
    if let Some(timer) = QUITTING.take() {
        timer.remove();
    }
    if app(|app| std::mem::replace(&mut app.leaving, true)) {
        return;
    }
    save_window();
    crate::notify::clear();
    leave::finish(|| {
        let window = app::window();
        let application = window.as_ref().and_then(|window| window.application());
        mini::close_all();
        view::close_all();
        if let Some(window) = window {
            window.destroy();
        }
        if let Some(application) = application {
            application.quit();
        }
    });
}

/// Remembers how large the window is, for next time. Where it is is the desktop's business.
fn save_window() {
    let Some(window) = app::window() else { return };
    let (w, h) = app(|app| app.size);
    if w > 0 && !app(|app| app.fullscreen) {
        save("window", &json!({ "w": w, "h": h, "maximised": window.is_maximized() }));
    }
}

/// Makes the window as large as it was last time and shows it.
pub fn show_window() {
    let Some(window) = app::window() else { return };
    let saved = stored("window");
    let side = |name: &str| saved.get(name).and_then(Value::as_i64).unwrap_or(0) as i32;
    let screen = gtk::gdk::Display::default().and_then(|display| display.monitors().item(0)).and_downcast::<gtk::gdk::Monitor>().map(|monitor| monitor.geometry());
    let (width, height) = screen.map_or((1440, 900), |screen| (screen.width(), screen.height()));
    if side("w") >= 300 && side("h") >= 200 {
        window.set_default_size(side("w"), side("h"));
    } else {
        // First run: most of the screen.
        window.set_default_size(width * 3 / 4, height * 4 / 5);
    }
    if on(&saved, "maximised", false) {
        window.maximize();
    }
    // A test run doesn't ask to come to the front.
    if util::quiet() {
        window.set_visible(true);
    } else {
        window.present();
    }
}

/// Addresses handed over by another start of Drift (a link clicked elsewhere): open them, and
/// come to the front.
pub fn open_from_outside(addresses: Vec<String>) {
    mini::front();
    emit(json!({ "e": "open", "urls": addresses }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_cannot_have_the_interface() {
        assert!(asset("drift://app/chrome/index.html", false).is_some());
        for address in ["drift://app/chrome/index.html", "drift://app/chrome/host.js?x", "drift://app/pages/../chrome/host.js", "drift://app/shot/1.png", "https://app/pages/settings.html"] {
            assert!(asset(address, true).is_none(), "{address}");
        }
        assert!(asset("drift://app/pages/settings.html", true).is_some());
    }

    #[test]
    fn stores_stay_in_their_folder() {
        assert!(store_path("settings").is_some());
        assert!(store_path("../x").is_none() && store_path("").is_none() && store_path("a/b").is_none() && store_path("A").is_none());
    }
}
