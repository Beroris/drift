//! Browser extensions, run by WebKit's own support for them (WKWebExtension, macOS 15.4 and
//! later): the ones made for Chrome, fetched from its store.
//!
//! WebKit loads an unpacked extension and runs it; Drift does the rest. It fetches the package
//! from the Chrome Web Store (or Edge Add-ons), checks its signature, unpacks it, and tells WebKit
//! what an extension may ask a browser: which tabs there are, which is in front, how to open one.
//! Each extension's buttons and pop-up are drawn by the interface, as on Windows; the pop-up is
//! one of Drift's own web views, set up the way WebKit sets up an extension's pages.
//!
//! An extension isn't told the same thing twice: what it was granted at install (its manifest's
//! permissions and sites) is granted each time it's loaded, and anything else it asks for later
//! is asked of the person.

use crate::app::{Parcel, app, emit, from_worker};
use crate::util::{self, ns};
use crate::{banners, bridge, crx, log, net, pages, web};
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, Message, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSModalResponse};
use objc2_foundation::{NSArray, NSDate, NSError, NSRect, NSSet, NSString, NSURL, NSUUID};
use objc2_web_kit::{
    WKWebExtension, WKWebExtensionContext, WKWebExtensionController, WKWebExtensionControllerConfiguration, WKWebExtensionControllerDelegate, WKWebExtensionDataRecord, WKWebExtensionMatchPattern, WKWebExtensionPermission,
    WKWebExtensionContextPermissionStatus, WKWebExtensionTab, WKWebExtensionTabChangedProperties, WKWebExtensionTabConfiguration, WKWebExtensionWindow, WKWebExtensionWindowState, WKWebExtensionWindowType, WKWebView, WKWebViewConfiguration,
};
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr::{NonNull, null_mut};
use std::time::{SystemTime, UNIX_EPOCH};

/// The largest package Drift will fetch.
const PACKAGE_LIMIT: usize = 200 * 1024 * 1024;
/// The browser the stores are told they're serving. They hold back packages from a browser they
/// take to be too old for them.
const CHROME_VERSION: &str = "150.0.0.0";

#[derive(Default)]
struct State {
    controller: Option<Retained<WKWebExtensionController>>,
    delegate: Option<Retained<Delegate>>,
    window: Option<Retained<ExtWindow>>,
    /// Every installed extension WebKit has read, by its store id, loaded or not.
    contexts: HashMap<String, Retained<WKWebExtensionContext>>,
    /// What extensions see of each tab, by the tab's view.
    tabs: HashMap<String, Retained<ExtTab>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// What's kept, taken out before WebKit is called: WebKit may call back in at once.
fn with<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

fn controller() -> Option<Retained<WKWebExtensionController>> {
    with(|state| state.controller.clone())
}

fn context(id: &str) -> Option<Retained<WKWebExtensionContext>> {
    with(|state| state.contexts.get(id).cloned())
}

fn tab(id: &str) -> Option<Retained<ExtTab>> {
    with(|state| state.tabs.get(id).cloned())
}

fn window_object() -> Option<Retained<ProtocolObject<dyn WKWebExtensionWindow>>> {
    with(|state| state.window.clone()).map(ProtocolObject::<dyn WKWebExtensionWindow>::from_retained)
}

/// This WebKit can run extensions.
pub fn available() -> bool {
    AnyClass::get(c"WKWebExtensionController").is_some()
}

/// Where unpacked extensions are kept, each in a folder named for its store id, with a record
/// beside it.
pub fn folder() -> PathBuf {
    util::data_dir().join("extensions")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn store_address(store: &str, id: &str, answer: &str) -> String {
    if store == "edge" {
        format!("https://edge.microsoft.com/extensionwebstorebase/v1/crx?response={answer}&prod=chromiumcrx&prodchannel=&prodversion={CHROME_VERSION}&x=id%3D{id}%26installsource%3Dondemand%26uc")
    } else {
        format!("https://clients2.google.com/service/update2/crx?response={answer}&acceptformat=crx3&prodversion={CHROME_VERSION}&x=id%3D{id}%26installsource%3Dondemand%26uc")
    }
}

// ---------------------------------------------------------------------------------------------
// Records and manifests
// ---------------------------------------------------------------------------------------------

fn record_path(id: &str) -> PathBuf {
    folder().join(format!("{id}.json"))
}

fn record(id: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str(&std::fs::read_to_string(record_path(id)).ok()?).ok()? {
        Value::Object(record) => Some(record),
        _ => None,
    }
}

fn write_record(id: &str, change: impl FnOnce(&mut Map<String, Value>)) {
    let mut kept = record(id).unwrap_or_default();
    change(&mut kept);
    let _ = std::fs::create_dir_all(folder());
    let _ = std::fs::write(record_path(id), Value::Object(kept).to_string());
}

/// Something kept in Drift's record of an installed extension.
pub fn noted(id: &str, name: &str) -> Option<Value> {
    record(id)?.get(name).cloned()
}

pub fn note(id: &str, name: &str, value: Value) {
    if record(id).is_some() {
        write_record(id, |record| drop(record.insert(name.into(), value)));
    }
}

fn enabled(id: &str) -> bool {
    record(id).and_then(|record| record.get("enabled").and_then(Value::as_bool)).unwrap_or(true)
}

/// The extensions installed, in the order they were added.
fn installed() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder()) else { return Vec::new() };
    let mut found: Vec<(u64, String)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            let id = name.strip_suffix(".json")?.to_string();
            (crx::valid(&id) && folder().join(&id).join("manifest.json").is_file()).then(|| (record(&id).and_then(|record| record.get("added").and_then(Value::as_u64)).unwrap_or(0), id))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, id)| id).collect()
}

pub fn read_manifest(folder: &Path) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(folder.join("manifest.json")).ok()?;
    let text = text.trim_start_matches('\u{feff}');
    match serde_json::from_str(text) {
        Ok(Value::Object(manifest)) => Some(manifest),
        _ => {
            // Chrome lets a manifest carry comments on lines of their own.
            let plain: String = text.lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
            match serde_json::from_str(&plain) {
                Ok(Value::Object(manifest)) => Some(manifest),
                _ => None,
            }
        }
    }
}

