//! Keeping Drift current.
//!
//! Once a day at most, Drift fetches one small file that names the newest version, where its
//! files are and what they hash to. The file for this kind of copy is then fetched and checked
//! against that hash. Nothing changes while Drift is open: the new version goes in once the window
//! has closed, by the process that just closed it, so nothing is left running to do it.
//!
//! - An installed copy runs the new installer with no window of its own.
//! - A portable copy puts the new exe in its own place, under the same file name, so shortcuts to
//!   it still work.
//! - Any other copy, such as one just built, isn't Drift's to replace and never updates.
//!
//! When to look and what to say about it is the interface's business: `ui/chrome/update.js`.

use crate::util::{self, wide};
use crate::{bridge, ext, log, net};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::Threading::*;
use windows::core::{PCSTR, PCWSTR};

/// Where the newest version is named. This one line is all that changes if it moves; it has to be
/// readable by anyone. `scripts/write-update.ps1` writes the file.
const ADDRESS: &str = "https://raw.githubusercontent.com/Beroris/drift/main/update.json";
/// The public half of the key releases are signed with: 64 bytes as base64, from
/// `scripts/update-key.ps1`. While it's empty, what's trusted is whoever can write to `ADDRESS`.
/// Once it's set, a version that isn't signed with the other half is refused.
const KEY: &str = "WawKb742WQ9mZ5ileBArbBSUBfLdWLK14HyJZHeVAqvhHmowPJO5lP1+82kd936BvBlwO37iWqHHBac1U7Wq/A==";

const PAGE_LIMIT: usize = 64 * 1024;
const FILE_LIMIT: usize = 64 * 1024 * 1024;
/// How many times an update that fails is tried before it's left to the person.
const TRIES: u64 = 2;
const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Installed,
    Portable,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Installed => "setup",
            Kind::Portable => "portable",
        }
    }
}

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

/// What kind of copy this is, or None for one that isn't Drift's to replace. The installer leaves
/// its uninstaller beside the exe, which is how an installed copy knows itself.
fn kind() -> Option<Kind> {
    if util::is_portable() {
        return Some(Kind::Portable);
    }
    let exe = exe();
    let installed = exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case("Drift.exe")) && exe.with_file_name("unins000.exe").is_file();
    installed.then_some(Kind::Installed)
}

/// The address and key in use. A copy with a data folder of its own, which is a test, can be
/// pointed somewhere else.
fn source() -> (String, String) {
    if std::env::var_os("DRIFT_DATA_DIR").is_some() && let Ok(address) = std::env::var("DRIFT_UPDATE_FROM") {
        return (address, std::env::var("DRIFT_UPDATE_KEY").unwrap_or_default());
    }
    (ADDRESS.to_string(), KEY.to_string())
}

/// Where a fetched version waits.
fn folder() -> PathBuf {
    util::profile_dir().with_file_name("updates")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as u64)
}

fn kept() -> Value {
    let kept = bridge::stored("updates");
    if kept.is_object() { kept } else { json!({}) }
}

fn keep(change: impl FnOnce(&mut Value)) {
    let mut value = kept();
    change(&mut value);
    bridge::save("updates", &value);
}

fn word<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or("")
}

/// Where a fetched file waits, if it's the newest version, and whole.
fn ready(state: &Value) -> Option<PathBuf> {
    let offer = state.get("offer")?;
    let path = folder().join(file_name(word(offer, "version")));
    (ext::newer(word(offer, "version"), CURRENT) && word(state, "fetched") == word(offer, "sha256") && path.is_file()).then_some(path)
}

fn file_name(version: &str) -> String {
    format!("Drift-{version}.exe")
}

fn tries(state: &Value) -> u64 {
    let tried = state.get("tried");
    let same = tried.map(|tried| word(tried, "version")) == state.get("offer").map(|offer| word(offer, "version"));
    if same { tried.and_then(|tried| tried.get("times")).and_then(Value::as_u64).unwrap_or(0) } else { 0 }
}

/// How things stand, for the interface and the settings page.
pub fn state() -> Value {
    let state = kept();
    let offer = state.get("offer").filter(|offer| ext::newer(word(offer, "version"), CURRENT)).cloned();
    json!({
        "version": CURRENT,
        "kind": kind().map(Kind::name),
        "checked": state.get("checked"),
        "offer": offer.as_ref().map(|offer| json!({ "version": word(offer, "version"), "notes": word(offer, "notes") })),
        "ready": ready(&state).is_some(),
        "failed": tries(&state) >= TRIES,
        // The version that was here before, just after an update.
        "from": state.get("from").and_then(Value::as_str).filter(|from| ext::newer(CURRENT, from)),
        // A test run only looks where a test tells it to.
        "look": !util::quiet() || std::env::var_os("DRIFT_UPDATE_FROM").is_some(),
    })
}

