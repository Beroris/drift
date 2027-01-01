//! What the interface asks of the host, and the files it's made of.
//!
//! The interface is a web page: it decides what tabs there are and where pages go. The host does
//! what a page can't: makes and places the WebView2s, keeps files, moves the window.

use crate::app::{self, Pane, Target, app, emit, later};
use crate::util::{self, wide};
use crate::{ext, import, jars, leave, lock, log, mini, private, secure, update, view};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::Duration;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, w};

/// Where Drift's own files are served from: a scheme of its own, answered from the files built
/// into the exe. Extensions can't reach into pages on it, as they could on https.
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

/// A keyboard shortcut of Drift's, pressed while a page had the keyboard: its name, and whether
/// the page should be kept from seeing the key.
pub fn shortcut(key: u16, ctrl: bool, shift: bool, alt: bool) -> Option<(String, bool)> {
    // Keys the owner has changed come before the ones below, which are what Drift begins with.
    if app(|app| app.recording || !app.taken.is_empty() || !app.freed.is_empty())
        && let Some(combo) = key_name(key, ctrl, shift, alt)
    {
        if app(|app| app.recording || app.taken.contains(&combo)) {
            return Some((combo, true));
        }
        if app(|app| app.freed.contains(&combo) && !app.keys.contains(&combo)) {
            return None;
        }
    }
    let key = VIRTUAL_KEY(key);
    let name = match key {
        VK_ESCAPE if !ctrl && !alt => return Some(("escape".to_string(), false)),
        VK_F11 if !ctrl && !alt => "f11",
        VK_F3 if !ctrl && !alt => "f3",
        VK_F6 if !ctrl && !alt => "f6",
        VK_TAB if ctrl && !alt => "tab",
        VK_OEM_COMMA if ctrl && !alt && !shift => ",",
        VK_LEFT if alt && ctrl => "left",
        VK_RIGHT if alt && ctrl => "right",
        VK_NEXT if ctrl && !alt => "pagedown",
        VK_PRIOR if ctrl && !alt => "pageup",
        VK_F4 if ctrl && !alt && !shift => "f4",
        VK_DELETE if ctrl && shift && !alt => "delete",
        _ => {
            let code = key.0;
            let letter = (0x41..=0x5a).contains(&code) || (0x30..=0x39).contains(&code);
            if !letter || !(ctrl || alt) {
                return None;
            }
            let combo = format!("{}{}{}{}", if ctrl { "ctrl+" } else { "" }, if alt { "alt+" } else { "" }, if shift { "shift+" } else { "" }, (code as u8 as char).to_ascii_lowercase());
            const OURS: &[&str] = &[
                "ctrl+t", "ctrl+w", "ctrl+shift+t", "ctrl+l", "alt+d", "ctrl+k", "ctrl+b", "ctrl+shift+c", "ctrl+h", "ctrl+j", "ctrl+d", "ctrl+shift+d", "ctrl+alt+c", "ctrl+alt+v", "ctrl+alt+h",
                "ctrl+alt+u", "ctrl+alt+e", "ctrl+alt+q", "ctrl+shift+a", "ctrl+1", "ctrl+2", "ctrl+3", "ctrl+4", "ctrl+5", "ctrl+6", "ctrl+7", "ctrl+8", "ctrl+9", "ctrl+n", "ctrl+shift+n",
                "ctrl+shift+b", "ctrl+shift+m", "ctrl+m", "ctrl+e", "ctrl+alt+shift+c", "ctrl+alt+g", "ctrl+alt+l", "ctrl+alt+o", "ctrl+alt+k",
                "alt+1", "alt+2", "alt+3", "alt+4", "alt+5", "alt+6", "alt+7", "alt+8", "alt+9",
                "ctrl+f", "ctrl+g", "ctrl+shift+g", "alt+p", "alt+shift+l", "ctrl+shift+s", "ctrl+shift+p",
            ];
            return (OURS.contains(&combo.as_str()) || app(|app| app.keys.contains(&combo))).then_some((combo, true));
        }
    };
    let combo = format!("{}{}{}{name}", if ctrl { "ctrl+" } else { "" }, if alt { "alt+" } else { "" }, if shift { "shift+" } else { "" });
    Some((combo, true))
}

/// Whether a key is one the owner has let go of. The engine has uses of its own for some, and
/// mustn't fall back on them: the key is the page's.
pub fn freed(key: u16, ctrl: bool, shift: bool, alt: bool) -> bool {
    app(|app| !app.freed.is_empty()) && key_name(key, ctrl, shift, alt).is_some_and(|combo| app(|app| app.freed.contains(&combo)))
}

/// What a key is called, with what's held: "ctrl+shift+x". The interface has the same names, in
/// `comboOf`. Only keys something could be given to have one: with Ctrl or Alt, or F1 and on, and
/// Esc, which stops the Shortcuts page waiting.
fn key_name(key: u16, ctrl: bool, shift: bool, alt: bool) -> Option<String> {
    let code = VIRTUAL_KEY(key);
    let name = match code {
        VK_ESCAPE => "escape".to_string(),
        VK_TAB => "tab".to_string(),
        VK_RETURN => "enter".to_string(),
        VK_SPACE => "space".to_string(),
        VK_BACK => "backspace".to_string(),
        VK_INSERT => "insert".to_string(),
        VK_DELETE => "delete".to_string(),
        VK_HOME => "home".to_string(),
        VK_END => "end".to_string(),
        VK_PRIOR => "pageup".to_string(),
        VK_NEXT => "pagedown".to_string(),
        VK_LEFT => "left".to_string(),
        VK_RIGHT => "right".to_string(),
        VK_UP => "up".to_string(),
        VK_DOWN => "down".to_string(),
        VK_ADD => "=".to_string(),
        VK_SUBTRACT => "-".to_string(),
        _ if (VK_F1.0..=VK_F24.0).contains(&key) => format!("f{}", key - VK_F1.0 + 1),
        _ if (0x30..=0x39).contains(&key) || (0x41..=0x5a).contains(&key) => (key as u8 as char).to_ascii_lowercase().to_string(),
        // Marks are where the keyboard's layout puts them. Those run from VK_OEM_1 to VK_OEM_102.
        _ if (VK_OEM_1.0..=VK_OEM_102.0).contains(&key) => char::from_u32(unsafe { MapVirtualKeyW(key as u32, MAPVK_VK_TO_CHAR) } & 0xffff).filter(|mark| !mark.is_control())?.to_lowercase().to_string(),
        _ => return None,
    };
    let alone = code == VK_ESCAPE || (VK_F1.0..=VK_F24.0).contains(&key);
    (ctrl || alt || alone).then(|| format!("{}{}{}{name}", if ctrl { "ctrl+" } else { "" }, if alt { "alt+" } else { "" }, if shift { "shift+" } else { "" }))
}

