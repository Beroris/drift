//! Browser extensions: the ones made for Chrome and Edge, run by the browser engine.
//!
//! The engine can load an extension from a folder but has no shop window, so Drift does the rest:
//! it fetches the package from the Chrome Web Store or Edge Add-ons, checks its signature, unpacks
//! it and hands the folder over. Each extension's buttons and pop-up are drawn by the interface.
//!
//! One thing has to be mended on the way in. The engine gives every page a window of its own, so
//! an extension asking for "the active tab" would get whichever page has the keyboard, often its
//! own pop-up. Drift adds a small script to each extension (`ui/helper/shim.js`) that asks Drift's
//! helper extension instead, and the helper (`ui/helper/bridge.js`, in a view nobody sees) is told
//! here which page is in front. A tab an extension opens would get a window of the engine's own as
//! well, so the same script asks for it here, and it becomes a tab like any other.

use crate::app::{self, Target, app, emit, from_worker};
use crate::util::{self, wide};
use crate::view::{self, flag, text};
use crate::{bridge, jars, log, net};
use serde_json::{Map, Value, json};
use std::ffi::c_void;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;
use windows::core::{Interface, PCWSTR};

/// How a step of an install went: done, or what to tell the person.
type Result<T> = std::result::Result<T, String>;

/// The helper extension's name to the engine, which follows from the key in its manifest.
pub const HELPER: &str = "megkdkdokhhlocmaohoecaodnjhomkdk";
/// uBlock Origin Lite, whose list of cookie banners Drift has a setting for.
const BLOCKER: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";
/// How long the first pages wait at most for extensions to be loaded again, in ms.
pub const HOLD_LIMIT: u64 = 5_000;
/// The view the helper's page runs in.
pub const BRIDGE: &str = "~bridge";
/// The largest package Drift will fetch, and the most it will unpack to.
const PACKAGE_LIMIT: usize = 200 * 1024 * 1024;
const UNPACKED_LIMIT: u64 = 600 * 1024 * 1024;

/// Where an extension came from, which is where its updates come from.
#[derive(Clone, Copy, PartialEq)]
pub enum Store {
    Chrome,
    Edge,
}

impl Store {
    pub fn named(name: &str) -> Store {
        if name == "edge" { Store::Edge } else { Store::Chrome }
    }

    fn name(self) -> &'static str {
        match self {
            Store::Chrome => "chrome",
            Store::Edge => "edge",
        }
    }

    /// The address a store answers at: with the package itself, or with word of the newest version.
    fn address(self, id: &str, answer: &str) -> String {
        // The stores hold back packages from browsers they take to be too old for them.
        let engine = util::engine();
        match self {
            Store::Chrome => format!("https://clients2.google.com/service/update2/crx?response={answer}&acceptformat=crx3&prodversion={engine}&x=id%3D{id}%26installsource%3Dondemand%26uc"),
            Store::Edge => format!("https://edge.microsoft.com/extensionwebstorebase/v1/crx?response={answer}&prod=chromiumcrx&prodchannel=&prodversion={engine}&x=id%3D{id}%26installsource%3Dondemand%26uc"),
        }
    }
}

/// Where unpacked extensions are kept: beside the browser's profile.
pub fn folder() -> PathBuf {
    util::profile_dir().with_file_name("extensions")
}

pub fn valid(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| (b'a'..=b'p').contains(&byte))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

// ---------------------------------------------------------------------------------------------
// Packages
// ---------------------------------------------------------------------------------------------

/// The length-delimited fields of a protobuf message: each one's number and bytes.
fn fields(mut data: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    fn varint(data: &mut &[u8]) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = data.split_first()?;
            *data = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    let mut found = Vec::new();
    while !data.is_empty() {
        let key = varint(&mut data)?;
        match key & 7 {
            0 => {
                varint(&mut data)?;
            }
            1 => data = data.get(8..)?,
            5 => data = data.get(4..)?,
            2 => {
                let length = usize::try_from(varint(&mut data)?).ok()?;
                let (field, rest) = data.split_at_checked(length)?;
                found.push((key >> 3, field));
                data = rest;
            }
            _ => return None,
        }
    }
    Some(found)
}

fn field<'a>(fields: &[(u64, &'a [u8])], number: u64) -> Option<&'a [u8]> {
    fields.iter().find(|(found, _)| *found == number).map(|(_, data)| *data)
}

pub fn sha256(parts: &[&[u8]]) -> Option<[u8; 32]> {
    let mut hash = [0u8; 32];
    let all = parts.concat();
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &all, &mut hash).is_ok().then_some(hash) }
}

/// The name the engine gives an extension, which it works out from the extension's public key.
fn id_of(key: &[u8]) -> Option<String> {
    let hash = sha256(&[key])?;
    Some(hash[..16].iter().flat_map(|byte| [byte >> 4, byte & 15]).map(|half| (b'a' + half) as char).collect())
}

