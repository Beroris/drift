//! Bringing things over from another browser: Zen, Firefox, Chrome and Edge.
//!
//! Only reads, and only what's asked for: the other browser's files are copied to a folder of
//! Drift's own, read there, and the copies deleted. That way it works while the other browser is
//! running and nothing of its is ever changed. The files that hold saved passwords, cookies and
//! form details are never opened.
//!
//! What comes out is the same for every browser: essentials, workspaces with their pinned and
//! open tabs, history, the search engine, and which extensions there were. The interface decides
//! what to do with it.

use crate::{ext, log, util};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{PCSTR, w};

/// As much history as Drift keeps.
const MOST_VISITS: usize = 4000;
/// The largest file read whole, and the most a packed one may unpack to.
const FILE_LIMIT: u64 = 256 * 1024 * 1024;
/// A tab's picture is kept in the session file, so a large one is left behind.
const ICON_LIMIT: usize = 16 * 1024;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Zen,
    Firefox,
    Chromium,
}

struct Source {
    /// What the interface calls it by. Only ever looked up in the list, never used as a path.
    id: String,
    name: &'static str,
    profile: String,
    folder: PathBuf,
    kind: Kind,
    /// When it was last used, in ms.
    used: u64,
}

/// The roaming and local folders browsers keep their profiles under. `DRIFT_IMPORT_FROM` names a
/// folder holding `Roaming` and `Local` to read instead, and a test run reads nothing without it.
fn roots() -> Option<(PathBuf, PathBuf)> {
    if let Some(folder) = std::env::var_os("DRIFT_IMPORT_FROM") {
        let folder = PathBuf::from(folder);
        return Some((folder.join("Roaming"), folder.join("Local")));
    }
    if util::quiet() {
        return None;
    }
    Some((std::env::var_os("APPDATA")?.into(), std::env::var_os("LOCALAPPDATA")?.into()))
}

fn modified(path: &Path) -> u64 {
    std::fs::metadata(path).and_then(|about| about.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |since| since.as_millis() as u64)
}

/// The profiles `profiles.ini` lists, for Firefox and the browsers made from it.
fn mozilla(root: &Path, name: &'static str, kind: Kind, found: &mut Vec<Source>) {
    let Ok(text) = std::fs::read_to_string(root.join("profiles.ini")) else { return };
    let (mut section, mut profile, mut path, mut relative) = (String::new(), String::new(), String::new(), true);
    let mut add = |section: &str, profile: &str, path: &str, relative: bool| {
        if !section.starts_with("Profile") || path.is_empty() {
            return;
        }
        let folder = if relative { root.join(path) } else { PathBuf::from(path) };
        // One that has never been used has nothing to bring.
        let used = modified(&folder.join("places.sqlite")).max(modified(&folder.join("sessionstore-backups").join("recovery.jsonlz4")));
        if used > 0 {
            found.push(Source { id: format!("{name}/{path}"), name, profile: profile.to_string(), folder, kind, used });
        }
    };
    for line in text.lines().map(str::trim) {
        if let Some(next) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            add(&section, &profile, &path, relative);
            (section, profile, path, relative) = (next.to_string(), String::new(), String::new(), true);
        } else if let Some((key, value)) = line.split_once('=') {
            match key {
                "Name" => profile = value.to_string(),
                "Path" => path = value.to_string(),
                "IsRelative" => relative = value != "0",
                _ => {}
            }
        }
    }
    add(&section, &profile, &path, relative);
}

/// The profiles of Chrome, or a browser made from it.
fn chromium(root: &Path, name: &'static str, found: &mut Vec<Source>) {
    let names = read_json(&root.join("Local State")).and_then(|state| state.pointer("/profile/info_cache").cloned()).unwrap_or(Value::Null);
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let folder = entry.path();
        let history = folder.join("History");
        if !history.is_file() {
            continue;
        }
        let inside = entry.file_name().to_string_lossy().to_string();
        if inside == "System Profile" || inside == "Guest Profile" {
            continue;
        }
        let profile = names.get(&inside).and_then(|about| about.get("name")).and_then(Value::as_str).unwrap_or(&inside).to_string();
        found.push(Source { id: format!("{name}/{inside}"), name, profile, folder, kind: Kind::Chromium, used: modified(&history) });
    }
}