/// The sizes a page can be zoomed to, a step at a time, as the engine's own keys have them.
const ZOOMS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

fn store_path(key: &str) -> Option<PathBuf> {
    let plain = !key.is_empty() && key.len() <= 40 && key.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    plain.then(|| util::data_dir().join(format!("{key}.json")))
}

/// One of the files Drift keeps, as it is on disk.
pub fn stored(key: &str) -> Value {
    load(key)
}

fn load(key: &str) -> Value {
    if key == SESSION { store_path(key).map_or(Value::Null, |path| load_session(&path)) } else { store_path(key).and_then(|path| read(&path)).unwrap_or(Value::Null) }
}

/// What a file holds, or nothing if it isn't there or isn't whole. One that another program has
/// hold of, as a virus scanner may, is waited for a moment.
fn read(path: &Path) -> Option<Value> {
    for wait in [20, 60, 150, 0] {
        match std::fs::read(path) {
            Ok(content) => return serde_json::from_slice(&content).ok(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound || wait == 0 => return None,
            Err(_) => std::thread::sleep(Duration::from_millis(wait)),
        }
    }
    None
}

/// The tabs. They're kept twice: as they are, and as they were a few minutes earlier, in case the
/// PC loses power before Windows has put the newer file on the disk.
const SESSION: &str = "session";
/// How old the earlier copy gets before the next one is made.
const EARLIER: Duration = Duration::from_secs(5 * 60);

/// Whether what was read is a list of tabs that can be opened again.
fn is_session(value: &Value) -> bool {
    value.get("spaces").and_then(Value::as_array).is_some_and(|spaces| !spaces.is_empty())
}

fn load_session(path: &Path) -> Value {
    let value = read(path).filter(is_session).or_else(|| {
        let earlier = read(&earlier(path)).filter(is_session)?;
        log!("the tabs can't be read: using the earlier copy");
        Some(earlier)
    });
    CLOSED.set(value.as_ref().map_or(0, closed_in));
    value.unwrap_or(Value::Null)
}

fn earlier(path: &Path) -> PathBuf {
    path.with_file_name("session-earlier.json")
}

/// How many closed tabs a session remembers.
fn closed_in(value: &Value) -> usize {
    value.get("closed").and_then(Value::as_array).map_or(0, Vec::len)
}

/// Keeps `value`, the tabs as they're about to be written, as the earlier copy too, if the one
/// there is getting old. Or if closed tabs have been cleared from the list: what the owner has had
/// forgotten isn't to stay in a copy.
fn keep_earlier(path: &Path, value: &Value) {
    let earlier = earlier(path);
    let forgotten = closed_in(value) < CLOSED.replace(closed_in(value));
    let fresh = std::fs::metadata(&earlier).and_then(|about| about.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age < EARLIER);
    if (fresh && !forgotten) || !is_session(value) {
        return;
    }
    let beside = path.with_file_name("session-earlier.json.new");
    let copied = std::fs::File::create(&beside).and_then(|mut file| {
        std::io::Write::write_all(&mut file, value.to_string().as_bytes())?;
        // This one has to be on the disk itself.
        file.sync_all()
    });
    if let Err(error) = copied.and_then(|()| std::fs::rename(&beside, &earlier)) {
        log!("no earlier copy of the tabs: {error}");
        // Better none than one that remembers too much.
        if forgotten {
            let _ = std::fs::remove_file(&earlier);
        }
    }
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
    if key == SESSION {
        keep_earlier(&path, value);
    }
    let beside = path.with_extension("json.new");
    if let Err(error) = std::fs::write(&beside, value.to_string()) {
        return log!("{key} can't be written: {error}");
    }
    // Another program may have the old file open for a moment.
    for wait in [10, 40, 0] {
        match std::fs::rename(&beside, &path) {
            Ok(()) => return,
            Err(error) if wait == 0 => log!("{key} can't be replaced: {error}"),
            Err(_) => std::thread::sleep(Duration::from_millis(wait)),
        }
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

fn number(message: &Value, name: &str) -> i32 {
    message.get(name).and_then(Value::as_f64).unwrap_or(0.0).round() as i32
}

/// Tells one WebView2 something: the interface, or a page of Drift's own that's still showing.
fn post(to: &Target, message: &Value) {
    let id = match to {
        Target::Ui => return emit(message.clone()),
        Target::Page(id) => id,
    };
    let Some(webview) = view::webview(id) else { return };
    unsafe {
        // The tab may have gone somewhere else since it asked.
        if view::text(|value| webview.Source(value)).starts_with(SITE) {
            let _ = webview.PostWebMessageAsJson(PCWSTR(wide(&message.to_string()).as_ptr()));
        }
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

thread_local! {
    /// The interface has been told how things stand once already.
    static GREETED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many closed tabs the session on the disk remembers.
    static CLOSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Drift has been asked to close.
    static CLOSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether Drift is on its way out.
pub fn closing() -> bool {
    CLOSING.get()
}

/// What a page of Drift's own, in a tab, may ask for. The interface may ask for anything.
const FOR_PAGES: &[&str] = &["ext.list", "ext.install", "ext.enable", "ext.remove", "store.get", "ui", "about", "default.open", "theme.get", "data.clear", "folder.pick", "perm.list", "perm.reset", "lock.state", "language.list", "language.files", "language.forget", "secure.allow", "secure.back", "update.state", "update.check", "news.allowed", "news.settings", "sync.state", "sync.connect", "sync.now", "sync.off", "ai.state", "ai.forget", "ai.stop", "ai.downloads", "ai.from"];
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
    let answer = app::Parcel::new(answer);
    std::thread::spawn(move || {
        let ideas = crate::net::get(&address, 64 * 1024).ok().and_then(|body| serde_json::from_slice::<Value>(&body).ok()).and_then(|body| body.get(1).cloned()).unwrap_or_else(|| json!([]));
        app::from_worker(move || answer.open()(ideas));
    });
}

/// Does `work` on a worker thread, and hands what it comes to back to `answer` on this one.
fn elsewhere(work: impl FnOnce() -> Value + Send + 'static, answer: impl FnOnce(Value) + 'static) {
    let answer = app::Parcel::new(answer);
    std::thread::spawn(move || {
        let value = work();
        app::from_worker(move || answer.open()(value));
    });
}

/// Whether links open in Drift, and whether Windows would offer it: only an installed copy has
/// told Windows that it's a browser. Asks, and changes nothing.
fn default_state() -> Value {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::Win32::UI::Shell::{AL_EFFECTIVE, AT_URLPROTOCOL, ApplicationAssociationRegistration, IApplicationAssociationRegistration};
    unsafe {
        let mut path = [0u16; 1024];
        let mut size = size_of_val(&path) as u32;
        let known = RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Clients\\StartMenuInternet\\Drift\\shell\\open\\command"), None, RRF_RT_REG_SZ, None, Some(path.as_mut_ptr() as _), Some(&mut size)).is_ok();
        let command = String::from_utf16_lossy(&path[..(size as usize / 2).min(path.len())]).to_lowercase();
        let here = std::env::current_exe().map(|exe| exe.to_string_lossy().to_lowercase()).unwrap_or_default();
        let can = known && !here.is_empty() && command.contains(&here);
        let chosen = CoCreateInstance::<_, IApplicationAssociationRegistration>(&ApplicationAssociationRegistration, None, CLSCTX_INPROC_SERVER).and_then(|asked| asked.QueryCurrentDefault(w!("https"), AT_URLPROTOCOL, AL_EFFECTIVE)).ok();
        let name = chosen.map(|name| {
            let text = name.to_string().unwrap_or_default();
            CoTaskMemFree(Some(name.0 as _));
            text
        });
        json!({ "can": can, "is": can && name.as_deref() == Some("DriftHTML") })
    }
}

/// Puts text on the clipboard. The interface can't do it itself while a page has the keyboard:
/// the engine lets only the focused document write there.
fn copy_text(hwnd: HWND, text: &str) -> bool {
    const CF_UNICODETEXT: u32 = 13;
    let bytes: Vec<u8> = wide(text).iter().flat_map(|unit| unit.to_le_bytes()).collect();
    put_on_clipboard(hwnd, &[(CF_UNICODETEXT, &bytes)])
}

/// Replaces what's on the clipboard with one thing, in each of the formats given. True if any of
/// them made it there.
pub fn put_on_clipboard(hwnd: HWND, formats: &[(u32, &[u8])]) -> bool {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    unsafe {
        // Another program may hold the clipboard for a moment.
        let mut open = false;
        for _ in 0..5 {
            if OpenClipboard(Some(hwnd)).is_ok() {
                open = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        if !open {
            return false;
        }
        let mut any = false;
        if EmptyClipboard().is_ok() {
            for (format, bytes) in formats {
                let Ok(block) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { continue };
                let mut done = false;
                let to = GlobalLock(block) as *mut u8;
                if !to.is_null() {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
                    let _ = GlobalUnlock(block);
                    // Once it's handed over, the clipboard owns the block.
                    done = SetClipboardData(*format, Some(HANDLE(block.0))).is_ok();
                }
                if !done {
                    let _ = GlobalFree(Some(block));
                }
                any |= done;
            }
        }
        let _ = CloseClipboard();
        any
    }
}

/// Asks for a folder, in Windows' own dialog. None if it was shut without one being chosen.
fn pick_folder(hwnd: HWND) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        dialog.Show(Some(hwnd)).ok()?;
        let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let folder = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as _));
        folder
    }
}

/// What a website can be allowed or refused, by the names the settings page shows.
const PERMISSIONS: &[(COREWEBVIEW2_PERMISSION_KIND, &str)] = &[
    (COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, "Microphone"),
    (COREWEBVIEW2_PERMISSION_KIND_CAMERA, "Camera"),
    (COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION, "Location"),
    (COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, "Notifications"),
    (COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS, "Motion sensors"),
    (COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ, "Clipboard"),
    (COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS, "Automatic downloads"),
    (COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE, "File editing"),
    (COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY, "Autoplay"),
    (COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS, "Fonts on this PC"),
    (COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES, "MIDI devices"),
    (COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT, "Window placement"),
];

/// Lists what websites have been allowed or refused: `[{ kind, name, origin, allowed }]`.
/// They're those of whoever asks: a page in a workspace with sign-ins of its own has its own.
fn permissions(from: &Target, answer: impl FnOnce(Value) + 'static) {
    let Some(profile) = jars::profile::<ICoreWebView2Profile4>(from) else { return answer(json!([])) };
    let listed = webview2_com::GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(move |result, list| {
        let mut found = Vec::new();
        if let Some(list) = list.filter(|_| result.is_ok()) {
            unsafe {
                let mut count = 0u32;
                let _ = list.Count(&mut count);
                for index in 0..count {
                    let Ok(each) = list.GetValueAtIndex(index) else { continue };
                    let (mut kind, mut state) = (COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION, COREWEBVIEW2_PERMISSION_STATE_DEFAULT);
                    let _ = each.PermissionKind(&mut kind);
                    let _ = each.PermissionState(&mut state);
                    let name = PERMISSIONS.iter().find(|(known, _)| *known == kind).map_or("Other", |(_, name)| name);
                    found.push(json!({ "kind": kind.0, "name": name, "origin": view::text(|value| each.PermissionOrigin(value)), "allowed": state == COREWEBVIEW2_PERMISSION_STATE_ALLOW }));
                }
            }
        }
        answer(Value::Array(found));
        Ok(())
    }));
    unsafe {
        let _ = profile.GetNonDefaultPermissionSettings(&listed);
    }
}

/// Clears what the engine has kept: `kinds` names what, `since` is how many seconds back, 0 for
/// everything. Answers true once it's done, in every workspace's sign-ins.
pub fn clear_data(message: &Value, answer: impl FnOnce(Value) + 'static) {
    let Some(profile) = view::profile::<ICoreWebView2Profile2>() else { return answer(json!(false)) };
    let mut kinds = 0;
    for kind in message.get("kinds").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        kinds |= match kind {
            "history" => COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY.0,
            "cookies" => COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0,
            "cache" => COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0,
            "downloads" => COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY.0,
            "autofill" => COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE.0,
            "permissions" => COREWEBVIEW2_BROWSING_DATA_KINDS_SETTINGS.0,
            _ => 0,
        };
    }
    if kinds == 0 {
        return answer(json!(false));
    }
    // The earlier copy of the tabs names ones closed since.
    if kinds & COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY.0 != 0 {
        discard("session-earlier");
    }
    let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(kinds);
    let since = message.get("since").and_then(Value::as_f64).unwrap_or(0.0);
    clear_one(&profile, kinds, since, move |cleared| {
        let each = std::rc::Rc::new(move |profile: &ICoreWebView2Profile, done: Box<dyn FnOnce(bool)>| match profile.cast::<ICoreWebView2Profile2>() {
            Ok(profile) => clear_one(&profile, kinds, since, done),
            Err(_) => done(false),
        });
        jars::everywhere(each, Box::new(move |rest| answer(json!(cleared && rest))));
    });
}

/// Clears what sites have kept in every workspace that has sign-ins of its own, and in none of
/// the ones that share theirs.
pub fn clear_sites_apart(done: impl FnOnce(bool) + 'static) {
    let each = std::rc::Rc::new(move |profile: &ICoreWebView2Profile, done: Box<dyn FnOnce(bool)>| match profile.cast::<ICoreWebView2Profile2>() {
        Ok(profile) => clear_one(&profile, COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE, 0.0, done),
        Err(_) => done(false),
    });
    jars::everywhere(each, Box::new(done));
}

fn clear_one(profile: &ICoreWebView2Profile2, kinds: COREWEBVIEW2_BROWSING_DATA_KINDS, since: f64, done: impl FnOnce(bool) + 'static) {
    // Whoever was signed in may not be any more.
    crate::outlook::forget_all();
    let done = webview2_com::ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
        done(result.is_ok());
        Ok(())
    }));
    unsafe {
        let asked = if since > 0.0 {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_secs_f64()).unwrap_or(0.0);
            profile.ClearBrowsingDataInTimeRange(kinds, now - since, now + 60.0, &done)
        } else {
            profile.ClearBrowsingData(kinds, &done)
        };
        if let Err(error) = asked {
            log!("clearing failed: {error:?}");
        }
    }
}