/// Whether `signature` is `key`'s, over a package's signed part and its files.
fn signed_by(key: &[u8], signature: &[u8], signed: &[u8], archive: &[u8]) -> bool {
    unsafe {
        let Some(hash) = sha256(&[b"CRX3 SignedData\0", &(signed.len() as u32).to_le_bytes(), signed, archive]) else { return false };
        let mut info: *mut CERT_PUBLIC_KEY_INFO = std::ptr::null_mut();
        let mut size = 0u32;
        if CryptDecodeObjectEx(X509_ASN_ENCODING, X509_PUBLIC_KEY_INFO, key, CRYPT_DECODE_ALLOC_FLAG, None, Some(&mut info as *mut _ as *mut c_void), &mut size).is_err() || info.is_null() {
            return false;
        }
        let mut handle = BCRYPT_KEY_HANDLE::default();
        let imported = CryptImportPublicKeyInfoEx2(X509_ASN_ENCODING, info, CRYPT_IMPORT_PUBLIC_KEY_FLAGS(0), None, &mut handle);
        let _ = LocalFree(Some(HLOCAL(info as *mut c_void)));
        if imported.is_err() {
            return false;
        }
        let padding = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
        let genuine = BCryptVerifySignature(handle, Some(&padding as *const _ as *const c_void), &hash, signature, BCRYPT_PAD_PKCS1).is_ok();
        let _ = BCryptDestroyKey(handle);
        genuine
    }
}

/// Opens a store package (a CRX file, version 3) meant to be the extension `id`: its public key
/// and its files, as a zip. Refuses one that isn't signed with that extension's key.
fn open_package<'a>(bytes: &'a [u8], id: &str) -> Result<(&'a [u8], &'a [u8])> {
    let bad = || "That isn't an extension package.".to_string();
    if bytes.len() < 12 || &bytes[..4] != b"Cr24" || bytes[4..8] != 3u32.to_le_bytes() {
        return Err(bad());
    }
    let size = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let (header, archive) = bytes[12..].split_at_checked(size).ok_or_else(bad)?;
    let top = fields(header).ok_or_else(bad)?;
    let signed = field(&top, 10000).ok_or_else(bad)?;
    let named = fields(signed).and_then(|inside| field(&inside, 1).map(<[u8]>::to_vec)).ok_or_else(bad)?;
    for (number, proof) in &top {
        if *number != 2 {
            continue;
        }
        let Some(parts) = fields(proof) else { continue };
        let (Some(key), Some(signature)) = (field(&parts, 1), field(&parts, 2)) else { continue };
        if id_of(key).as_deref() != Some(id) {
            continue;
        }
        let hash = sha256(&[key]).ok_or_else(bad)?;
        if named != hash[..16] || !signed_by(key, signature, signed, archive) {
            return Err("The package's signature doesn't match. It wasn't installed.".into());
        }
        return Ok((key, archive));
    }
    Err("The package isn't signed for that extension. It wasn't installed.".into())
}

fn unpack(archive: &[u8], into: &Path) -> Result<()> {
    let failed = |_| "The package couldn't be unpacked.".to_string();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|_| "The package couldn't be unpacked.".to_string())?;
    let mut room = UNPACKED_LIMIT;
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).map_err(|_| "The package couldn't be unpacked.".to_string())?;
        // A name that would land outside the folder is left out.
        let Some(inside) = file.enclosed_name() else { continue };
        let path = into.join(inside);
        if file.is_dir() {
            std::fs::create_dir_all(&path).map_err(failed)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        let mut out = std::fs::File::create(&path).map_err(failed)?;
        let wrote = std::io::copy(&mut (&mut file).take(room + 1), &mut out).map_err(failed)?;
        if wrote > room {
            return Err("The package is larger than expected.".into());
        }
        room -= wrote;
    }
    Ok(())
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

/// Every file under `folder` whose name ends in `.html` or `.htm`.
fn pages_in(folder: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            pages_in(&path, found);
        } else if path.extension().and_then(|kind| kind.to_str()).is_some_and(|kind| kind.eq_ignore_ascii_case("html") || kind.eq_ignore_ascii_case("htm")) {
            found.push(path);
        }
    }
}