/// The interface has said that Drift was updated, and needn't again.
pub fn said() {
    keep(|state| {
        if let Some(state) = state.as_object_mut() {
            state.remove("from");
        }
    });
}

/// What the file at the address says, as far as this copy needs it: `{ version, notes, url, size,
/// sha256 }`.
fn offered(page: &Value, kind: Kind, address: &str, key: &str) -> Result<Value, String> {
    let bad = || "The update file doesn't make sense.".to_string();
    let version = word(page, "version");
    if version.is_empty() || !version.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.') {
        return Err(bad());
    }
    let file = page.get(kind.name()).ok_or_else(bad)?;
    let (url, hash) = (word(file, "url"), word(file, "sha256").to_ascii_lowercase());
    // Only a test, whose own address is plain http, may fetch over plain http.
    let safe = url.starts_with("https://") || (address.starts_with("http://127.0.0.1:") && url.starts_with("http://127.0.0.1:"));
    if !safe || hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(bad());
    }
    if !key.is_empty() {
        let hash_of = |kind: &str| page.get(kind).map_or("", |file| word(file, "sha256")).to_ascii_lowercase();
        let signed = format!("Drift {version}\nsetup {}\nportable {}\n", hash_of("setup"), hash_of("portable"));
        if !genuine(signed.as_bytes(), word(page, "signature"), key) {
            return Err("The update isn't signed by Drift's maker. It wasn't used.".into());
        }
    }
    let notes = Some(word(page, "notes")).filter(|notes| notes.starts_with("https://")).unwrap_or("");
    Ok(json!({ "version": version, "notes": notes, "url": url, "sha256": hash }))
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    let text = std::ffi::CString::new(text).ok()?;
    let mut out = vec![0u8; text.as_bytes().len()];
    let mut size = out.len() as u32;
    unsafe { CryptStringToBinaryA(PCSTR(text.as_ptr() as *const u8).as_bytes(), CRYPT_STRING_BASE64, Some(out.as_mut_ptr()), &mut size, None, None).ok()? };
    out.truncate(size as usize);
    Some(out)
}

/// Whether `signature` was made over `signed` with the other half of `key` (ECDSA, P-256).
fn genuine(signed: &[u8], signature: &str, key: &str) -> bool {
    let (Some(signature), Some(key), Some(hash)) = (unbase64(signature), unbase64(key), ext::sha256(&[signed])) else { return false };
    if key.len() != 64 || signature.len() != 64 {
        return false;
    }
    let mut blob = Vec::with_capacity(72);
    blob.extend_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(&key);
    unsafe {
        let mut handle = BCRYPT_KEY_HANDLE::default();
        if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut handle, &blob, 0).is_err() {
            return false;
        }
        let good = BCryptVerifySignature(handle, None, &hash, &signature, BCRYPT_FLAGS(0)).is_ok();
        let _ = BCryptDestroyKey(handle);
        good
    }
}

/// Asks which version is the newest. Answers with how things stand, and `error` if it couldn't be
/// asked. Runs on a worker thread.
pub fn check() -> Value {
    let Some(kind) = kind() else { return state() };
    let (address, key) = source();
    let found = net::get(&address, PAGE_LIMIT).and_then(|page| serde_json::from_slice::<Value>(&page).map_err(|_| "The update file couldn't be read.".to_string())).and_then(|page| offered(&page, kind, &address, &key));
    let error = match found {
        Ok(offer) => {
            keep(|state| {
                state["checked"] = json!(now());
                state["offer"] = offer;
            });
            None
        }
        Err(error) => {
            log!("updates: {error}");
            // One that can't be reached is left until tomorrow too.
            keep(|state| state["missed"] = json!(now()));
            Some(error)
        }
    };
    let mut answer = state();
    answer["error"] = json!(error);
    answer
}

/// Whether it's been a day since Drift last looked.
pub fn due() -> bool {
    let state = kept();
    let last = ["checked", "missed"].iter().filter_map(|name| state.get(name).and_then(Value::as_u64)).max().unwrap_or(0);
    // A clock that has been set back would otherwise put it off for good.
    now().checked_sub(last).is_none_or(|since| since > 24 * 60 * 60 * 1000)
}

fn hash_of(bytes: &[u8]) -> String {
    ext::sha256(&[bytes]).map(|hash| hash.iter().map(|byte| format!("{byte:02x}")).collect()).unwrap_or_default()
}