/// Watches for the Ctrl key coming up, which ends a walk through the tabs with Ctrl+Tab. The key
/// may be let go of over a page, over the interface or in another window, so it's looked at
/// rather than listened for.
extern "system" fn ctrl_watch(hwnd: HWND, _: u32, timer: usize, _: u32) {
    unsafe {
        if GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 {
            return;
        }
        let _ = KillTimer(Some(hwnd), timer);
    }
    emit(json!({ "e": "key", "key": "ctrl-up" }));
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
    let hwnd = app(|app| app.hwnd);
    match name.as_str() {
        "ready" => {
            let waiting = app(|app| {
                app.ui_ready = true;
                std::mem::take(&mut app.outbox)
            });
            // The interface may be starting again in the middle of a run. It's told which pages are
            // here already, and the addresses Drift was started with aren't opened twice.
            let first = !GREETED.replace(true);
            let begin = move || {
                let own = |key: &str| if private::is() { Value::Null } else { load(key) };
                emit(json!({
                    "e": "init",
                    "version": env!("CARGO_PKG_VERSION"),
                    "dev": util::dev(),
                    "private": private::is(),
                    "session": own("session"),
                    "settings": load("settings"),
                    "systemDark": crate::system_dark(),
                    "open": if first { crate::startup_addresses() } else { Vec::new() },
                    "live": view::standings(),
                    "doubted": secure::doubtful(),
                    // A test run only shows the welcome when it's the welcome being tested, and a
                    // private window never does.
                    "welcome": !private::is() && (!util::quiet() || std::env::var_os("DRIFT_WELCOME").is_some()),
                }));
                app::report_window();
                mini::tell();
            };
            // What an earlier run was cut short of wiping goes before any tab loads.
            if first { leave::settle(begin) } else { begin() }
            let webview = app(|app| app.ui.as_ref().map(|ui| ui.webview.clone()));
            if let Some(webview) = webview {
                for text in waiting {
                    unsafe {
                        let _ = webview.PostWebMessageAsJson(PCWSTR(wide(&text).as_ptr()));
                    }
                }
            }
        }
        "layout" => {
            let truth = |pane: &Value, name: &str| pane.get(name).and_then(Value::as_bool).unwrap_or(false);
            let panes: Vec<Pane> = message
                .get("panes")
                .and_then(Value::as_array)
                .map(|panes| {
                    panes
                        .iter()
                        .map(|pane| {
                            let (x, y) = (number(pane, "x"), number(pane, "y"));
                            Pane { id: word(pane, "id").to_string(), rect: RECT { left: x, top: y, right: x + number(pane, "w"), bottom: y + number(pane, "h") }, round: number(pane, "r"), size: pane.get("sw").map(|_| (number(pane, "sw"), number(pane, "sh"))), fit: truth(pane, "fit"), fade: pane.get("fade").and_then(Value::as_f64).unwrap_or(1.0) as f32, under: truth(pane, "under") }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let covers: Vec<RECT> = message
                .get("covers")
                .and_then(Value::as_array)
                .map(|covers| {
                    covers
                        .iter()
                        .map(|cover| {
                            let (x, y) = (number(cover, "x"), number(cover, "y"));
                            RECT { left: x, top: y, right: x + number(cover, "w"), bottom: y + number(cover, "h") }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let overlay = message.get("overlay").and_then(Value::as_bool).unwrap_or(false);
            let named = |name: &str| message.get(name).and_then(Value::as_str).map(str::to_string);
            let (only, using) = (named("only"), named("using"));
            app(|app| {
                if let Some(area) = message.get("area").filter(|area| number(area, "w") > 0 && number(area, "h") > 0) {
                    let (x, y) = (number(area, "x"), number(area, "y"));
                    app.stage = RECT { left: x, top: y, right: x + number(area, "w"), bottom: y + number(area, "h") };
                }
                app.panes = panes;
                app.covers = covers;
                app.overlay = overlay;
                app.only = only;
                app.using = using;
            });
            app::arrange();
        }
        // The pages are where the last layout put them, on the screen itself.
        "layout.placed" => {
            if let Some(device) = app(|app| app.device.clone()) {
                unsafe {
                    let _ = device.WaitForCommitCompletion();
                }
            }
            answer(Value::Null);
        }
        "view.create" => {
            let address = message.get("url").and_then(Value::as_str).map(str::to_string);
            if !app(|app| app.views.contains_key(&id) || app.pending.contains_key(&id)) {
                let said = |name: &str| message.get(name).and_then(Value::as_bool).unwrap_or(false);
                crate::agents::coming(&id, said("chosen"), said("had"));
                jars::put(&id, word(&message, "jar"));
                view::create(Target::Page(id), address, None);
            } else {
                // It's here already, and won't load again to say how it stands.
                view::tell(&id);
            }
        }
        "view.close" => view::close(&id),
        // With `look`, the page is watched for a while first, and the answer waits for that.
        "view.unload" if message.get("look").and_then(Value::as_bool).unwrap_or(false) => crate::rest::unload(&id, move |gone| answer(json!(gone))),
        "view.sleep" => crate::rest::sleep(&id),
        // Closing a page that's been left alone, unless it turns out to be in use: answers
        // whether it was closed.
        "view.unload" => {
            let free = !crate::rest::busy(&id);
            if free {
                view::close(&id);
            }
            answer(json!(free));
        }
        "view.nav" => {
            let (page, address) = (id.clone(), word(&message, "url").to_string());
            view::ready(&id, move || view::navigate(&page, &address));
        }
        "view.back" if secure::back(&id) => {}
        "view.back" | "view.forward" | "view.reload" => {
            if let Some(webview) = view::webview(&id) {
                view::ready(&id, move || unsafe {
                    let _ = match name.as_str() {
                        "view.back" => webview.GoBack(),
                        "view.forward" => webview.GoForward(),
                        _ => webview.Reload(),
                    };
                });
            }
        }
        "view.stop" | "view.devtools" | "view.print" => {
            if let Some(webview) = view::webview(&id) {
                unsafe {
                    let _ = match name.as_str() {
                        "view.stop" => webview.Stop(),
                        "view.print" => webview.cast::<ICoreWebView2_16>().and_then(|webview| webview.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER)),
                        _ => webview.OpenDevToolsWindow(),
                    };
                }
            }
        }
        "view.mute" => {
            let on = message.get("on").and_then(Value::as_bool).unwrap_or(false);
            // One that's still being made is muted as soon as it's there, before it goes anywhere.
            app(|app| if on && app.pending.contains_key(&id) { app.silent.insert(id.clone()) } else { app.silent.remove(&id) });
            if let Some(webview) = view::webview(&id).and_then(|webview| webview.cast::<ICoreWebView2_8>().ok()) {
                unsafe {
                    let _ = webview.SetIsMuted(on);
                }
            }
        }
        "view.zoom" => {
            let controller = app(|app| app.views.get(&id).map(|view| view.controller.clone()));
            if let Some(controller) = controller {
                unsafe {
                    let factor = message.get("factor").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.25, 5.0);
                    let _ = controller.SetZoomFactor(factor);
                    emit(json!({ "e": "view", "id": id, "zoom": factor }));
                }
            }
            // Back to normal is back from a pinch too.
            if message.get("factor").and_then(Value::as_f64).unwrap_or(1.0) == 1.0 {
                crate::pinch::undo(&id);
            }
        }
        "view.zoom.step" => {
            let controller = app(|app| app.views.get(&id).map(|view| view.controller.clone()));
            if let Some(controller) = controller {
                unsafe {
                    let mut now = 1.0;
                    let _ = controller.ZoomFactor(&mut now);
                    let next = if number(&message, "by") > 0 { ZOOMS.iter().find(|step| **step > now + 0.01) } else { ZOOMS.iter().rev().find(|step| **step < now - 0.01) };
                    if let Some(next) = next {
                        let _ = controller.SetZoomFactor(*next);
                        emit(json!({ "e": "view", "id": id, "zoom": next }));
                    }
                }
            }
        }
        // The bar is the interface's: see ui/chrome/find.js.
        "view.find" => emit(json!({ "e": "find", "open": true, "words": word(&message, "words") })),
        "view.find.look" => {
            let on = |name: &str| message.get(name).and_then(Value::as_bool).unwrap_or(false);
            view::find(&id, message.get("n").and_then(Value::as_i64).unwrap_or(0), word(&message, "words"), on("exact"), on("whole"));
        }
        "view.find.step" => view::find_step(&id, message.get("on").and_then(Value::as_bool).unwrap_or(true)),
        "view.find.own" => view::find_own(&id),
        "view.find.stop" => view::find_stop(&id),
        // What's selected on a page, as long as it's a few words in a line.
        "view.selected" => {
            let code = "String(getSelection()).trim().slice(0, 201)".to_string();
            crate::page::run(&id, code, app::in_time(1000, Value::Null, move |found| {
                let few = found["value"].as_str().filter(|words| words.chars().count() <= 200 && !words.contains('\n'));
                answer(json!(few.unwrap_or("")));
            }));
        }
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
            let webview = app(|app| app.ui.as_ref().map(|ui| ui.webview.clone()));
            if let Some(webview) = webview {
                unsafe {
                    let _ = webview.OpenDevToolsWindow();
                }
            }
        }
        "win.min" => unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        },
        "win.max" => unsafe {
            let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
        },
        "win.close" => quit(),
        "win.fullscreen" => app::set_fullscreen(message.get("on").and_then(Value::as_bool).unwrap_or(false)),
        "win.menu" => unsafe {
            // The menu a title bar gives on a right click: restore, move, size, close.
            let menu = GetSystemMenu(hwnd, false);
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None);
            if chosen.0 != 0 {
                let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(chosen.0 as usize), LPARAM(0));
            }
        },
        "theme" => {
            app::set_dark(message.get("dark").and_then(Value::as_bool).unwrap_or(true));
            // Websites may be set to follow it.
            view::apply_profile();
        }
        "theme.get" => answer(json!(app(|app| app.dark))),
        "settings.apply" => {
            app(|app| app.settings = message.get("settings").cloned().unwrap_or(Value::Null));
            view::apply_everywhere();
            view::apply_keys();
            crate::away::check();
            leave::changed();
            crate::outlook::changed();
            ext::settled();
            crate::agents::settled(&app(|app| app.settings.clone()));
        }
        "link.under" => crate::links::under(&id, answer),
        "tabs.kept" => crate::links::keep(message.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()),
        "view.key" => view::keys_press(&id, word(&message, "key")),
        "view.volume" => view::set_volume(&id, message.get("level").and_then(Value::as_f64).unwrap_or(1.0), message.get("settled").and_then(Value::as_bool).unwrap_or(true)),
        "media.read" => crate::media::read(&id, &message, answer),
        "media.act" => crate::media::act(&id, &message, answer),
        "media.known" => crate::media::known(&message),
        "dl.pause" | "dl.resume" | "dl.cancel" | "dl.there" | "dl.open" | "dl.show" => crate::downloads::command(&name, &message, answer),
        "update.state" => answer(update::state()),
        "update.said" => update::said(),
        // Looks for a newer version: now, or with `due`, only if it's been a day.
        "update.check" => {
            if message.get("due").and_then(Value::as_bool).unwrap_or(false) && !update::due() {
                answer(update::state());
            } else {
                elsewhere(update::check, answer);
            }
        }
        "update.fetch" => elsewhere(update::fetch, answer),
        "update.install" => {
            app(|app| (app.update, app.restart) = (true, true));
            quit();
        }
        "import.sources" => elsewhere(import::sources, answer),
        "import.read" => elsewhere(move || import::read(&id), answer),
        "default.state" => answer(default_state()),
        "restart" => {
            app(|app| app.restart = true);
            quit();
        }
        "data.clear" => clear_data(&message, answer),
        "copy" => answer(json!(copy_text(hwnd, word(&message, "text")))),
        "folder.pick" => answer(pick_folder(hwnd).map_or(Value::Null, Value::String)),
        "perm.list" => permissions(from, answer),
        "perm.reset" => {
            let kind = COREWEBVIEW2_PERMISSION_KIND(number(&message, "kind"));
            let origin = wide(word(&message, "origin"));
            match jars::profile::<ICoreWebView2Profile4>(from) {
                Some(profile) => unsafe {
                    let done = webview2_com::SetPermissionStateCompletedHandler::create(Box::new(move |result| {
                        answer(json!(result.is_ok()));
                        Ok(())
                    }));
                    let _ = profile.SetPermissionState(kind, PCWSTR(origin.as_ptr()), COREWEBVIEW2_PERMISSION_STATE_DEFAULT, &done);
                },
                None => answer(json!(false)),
            }
        }
        "context.pick" => view::menu_done(number(&message, "serial") as u32, message.get("command").and_then(Value::as_i64).map(|command| command as i32)),
        "keys.watch" => unsafe {
            SetTimer(Some(hwnd), 2, 25, Some(ctrl_watch));
        },
        "store.set" => save(word(&message, "key"), message.get("value").unwrap_or(&Value::Null)),
        "store.drop" => discard(word(&message, "key")),
        "sync.known" => crate::sync::known(message.get("settings").unwrap_or(&Value::Null)),
        "sync.state" => answer(crate::sync::state()),
        "sync.connect" => {
            let (server, token) = (word(&message, "server").to_string(), word(&message, "token").to_string());
            // Sealing the token and writing it down is quick, but not the interface thread's to wait on.
            elsewhere(move || crate::sync::connect(&server, &token), answer);
        }
        "sync.now" => crate::sync::now_please(),
        "sync.off" => crate::sync::off(),
        "store.get" => {
            let key = word(&message, "key");
            // A private window knows the settings, and nothing of where the ordinary one has been.
            let kept = !private::is() || key == "settings";
            answer(if kept && (*from == Target::Ui || PAGE_STORES.contains(&key)) { load(key) } else { Value::Null });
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
        "default.open" => unsafe {
            // Windows only lets a person choose the default browser, in its own settings.
            windows::Win32::UI::Shell::ShellExecuteW(Some(hwnd), w!("open"), w!("ms-settings:defaultapps?registeredAppUser=Drift"), None, None, SW_SHOWNORMAL);
        },
        "about" => answer(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "system": util::system(),
            "engine": util::engine(),
            "started": app(|app| app.started.clone()),
            "downloads": util::downloads_dir().map(|folder| folder.to_string_lossy().into_owned()),
            // This host keeps settings in step with a sync server, when it's set up.
            "sync": !private::is(),
        })),
        "suggest" => suggest(word(&message, "url").chars().take(2000).collect(), answer),
        "live.ask" => crate::live::ask(&message, answer),
        "tell" => tell_all(message.get("message").cloned().unwrap_or(Value::Null)),
        "view.downloads" => {
            if let Some(webview) = view::webview(&id).and_then(|webview| webview.cast::<ICoreWebView2_9>().ok()) {
                unsafe {
                    let _ = webview.OpenDefaultDownloadDialog();
                }
            }
        }
        "page.run" => crate::page::run(&id, word(&message, "code").to_string(), answer),
        // AI tools: what the owner says about them, and what the interface knows of tabs.
        "ai.state" => crate::agents::told(),
        "ai.allow" => crate::agents::allow(number(&message, "client") as u64, message.get("yes").and_then(Value::as_bool).unwrap_or(false), message.get("remember").and_then(Value::as_bool).unwrap_or(false)),
        "ai.answer" => crate::agents::answer(number(&message, "request") as u64, message.get("tab").and_then(Value::as_str), message.get("at").and_then(Value::as_str).unwrap_or_default()),
        "ai.stop" => crate::agents::stop(number(&message, "client") as u64),
        "ai.unshare" => crate::agents::unshare(&id),
        "ai.forget" => crate::agents::forget(word(&message, "key")),
        "ai.gone" => crate::agents::closed(&id, message.get("kept").and_then(Value::as_bool).unwrap_or(false)),
        // Only from the Settings page: see [`may`]. The interface passes on what other pages say.
        "ai.downloads" if *from != Target::Ui => answer(crate::fetch::change(&message).err().map_or(Value::Null, Value::from)),
        "ai.from" => crate::fetch::answer(word(&message, "site"), word(&message, "from"), message.get("yes").and_then(Value::as_bool).unwrap_or(false)),
        // For tests: two fingers going sideways over a page, which nothing but a touchpad can do.
        "swipe.try" if util::dev() => {
            let number = |name: &str| message.get(name).and_then(Value::as_i64).unwrap_or(0) as i32;
            let sideways = message.get("down").and_then(Value::as_bool) != Some(true);
            let ctrl = message.get("ctrl").and_then(Value::as_bool) == Some(true);
            let pad = message.get("mouse").and_then(Value::as_bool) != Some(true);
            answer(json!(crate::app::turn_wheel(&id, sideways, number("turned"), ctrl, POINT { x: number("x"), y: number("y") }, pad)));
        }
        "grab.try" if util::dev() => answer(json!(crate::grab::tried(message.get("alt").and_then(Value::as_bool)))),
        "touchpad.said" => answer(json!(crate::touchpad::report(unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) } * 100 / 96))),
        "news.notify" => {
            if let Err(error) = crate::notify::show(word(&message, "key"), word(&message, "title"), word(&message, "body")) {
                crate::log!("notification: {error}");
            }
        }
        "news.allowed" => answer(json!(crate::notify::allowed())),
        "news.settings" => unsafe {
            windows::Win32::UI::Shell::ShellExecuteW(Some(hwnd), w!("open"), w!("ms-settings:notifications"), None, None, SW_SHOWNORMAL);
        },
        "news.seen" => crate::notify::seen(word(&message, "key")),
        "outlook.said" => answer(json!(crate::outlook::report())),
        "boosts.set" => crate::page::set_boosts(message.get("value").unwrap_or(&Value::Null)),
        "shot.take" => {
            let side = |name: &str| message.get("clip").and_then(|clip| clip.get(name)).and_then(Value::as_f64);
            let clip = side("w").filter(|w| *w > 0.0).zip(side("h").filter(|h| *h > 0.0)).map(|(w, h)| [side("x").unwrap_or(0.0), side("y").unwrap_or(0.0), w, h]);
            crate::page::shoot(&id, clip, message.get("scale").and_then(Value::as_f64).unwrap_or(1.0), message.get("quick").and_then(Value::as_bool) == Some(true), answer);
        }
        // With `wait`, the page is drawn out of sight for that long first: many put off what's on
        // them until they can be seen.
        "still" if message.get("wait").and_then(Value::as_u64).unwrap_or(0) > 0 => {
            let then = message.clone();
            let wait = then.get("wait").and_then(Value::as_u64).unwrap_or(0).min(10_000);
            crate::peek::hold(&id);
            app::after(wait, move || {
                crate::page::still(&id, then.get("w").and_then(Value::as_f64).unwrap_or(320.0), answer);
                crate::peek::release(&id);
            });
        }
        "still" => crate::page::still(&id, message.get("w").and_then(Value::as_f64).unwrap_or(320.0), answer),
        "view.cast" => crate::page::cast(&id, message.get("w").and_then(Value::as_i64).unwrap_or(320)),
        "view.cast.more" => crate::page::cast_more(&id),
        "view.cast.stop" => crate::page::cast_stop(&id),
        "shot.copy" => crate::page::copy_shot(hwnd, answer),
        "shot.save" => crate::page::save_shot(word(&message, "name"), answer),
        "shot.drop" => crate::page::forget_shot(),
        "language.list" => crate::page::catalogue(answer),
        "language.of" => crate::page::language_of(word(&message, "text"), answer),
        "language.fetch" => crate::page::fetch(&message, answer),
        "language.files" => answer(crate::page::language_files()),
        "language.forget" => {
            crate::page::forget_languages(message.get("hashes").unwrap_or(&Value::Null));
            answer(Value::Null);
        }
        "quit" => finish(hwnd),
        "private.open" => private::open(message.get("urls").and_then(Value::as_array).map(|urls| urls.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()),
        "main.open" => private::open_outside(word(&message, "url").to_string()),
        "win.front" => mini::front(),
        "secure.back" => {
            if let Target::Page(page) = from {
                secure::back(page);
            }
        }
        "secure.allow" => answer(json!(secure::allow(word(&message, "url")))),
        // Not for pages: only the person, through the interface, gets to say this.
        "secure.trust" => answer(json!(secure::trust(word(&message, "url")))),
        _ if name.starts_with("mini.") => answer(mini::command(&name, &id, &message)),
        "keys" => {
            let keys = message.get("list").and_then(Value::as_array).map(|keys| keys.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            app(|app| app.keys = keys);
        }
        // The keys the owner has changed: ones to take from a page, and ones to leave it.
        "keys.bound" => {
            let list = |name: &str| message.get(name).and_then(Value::as_array).map(|keys| keys.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>()).unwrap_or_default();
            let (taken, freed) = (list("take"), list("leave"));
            app(|app| (app.taken, app.freed) = (taken, freed));
        }
        "keys.record" => app(|app| app.recording = message.get("on").and_then(Value::as_bool).unwrap_or(false)),
        "front" => ext::set_front(message.get("id").and_then(Value::as_str).map(str::to_string)),
        "ext.list" => ext::list(answer),
        "ext.install" => ext::install(id, ext::Store::named(word(&message, "store")), answer),
        "ext.enable" => ext::change(id, Some(message.get("on").and_then(Value::as_bool).unwrap_or(true)), answer),
        "ext.remove" => ext::change(id, None, answer),
        "ext.popup" => ext::popup(&id, answer),
        "ext.popup.close" => ext::close_popup(),
        "ext.opened" => ext::opened(word(&message, "from"), message.get("n").and_then(Value::as_u64).unwrap_or(0), &id),
        "jar.remove" => jars::remove(word(&message, "jar").to_string(), answer),
        "lock.state" => lock::state(answer),
        "lock.set" => lock::set(word(&message, "pin").to_string(), answer),
        "lock.try" => lock::attempt(word(&message, "pin").to_string(), answer),
        "lock.hello" => lock::hello(word(&message, "why").to_string(), answer),
        "lock.clear" => lock::clear(),
        "lock.watch" => lock::watch(message.get("on").and_then(Value::as_bool).unwrap_or(false), message.get("minutes").and_then(Value::as_f64).unwrap_or(5.0)),
        "lock.shut" => lock::shut(),
        "log" => log!("ui: {}", word(&message, "text")),
        _ => {
            log!("unknown command {name}");
            // Whoever asked is waiting for an answer.
            answer(Value::Null);
        }
    }
}

/// Closes Drift. The interface is asked first, so it can write down its tabs; a timer closes the
/// window if it doesn't answer.
pub fn quit() {
    CLOSING.set(true);
    let (hwnd, ready) = app(|app| (app.hwnd, app.ui_ready));
    unsafe {
        if ready {
            emit(json!({ "e": "quit" }));
            SetTimer(Some(hwnd), 1, 800, Some(give_up));
        } else {
            finish(hwnd);
        }
    }
}

extern "system" fn give_up(hwnd: HWND, _: u32, _: usize, _: u32) {
    finish(hwnd);
}

/// Closes the window, and Drift with it, once what's to be wiped on the way out has been.
fn finish(hwnd: HWND) {
    CLOSING.set(true);
    unsafe {
        let _ = KillTimer(Some(hwnd), 1);
    }
    save_window(hwnd);
    // Every view goes with the window, so not from inside an answer of one of theirs: see `view::shut`.
    leave::finish(hwnd, move || {
        later(move || unsafe {
            let _ = DestroyWindow(hwnd);
        });
    });
}

/// Remembers where the window is, for next time.
fn save_window(hwnd: HWND) {
    unsafe {
        if app(|app| app.restore.is_some()) {
            return;
        }
        let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if GetWindowPlacement(hwnd, &mut placement).is_ok() {
            let at = placement.rcNormalPosition;
            save("window", &json!({ "x": at.left, "y": at.top, "w": at.right - at.left, "h": at.bottom - at.top, "maximised": IsZoomed(hwnd).as_bool() }));
        }
    }
}

/// Puts the window where it was last time, if that's still on a screen, and shows it.
pub fn show_window(hwnd: HWND) {
    let saved = load("window");
    unsafe {
        let (w, h) = (number(&saved, "w"), number(&saved, "h"));
        if w >= 300 && h >= 200 {
            let at = RECT { left: number(&saved, "x"), top: number(&saved, "y"), right: number(&saved, "x") + w, bottom: number(&saved, "y") + h };
            let placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, showCmd: SW_HIDE.0 as u32, rcNormalPosition: at, ..Default::default() };
            let _ = SetWindowPlacement(hwnd, &placement);
        } else {
            // First run: most of the screen, in the middle of it.
            let width = GetSystemMetrics(SM_CXSCREEN);
            let height = GetSystemMetrics(SM_CYSCREEN);
            let (w, h) = (width * 3 / 4, height * 4 / 5);
            let _ = SetWindowPos(hwnd, None, (width - w) / 2, (height - h) / 2, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        // A test run stays behind every other window and never takes the keyboard.
        if crate::util::quiet() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            crate::away::start(hwnd);
            return;
        }
        let maximised = saved.get("maximised").and_then(Value::as_bool).unwrap_or(false);
        let _ = ShowWindow(hwnd, if maximised { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        let _ = SetForegroundWindow(hwnd);
        crate::away::start(hwnd);
    }
}

/// Addresses handed over by another start of Drift (a link clicked elsewhere): open them, and
/// come to the front.
pub fn open_from_outside(text: &str) {
    let addresses: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    mini::front();
    emit(json!({ "e": "open", "urls": addresses }));
}

/// Something Drift can't run without is missing: say so, and stop.
pub fn fatal(text: &str) {
    let hwnd = app(|app| app.hwnd);
    unsafe {
        MessageBoxW(Some(hwnd), PCWSTR(wide(text).as_ptr()), w!("Drift"), MB_OK | MB_ICONERROR);
        let _ = DestroyWindow(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Report a problem" fills in the form's two version boxes, by their names, and nothing else.
    #[test]
    fn a_report_fills_in_two_versions() {
        let page = include_str!("../../../ui/pages/settings.html");
        let form = include_str!("../../../.github/ISSUE_TEMPLATE/problem.yml");
        let address = page.split_once("issues/new?").and_then(|(_, rest)| rest.split_once('`')).expect("the form's address").0;
        let names: Vec<&str> = address.split('&').filter_map(|part| part.split_once('=')).map(|(name, _)| name).collect();
        assert_eq!(names, ["template", "version", "system"]);
        for id in &names[1..] {
            assert!(form.lines().any(|line| line.trim() == format!("id: {id}")), "no {id} box");
        }
        assert!(util::system().starts_with("Windows 1") && util::system().contains("(build "));
    }

    /// The tabs come back from the earlier copy when the newer file is cut short, full of zeros or
    /// gone, and such a file never takes that copy's place.
    #[test]
    fn tabs_survive_a_broken_file() {
        let folder = std::env::temp_dir().join(format!("drift-session-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("session.json");
        let tabs = |name: &str, closed: usize| json!({ "v": 1, "spaces": [{ "id": name }], "closed": vec![json!({}); closed] });
        let write = |value: &Value| {
            keep_earlier(&path, value);
            std::fs::write(&path, value.to_string()).unwrap();
        };
        assert!(load_session(&path).is_null());
        write(&tabs("old", 1));
        // The copy is new, so it's left alone.
        write(&tabs("new", 2));
        assert_eq!(load_session(&path), tabs("new", 2));
        for broken in [&b"{\"v\":1,\"spa"[..], &[0u8; 400][..], b"", b"{}", b"null"] {
            std::fs::write(&path, broken).unwrap();
            assert_eq!(load_session(&path), tabs("old", 1));
        }
        // What isn't a list of tabs never takes the copy's place, however old it is.
        let age = || std::fs::File::options().write(true).open(earlier(&path)).unwrap().set_modified(std::time::SystemTime::now() - EARLIER * 2).unwrap();
        age();
        write(&json!({ "v": 1, "spaces": [] }));
        assert_eq!(load_session(&path), tabs("old", 1));
        write(&tabs("later", 3));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(load_session(&path), tabs("later", 3));
        // Closed tabs that are cleared go from the copy at once.
        write(&tabs("cleared", 0));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(load_session(&path), tabs("cleared", 0));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The names have to match the interface's (`comboOf` in ui/shared/actions.js), or a key
    /// given to something would never be taken from a page.
    #[test]
    fn keys_are_named_as_the_interface_names_them() {
        let name = |key: VIRTUAL_KEY, ctrl, shift, alt| key_name(key.0, ctrl, shift, alt);
        assert_eq!(name(VK_X, true, true, false).as_deref(), Some("ctrl+shift+x"));
        assert_eq!(name(VK_3, true, false, true).as_deref(), Some("ctrl+alt+3"));
        assert_eq!(name(VK_F8, false, false, false).as_deref(), Some("f8"));
        assert_eq!(name(VK_F12, false, true, false).as_deref(), Some("shift+f12"));
        assert_eq!(name(VK_NEXT, true, true, false).as_deref(), Some("ctrl+shift+pagedown"));
        assert_eq!(name(VK_LEFT, false, false, true).as_deref(), Some("alt+left"));
        assert_eq!(name(VK_OEM_COMMA, true, false, false).as_deref(), Some("ctrl+,"));
        assert_eq!(name(VK_OEM_PLUS, true, false, false).as_deref(), Some("ctrl+="));
        assert_eq!(name(VK_ESCAPE, false, false, false).as_deref(), Some("escape"));
        // Ordinary typing, and a Ctrl by itself, are nobody's shortcut.
        assert_eq!(name(VK_X, false, false, false), None);
        assert_eq!(name(VK_X, false, true, false), None);
        assert_eq!(name(VK_TAB, false, false, false), None);
        assert_eq!(name(VK_CONTROL, true, false, false), None);
    }
}