/// Where in a page a script can go so it runs before the page's own: after `<head>`, or failing
/// that after `<html>` or the doctype, or at the very start.
fn script_place(page: &[u8]) -> usize {
    let lower = page.to_ascii_lowercase();
    let after = |tag: &[u8]| {
        let start = lower.windows(tag.len()).position(|window| window == tag)?;
        // `<head>` and `<head lang>`, but not `<header>`.
        if !matches!(lower.get(start + tag.len()), Some(b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/')) {
            return None;
        }
        lower[start..].iter().position(|byte| *byte == b'>').map(|end| start + end + 1)
    };
    after(b"<head").or_else(|| after(b"<html")).or_else(|| after(b"<!doctype")).unwrap_or(0)
}

/// Makes an unpacked store package into a folder the engine will load as the same extension:
/// keeps its store name by writing its key into the manifest, and adds Drift's script to its
/// background worker and to each of its pages.
fn prepare(folder: &Path, key: &[u8]) -> Result<()> {
    let failed = |_| "The extension couldn't be set up.".to_string();
    let mut manifest = read_manifest(folder).ok_or("The extension's manifest couldn't be read.")?;
    manifest.insert("key".into(), json!(util::base64(key)));
    // Drift fetches updates itself.
    manifest.remove("update_url");
    let shim = bridge::asset(&format!("{}helper/shim.js", bridge::SITE), false).ok_or("Drift's own files are missing.")?.1;
    std::fs::write(folder.join("drift-shim.js"), &shim).map_err(failed)?;
    if let Some(Value::Object(background)) = manifest.get_mut("background") {
        if let Some(worker) = background.get("service_worker").and_then(Value::as_str).map(|worker| worker.trim_start_matches('/').to_string()) {
            // A worker beside the real one, which runs Drift's script and then it. Beside, because
            // that's where the real one looks for the files it pulls in.
            let beside = match worker.rsplit_once('/') {
                Some((within, _)) => format!("{within}/drift-worker.js"),
                None => "drift-worker.js".to_string(),
            };
            let module = background.get("type").and_then(Value::as_str) == Some("module");
            let script = if module { format!("import '/drift-shim.js';\nimport '/{worker}';\n") } else { format!("importScripts('/drift-shim.js', '/{worker}');\n") };
            std::fs::write(folder.join(&beside), script).map_err(failed)?;
            background.insert("service_worker".into(), json!(beside));
        }
        if let Some(Value::Array(scripts)) = background.get_mut("scripts") {
            scripts.insert(0, json!("drift-shim.js"));
        }
    }
    let sandboxed: Vec<String> = manifest
        .get("sandbox")
        .and_then(|sandbox| sandbox.get("pages"))
        .and_then(Value::as_array)
        .map(|pages| pages.iter().filter_map(Value::as_str).map(|page| page.trim_start_matches('/').to_string()).collect())
        .unwrap_or_default();
    std::fs::write(folder.join("manifest.json"), Value::Object(manifest).to_string()).map_err(failed)?;
    // The store's own record of the files, which no longer matches them.
    let _ = std::fs::remove_dir_all(folder.join("_metadata"));
    let mut pages = Vec::new();
    pages_in(folder, &mut pages);
    for path in pages {
        let inside = path.strip_prefix(folder).map(|inside| inside.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        // A sandboxed page can't use the extension's powers, so it has nothing to mend.
        if sandboxed.contains(&inside) {
            continue;
        }
        let Ok(mut page) = std::fs::read(&path) else { continue };
        let tag = b"<script src=\"/drift-shim.js\"></script>";
        let at = script_place(&page);
        page.splice(at..at, tag.iter().copied());
        std::fs::write(&path, page).map_err(failed)?;
    }
    Ok(())
}

/// Fetches the extension `id` from its store and leaves it, checked and ready to load, in
/// `into`. Runs on a worker thread.
fn fetch(id: &str, store: Store, address: Option<&str>, into: &Path) -> Result<()> {
    let address = address.map_or_else(|| store.address(id, "redirect"), str::to_string);
    let package = net::get(&address, PACKAGE_LIMIT)?;
    if package.is_empty() {
        return Err("The store has no package for this browser.".into());
    }
    let (key, archive) = open_package(&package, id)?;
    let _ = std::fs::remove_dir_all(into);
    std::fs::create_dir_all(into).map_err(|_| "The extension's folder couldn't be made.".to_string())?;
    let done = unpack(archive, into).and_then(|()| prepare(into, key));
    if done.is_err() {
        let _ = std::fs::remove_dir_all(into);
    }
    done
}

fn record_path(id: &str) -> PathBuf {
    folder().join(format!("{id}.json"))
}

fn record(id: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(record_path(id)).ok()?).ok()
}

fn write_record(id: &str, store: Store) {
    let _ = std::fs::write(record_path(id), json!({ "store": store.name(), "checked": now() }).to_string());
}

// ---------------------------------------------------------------------------------------------
// What the interface shows of an extension
// ---------------------------------------------------------------------------------------------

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
/// least 32 pixels, which stays sharp on a dense screen.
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

/// What the manifest says of an extension: its version, pop-up, settings page and picture.
fn details(id: &str) -> Option<Value> {
    let folder = folder().join(id);
    let manifest = read_manifest(&folder)?;
    let action = manifest.get("action").or_else(|| manifest.get("browser_action"));
    let page = |path: Option<&str>| path.map(|path| format!("chrome-extension://{id}/{}", path.trim_start_matches('/')));
    let keys = manifest
        .get("commands")
        .and_then(|commands| commands.get("_execute_action").or_else(|| commands.get("_execute_browser_action")))
        .and_then(|command| command.get("suggested_key"))
        .and_then(|key| key.get("windows").or_else(|| key.get("default")))
        .and_then(Value::as_str);
    Some(json!({
        "version": manifest.get("version").and_then(Value::as_str).unwrap_or(""),
        "about": worded(&folder, &manifest, manifest.get("description").and_then(Value::as_str).unwrap_or("")),
        "title": action.and_then(|action| action.get("default_title")).and_then(Value::as_str).map(|title| worded(&folder, &manifest, title)),
        "popup": page(action.and_then(|action| action.get("default_popup")).and_then(Value::as_str)),
        "options": page(manifest.get("options_ui").and_then(|options| options.get("page")).and_then(Value::as_str).or_else(|| manifest.get("options_page").and_then(Value::as_str))),
        "icon": icon(&folder, &manifest),
        "keys": keys,
        "store": record(id).and_then(|record| record.get("store").and_then(Value::as_str).map(str::to_string)),
    }))
}

// ---------------------------------------------------------------------------------------------
// The engine's side
// ---------------------------------------------------------------------------------------------

/// The browser profile every page shares, which is where extensions are installed.
fn profile() -> Option<ICoreWebView2Profile7> {
    let webview = app(|app| app.ui.as_ref().map(|ui| ui.webview.clone()))?;
    unsafe { webview.cast::<ICoreWebView2_13>().ok()?.Profile().ok()?.cast().ok() }
}

fn id_in(extension: &ICoreWebView2BrowserExtension) -> String {
    unsafe { text(|value| extension.Id(value)) }
}

/// An extension as the interface lists it. None for the helper and for the engine's own.
fn describe(extension: &ICoreWebView2BrowserExtension) -> Option<Value> {
    let id = id_in(extension);
    if id == HELPER {
        return None;
    }
    let mut described = details(&id)?;
    let fields = described.as_object_mut()?;
    unsafe {
        fields.insert("id".into(), json!(id));
        fields.insert("name".into(), json!(text(|value| extension.Name(value))));
        fields.insert("enabled".into(), json!(flag(|value| extension.IsEnabled(value))));
    }
    Some(described)
}

/// Every extension the profile holds, handed to `then`.
pub fn each(then: impl FnOnce(Vec<ICoreWebView2BrowserExtension>) + 'static) {
    let Some(profile) = profile() else { return then(Vec::new()) };
    each_in(&profile, then);
}

/// The same, for one profile.
pub fn each_in(profile: &ICoreWebView2Profile7, then: impl FnOnce(Vec<ICoreWebView2BrowserExtension>) + 'static) {
    let mut then = Some(then);
    let got = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |result, list| {
        let mut found = Vec::new();
        if let Some(list) = list.filter(|_| result.is_ok()) {
            unsafe {
                let mut count = 0u32;
                let _ = list.Count(&mut count);
                for index in 0..count {
                    if let Ok(extension) = list.GetValueAtIndex(index) {
                        found.push(extension);
                    }
                }
            }
        }
        if let Some(then) = then.take() {
            then(found);
        }
        Ok(())
    }));
    unsafe {
        if let Err(error) = profile.GetBrowserExtensions(&got) {
            log!("extensions: can't list: {error:?}");
        }
    }
}