/// Text from a manifest, which may be a pointer (`__MSG_name__`) into the extension's
/// translations.
pub fn worded(folder: &Path, manifest: &Map<String, Value>, text: &str) -> String {
    let Some(key) = text.strip_prefix("__MSG_").and_then(|rest| rest.strip_suffix("__")) else { return text.to_string() };
    let locale = manifest.get("default_locale").and_then(Value::as_str).unwrap_or("en");
    let Some(Value::Object(messages)) = std::fs::read_to_string(folder.join("_locales").join(locale).join("messages.json")).ok().and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
    else {
        return String::new();
    };
    messages.iter().find(|(name, _)| name.eq_ignore_ascii_case(key)).and_then(|(_, entry)| entry.get("message")).and_then(Value::as_str).unwrap_or("").to_string()
}

/// The picture for an extension's button, as an address a page can show: the smallest one of at
/// least 32 pixels, which stays sharp on a Retina screen.
fn icon(folder: &Path, manifest: &Map<String, Value>) -> Option<String> {
    let action = manifest.get("action").or_else(|| manifest.get("browser_action"));
    let sets = [action.and_then(|action| action.get("default_icon")), manifest.get("icons")];
    let path = sets.into_iter().flatten().find_map(|set| match set {
        Value::String(path) => Some(path.clone()),
        Value::Object(sizes) => {
            let mut sized: Vec<(u32, &str)> = sizes.iter().filter_map(|(size, path)| Some((size.parse().ok()?, path.as_str()?))).collect();
            sized.sort();
            sized.iter().find(|(size, _)| *size >= 32).or(sized.last()).map(|(_, path)| path.to_string())
        }
        _ => None,
    })?;
    let path = path.trim_start_matches('/');
    if path.contains("..") {
        return None;
    }
    let content = std::fs::read(folder.join(path)).ok().filter(|content| content.len() < 512 * 1024)?;
    let kind = if path.ends_with(".svg") { "image/svg+xml" } else { "image/png" };
    Some(format!("data:{kind};base64,{}", util::base64(&content)))
}

/// An extension's own page, by its path in the package.
fn page(id: &str, path: Option<&str>) -> Option<String> {
    path.map(|path| format!("webkit-extension://{id}/{}", path.trim_start_matches('/')))
}

/// An extension as the interface lists it.
fn describe(id: &str) -> Option<Value> {
    let place = folder().join(id);
    let manifest = read_manifest(&place)?;
    let action = manifest.get("action").or_else(|| manifest.get("browser_action"));
    let keys = manifest
        .get("commands")
        .and_then(|commands| commands.get("_execute_action").or_else(|| commands.get("_execute_browser_action")))
        .and_then(|command| command.get("suggested_key"))
        .and_then(|key| key.get("mac").or_else(|| key.get("default")))
        .and_then(Value::as_str)
        .and_then(crate::keys::extension_keys);
    let loaded = context(id);
    let mut about = worded(&place, &manifest, manifest.get("description").and_then(Value::as_str).unwrap_or(""));
    // An extension WebKit can't run says so, rather than sitting there doing nothing.
    let problem = loaded.as_ref().and_then(|context| trouble(context));
    if let Some(problem) = &problem {
        about = problem.clone();
    }
    Some(json!({
        "id": id,
        "name": worded(&place, &manifest, manifest.get("name").and_then(Value::as_str).unwrap_or(id)),
        "enabled": enabled(id),
        "version": manifest.get("version").and_then(Value::as_str).unwrap_or(""),
        "about": about,
        "title": action.and_then(|action| action.get("default_title")).and_then(Value::as_str).map(|title| worded(&place, &manifest, title)),
        "popup": page(id, action.and_then(|action| action.get("default_popup")).and_then(Value::as_str)),
        "options": page(id, manifest.get("options_ui").and_then(|options| options.get("page")).and_then(Value::as_str).or_else(|| manifest.get("options_page").and_then(Value::as_str))),
        "icon": icon(&place, &manifest),
        "keys": keys,
        "store": record(id).and_then(|record| record.get("store").and_then(Value::as_str).map(str::to_string)),
        "problem": problem,
    }))
}

/// Why a loaded extension isn't running, if its background couldn't start, in words for the
/// person: most often it needs a part of Chrome that WebKit doesn't have.
fn trouble(context: &WKWebExtensionContext) -> Option<String> {
    let errors: Vec<String> = unsafe { context.errors() }.iter().map(|error| util::error_text(&error)).collect();
    if !errors.iter().any(|error| error.contains("background content failed to load")) {
        return None;
    }
    log!("extensions: {} stopped: {errors:?}", unsafe { context.uniqueIdentifier() });
    Some(match errors.iter().find_map(|error| missing_api(error)) {
        Some(api) => format!("Doesn't run in Drift on a Mac: it needs {api}, which WebKit doesn't have."),
        None => "Doesn't run in Drift on a Mac: WebKit stopped it as it started.".to_string(),
    })
}