fn all() -> Vec<Source> {
    let mut found = Vec::new();
    let Some((roaming, local)) = roots() else { return found };
    mozilla(&roaming.join("zen"), "Zen", Kind::Zen, &mut found);
    mozilla(&roaming.join("Mozilla").join("Firefox"), "Firefox", Kind::Firefox, &mut found);
    chromium(&local.join("Google").join("Chrome").join("User Data"), "Chrome", &mut found);
    chromium(&local.join("Microsoft").join("Edge").join("User Data"), "Edge", &mut found);
    found.sort_by(|a, b| b.used.cmp(&a.used));
    found
}

/// The browsers found on this PC, the last used first. Looks at which files there are and what
/// the profiles are called, and nothing inside them.
pub fn sources() -> Value {
    Value::Array(all().iter().map(|source| json!({ "id": source.id, "name": source.name, "profile": source.profile, "used": source.used })).collect())
}

/// Reads what can be brought over from one of them. Runs on a worker thread.
pub fn read(id: &str) -> Value {
    let Some(source) = all().into_iter().find(|source| source.id == id) else { return json!({ "error": "That browser isn't here any more." }) };
    // What an earlier run was stopped in the middle of reading goes too.
    let copies = util::profile_dir().with_file_name("import");
    let _ = std::fs::remove_dir_all(&copies);
    let mut found = json!({ "name": source.name, "spaces": [], "essentials": [], "history": [], "extensions": [], "search": null });
    if let Some(fields) = found.as_object_mut() {
        match source.kind {
            Kind::Zen | Kind::Firefox => read_mozilla(&source, &copies, fields),
            Kind::Chromium => read_chromium(&source, &copies, fields),
        }
    }
    let _ = std::fs::remove_dir_all(&copies);
    found
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    (std::fs::metadata(path).ok()?.len() <= FILE_LIMIT).then(|| std::fs::read(path).ok())?
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&read_file(path)?).ok()
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or("")
}

fn list<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value.get(name).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn truth(value: &Value, name: &str) -> bool {
    value.get(name).and_then(Value::as_bool).unwrap_or(false)
}

// ---------------------------------------------------------------------------------------------
// Firefox's own file formats
// ---------------------------------------------------------------------------------------------

/// Unpacks an LZ4 block, which is how Firefox packs its JSON files.
fn lz4(mut from: &[u8], size: usize) -> Option<Vec<u8>> {
    fn byte(from: &mut &[u8]) -> Option<usize> {
        let (&first, rest) = from.split_first()?;
        *from = rest;
        Some(first as usize)
    }
    fn length(from: &mut &[u8], start: usize) -> Option<usize> {
        let mut total = start;
        if start == 15 {
            loop {
                let more = byte(from)?;
                total += more;
                if more != 255 {
                    break;
                }
            }
        }
        Some(total)
    }
    let mut out: Vec<u8> = Vec::with_capacity(size);
    while !from.is_empty() {
        let token = byte(&mut from)?;
        let plain = length(&mut from, token >> 4)?;
        let (literal, rest) = from.split_at_checked(plain)?;
        if out.len() + plain > size {
            return None;
        }
        out.extend_from_slice(literal);
        from = rest;
        // The last piece has nothing to repeat.
        if from.is_empty() {
            break;
        }
        let back = byte(&mut from)? | byte(&mut from)? << 8;
        let repeat = length(&mut from, token & 15)? + 4;
        let start = out.len().checked_sub(back).filter(|_| back > 0)?;
        if out.len() + repeat > size {
            return None;
        }
        // The repeat may run on into what it's writing.
        for index in start..start + repeat {
            out.push(out[index]);
        }
    }
    (out.len() == size).then_some(out)
}