/// The extensions installed, for the interface to list.
pub fn list(then: impl FnOnce(Value) + 'static) {
    // None of them runs in a private window.
    if crate::private::is() {
        return then(json!([]));
    }
    each(move |found| then(Value::Array(found.iter().filter_map(describe).collect())));
}

/// Tells the interface and Drift's own pages that the list has changed.
fn changed() {
    list(|extensions| bridge::tell_all(json!({ "e": "extensions", "list": extensions })));
}

/// Loads the unpacked extension in `folder`. The engine remembers it from then on.
fn load(folder: &Path, then: impl FnOnce(Result<ICoreWebView2BrowserExtension>) + 'static) {
    let Some(profile) = profile() else { return then(Err("The browser isn't ready.".into())) };
    let mut then = Some(then);
    let added = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |result, extension| {
        if let Some(then) = then.take() {
            match extension.filter(|_| result.is_ok()) {
                Some(extension) => then(Ok(extension)),
                None => {
                    log!("extensions: add failed: {result:?}");
                    then(Err("The browser wouldn't load the extension.".into()));
                }
            }
        }
        Ok(())
    }));
    unsafe {
        if let Err(error) = profile.AddBrowserExtension(PCWSTR(wide(&folder.to_string_lossy()).as_ptr()), &added) {
            log!("extensions: can't add: {error:?}");
        }
    }
}

/// Installs the extension `id` from its store. `then` hears how it went: the extension as the
/// interface lists it, or `{ error }`.
pub fn install(id: String, store: Store, then: impl FnOnce(Value) + 'static) {
    if !valid(&id) || id == HELPER {
        return then(json!({ "error": "That isn't an extension's address." }));
    }
    let place = folder().join(&id);
    // One that's installed is replaced in place, which keeps what it has stored.
    let fresh = folder().join(format!("{id}.fetching"));
    let then = app::Parcel::new(then);
    std::thread::spawn(move || {
        let fetched = fetch(&id, store, None, &fresh).and_then(|()| {
            let _ = std::fs::remove_dir_all(&place);
            std::fs::rename(&fresh, &place).map_err(|_| "The extension is in use. Close Drift and try again.".to_string())
        });
        from_worker(move || {
            let then = then.open();
            if let Err(error) = fetched {
                log!("extensions: install {id}: {error}");
                return then(json!({ "error": error }));
            }
            write_record(&id, store);
            tell_blocker();
            let now = stamp(&id);
            load(&place, move |loaded| {
                match loaded {
                    Ok(extension) => {
                        loaded_as("", &id, now);
                        want_off(&id, None);
                        then(describe(&extension).unwrap_or(Value::Null));
                        jars::restock(vec![id]);
                    }
                    Err(error) => {
                        // What the engine never took isn't kept, or it would be waited for at every start.
                        each(move |found| {
                            if !found.is_empty() && !found.iter().any(|extension| id_in(extension) == id) {
                                let _ = std::fs::remove_file(record_path(&id));
                                let _ = std::fs::remove_dir_all(folder().join(&id));
                            }
                        });
                        then(json!({ "error": error }));
                    }
                }
                changed();
            });
        });
    });
}