/// Fetches the newest version, checks it, and leaves it ready to go in. Runs on a worker thread.
pub fn fetch() -> Value {
    let kept = kept();
    let mut error = None;
    if ready(&kept).is_none() && kind().is_some() {
        let offer = kept.get("offer").cloned().unwrap_or(Value::Null);
        error = fetch_file(&offer).err();
        if error.is_none() {
            keep(|state| state["fetched"] = json!(word(&offer, "sha256")));
        }
    }
    if let Some(error) = &error {
        log!("updates: {error}");
    }
    let mut answer = state();
    answer["error"] = json!(error);
    answer
}

fn fetch_file(offer: &Value) -> Result<(), String> {
    let version = word(offer, "version");
    if !ext::newer(version, CURRENT) {
        return Err("There's nothing newer.".into());
    }
    let bytes = net::get(word(offer, "url"), FILE_LIMIT)?;
    if hash_of(&bytes) != word(offer, "sha256") {
        return Err("The download doesn't match what was published. It wasn't kept.".into());
    }
    let failed = |_| "The update couldn't be saved.".to_string();
    let _ = std::fs::remove_dir_all(folder());
    std::fs::create_dir_all(folder()).map_err(failed)?;
    let path = folder().join(file_name(version));
    let part = path.with_extension("part");
    std::fs::write(&part, &bytes).map_err(failed)?;
    std::fs::rename(&part, &path).map_err(failed)
}

// ---------------------------------------------------------------------------------------------
// Putting it in
// ---------------------------------------------------------------------------------------------

/// The name of the lock held while this exe is being replaced.
fn lock_name(exe: &Path) -> Vec<u16> {
    let path = exe.to_string_lossy().to_lowercase().replace('\\', "/");
    let start = path.char_indices().rev().nth(199).map_or(0, |(at, _)| at);
    wide(&format!("Local\\DriftUpdating:{}", &path[start..]))
}

/// What a replaced exe is called until it can be deleted.
fn aside(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

/// Started while this very exe is being replaced: waits until that's done, then starts the new
/// one in its stead. True if it did, and this process should end.
pub fn wait_for_update() -> bool {
    let exe = exe();
    unsafe {
        let Ok(lock) = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(lock_name(&exe).as_ptr())) else { return false };
        WaitForSingleObject(lock, 120_000);
        let _ = CloseHandle(lock);
    }
    std::process::Command::new(&exe).args(std::env::args_os().skip(1)).spawn().is_ok()
}

/// Whether an update goes in as this run of Drift ends. `asked` is when somebody pressed the
/// button; otherwise only with updates set to automatic, and not one that keeps failing.
pub fn wanted(asked: bool, settings: &Value) -> bool {
    // Windows is on its way down, and wouldn't wait for the installer.
    if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
        return false;
    }
    let state = kept();
    let automatic = word(settings, "updates") != "ask" && word(settings, "updates") != "off";
    kind().is_some() && ready(&state).is_some() && (asked || (automatic && tries(&state) < TRIES))
}

/// Replaces this exe with the version that was fetched. The window has closed by now.
pub fn put_in() {
    let state = kept();
    let (Some(kind), Some(file)) = (kind(), ready(&state)) else { return };
    let exe = exe();
    let lock: Option<HANDLE> = unsafe { CreateMutexW(None, true, PCWSTR(lock_name(&exe).as_ptr())).ok() };
    let version = word(&state["offer"], "version").to_string();
    // It may have waited there for days: it's only used if it's still what was published.
    let whole = std::fs::read(&file).is_ok_and(|bytes| hash_of(&bytes) == word(&state, "fetched"));
    let done = whole
        && match kind {
            Kind::Installed => run_setup(&file, &exe),
            Kind::Portable => swap(&file, &exe),
        };
    log!("updates: {version} {}", if done { "is in" } else { "failed" });
    keep(|state| {
        if done {
            state["from"] = json!(CURRENT);
        } else {
            let times = tries(state) + 1;
            state["tried"] = json!({ "version": version, "times": times });
            if !whole {
                state["fetched"] = json!("");
            }
        }
    });
    if let Some(lock) = lock {
        unsafe {
            let _ = ReleaseMutex(lock);
            let _ = CloseHandle(lock);
        }
    }
}

/// Runs the installer over this copy, and waits for it.
fn run_setup(setup: &Path, exe: &Path) -> bool {
    let Some(into) = exe.parent() else { return false };
    let mut command = std::process::Command::new(setup);
    command.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"]);
    command.arg(format!("/DIR={}", into.display())).arg(format!("/LOG={}", folder().join("setup.log").display()));
    let Ok(mut running) = command.spawn() else { return false };
    for _ in 0..1200 {
        match running.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return false,
        }
    }
    false
}