/// A packed JSON file of Firefox's.
fn read_packed(path: &Path) -> Option<Value> {
    let bytes = read_file(path)?;
    let rest = bytes.strip_prefix(b"mozLz40\0")?;
    let (size, block) = rest.split_at_checked(4)?;
    let size = u32::from_le_bytes(size.try_into().ok()?);
    if u64::from(size) > FILE_LIMIT {
        return None;
    }
    serde_json::from_slice(&lz4(block, size as usize)?).ok()
}

/// Undoes `%20` and the like.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten().and_then(|digits| u8::from_str_radix(digits, 16).ok());
        out.push(hex.unwrap_or(bytes[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A tab's picture as an address Drift can show, or nothing.
fn picture(image: &str) -> String {
    // Firefox wraps some in an address of its own.
    let inner = image.strip_prefix("moz-remote-image://").and_then(|rest| rest.split_once("url=")).map(|(_, rest)| decoded(rest.split('&').next().unwrap_or("")));
    let image = inner.unwrap_or_else(|| image.to_string());
    let usable = image.starts_with("http") || image.starts_with("data:image/");
    if usable && image.len() <= ICON_LIMIT { image } else { String::new() }
}

/// Whether an address means anything outside the browser it's from.
fn portable(url: &str) -> bool {
    ["https://", "http://", "file:///"].iter().any(|start| url.starts_with(start))
}

/// A tab out of a session file: `{ url, title, icon, home, folder }`.
fn tab(tab: &Value, folders: &HashMap<&str, &Value>) -> Option<Value> {
    let entries = list(tab, "entries");
    let at = tab.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
    let entry = entries.get(at.wrapping_sub(1)).or(entries.last());
    let start = tab.pointer("/_zenPinnedInitialState/entry");
    let home = start.map(|start| text(start, "url")).filter(|url| portable(url));
    let url = entry.map(|entry| text(entry, "url")).filter(|url| portable(url)).or(home)?;
    let given = text(tab, "zenStaticLabel");
    let title = if given.is_empty() { entry.map_or("", |entry| text(entry, "title")) } else { given };
    // The folders it's in, the outermost first. A split view is a group too, but not a folder.
    let mut inside = Vec::new();
    let mut group = text(tab, "groupId");
    while let Some(folder) = folders.get(group).filter(|_| inside.len() < 16) {
        if !truth(folder, "splitViewGroup") {
            inside.insert(0, text(folder, "name"));
        }
        group = text(folder, "parentId");
    }
    let mut icon = picture(text(tab, "image"));
    if icon.is_empty() {
        icon = picture(tab.pointer("/_zenPinnedInitialState/image").and_then(Value::as_str).unwrap_or(""));
    }
    Some(json!({ "url": url, "title": title, "icon": icon, "home": home, "folder": inside }))
}

/// The tabs: Zen's workspaces from its own session file, anything else from Firefox's.
fn read_tabs(source: &Source, fields: &mut Map<String, Value>) {
    let backups = source.folder.join("sessionstore-backups");
    // Written while it runs, and when it has closed: whichever is newer.
    let mut sessions = [backups.join("recovery.jsonlz4"), source.folder.join("sessionstore.jsonlz4")];
    sessions.sort_by_key(|path| std::cmp::Reverse(modified(path)));
    let session = sessions.iter().find_map(|path| read_packed(path)).unwrap_or(Value::Null);
    let windows = list(&session, "windows");
    let mut open: Vec<&Value> = windows.iter().flat_map(|window| list(window, "tabs")).collect();

    let zen = (source.kind == Kind::Zen).then(|| {
        let kept = source.folder.join("zen-sessions-backup");
        [source.folder.join("zen-sessions.jsonlz4"), kept.join("clean.jsonlz4"), kept.join("recovery.baklz4")].iter().find_map(|path| read_packed(path).filter(|state| !list(state, "spaces").is_empty()))
    });
    let zen = zen.flatten().unwrap_or(Value::Null);
    let spaces = list(&zen, "spaces");
    if !spaces.is_empty() {
        // The pinned tabs come from Zen's file. It only has the open ones too when Zen is set to
        // bring them back; otherwise they're in Firefox's.
        let kept = list(&zen, "tabs");
        if kept.iter().any(|tab| !truth(tab, "pinned")) {
            open.clear();
        }
        open.retain(|tab| !truth(tab, "pinned"));
        open.extend(kept);
    }
    let folders: HashMap<&str, &Value> = list(&zen, "folders").iter().map(|folder| (text(folder, "id"), folder)).collect();

    let mut essentials = Vec::new();
    let mut made: Vec<(Value, Vec<Value>, Vec<Value>)> = spaces.iter().map(|space| (json!({ "id": text(space, "uuid"), "name": text(space, "name"), "icon": text(space, "icon") }), Vec::new(), Vec::new())).collect();
    if made.is_empty() {
        made.push((json!({ "id": "", "name": "", "icon": "" }), Vec::new(), Vec::new()));
    }
    for each in open {
        if truth(each, "zenIsEmpty") || truth(each, "zenIsGlance") || truth(each, "hidden") {
            continue;
        }
        let Some(found) = tab(each, &folders) else { continue };
        if truth(each, "zenEssential") {
            essentials.push(found);
            continue;
        }
        let home = text(each, "zenWorkspace");
        let at = made.iter().position(|(space, _, _)| text(space, "id") == home).unwrap_or(0);
        if truth(each, "pinned") { made[at].1.push(found) } else { made[at].2.push(found) }
    }
    fields.insert("essentials".into(), Value::Array(essentials));
    let spaces = made
        .into_iter()
        .map(|(mut space, pinned, tabs)| {
            space["pinned"] = Value::Array(pinned);
            space["tabs"] = Value::Array(tabs);
            space
        })
        .collect();
    fields.insert("spaces".into(), Value::Array(spaces));
}

/// Extensions by the name Firefox's store gives them, and where the same one is in Chrome's.
/// Each pair was looked up in both stores on 2026-12-20. uBlock Origin itself can't run on
/// Chrome's engine any more, so it becomes its Lite version.
const SAME: &[(&str, &str)] = &[
    ("uBlock0@raymondhill.net", BLOCKER),
    ("uBOLite@raymondhill.net", BLOCKER),
    ("{d634138d-c276-4fc8-924b-40a0ea21d284}", "aeblfdkhhhdcdjpifhhbdiojplfjncoa"), // 1Password
    ("{446900e4-71c2-419f-a6a7-df9c091e268b}", "nngceckbapebfimnlniiiahkandclblb"), // Bitwarden
    ("78272b6fa58f4a1abaac99321d503a20@proton.me", "ghmbeldphafepmbegfdlkpapadhbakde"), // Proton Pass
    ("support@lastpass.com", "hdokiejnpimakedhajhdlcegeplioahd"),
    ("keepassxc-browser@keepassxc.org", "oboonakemofpalcgghocfoadofidjkkk"),
    ("addon@darkreader.org", "eimadpbcbfnmbkopoojfekhnkhdbieeh"),
    ("sponsorBlocker@ajay.app", "mnjggcdmjocbbbhaepdhchncahnbgone"),
    ("deArrow@ajay.app", "enamippconapkdmgfgjchkhakpfinmaj"),
    ("{762f9885-5a13-4abd-9c77-433dcd38b8fd}", "gebbhagfogifgggkldgodflihgfeippi"), // Return YouTube Dislike
    ("enhancerforyoutube@maximerf.addons.mozilla.org", "ponfpcnoihfmfllpaingbgckeeldkhle"),
    ("{d7742d87-e61d-4b78-b8a1-b469842139fa}", "dbepggeogbaibhgnhhndojpepiihcmeb"), // Vimium
    ("firefox@tampermonkey.net", "dhdgffkkebhmkfjojejmpbldmpobfkfo"),
    ("{7a7a4a92-a2a0-41d1-9fd7-1e92480d612d}", "clngdbkpkpeebahjckkjfobafhncgmne"), // Stylus
    ("jid1-MnnxcxisBPnSXQ@jetpack", "pkehgijcmpdhfbdbbnkijodmdjhbjlgp"),            // Privacy Badger
    ("jid1-ZAdIEUB7XOzOJw@jetpack", "bkdgflcldnnnapblkhphbgpggdiikppg"),            // DuckDuckGo
    ("87677a2c52b84ad3a151a4a72f5bd3c4@jetpack", "kbfnbcaeplbcioakkpcpgfkobkghlhen"), // Grammarly
    ("languagetool-webextension@languagetool.org", "oldceeleldhonbafppcapldpdifcinji"),
    ("{a4c4eda4-fb84-4a84-b4a1-f7c1cbf2a1ad}", "hlepfoohegkhhmjieoechaddaejaokhf"), // Refined GitHub
    ("vpn@proton.ch", "jplgfhpmjnbigmhklmmbgecoobifkmpa"),
    ("addon@simplelogin", "dphilobhebphkdjbpfohgikllaljmgbn"),
    ("wappalyzer@crunchlabz.com", "gppongmhjkpfnbhagpmjfkannfbllamg"),
    ("@react-devtools", "fmkadmapgofadopljbjfkapdkoienihi"),
    ("gdpr@cavi.au.dk", "mdjildafknihdffpkfmmpnpoiajfjnjd"), // Consent-O-Matic
    ("simple-translate@sienori", "ibplnjkanclpjokhdolnendpplpjiace"),
];
/// uBlock Origin Lite.
const BLOCKER: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";
/// uBlock Origin, as Chrome's store knows it.
const OLD_BLOCKER: &str = "cjpalhdlnbpafiamejdnhcphjbkeiagm";

fn read_mozilla(source: &Source, copies: &Path, fields: &mut Map<String, Value>) {
    read_tabs(source, fields);
    let visits = query(
        &source.folder.join("places.sqlite"),
        copies,
        // Times are in microseconds.
        &format!("SELECT url, title, visit_count, last_visit_date / 1000 FROM moz_places WHERE hidden = 0 AND last_visit_date > 0 AND url LIKE 'http%' ORDER BY last_visit_date DESC LIMIT {MOST_VISITS}"),
    );
    fields.insert("history".into(), visits);

    let addons = read_json(&source.folder.join("extensions.json")).unwrap_or(Value::Null);
    let extensions = list(&addons, "addons")
        .iter()
        // The ones somebody chose, not the ones that came with the browser.
        .filter(|addon| text(addon, "type") == "extension" && text(addon, "location") == "app-profile" && truth(addon, "active"))
        .map(|addon| {
            let id = SAME.iter().find(|(theirs, _)| *theirs == text(addon, "id")).map(|(_, ours)| *ours);
            let name = addon.pointer("/defaultLocale/name").and_then(Value::as_str).unwrap_or_else(|| text(addon, "id"));
            json!({ "name": name, "id": id, "store": "chrome" })
        })
        .collect();
    fields.insert("extensions".into(), Value::Array(extensions));

    // Named only when somebody changed it.
    if let Some(search) = read_packed(&source.folder.join("search.json.mozlz4")) {
        let chosen = search.pointer("/metaData/defaultEngineId").and_then(Value::as_str).unwrap_or("");
        if let Some(engine) = list(&search, "engines").iter().find(|engine| !chosen.is_empty() && text(engine, "id") == chosen) {
            fields.insert("search".into(), json!({ "name": text(engine, "_name"), "url": template(engine) }));
        }
    }
}

/// The address an engine added by hand searches at, with `%s` for the words.
fn template(engine: &Value) -> Option<String> {
    let urls = list(engine, "_urls");
    let url = urls.iter().find(|url| matches!(text(url, "type"), "" | "text/html"))?;
    let mut address = text(url, "template").to_string();
    for param in list(url, "params") {
        address.push(if address.contains('?') { '&' } else { '?' });
        address.push_str(&format!("{}={}", text(param, "name"), text(param, "value")));
    }
    let address = address.replace("{searchTerms}", "%s");
    (address.starts_with("https://") && address.contains("%s") && !address.contains('{')).then_some(address)
}

// ---------------------------------------------------------------------------------------------
// Chrome and Edge
// ---------------------------------------------------------------------------------------------

fn read_chromium(source: &Source, copies: &Path, fields: &mut Map<String, Value>) {
    let visits = query(
        &source.folder.join("History"),
        copies,
        // Times are in microseconds since 1601.
        &format!("SELECT url, title, visit_count, last_visit_time / 1000 - 11644473600000 FROM urls WHERE hidden = 0 AND last_visit_time > 0 AND url LIKE 'http%' ORDER BY last_visit_time DESC LIMIT {MOST_VISITS}"),
    );
    fields.insert("history".into(), visits);

    let preferences: Vec<Value> = ["Secure Preferences", "Preferences"].iter().filter_map(|name| read_json(&source.folder.join(name))).collect();
    let searched = preferences.iter().find_map(|kept| kept.pointer("/default_search_provider_data/template_url_data"));
    if let Some(engine) = searched {
        let url = text(engine, "url").replace("{searchTerms}", "%s");
        let url = (url.starts_with("https://") && url.contains("%s") && !url.contains('{')).then_some(url);
        fields.insert("search".into(), json!({ "name": text(engine, "short_name"), "url": url }));
    }

    let mut extensions = Vec::new();
    let mut taken = Vec::new();
    for entry in std::fs::read_dir(source.folder.join("Extensions")).into_iter().flatten().flatten() {
        let id = entry.file_name().to_string_lossy().to_string();
        let about = preferences.iter().find_map(|kept| kept.pointer(&format!("/extensions/settings/{id}")));
        // The browser's own, and the ones that were turned off.
        let off = about.is_some_and(|about| truth(about, "was_installed_by_default") || about.get("state").and_then(Value::as_i64) == Some(0) || about.get("disable_reasons").is_some_and(|why| why.as_i64().is_some_and(|why| why != 0) || why.as_array().is_some_and(|why| !why.is_empty())));
        if !ext::valid(&id) || about.is_none() || off {
            continue;
        }
        // A folder for each version: the newest one.
        let mut versions: Vec<PathBuf> = std::fs::read_dir(entry.path()).into_iter().flatten().flatten().map(|version| version.path()).filter(|path| path.join("manifest.json").is_file()).collect();
        versions.sort_by_key(|path| modified(path));
        let Some(folder) = versions.pop() else { continue };
        let Some(manifest) = ext::read_manifest(&folder) else { continue };
        let name = ext::worded(&folder, &manifest, manifest.get("name").and_then(Value::as_str).unwrap_or(""));
        let store = if manifest.get("update_url").and_then(Value::as_str).unwrap_or("").contains("edge.microsoft.com") { "edge" } else { "chrome" };
        // Themes are packaged as extensions too.
        if name.is_empty() || manifest.contains_key("theme") {
            continue;
        }
        let same = if id == OLD_BLOCKER { BLOCKER.to_string() } else { id };
        if !taken.contains(&same) {
            extensions.push(json!({ "name": name, "id": same, "store": store }));
            taken.push(same);
        }
    }
    fields.insert("extensions".into(), Value::Array(extensions));
}

// ---------------------------------------------------------------------------------------------
// Databases
// ---------------------------------------------------------------------------------------------

/// The few calls needed of the SQLite that comes with Windows. It's loaded the first time
/// something is brought over, so it costs nothing to anyone who never does.
struct Sqlite {
    open: unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int,
    prepare: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int,
    step: unsafe extern "C" fn(*mut c_void) -> c_int,
    text: unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char,
    number: unsafe extern "C" fn(*mut c_void, c_int) -> i64,
    finalize: unsafe extern "C" fn(*mut c_void) -> c_int,
    close: unsafe extern "C" fn(*mut c_void) -> c_int,
}

impl Sqlite {
    // Each call's type is the one its field above gives it.
    #[allow(clippy::missing_transmute_annotations)]
    fn load() -> Option<Sqlite> {
        unsafe {
            let library = LoadLibraryW(w!("winsqlite3.dll")).ok()?;
            macro_rules! call {
                ($name:literal) => {
                    std::mem::transmute(GetProcAddress(library, PCSTR(concat!($name, "\0").as_ptr()))?)
                };
            }
            Some(Sqlite {
                open: call!("sqlite3_open_v2"),
                prepare: call!("sqlite3_prepare_v2"),
                step: call!("sqlite3_step"),
                text: call!("sqlite3_column_text"),
                number: call!("sqlite3_column_int64"),
                finalize: call!("sqlite3_finalize"),
                close: call!("sqlite3_close_v2"),
            })
        }
    }
}

/// Copies a database to `copies` and asks it for visits: address, title, times, and when last in
/// ms. Answers with them as Drift's history has them, or an empty list.
fn query(database: &Path, copies: &Path, sql: &str) -> Value {
    const READ_WRITE: c_int = 2;
    const ROW: c_int = 100;
    let mut visits = Vec::new();
    let copy = copies.join("copy.sqlite");
    let copied = std::fs::create_dir_all(copies).and_then(|()| std::fs::copy(database, &copy));
    if let Err(error) = copied {
        log!("import: can't copy {}: {error}", database.display());
        return json!([]);
    }
    // What was written last may still be in a file beside it.
    for beside in ["-wal", "-journal"] {
        let from = PathBuf::from(format!("{}{beside}", database.display()));
        let to = copies.join(format!("copy.sqlite{beside}"));
        let _ = std::fs::remove_file(&to);
        if from.is_file() {
            let _ = std::fs::copy(from, to);
        }
    }
    let Some(sqlite) = Sqlite::load() else { return json!([]) };
    let (Ok(path), Ok(sql)) = (CString::new(copy.to_string_lossy().as_bytes()), CString::new(sql)) else { return json!([]) };
    unsafe {
        let (mut open, mut statement) = (std::ptr::null_mut(), std::ptr::null_mut());
        let read = |statement: *mut c_void, column: c_int| {
            let value = (sqlite.text)(statement, column);
            if value.is_null() { String::new() } else { CStr::from_ptr(value).to_string_lossy().into_owned() }
        };
        // Opened to write, since taking in the file beside it changes the copy.
        if (sqlite.open)(path.as_ptr(), &mut open, READ_WRITE, std::ptr::null()) == 0 && (sqlite.prepare)(open, sql.as_ptr(), -1, &mut statement, std::ptr::null_mut()) == 0 {
            while (sqlite.step)(statement) == ROW {
                let url = read(statement, 0);
                // A long one is a page's own business, not somewhere to go back to.
                if url.len() <= 2000 {
                    visits.push(json!({ "u": url, "t": read(statement, 1), "n": (sqlite.number)(statement, 2).max(1), "at": (sqlite.number)(statement, 3) }));
                }
            }
        } else {
            log!("import: can't read {}", database.display());
        }
        (sqlite.finalize)(statement);
        (sqlite.close)(open);
    }
    Value::Array(visits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_lz4() {
        // "abcabcabcabcX": three letters, then a repeat that runs into itself, then one more.
        assert_eq!(lz4(&[0x35, b'a', b'b', b'c', 3, 0, 0x10, b'X'], 13).as_deref(), Some(&b"abcabcabcabcX"[..]));
        assert_eq!(lz4(&[0x35, b'a', b'b', b'c', 9, 0], 12), None);
        assert_eq!(lz4(&[0xf0], 20), None);
        assert_eq!(lz4(&[0x35, b'a', b'b', b'c', 3, 0, 0x10, b'X'], 5), None);
    }

    #[test]
    fn unwraps_pictures() {
        assert_eq!(picture("moz-remote-image://?url=https%3A%2F%2Fa.b%2Fc.png&size=16"), "https://a.b/c.png");
        assert_eq!(picture("chrome://global/skin/x.svg"), "");
        assert_eq!(decoded("50%"), "50%");
    }
}