/// Turns an extension on or off, or with `None`, takes it out.
pub fn change(id: String, enable: Option<bool>, then: impl FnOnce(Value) + 'static) {
    each(move |found| {
        let Some(extension) = found.into_iter().find(|extension| id_in(extension) == id) else { return then(json!(false)) };
        let mut then = Some(then);
        unsafe {
            let _ = match enable {
                Some(on) => {
                    // One that's being loaded again is left as this says, not as it was.
                    if wanted_off(&id).is_some() {
                        want_off(&id, Some(!on));
                    }
                    let done = BrowserExtensionEnableCompletedHandler::create(Box::new(move |result| {
                        if let Some(then) = then.take() {
                            then(json!(result.is_ok()));
                        }
                        changed();
                        jars::restock(Vec::new());
                        Ok(())
                    }));
                    extension.Enable(on, &done)
                }
                None => {
                    let done = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |result| {
                        if result.is_ok() {
                            let _ = std::fs::remove_file(record_path(&id));
                            // If the engine still holds a file open, the folder goes at the next start.
                            let _ = std::fs::remove_dir_all(folder().join(&id));
                        }
                        if let Some(then) = then.take() {
                            then(json!(result.is_ok()));
                        }
                        changed();
                        jars::restock(Vec::new());
                        Ok(())
                    }));
                    extension.Remove(&done)
                }
            };
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Start-up, and updates
// ---------------------------------------------------------------------------------------------

/// Before the engine starts: puts updates fetched last time in place, and clears out what's left
/// of extensions that were removed.
pub fn tidy() {
    let Ok(entries) = std::fs::read_dir(folder()) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !path.is_dir() {
            continue;
        }
        if let Some(id) = name.strip_suffix(".update") {
            let place = folder().join(id);
            if record(id).is_some() && (!place.exists() || std::fs::remove_dir_all(&place).is_ok()) && std::fs::rename(&path, &place).is_ok() {
                log!("extensions: {id} updated");
            } else {
                let _ = std::fs::remove_dir_all(&path);
            }
        } else if name.ends_with(".fetching") || (valid(&name) && record(&name).is_none()) {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
    // Drift's own script in each may be from an older version of Drift.
    let shim = bridge::asset(&format!("{}helper/shim.js", bridge::SITE), false).map(|(_, shim)| shim);
    for entry in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
        let path = entry.path().join("drift-shim.js");
        if let (Some(shim), Ok(has)) = (&shim, std::fs::read(&path))
            && has != shim[..]
        {
            let _ = std::fs::write(&path, shim);
        }
    }
    // No page goes anywhere before those are loaded again, or the new version's scripts would run in it
    // with the old version's worker behind them.
    if !outdated("").is_empty() {
        jars::hold();
    }
}

/// Where it's noted what each jar's extensions were last loaded as.
fn loaded_path() -> PathBuf {
    folder().join("loaded.json")
}

/// What an extension's files would be loaded as now. It changes with the extension's own version and
/// with Drift's script in it. None for one that Drift didn't unpack.
pub fn stamp(id: &str) -> Option<String> {
    let place = folder().join(id);
    let (manifest, shim) = (std::fs::read(place.join("manifest.json")).ok()?, std::fs::read(place.join("drift-shim.js")).ok()?);
    Some(sha256(&[&manifest, &shim])?[..8].iter().map(|byte| format!("{byte:02x}")).collect())
}

fn notes() -> Map<String, Value> {
    std::fs::read(loaded_path()).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// Written beside and then put in place, so that there's never half a file.
fn note(noted: Map<String, Value>) {
    let beside = loaded_path().with_extension("new");
    if std::fs::write(&beside, Value::Object(noted).to_string()).is_ok() {
        let _ = std::fs::rename(beside, loaded_path());
    }
}

/// Of the extensions there are, those that `noted` doesn't say were loaded in a jar as they are now.
fn stale(noted: &Map<String, Value>, jar: &str, there: Vec<(String, String)>) -> Vec<String> {
    there.into_iter().filter(|(id, now)| noted.get(jar).and_then(|jar| jar.get(id)).and_then(Value::as_str) != Some(now)).map(|(id, _)| id).collect()
}

/// The extensions a jar has to load again because their files have changed since it did: an update was
/// put in place, or Drift's script in them is another. The engine goes on running the copy it kept of
/// an extension's worker, whatever the files say, with the new version's scripts in the pages.
pub fn outdated(jar: &str) -> Vec<String> {
    let there = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().to_string());
    stale(&notes(), jar, there.filter(|id| valid(id)).filter_map(|id| stamp(&id).map(|now| (id, now))).collect())
}

/// Notes that a jar has loaded an extension as `stamp`. Only said once it has, so that one that couldn't
/// be loaded is tried again the next time.
pub fn loaded_as(jar: &str, id: &str, stamp: Option<String>) {
    let Some(stamp) = stamp else { return };
    let mut noted = notes();
    let jar = noted.entry(jar.to_string()).or_insert_with(|| json!({}));
    // Before 1.14.1 there was one note for all of a jar's.
    if !jar.is_object() {
        *jar = json!({});
    }
    jar[id] = json!(stamp);
    note(noted);
}

/// While an extension is loaded again, which turns it on: whether it's to be off after. Kept with the
/// notes, so that it's still known if Drift stops before that's done.
fn wanted_off(id: &str) -> Option<bool> {
    notes().get("off")?.get(id)?.as_bool()
}

fn want_off(id: &str, off: Option<bool>) {
    let mut noted = notes();
    let mut all = noted.get("off").and_then(Value::as_object).cloned().unwrap_or_default();
    match off {
        Some(off) => all.insert(id.to_string(), json!(off)),
        None => all.remove(id),
    };
    noted.insert("off".into(), Value::Object(all));
    note(noted);
}

/// Writes down, where the blocker's own script looks, whether cookie banners are to be hidden.
/// True if that's news. Done once the settings have been read and before the engine starts, too.
pub fn tell_blocker() -> bool {
    let place = folder().join(BLOCKER);
    if !place.is_dir() {
        return false;
    }
    let hide = app(|app| app.settings.get("hideCookies").and_then(Value::as_bool)).unwrap_or(true);
    let said = json!({ "hideCookies": hide }).to_string();
    let path = place.join("drift.json");
    std::fs::read(&path).ok().as_deref() != Some(said.as_bytes()) && std::fs::write(&path, said).is_ok()
}

/// The settings have changed.
pub fn settled() {
    if !crate::private::is() && tell_blocker() {
        let message = json!({ "drift": "settings", "to": BLOCKER });
        say(&message);
        for bridge in jars::bridges() {
            post(&bridge, &message);
        }
    }
}

/// Loads an extension of the shared jar again from its files, and leaves it off if it was. What it has
/// stored stays. `last` is let go of when that's done, however it went.
fn load_again(extension: &ICoreWebView2BrowserExtension, last: Rc<jars::Last>) {
    let id = id_in(extension);
    let off = wanted_off(&id).unwrap_or_else(|| unsafe { !flag(|value| extension.IsEnabled(value)) });
    want_off(&id, Some(off));
    let now = stamp(&id);
    load(&folder().join(&id), move |loaded| {
        log!("extensions: {id} loaded again, its files are new: {}", loaded.is_ok());
        let Ok(extension) = loaded else { return };
        // Asked again, as it may have been turned on or off meanwhile.
        if !wanted_off(&id).unwrap_or(off) {
            loaded_as("", &id, now);
            want_off(&id, None);
            return changed();
        }
        // Loading one turns it on.
        let done = BrowserExtensionEnableCompletedHandler::create(Box::new(move |result| {
            let _ = &last;
            if result.is_ok() {
                loaded_as("", &id, now.clone());
                want_off(&id, None);
            }
            changed();
            Ok(())
        }));
        unsafe {
            let _ = extension.Enable(false, &done);
        }
    });
}

/// Once the interface exists: loads Drift's helper extension if it isn't there or has changed,
/// starts its page, and looks for updates in a while.
pub fn start() {
    // Pages aren't kept waiting for long, whatever becomes of the extensions.
    app::after(HOLD_LIMIT, || {
        if jars::release() {
            log!("extensions: still being loaded again after {HOLD_LIMIT} ms, pages go on without");
        }
    });
    let place = folder().join("helper");
    let _ = std::fs::create_dir_all(&place);
    let mut stale = false;
    for name in ["manifest.json", "bridge.html", "bridge.js"] {
        let Some((_, content)) = bridge::asset(&format!("{}helper/{name}", bridge::SITE), false) else { continue };
        let path = place.join(name);
        if std::fs::read(&path).ok().as_deref() != Some(&content[..]) {
            stale = true;
            let _ = std::fs::write(&path, &content);
        }
    }
    each(move |found| {
        let open_bridge = || view::create(Target::Page(BRIDGE.to_string()), Some(format!("chrome-extension://{HELPER}/bridge.html")), None);
        if stale || !found.iter().any(|extension| id_in(extension) == HELPER) {
            load(&place, move |loaded| {
                if loaded.is_ok() {
                    open_bridge();
                }
            });
        } else {
            open_bridge();
        }
        let outdated = outdated("");
        let any = !outdated.is_empty();
        let last = jars::Last::new(move || {
            // The other jars didn't wait for it, and may have taken one for on that is off.
            if !jars::release() && any {
                jars::restock(Vec::new());
            }
        });
        for extension in found.iter().filter(|extension| outdated.contains(&id_in(extension))) {
            load_again(extension, last.clone());
        }
        let installed: Vec<String> = found.iter().map(id_in).collect();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(45));
            for id in installed {
                update(&id);
            }
        });
    });
}