/// Puts the new exe in this one's place. Windows lets a running exe be renamed, if not replaced.
fn swap(new: &Path, exe: &Path) -> bool {
    let old = aside(exe);
    // One that's still running, as `drift mcp` is while an AI tool is open, can't be deleted, but
    // it can be moved out of the way.
    if std::fs::remove_file(&old).is_err() && old.exists() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_secs()).unwrap_or(0);
        let _ = std::fs::rename(&old, exe.with_extension(format!("exe.{now}.old")));
    }
    // Copied beside it first, so the moment there's no exe under that name is as short as can be.
    let beside = exe.with_extension("new");
    if std::fs::copy(new, &beside).is_err() {
        let _ = std::fs::remove_file(&beside);
        return false;
    }
    if std::fs::rename(exe, &old).is_err() {
        let _ = std::fs::remove_file(&beside);
        return false;
    }
    if std::fs::rename(&beside, exe).is_err() {
        let _ = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&beside);
        return false;
    }
    true
}

/// Clears away what an update left: the exe it replaced, and the file it came from.
pub fn tidy() {
    if kind().is_none() {
        return;
    }
    let exe = exe();
    let old: Vec<PathBuf> = exe.parent().and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| replaced(path, &exe)).collect();
    let spent = ready(&kept()).is_none() && folder().exists();
    if !spent && old.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        if spent {
            let _ = std::fs::remove_dir_all(folder());
        }
        // The process that replaced it may still be on its way out.
        let mut old = old;
        for _ in 0..20 {
            old.retain(|old| std::fs::remove_file(old).is_err() && old.exists());
            if old.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// Whether `path` is what an update moved out of the way of `exe`: beside it, under its name with
/// `.old` after, and maybe a number between. The installer names them the same way.
pub fn replaced(path: &Path, exe: &Path) -> bool {
    let plain = |path: &Path| path.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
    let (path, exe) = (plain(path), plain(exe));
    path.strip_prefix(&exe).and_then(|rest| rest.strip_suffix(".old")).is_some_and(|number| number.is_empty() || number.strip_prefix('.').is_some_and(|number| !number.is_empty() && number.bytes().all(|each| each.is_ascii_digit())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_exe_is_known_by_its_name() {
        let is = |path: &str| replaced(Path::new(path), Path::new(r"C:\Apps\Drift\Drift.exe"));
        assert!(is(r"C:\Apps\Drift\Drift.exe.old") && is(r"\\?\c:\apps\drift\drift.exe.20261222.old"));
        assert!(!is(r"C:\Apps\Drift\Drift.exe") && !is(r"C:\Apps\Drift\Drift.exe..old") && !is(r"C:\Apps\Drift\Drift.exe.x.old") && !is(r"C:\Apps\Other\Drift.exe.old"));
        assert!(!is(r"C:\Apps\Drift\Drift.exe.old\Drift.exe.old") && !is(r"C:\Apps\Drift\Drift.exe.1\x.old"));
    }

    fn page(url: &str) -> Value {
        json!({ "version": "9.0.0", "setup": { "url": url, "sha256": "ab".repeat(32) }, "portable": { "url": url, "sha256": "cd".repeat(32) } })
    }

    #[test]
    fn only_takes_files_over_https() {
        let real = "https://example.com/update.json";
        assert!(offered(&page("https://example.com/a.exe"), Kind::Installed, real, "").is_ok());
        assert!(offered(&page("http://example.com/a.exe"), Kind::Installed, real, "").is_err());
        assert!(offered(&page("http://127.0.0.1:1/a.exe"), Kind::Installed, real, "").is_err());
        assert!(offered(&json!({ "version": "../../x" }), Kind::Installed, real, "").is_err());
    }

    #[test]
    fn refuses_what_is_not_signed() {
        // Made with .NET's ECDsa over the text `offered` builds for `page`.
        let key = "bmZEelqTgfGqxS8iH7Jqyu7tTGX31y9G/dJGlhcVl5U5bngeZWeAB5Jkqh32FL+3HaKXDswavY0gPLw+3DgAVw==";
        let mut signed = page("https://example.com/a.exe");
        assert!(offered(&signed, Kind::Portable, "https://example.com/", key).is_err());
        signed["signature"] = json!("tuqspjO9Em1izZulId+h3xHKNg8AMZX4JchIFOPJEGdS1LIeZpHXuO2XOUzo3enCeFR+Rw5FU4H/4XAOg1iUsQ==");
        assert!(offered(&signed, Kind::Portable, "https://example.com/", key).is_ok());
        signed["version"] = json!("9.0.1");
        assert!(offered(&signed, Kind::Portable, "https://example.com/", key).is_err());
    }
}