/// The part of Chrome's extension API an error says is missing, as in "evaluating
/// 'chrome.notifications.onClicked'".
fn missing_api(error: &str) -> Option<String> {
    let start = error.find("evaluating 'chrome.")? + "evaluating '".len();
    let name: String = error[start..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_').collect();
    let mut parts = name.split('.');
    Some(format!("{}.{}", parts.next()?, parts.next()?))
}

// ---------------------------------------------------------------------------------------------
// Starting
// ---------------------------------------------------------------------------------------------

/// Sets WebKit's side up, puts any update fetched last time in place, and loads what's
/// installed.
pub fn start(mtm: MainThreadMarker) {
    if !available() {
        log!("extensions: this WebKit can't run them");
        return;
    }
    let config = unsafe {
        let own = util::own_profile().then(|| NSUUID::initWithUUIDString(NSUUID::alloc(), &ns(&web::profile_uuid()))).flatten();
        match own {
            Some(uuid) => WKWebExtensionControllerConfiguration::configurationWithIdentifier(&uuid, mtm),
            None => WKWebExtensionControllerConfiguration::defaultConfiguration(mtm),
        }
    };
    unsafe { config.setDefaultWebsiteDataStore(Some(&web::data_store(mtm))) };
    // Extensions tell browsers apart by the user agent, as pages do: without Safari's name in
    // it, Bitwarden finds no browser it knows and stops as it starts.
    unsafe {
        let pages = config.webViewConfiguration();
        pages.setApplicationNameForUserAgent(Some(&ns(&web::agent_name())));
        config.setWebViewConfiguration(Some(&pages));
    }
    let controller = unsafe { WKWebExtensionController::initWithConfiguration(WKWebExtensionController::alloc(mtm), &config) };
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    let window: Retained<ExtWindow> = unsafe { msg_send![ExtWindow::alloc(mtm), init] };
    unsafe { controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    with(|state| {
        state.controller = Some(controller.clone());
        state.delegate = Some(delegate);
        state.window = Some(window.clone());
    });
    unsafe { controller.didOpenWindow(ProtocolObject::from_ref(&*window)) };
    for id in installed() {
        let staged = folder().join(format!("{id}.update"));
        if staged.join("manifest.json").is_file() {
            let place = folder().join(&id);
            let _ = std::fs::remove_dir_all(&place);
            match std::fs::rename(&staged, &place) {
                Ok(()) => log!("extensions: {id} updated"),
                Err(error) => log!("extensions: {id} update not put in place: {error}"),
            }
        }
        read_extension(id, |_| tell_list());
    }
    crate::app::after(45_000, || {
        for id in installed() {
            update(id);
        }
    });
}

/// The file Drift puts in front of an extension's background, and the one it starts from.
const SHIM: &str = "drift-shim.js";
const STARTER: &str = "drift-background.js";
/// Put at the head of a background that's a module, to give it the stand-ins (see js/extshim.js).
const GIVEN: &str = "/* Drift */const chrome = globalThis.__driftChrome ?? globalThis.chrome, browser = globalThis.__driftBrowser ?? globalThis.browser;";

/// Puts Drift's stand-ins for what WebKit lacks (js/extshim.js) in front of an extension's
/// background service worker. Done each time it's read, so an update or a newer Drift gets them
/// too; the extension's own files are left as they came but for the line at the head of a
/// module background, which keeps its line numbers.
fn fit(place: &Path) {
    let Some(mut manifest) = read_manifest(place) else { return };
    let Some(background) = manifest.get_mut("background").and_then(Value::as_object_mut) else { return };
    let Some(worker) = background.get("service_worker").and_then(Value::as_str).map(|worker| worker.trim_start_matches('/').to_string()) else { return };
    let module = background.get("type").and_then(Value::as_str) == Some("module");
    if std::fs::write(place.join(SHIM), include_str!("js/extshim.js")).is_err() {
        return;
    }
    if worker == STARTER {
        return;
    }
    // A worker that names `chrome` or `browser` itself can't be given them as well.
    let own = place.join(&worker);
    let Ok(text) = std::fs::read_to_string(&own) else { return };
    let names_them = names_api(&text);
    let start = if module {
        if !names_them && !text.starts_with("/* Drift */") && std::fs::write(&own, format!("{GIVEN}{text}")).is_err() {
            return;
        }
        format!("import './{SHIM}';\nimport './{worker}';\n")
    } else if names_them {
        format!("importScripts('{SHIM}', '{worker}');\n")
    } else {
        format!("importScripts('{SHIM}');\n{}\nimportScripts('{worker}');\n", GIVEN.trim_start_matches("/* Drift */"))
    };
    if std::fs::write(place.join(STARTER), start).is_err() {
        return;
    }
    background.insert("service_worker".into(), json!(STARTER));
    match serde_json::to_string_pretty(&manifest) {
        Ok(text) if std::fs::write(place.join("manifest.json"), &text).is_ok() => log!("extensions: stand-ins put in front of {}", place.display()),
        _ => log!("extensions: stand-ins not put in front of {}", place.display()),
    }
}

/// Whether a script declares or imports a name `chrome` or `browser` of its own, so that one
/// given at its head would clash. Errs on the side of yes.
fn names_api(text: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let named = |part: &str| {
        ["chrome", "browser"].iter().any(|name| {
            part.match_indices(name).any(|(at, _)| {
                let before = part[..at].chars().next_back();
                let after = part[at + name.len()..].chars().next();
                !before.is_some_and(word) && !after.is_some_and(word) && before != Some('.')
            })
        })
    };
    // What an import brings in, up to its `from`.
    let imports = text.match_indices("import").any(|(at, _)| {
        let rest = &text[at + "import".len()..];
        let end = rest.find("from").filter(|end| *end < 400).unwrap_or(0);
        named(&rest[..end])
    });
    let declares = ["var ", "let ", "const ", "function ", "class ", "var\n", "let\n", "const\n"].iter().any(|keyword| {
        text.match_indices(keyword).any(|(at, _)| {
            let name: String = text[at + keyword.len()..].trim_start().chars().take_while(|c| word(*c)).collect();
            name == "chrome" || name == "browser"
        })
    });
    imports || declares
}

/// Has WebKit read the extension in its folder and keeps what it made of it. Loads it unless
/// it was turned off.
fn read_extension(id: String, then: impl FnOnce(Result<(), String>) + 'static) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let place = folder().join(&id);
    fit(&place);
    if id == banners::BLOCKER {
        let _ = std::fs::write(place.join(banners::PAGE), "<!doctype html><title></title>");
    }
    let url = NSURL::fileURLWithPath_isDirectory(&ns(&place.to_string_lossy()), true);
    let then = Cell::new(Some(then));
    let read = RcBlock::new(move |extension: *mut WKWebExtension, error: *mut NSError| {
        let Some(then) = then.take() else { return };
        let Some(extension) = (unsafe { extension.as_ref() }) else {
            let why = unsafe { error.as_ref() }.map(util::error_text).unwrap_or_default();
            log!("extensions: {id} couldn't be read: {why}");
            return then(Err("WebKit couldn't read the extension.".into()));
        };
        let context = unsafe { WKWebExtensionContext::contextForExtension(extension) };
        unsafe {
            // The same name each time, which is where what it stores is kept.
            context.setUniqueIdentifier(&ns(&id));
            if let Some(base) = util::url(&format!("webkit-extension://{id}/")) {
                context.setBaseURL(&base);
            }
            context.setInspectable(true);
            // What it asked for at install, which the person agreed to by adding it.
            for permission in extension.requestedPermissions().iter() {
                context.setPermissionStatus_forPermission(WKWebExtensionContextPermissionStatus::GrantedExplicitly, &permission);
            }
            // Native messages only ever reach Drift's own answer that there's no app. An
            // extension built for Safari may wait on that answer in a loop without asking for
            // the permission first, and spins if WebKit refuses it at once.
            let native = objc2_foundation::ns_string!("nativeMessaging");
            if extension.optionalPermissions().containsObject(native) {
                context.setPermissionStatus_forPermission(WKWebExtensionContextPermissionStatus::GrantedExplicitly, native);
            }
            for pattern in extension.allRequestedMatchPatterns().iter() {
                context.setPermissionStatus_forMatchPattern(WKWebExtensionContextPermissionStatus::GrantedExplicitly, &pattern);
            }
        }
        let problems: Vec<String> = unsafe { extension.errors() }.iter().map(|error| util::error_text(&error)).collect();
        if !problems.is_empty() {
            log!("extensions: {id} read with warnings: {problems:?}");
        }
        with(|state| state.contexts.insert(id.clone(), context.clone()));
        let result = if enabled(&id) { switch(&context, true) } else { Ok(()) };
        then(result);
    });
    unsafe { WKWebExtension::extensionWithResourceBaseURL_completionHandler(&url, &read, mtm) };
}

/// Starts or stops an extension, and has it meet the tabs that are open.
fn switch(context: &WKWebExtensionContext, on: bool) -> Result<(), String> {
    let Some(controller) = controller() else { return Err("Extensions aren't running.".into()) };
    let loaded = unsafe { context.isLoaded() };
    let result = unsafe {
        match (on, loaded) {
            (true, false) => controller.loadExtensionContext_error(context),
            (false, true) => controller.unloadExtensionContext_error(context),
            _ => Ok(()),
        }
    };
    if on && result.is_ok() && unsafe { context.uniqueIdentifier() }.to_string() == banners::BLOCKER {
        crate::app::after(STARTING_MS, banners::follow);
    }
    result.map_err(|error| {
        let why = util::error_text(&error);
        log!("extensions: switching {} failed: {why}", unsafe { context.uniqueIdentifier() });
        why
    })
}

/// Pages are given the extensions as they're made.
pub fn attach(config: &WKWebViewConfiguration) {
    if let Some(controller) = controller() {
        unsafe { config.setWebExtensionController(Some(&controller)) };
    }
}

/// The set-up for a web view that shows one of an extension's own pages, from its address.
pub fn config_for(address: &str) -> Option<Retained<WKWebViewConfiguration>> {
    let id = address.strip_prefix("webkit-extension://")?.split('/').next()?;
    let context = context(id).filter(|context| unsafe { context.isLoaded() })?;
    unsafe { context.webViewConfiguration() }
}

// ---------------------------------------------------------------------------------------------
// What the interface and Drift's pages ask
// ---------------------------------------------------------------------------------------------

/// The extensions installed, for the interface to list.
pub fn list(answer: impl FnOnce(Value) + 'static) {
    // A private window runs none.
    if crate::private::is() {
        return answer(json!([]));
    }
    answer(Value::Array(installed().iter().filter_map(|id| describe(id)).collect()));
}

/// Tells the interface and Drift's own pages that the list has changed.
pub fn tell_list() {
    list(|extensions| bridge::tell_all(json!({ "e": "extensions", "list": extensions })));
}

/// How long a new extension's background is given to start before its install is reported.
const STARTING_MS: u64 = 1500;

/// Installs the extension `id` from its store. `answer` hears how it went: the extension as the
/// interface lists it, or `{ error }`.
pub fn install(id: String, store: String, answer: impl FnOnce(Value) + 'static) {
    if !available() {
        return answer(json!({ "error": "Extensions need macOS 15.4 or later." }));
    }
    if crate::private::is() {
        return answer(json!({ "error": "Add it from the ordinary window. Private windows run without extensions." }));
    }
    if !crx::valid(&id) {
        return answer(json!({ "error": "That isn't an extension's address." }));
    }
    if context(&id).is_some() {
        return answer(describe(&id).unwrap_or(Value::Null));
    }
    let store = if store == "edge" { "edge".to_string() } else { "chrome".to_string() };
    net::get(&store_address(&store, &id, "redirect"), PACKAGE_LIMIT, move |package| {
        let Some(package) = package.filter(|package| !package.is_empty()) else {
            return answer(json!({ "error": "The store couldn't be reached, or has no package for this browser." }));
        };
        let answer = Parcel::new(answer);
        std::thread::spawn(move || {
            let place = folder().join(&id);
            let unpacked = unpack(&id, &package, &place);
            from_worker(move || {
                let answer = answer.open();
                if let Err(error) = unpacked {
                    log!("extensions: install {id}: {error}");
                    return answer(json!({ "error": error }));
                }
                write_record(&id, |record| {
                    record.insert("store".into(), json!(store));
                    record.insert("checked".into(), json!(now()));
                    record.insert("added".into(), json!(now()));
                    record.insert("enabled".into(), json!(true));
                });
                let named = id.clone();
                read_extension(id, move |result| {
                    match result {
                        // Its background starts once it's loaded, and one WebKit can't run
                        // stops in the first moments: the answer waits that long, so it can
                        // say so.
                        Ok(()) => crate::app::after(STARTING_MS, move || {
                            answer(describe(&named).unwrap_or(Value::Null));
                            tell_list();
                        }),
                        Err(error) => {
                            answer(json!({ "error": error }));
                            tell_list();
                        }
                    }
                });
            });
        });
    });
}

/// Checks a store package and leaves its files in `into`. Runs on a worker thread.
fn unpack(id: &str, package: &[u8], into: &Path) -> Result<(), String> {
    let (_key, archive) = crx::open_package(package, id)?;
    let fresh = into.with_extension("fetching");
    let _ = std::fs::remove_dir_all(&fresh);
    std::fs::create_dir_all(&fresh).map_err(|_| "The extension's folder couldn't be made.".to_string())?;
    if let Err(error) = crx::unpack(archive, &fresh) {
        let _ = std::fs::remove_dir_all(&fresh);
        return Err(error);
    }
    // The store's own record of the files.
    let _ = std::fs::remove_dir_all(fresh.join("_metadata"));
    let _ = std::fs::remove_dir_all(into);
    std::fs::rename(&fresh, into).map_err(|_| "The extension couldn't be put in place.".to_string())
}

/// Turns an extension on or off, or with `None`, takes it out with what it stored.
pub fn change(id: String, on: Option<bool>, answer: impl FnOnce(Value) + 'static) {
    let Some(context) = context(&id) else {
        // One WebKit never read can still be taken out.
        if on.is_none() && record(&id).is_some() {
            forget(&id);
            tell_list();
            return answer(json!(true));
        }
        return answer(json!(false));
    };
    match on {
        Some(on) => {
            let result = switch(&context, on);
            if result.is_ok() {
                write_record(&id, |record| drop(record.insert("enabled".into(), json!(on))));
            }
            answer(json!(result.is_ok()));
            tell_list();
        }
        None => {
            if app(|app| app.popup.is_some()) {
                close_popup();
            }
            let remove_data = controller().map(|controller| {
                let types = unsafe { WKWebExtensionController::allExtensionDataTypes(MainThreadMarker::new().expect("main thread")) };
                let gone = controller.clone();
                let types_again = types.clone();
                let found = RcBlock::new(move |record: *mut WKWebExtensionDataRecord| {
                    if let Some(record) = unsafe { record.as_ref() } {
                        let records = NSArray::from_slice(&[record]);
                        let done = RcBlock::new(|| {});
                        unsafe { gone.removeDataOfTypes_fromDataRecords_completionHandler(&types_again, &records, &done) };
                    }
                });
                (controller, types, found)
            });
            if let Some((controller, types, found)) = &remove_data {
                unsafe { controller.fetchDataRecordOfTypes_forExtensionContext_completionHandler(types, &context, found) };
            }
            let _ = switch(&context, false);
            with(|state| state.contexts.remove(&id));
            forget(&id);
            answer(json!(true));
            tell_list();
        }
    }
}

fn forget(id: &str) {
    let _ = std::fs::remove_file(record_path(id));
    let _ = std::fs::remove_dir_all(folder().join(id));
    let _ = std::fs::remove_dir_all(folder().join(format!("{id}.update")));
}

// ---------------------------------------------------------------------------------------------
// Updates
// ---------------------------------------------------------------------------------------------

/// Compares two versions, each numbers with dots between.
fn newer(offered: &str, have: &str) -> bool {
    let parts = |version: &str| version.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(offered) > parts(have)
}

/// One attribute's value out of a piece of XML.
fn attribute<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let start = xml.find(&format!(" {name}=\""))? + name.len() + 3;
    xml[start..].split('"').next()
}

/// Asks the store whether `id` has a newer version, and if so fetches it to be put in place the
/// next time Drift starts. At most once a day.
fn update(id: String) {
    let Some(record) = record(&id) else { return };
    if now().saturating_sub(record.get("checked").and_then(Value::as_u64).unwrap_or(0)) < 24 * 60 * 60 {
        return;
    }
    let store = record.get("store").and_then(Value::as_str).unwrap_or("chrome").to_string();
    let Some(have) = read_manifest(&folder().join(&id)).and_then(|manifest| manifest.get("version").and_then(Value::as_str).map(str::to_string)) else { return };
    net::get(&store_address(&store, &id, "updatecheck"), 1024 * 1024, move |answer| {
        let Some(answer) = answer else { return };
        write_record(&id, |record| drop(record.insert("checked".into(), json!(now()))));
        let answer = String::from_utf8_lossy(&answer);
        let Some(check) = answer.find("<updatecheck").map(|start| &answer[start..]) else { return };
        let check = check.split('>').next().unwrap_or("");
        let (Some(offered), Some(address)) = (attribute(check, "version"), attribute(check, "codebase")) else { return };
        if !newer(offered, &have) || !address.starts_with("https://") {
            return;
        }
        let offered = offered.to_string();
        net::get(&address.replace("&amp;", "&"), PACKAGE_LIMIT, move |package| {
            let Some(package) = package else { return };
            std::thread::spawn(move || match unpack(&id, &package, &folder().join(format!("{id}.update"))) {
                Ok(()) => log!("extensions: {id} {offered} fetched, for the next start"),
                Err(error) => log!("extensions: update of {id} failed: {error}"),
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Pop-ups
// ---------------------------------------------------------------------------------------------

/// Opens an extension's pop-up in a view of its own, which the interface then places. Answers
/// with the view's name, or null when the extension has no pop-up.
pub fn popup(id: &str, answer: impl FnOnce(Value) + 'static) {
    close_popup();
    let Some(context) = context(id).filter(|context| unsafe { context.isLoaded() }) else { return answer(Value::Null) };
    let Some(address) = describe(id).and_then(|described| described.get("popup").and_then(Value::as_str).map(str::to_string)) else { return answer(Value::Null) };
    // Clicking an extension's button lets it at the page in front, as in Chrome ("activeTab").
    if let Some(front) = app(|app| app.front.clone()).and_then(|front| tab(&front)) {
        unsafe { context.userGesturePerformedInTab(ProtocolObject::from_ref(&*front)) };
    }
    let name = app(|app| {
        app.next_id += 1;
        let name = format!("~popup{}", app.next_id);
        app.popup = Some(name.clone());
        name
    });
    web::create_page(&name, Some(&address), None);
    answer(json!(name));
}

pub fn close_popup() {
    if let Some(open) = app(|app| app.popup.take()) {
        web::close(&open);
    }
}

// ---------------------------------------------------------------------------------------------
// Tabs, as extensions see them
// ---------------------------------------------------------------------------------------------

/// A tab has been made.
pub fn opened(id: &str) {
    let (Some(mtm), Some(controller)) = (MainThreadMarker::new(), controller()) else { return };
    let made = ExtTab::alloc(mtm).set_ivars(id.to_string());
    let made: Retained<ExtTab> = unsafe { msg_send![super(made), init] };
    with(|state| state.tabs.insert(id.to_string(), made.clone()));
    unsafe { controller.didOpenTab(ProtocolObject::from_ref(&*made)) };
}

/// A tab has gone.
pub fn closed(id: &str) {
    let Some(gone) = with(|state| state.tabs.remove(id)) else { return };
    if let Some(controller) = controller() {
        unsafe { controller.didCloseTab_windowIsClosing(ProtocolObject::from_ref(&*gone), false) };
    }
}

/// Something about a tab changed, by the web view's property that did.
pub fn tab_changed(id: &str, key: &str) {
    let changed = match key {
        "title" => WKWebExtensionTabChangedProperties::Title,
        "URL" => WKWebExtensionTabChangedProperties::URL,
        "loading" => WKWebExtensionTabChangedProperties::Loading,
        "_isPlayingAudio" => WKWebExtensionTabChangedProperties::PlayingAudio,
        _ => return,
    };
    let (Some(changed_tab), Some(controller)) = (tab(id), controller()) else { return };
    unsafe { controller.didChangeTabProperties_forTab(changed, ProtocolObject::from_ref(&*changed_tab)) };
}

/// The interface says which page is in front.
pub fn set_front(id: Option<String>) {
    let before = app(|app| std::mem::replace(&mut app.front, id.clone()));
    if before == id {
        return;
    }
    let (Some(now), Some(controller)) = (id.as_deref().and_then(tab), controller()) else { return };
    let before = before.as_deref().and_then(tab);
    unsafe { controller.didActivateTab_previousActiveTab(ProtocolObject::from_ref(&*now), before.as_ref().map(|before| ProtocolObject::from_ref(&**before))) };
}

/// The tabs, in the order the window has them.
fn tab_list() -> Vec<Retained<ProtocolObject<dyn WKWebExtensionTab>>> {
    let order = app(|app| app.order.clone());
    order.iter().rev().filter_map(|id| tab(id)).map(ProtocolObject::<dyn WKWebExtensionTab>::from_retained).collect()
}

/// How long an extension waits to hear there's no app to message.
const NO_APP_MS: u64 = 10_000;

/// The error an extension hears when it messages an app: Drift has none to pass it to.
fn no_app() -> Retained<NSError> {
    let words = ns("Drift has no app for this extension to talk to.");
    let info = objc2_foundation::NSDictionary::from_slices(&[unsafe { objc2_foundation::NSLocalizedDescriptionKey }], &[&*words as &objc2::runtime::AnyObject]);
    unsafe { NSError::errorWithDomain_code_userInfo(&ns("Drift"), 1, Some(&info)) }
}

fn done_with(done: &DynBlock<dyn Fn(*mut NSError)>) {
    done.call((null_mut(),));
}

define_class!(
    /// One tab, for extensions.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftExtensionTab"]
    #[ivars = String]
    pub struct ExtTab;

    unsafe impl NSObjectProtocol for ExtTab {}

    unsafe impl WKWebExtensionTab for ExtTab {
        #[unsafe(method_id(windowForWebExtensionContext:))]
        fn window_for(&self, _context: &WKWebExtensionContext) -> Option<Retained<ProtocolObject<dyn WKWebExtensionWindow>>> {
            window_object()
        }

        #[unsafe(method(indexInWindowForWebExtensionContext:))]
        fn index_for(&self, _context: &WKWebExtensionContext) -> usize {
            let order = app(|app| app.order.clone());
            order.iter().rev().position(|id| id == self.ivars()).unwrap_or(0)
        }

        #[unsafe(method_id(webViewForWebExtensionContext:))]
        fn web_view_for(&self, _context: &WKWebExtensionContext) -> Option<Retained<WKWebView>> {
            web::web(self.ivars()).map(Retained::into_super)
        }

        #[unsafe(method_id(titleForWebExtensionContext:))]
        fn title_for(&self, _context: &WKWebExtensionContext) -> Option<Retained<NSString>> {
            web::web(self.ivars()).and_then(|web| unsafe { web.title() })
        }

        #[unsafe(method_id(urlForWebExtensionContext:))]
        fn url_for(&self, _context: &WKWebExtensionContext) -> Option<Retained<NSURL>> {
            web::web(self.ivars()).and_then(|web| unsafe { web.URL() })
        }

        #[unsafe(method(isLoadingCompleteForWebExtensionContext:))]
        fn loaded_for(&self, _context: &WKWebExtensionContext) -> bool {
            web::web(self.ivars()).is_none_or(|web| unsafe { !web.isLoading() })
        }

        #[unsafe(method(isSelectedForWebExtensionContext:))]
        fn selected_for(&self, _context: &WKWebExtensionContext) -> bool {
            app(|app| app.front.as_deref() == Some(self.ivars().as_str()))
        }

        #[unsafe(method(isPlayingAudioForWebExtensionContext:))]
        fn audible_for(&self, _context: &WKWebExtensionContext) -> bool {
            web::web(self.ivars()).is_some_and(|web| web::is_playing(&web))
        }

        #[unsafe(method(isMutedForWebExtensionContext:))]
        fn muted_for(&self, _context: &WKWebExtensionContext) -> bool {
            web::web(self.ivars()).is_some_and(|web| web::is_muted(&web))
        }

        #[unsafe(method(zoomFactorForWebExtensionContext:))]
        fn zoom_for(&self, _context: &WKWebExtensionContext) -> f64 {
            app(|app| app.views.get(self.ivars()).map_or(1.0, |view| view.zoom))
        }

        #[unsafe(method(loadURL:forWebExtensionContext:completionHandler:))]
        fn load_for(&self, url: &NSURL, _context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            web::navigate(self.ivars(), &util::url_text(Some(url)));
            done_with(done);
        }

        #[unsafe(method(reloadFromOrigin:forWebExtensionContext:completionHandler:))]
        fn reload_for(&self, fresh: bool, _context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            if let Some(web) = web::web(self.ivars()) {
                unsafe {
                    if fresh {
                        web.reloadFromOrigin();
                    } else {
                        web.reload();
                    }
                }
            }
            done_with(done);
        }

        #[unsafe(method(goBackForWebExtensionContext:completionHandler:))]
        fn back_for(&self, _context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            if let Some(web) = web::web(self.ivars()) {
                unsafe { web.goBack() };
            }
            done_with(done);
        }

        #[unsafe(method(goForwardForWebExtensionContext:completionHandler:))]
        fn forward_for(&self, _context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            if let Some(web) = web::web(self.ivars()) {
                unsafe { web.goForward() };
            }
            done_with(done);
        }

        #[unsafe(method(activateForWebExtensionContext:completionHandler:))]
        fn activate_for(&self, _context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            emit(json!({ "e": "mac", "do": "activate", "id": self.ivars() }));
            done_with(done);
        }

        #[unsafe(method(closeForWebExtensionContext:completionHandler:))]
        fn close_for(&self, context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            log!("extensions: {} closes tab {}", unsafe { context.uniqueIdentifier() }, self.ivars());
            emit(json!({ "e": "closed", "id": self.ivars() }));
            done_with(done);
        }
    }
);

define_class!(
    /// Drift's one window, for extensions.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftExtensionWindow"]
    pub struct ExtWindow;

    unsafe impl NSObjectProtocol for ExtWindow {}

    unsafe impl WKWebExtensionWindow for ExtWindow {
        #[unsafe(method_id(tabsForWebExtensionContext:))]
        fn tabs_for(&self, _context: &WKWebExtensionContext) -> Retained<NSArray<ProtocolObject<dyn WKWebExtensionTab>>> {
            NSArray::from_retained_slice(&tab_list())
        }

        #[unsafe(method_id(activeTabForWebExtensionContext:))]
        fn active_for(&self, _context: &WKWebExtensionContext) -> Option<Retained<ProtocolObject<dyn WKWebExtensionTab>>> {
            app(|app| app.front.clone()).and_then(|front| tab(&front)).map(ProtocolObject::<dyn WKWebExtensionTab>::from_retained)
        }

        #[unsafe(method(windowTypeForWebExtensionContext:))]
        fn type_for(&self, _context: &WKWebExtensionContext) -> WKWebExtensionWindowType {
            WKWebExtensionWindowType::Normal
        }

        #[unsafe(method(windowStateForWebExtensionContext:))]
        fn state_for(&self, _context: &WKWebExtensionContext) -> WKWebExtensionWindowState {
            let Some(window) = app(|app| app.window.clone()) else { return WKWebExtensionWindowState::Normal };
            if window.styleMask().contains(objc2_app_kit::NSWindowStyleMask::FullScreen) {
                WKWebExtensionWindowState::Fullscreen
            } else if window.isMiniaturized() {
                WKWebExtensionWindowState::Minimized
            } else if window.isZoomed() {
                WKWebExtensionWindowState::Maximized
            } else {
                WKWebExtensionWindowState::Normal
            }
        }

        #[unsafe(method(isPrivateForWebExtensionContext:))]
        fn private_for(&self, _context: &WKWebExtensionContext) -> bool {
            false
        }

        #[unsafe(method(frameForWebExtensionContext:))]
        fn frame_for(&self, _context: &WKWebExtensionContext) -> NSRect {
            app(|app| app.window.as_ref().map(|window| window.frame())).unwrap_or_default()
        }

        #[unsafe(method(screenFrameForWebExtensionContext:))]
        fn screen_for(&self, _context: &WKWebExtensionContext) -> NSRect {
            app(|app| app.window.as_ref().and_then(|window| window.screen()).map(|screen| screen.frame())).unwrap_or_default()
        }

        #[unsafe(method(focusForWebExtensionContext:completionHandler:))]
        fn focus_for(&self, _context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            done_with(done);
        }
    }
);

define_class!(
    /// What WebKit asks of the browser on extensions' behalf.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftExtensions"]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl WKWebExtensionControllerDelegate for Delegate {
        #[unsafe(method_id(webExtensionController:openWindowsForExtensionContext:))]
        fn windows(&self, _controller: &WKWebExtensionController, _context: &WKWebExtensionContext) -> Retained<NSArray<ProtocolObject<dyn WKWebExtensionWindow>>> {
            match window_object() {
                Some(window) => NSArray::from_retained_slice(&[window]),
                None => NSArray::new(),
            }
        }

        #[unsafe(method_id(webExtensionController:focusedWindowForExtensionContext:))]
        fn focused(&self, _controller: &WKWebExtensionController, _context: &WKWebExtensionContext) -> Option<Retained<ProtocolObject<dyn WKWebExtensionWindow>>> {
            window_object()
        }

        #[unsafe(method(webExtensionController:openNewTabUsingConfiguration:forExtensionContext:completionHandler:))]
        fn new_tab(
            &self,
            _controller: &WKWebExtensionController,
            config: &WKWebExtensionTabConfiguration,
            _context: &WKWebExtensionContext,
            done: &DynBlock<dyn Fn(*mut ProtocolObject<dyn WKWebExtensionTab>, *mut NSError)>,
        ) {
            let address = util::url_text(unsafe { config.url() }.as_deref());
            log!("extensions: new tab {address}");
            let behind = unsafe { !config.shouldBeActive() };
            let opener = app(|app| app.front.clone()).unwrap_or_default();
            let made = pages::open_tab(&opener, if address.is_empty() { "about:blank" } else { &address }, true, behind, None);
            let made = made.and_then(|_| app(|app| app.order.first().cloned())).and_then(|id| tab(&id)).map(ProtocolObject::<dyn WKWebExtensionTab>::from_retained);
            match made {
                Some(made) => done.call((Retained::as_ptr(&made) as *mut _, null_mut())),
                None => done.call((null_mut(), null_mut())),
            }
        }

        #[unsafe(method(webExtensionController:sendMessage:toApplicationWithIdentifier:forExtensionContext:replyHandler:))]
        fn native_message(
            &self,
            _controller: &WKWebExtensionController,
            message: &objc2::runtime::AnyObject,
            application: Option<&NSString>,
            context: &WKWebExtensionContext,
            reply: &DynBlock<dyn Fn(*mut objc2::runtime::AnyObject, *mut NSError)>,
        ) {
            let command = message.downcast_ref::<objc2_foundation::NSDictionary>().and_then(|message| message.objectForKey(&ns("command"))).and_then(|command| command.downcast::<NSString>().ok()).map(|command| command.to_string());
            log!("extensions: {} messaged app {:?} ({command:?}): no app here", unsafe { context.uniqueIdentifier() }, application.map(|app| app.to_string()));
            // No app is there to answer, and that's said only after a pause: some extensions
            // built for Safari wait on their app in a loop (Bitwarden asks its app to "sleep",
            // and the app answers some seconds later), and an answer at once makes them spin.
            let reply = reply.copy();
            crate::app::after(NO_APP_MS, move || reply.call((null_mut(), Retained::as_ptr(&no_app()) as *mut _)));
        }

        #[unsafe(method(webExtensionController:connectUsingMessagePort:forExtensionContext:completionHandler:))]
        fn native_port(&self, _controller: &WKWebExtensionController, port: &objc2_web_kit::WKWebExtensionMessagePort, context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            log!("extensions: {} connected to app {:?}: no app here", unsafe { context.uniqueIdentifier() }, unsafe { port.applicationIdentifier() }.map(|app| app.to_string()));
            // Refused: the extension's runtime.connectNative() throws. Drift's stand-in in front of
            // its background turns that into what Chrome does (see js/extshim.js), as WebKit
            // passes on no error for a port closed once open.
            done.call((Retained::as_ptr(&no_app()) as *mut _,));
        }

        #[unsafe(method(webExtensionController:openOptionsPageForExtensionContext:completionHandler:))]
        fn options(&self, _controller: &WKWebExtensionController, context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            if let Some(url) = unsafe { context.optionsPageURL() } {
                // One that's open already is gone back to.
                emit(json!({ "e": "ext.open", "url": util::url_text(Some(&url)), "jar": "", "behind": false, "again": true }));
            }
            done_with(done);
        }

        #[unsafe(method(webExtensionController:promptForPermissions:inTab:forExtensionContext:completionHandler:))]
        fn ask_permissions(
            &self,
            _controller: &WKWebExtensionController,
            permissions: &NSSet<WKWebExtensionPermission>,
            _tab: Option<&ProtocolObject<dyn WKWebExtensionTab>>,
            context: &WKWebExtensionContext,
            done: &DynBlock<dyn Fn(NonNull<NSSet<WKWebExtensionPermission>>, *mut NSDate)>,
        ) {
            let names: Vec<String> = permissions.iter().map(|permission| permission.to_string()).collect();
            let asked = permissions.retain();
            let done = done.copy();
            ask(context, &format!("It asks to use: {}.", names.join(", ")), move |allowed| {
                let given = if allowed { asked.clone() } else { NSSet::new() };
                done.call((NonNull::from(&*given), null_mut()));
            });
        }

        #[unsafe(method(webExtensionController:promptForPermissionMatchPatterns:inTab:forExtensionContext:completionHandler:))]
        fn ask_sites(
            &self,
            _controller: &WKWebExtensionController,
            patterns: &NSSet<WKWebExtensionMatchPattern>,
            _tab: Option<&ProtocolObject<dyn WKWebExtensionTab>>,
            context: &WKWebExtensionContext,
            done: &DynBlock<dyn Fn(NonNull<NSSet<WKWebExtensionMatchPattern>>, *mut NSDate)>,
        ) {
            let names: Vec<String> = patterns.iter().map(|pattern| unsafe { pattern.string() }.to_string()).collect();
            let asked = patterns.retain();
            let done = done.copy();
            ask(context, &format!("It asks to read and change: {}.", names.join(", ")), move |allowed| {
                let given = if allowed { asked.clone() } else { NSSet::new() };
                done.call((NonNull::from(&*given), null_mut()));
            });
        }

        #[unsafe(method(webExtensionController:promptForPermissionToAccessURLs:inTab:forExtensionContext:completionHandler:))]
        fn ask_urls(
            &self,
            _controller: &WKWebExtensionController,
            urls: &NSSet<NSURL>,
            _tab: Option<&ProtocolObject<dyn WKWebExtensionTab>>,
            context: &WKWebExtensionContext,
            done: &DynBlock<dyn Fn(NonNull<NSSet<NSURL>>, *mut NSDate)>,
        ) {
            let names: Vec<String> = urls.iter().filter_map(|url| url.host().map(|host| host.to_string())).collect();
            let asked = urls.retain();
            let done = done.copy();
            ask(context, &format!("It asks to read and change {}.", names.join(", ")), move |allowed| {
                let given = if allowed { asked.clone() } else { NSSet::new() };
                done.call((NonNull::from(&*given), null_mut()));
            });
        }
    }
);

/// Asks the person whether an extension may have more than it was given at install, in a sheet
/// on the window.
fn ask(context: &WKWebExtensionContext, what: &str, then: impl FnOnce(bool) + 'static) {
    let (Some(mtm), Some(window)) = (MainThreadMarker::new(), app(|app| app.window.clone())) else { return then(false) };
    let name = unsafe { context.webExtension().displayName() }.map(|name| name.to_string()).unwrap_or_else(|| "An extension".into());
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns(&format!("Allow {name} more?")));
    alert.setInformativeText(&ns(what));
    alert.addButtonWithTitle(&ns("Allow"));
    alert.addButtonWithTitle(&ns("Don't allow"));
    let then = Cell::new(Some(then));
    let answered = RcBlock::new(move |response: NSModalResponse| {
        if let Some(then) = then.take() {
            then(response == NSAlertFirstButtonReturn);
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&answered));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("2026.1218.1630", "2026.1210.1"));
        assert!(newer("1.10", "1.9"));
        assert!(!newer("1.9", "1.10"));
        assert!(!newer("2.0", "2.0"));
    }

    #[test]
    fn update_answer_is_read() {
        let xml = r#"<app appid="x"><updatecheck codebase="https://example.com/a.crx?x=1&amp;y=2" version="1.2.3" status="ok"/></app>"#;
        let check = &xml[xml.find("<updatecheck").unwrap()..];
        assert_eq!(attribute(check, "version"), Some("1.2.3"));
        assert_eq!(attribute(check, "codebase"), Some("https://example.com/a.crx?x=1&amp;y=2"));
        assert_eq!(attribute(check, "missing"), None);
    }

    #[test]
    fn missing_parts_of_chrome_are_named() {
        assert_eq!(missing_api("TypeError: undefined is not an object (evaluating 'chrome.notifications.onClicked') (background.js:1:2)").as_deref(), Some("chrome.notifications"));
        assert_eq!(missing_api("TypeError: null is not an object (evaluating 'this.device.toString')"), None);
    }

    #[test]
    fn extension_pages_have_their_own_scheme() {
        assert_eq!(page("abc", Some("/popup.html")).as_deref(), Some("webkit-extension://abc/popup.html"));
        assert_eq!(page("abc", None), None);
    }
}

#[cfg(test)]
mod names {
    use super::names_api;

    #[test]
    fn sees_its_own_chrome_or_browser() {
        assert!(names_api("import { browser } from './ext.js';\nbrowser.runtime.id;"));
        assert!(names_api("import{x as y,browser as b}from\"./a.js\""));
        assert!(names_api("import chrome from './c.js'"));
        assert!(names_api("const browser = globalThis.browser;"));
        assert!(names_api("let chrome=1"));
        assert!(!names_api("import{coerce as P}from\"./vendor/semver.js\";chrome.runtime.id;browser.tabs.query({})"));
        assert!(!names_api("const browserName = 'x'; let chromeVersion = 2; a.browser = 1"));
    }
}