/// Compares two versions, each numbers with dots between.
pub fn newer(offered: &str, have: &str) -> bool {
    let parts = |version: &str| version.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(offered) > parts(have)
}

/// One attribute's value out of a piece of XML.
fn attribute<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let start = xml.find(&format!(" {name}=\""))? + name.len() + 3;
    xml[start..].split('"').next()
}

/// Asks the store whether `id` has a newer version, and if so fetches it to be put in place the
/// next time Drift starts. At most once a day. Runs on a worker thread.
fn update(id: &str) {
    let Some(record) = record(id) else { return };
    if now().saturating_sub(record.get("checked").and_then(Value::as_u64).unwrap_or(0)) < 24 * 60 * 60 {
        return;
    }
    let store = Store::named(record.get("store").and_then(Value::as_str).unwrap_or(""));
    let Some(have) = read_manifest(&folder().join(id)).and_then(|manifest| manifest.get("version").and_then(Value::as_str).map(str::to_string)) else { return };
    let Ok(answer) = net::get(&store.address(id, "updatecheck"), 1024 * 1024) else { return };
    write_record(id, store);
    let answer = String::from_utf8_lossy(&answer);
    let Some(check) = answer.find("<updatecheck").map(|start| &answer[start..]) else { return };
    let check = check.split('>').next().unwrap_or("");
    let (Some(offered), Some(address)) = (attribute(check, "version"), attribute(check, "codebase")) else { return };
    if !newer(offered, &have) || !address.starts_with("https://") {
        return;
    }
    let address = address.replace("&amp;", "&");
    match fetch(id, store, Some(&address), &folder().join(format!("{id}.update"))) {
        Ok(()) => log!("extensions: {id} {offered} fetched, for the next start"),
        Err(error) => log!("extensions: update of {id} failed: {error}"),
    }
}

// ---------------------------------------------------------------------------------------------
// The page in front, and pop-ups
// ---------------------------------------------------------------------------------------------

/// Tells the helper which page is in front, and which views aren't pages at all.
pub fn tell_front() {
    let (bridge, front, hidden) = app(|app| {
        let bridge = app.bridge_ready.then(|| app.views.get(BRIDGE).map(|view| view.webview.clone())).flatten();
        let front = app.front.as_ref().and_then(|id| app.views.get(id)).map(|view| view.engine_id.clone()).filter(|id| !id.is_empty());
        let unseen = app.views.iter().filter(|(id, _)| id.starts_with('~')).map(|(_, view)| view);
        let hidden: Vec<String> = unseen.chain(app.ui.as_ref()).map(|view| view.engine_id.clone()).filter(|id| !id.is_empty()).collect();
        (bridge, front, hidden)
    });
    let hidden: Vec<String> = hidden.into_iter().chain(view::emptied()).collect();
    let message = json!({ "drift": "front", "front": front, "hidden": hidden }).to_string();
    for bridge in bridge.into_iter().chain(jars::bridges()) {
        unsafe {
            let _ = bridge.PostWebMessageAsJson(PCWSTR(wide(&message).as_ptr()));
        }
    }
}

/// Says something to the helper's page, if it's listening.
pub fn say(message: &Value) {
    let bridge = app(|app| app.bridge_ready.then(|| app.views.get(BRIDGE).map(|view| view.webview.clone())).flatten());
    if let Some(bridge) = bridge {
        post(&bridge, message);
    }
}

fn post(bridge: &ICoreWebView2, message: &Value) {
    unsafe {
        let _ = bridge.PostWebMessageAsJson(PCWSTR(wide(&message.to_string()).as_ptr()));
    }
}

/// Answers one of the helper's pages about a tab it asked for.
fn answer_open(bridge: &str, n: u64, target: Option<&str>) {
    if let Some(bridge) = app(|app| app.views.get(bridge).map(|view| view.webview.clone())) {
        post(&bridge, &json!({ "drift": "opened", "n": n, "opened": target.is_some(), "target": target }));
    }
}

/// An extension wants a tab. The interface makes it, and says which one it is with `opened`.
fn open(bridge: &str, message: &Value) {
    let word = |name: &str| message.get(name).and_then(Value::as_str).unwrap_or("");
    let is = |name: &str| message.get(name).and_then(Value::as_bool).unwrap_or(false);
    let (n, url) = (message.get("n").and_then(Value::as_u64).unwrap_or(0), word("url"));
    // Anything else is left to the engine, which has its own rules for what an extension may open.
    if !["https://", "http://", "chrome-extension://"].iter().any(|start| url.starts_with(start)) && url != "about:blank" {
        return answer_open(bridge, n, None);
    }
    emit(json!({ "e": "ext.open", "from": bridge, "n": n, "url": url, "jar": jars::plain(&jars::of(bridge)), "behind": is("behind"), "again": is("again") }));
}

thread_local! {
    /// The tabs extensions have been given whose pages the engine hasn't named yet: the helper's
    /// page that asked, its number for it, and the tab.
    static OPENED: std::cell::RefCell<Vec<(String, u64, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The tab an extension asked for is there, or will be in a moment.
pub fn opened(bridge: &str, n: u64, id: &str) {
    OPENED.with_borrow_mut(|opened| {
        // Those the helper has given up on.
        if opened.len() > 20 {
            opened.remove(0);
        }
        opened.push((bridge.to_string(), n, id.to_string()));
    });
    named();
}

/// Tells the helper about the tabs whose pages the engine has named by now.
pub fn named() {
    let waiting = OPENED.take();
    let (there, rest): (Vec<_>, Vec<_>) = waiting.into_iter().map(|each| (app(|app| app.views.get(&each.2).map(|view| view.engine_id.clone())).filter(|name| !name.is_empty()), each)).partition(|(name, _)| name.is_some());
    OPENED.with_borrow_mut(|opened| opened.extend(rest.into_iter().map(|(_, each)| each)));
    for (name, (bridge, n, _)) in there {
        answer_open(&bridge, n, name.as_deref());
    }
}

/// The interface says which page is in front.
pub fn set_front(id: Option<String>) {
    if app(|app| std::mem::replace(&mut app.front, id.clone()) != id) {
        tell_front();
    }
}

/// Something one of Drift's unseen views said: the helper's page, or a pop-up.
pub fn heard(view: &str, message: &Value) {
    match message.get("drift").and_then(Value::as_str) {
        Some("bridge") if view == BRIDGE => {
            app(|app| app.bridge_ready = true);
            tell_front();
            crate::leave::ask();
        }
        Some("bridge") if view.starts_with(BRIDGE) => jars::bridge_up(view),
        Some("open") if view.starts_with(BRIDGE) => open(view, message),
        Some("cleared") if view == BRIDGE => crate::leave::answered(message.get("ok").and_then(Value::as_bool).unwrap_or(false)),
        Some("size") if !view.starts_with(BRIDGE) => {
            let size = |name: &str| message.get(name).and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, 4000.0);
            emit(json!({ "e": "popup", "id": view, "w": size("w"), "h": size("h") }));
        }
        Some("language") if view == BRIDGE => crate::page::language_heard(message),
        _ => {}
    }
}

/// Opens an extension's pop-up in a view of its own, which the interface then places. Answers
/// with the view's name, or null when the extension has no pop-up.
pub fn popup(id: &str, then: impl FnOnce(Value)) {
    close_popup();
    let Some(address) = details(id).and_then(|details| details.get("popup").and_then(Value::as_str).map(str::to_string)) else { return then(Value::Null) };
    let name = app(|app| {
        app.next_id += 1;
        let name = format!("~popup{}", app.next_id);
        app.popup = Some(name.clone());
        name
    });
    // The pop-up of the extension as the page in front has it, with that page's sign-ins.
    let jar = app(|app| app.front.clone()).map(|front| jars::of(&front)).unwrap_or_default();
    let made = name.clone();
    jars::helped(&jar.clone(), move || {
        // Put away again before it was made.
        if app(|app| app.popup.as_ref() == Some(&made)) {
            jars::put(&made, &jar);
            view::create(Target::Page(made), Some(address), None);
        }
    });
    then(json!(name));
}

pub fn close_popup() {
    if let Some(open) = app(|app| app.popup.take()) {
        view::close(&open);
        tell_front();
    }
}

/// Run in a pop-up before its own scripts: tells Drift how large the pop-up wants to be, which
/// is as large as its content, as in any browser.
pub const POPUP_SCRIPT: &str = r#"(() => {
  if (window.top !== window || !window.chrome?.webview) return;
  const port = window.chrome.webview;
  let last = '';
  const measure = () => {
    const root = document.documentElement;
    if (!root) return;
    // A page that doesn't say how large it is takes the size of what's in it.
    try {
      const set = root.computedStyleMap();
      if (!root.dataset.drift) {
        root.dataset.drift = '1';
        if (String(set.get('width')) === 'auto') root.style.width = 'max-content';
        if (String(set.get('height')) === 'auto') root.style.height = 'max-content';
      }
    } catch {}
    const box = root.getBoundingClientRect();
    const size = { drift: 'size', w: Math.ceil(box.width), h: Math.ceil(box.height) };
    const text = size.w + 'x' + size.h;
    if (text === last || !size.w || !size.h) return;
    last = text;
    port.postMessage(size);
  };
  const watch = () => {
    measure();
    try {
      const observer = new ResizeObserver(measure);
      observer.observe(document.documentElement);
      if (document.body) observer.observe(document.body);
    } catch {}
  };
  document.addEventListener('DOMContentLoaded', watch);
  window.addEventListener('load', measure);
  for (const wait of [50, 150, 400, 1000, 2500]) setTimeout(measure, wait);
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_extension_whose_files_are_new_is_loaded_again() {
        let there = || vec![("one".to_string(), "v2".to_string()), ("two".to_string(), "v1".to_string())];
        let noted = |value: Value| value.as_object().cloned().unwrap();
        let up_to_date = noted(json!({ "": { "one": "v2", "two": "v1" }, "space-a": { "one": "v1", "two": "v1" } }));
        assert!(stale(&up_to_date, "", there()).is_empty());
        // Each jar for itself: another may not have been open since.
        assert_eq!(stale(&up_to_date, "space-a", there()), ["one"]);
        assert_eq!(stale(&up_to_date, "space-b", there()), ["one", "two"]);
        // As it was noted before 1.14.1.
        assert_eq!(stale(&noted(json!({ "": "0123456789abcdef" })), "", there()), ["one", "two"]);
    }
}
