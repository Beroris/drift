//! Keeping Drift current.
//!
//! Once a day at most, Drift fetches one small file that names the newest version for the Mac,
//! where its disk image is, what that hashes to, and a signature over all that. The image is then
//! fetched and checked. As Drift quits, or when somebody presses the button, the app in it takes
//! the place of this one in a single step: at any moment there's a whole Drift where Drift was.
//!
//! Only a Drift.app that whoever is using it may change is replaced. One run from the disk image,
//! or from wherever macOS moves an app it hasn't let through yet, never updates.
//!
//! When to look and what to say about it is the interface's business: `ui/chrome/update.js`.

use crate::app::{Parcel, from_worker};
use crate::{bridge, crx, log, net, util};
use objc2_foundation::{NSBundle, NSData, NSDataBase64DecodingOptions, NSOperatingSystemVersion, NSProcessInfo, NSString};
use serde_json::{Value, json};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where the newest version is named: the same file every copy of Drift reads.
const ADDRESS: &str = "https://raw.githubusercontent.com/Beroris/drift/main/update.json";
/// The public half of the key releases are signed with: see `platforms/windows/src/update.rs`.
/// A version that isn't signed with the other half is refused.
const KEY: &str = "WawKb742WQ9mZ5ileBArbBSUBfLdWLK14HyJZHeVAqvhHmowPJO5lP1+82kd936BvBlwO37iWqHHBac1U7Wq/A==";
/// The part of the file that's about this system. The app is for both kinds of Mac.
const SYSTEM: &str = "macos";

const PAGE_LIMIT: usize = 64 * 1024;
const FILE_LIMIT: usize = 64 * 1024 * 1024;
/// How many times an update that fails is tried before it's left to the person.
const TRIES: u64 = 2;
const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// The longest one of the system's tools may take, as Drift waits for it before it quits.
const PATIENCE: Duration = Duration::from_secs(60);
/// What the new app is called beside the old one, until it takes its place.
const BESIDE: &str = ".Drift-update.app";

/// The app this is, if it's Drift's to replace.
fn bundle() -> Option<PathBuf> {
    let path = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string());
    let folder = path.parent()?;
    // macOS runs an app it hasn't let through yet from a place of its own, which goes.
    let moved = path.components().any(|part| part.as_os_str() == "AppTranslocation");
    let ours = path.extension().is_some_and(|end| end == "app") && !moved;
    (ours && writable(&path) && writable(folder)).then_some(path)
}

fn writable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: a string that ends in a nought, read and not kept.
    std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
}

/// The address and key in use. A copy with a data folder of its own, which is a test, can be
/// pointed somewhere else.
fn source() -> (String, String) {
    if util::own_profile() && let Ok(address) = std::env::var("DRIFT_UPDATE_FROM") {
        return (address, std::env::var("DRIFT_UPDATE_KEY").unwrap_or_default());
    }
    (ADDRESS.to_string(), KEY.to_string())
}

/// Where a fetched version waits.
fn folder() -> PathBuf {
    util::data_dir().join("updates")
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

/// Milliseconds since 1970.
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

/// A version's numbers, which have dots between.
fn parts(version: &str) -> Vec<u64> {
    version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

fn newer(offered: &str, have: &str) -> bool {
    parts(offered) > parts(have)
}

fn hash_of(bytes: &[u8]) -> String {
    crx::sha256(&[bytes]).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Where a fetched image waits, if it's the newest version.
fn ready(state: &Value) -> Option<PathBuf> {
    let offer = state.get("offer")?;
    let path = image(offer);
    (newer(word(offer, "version"), CURRENT) && word(state, "fetched") == word(offer, "sha256") && path.is_file()).then_some(path)
}

fn image(offer: &Value) -> PathBuf {
    folder().join(format!("Drift-{}.dmg", word(offer, "version")))
}

fn tries(state: &Value) -> u64 {
    let tried = state.get("tried");
    let same = tried.map(|tried| word(tried, "version")) == state.get("offer").map(|offer| word(offer, "version"));
    if same { tried.and_then(|tried| tried.get("times")).and_then(Value::as_u64).unwrap_or(0) } else { 0 }
}

/// How things stand, for the interface and the settings page.
pub fn state() -> Value {
    let state = kept();
    let offer = state.get("offer").filter(|offer| newer(word(offer, "version"), CURRENT));
    json!({
        "version": CURRENT,
        "kind": bundle().map(|_| "app"),
        "checked": state.get("checked"),
        "offer": offer.map(|offer| json!({ "version": word(offer, "version"), "notes": word(offer, "notes") })),
        "ready": ready(&state).is_some(),
        "failed": tries(&state) >= TRIES,
        // The version that was here before, just after an update.
        "from": state.get("from").and_then(Value::as_str).filter(|from| newer(CURRENT, from)),
        // A test run only looks where a test tells it to.
        "look": !util::quiet() || std::env::var_os("DRIFT_UPDATE_FROM").is_some(),
    })
}

/// How things stand, with what went wrong on the way there.
fn state_with(error: Option<String>) -> Value {
    if let Some(error) = &error {
        log!("updates: {error}");
    }
    let mut answer = state();
    answer["error"] = json!(error);
    answer
}

/// The interface has said that Drift was updated, and needn't again.
pub fn said() {
    keep(|state| {
        if let Some(state) = state.as_object_mut() {
            state.remove("from");
        }
    });
}

/// The text a release is signed over. `scripts/write-update.ps1` puts the same together.
fn signed_text(version: &str, dmg: &str) -> String {
    format!("Drift {version} {SYSTEM}\ndmg {dmg}\n")
}

fn is_version(version: &str) -> bool {
    !version.is_empty() && version.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.')
}

/// What the file at the address says, as far as a Mac needs it. Null if there's nothing in it for
/// one.
fn offered(page: &Value, address: &str, key: &str) -> Result<Value, String> {
    let bad = || "The update file doesn\u{2019}t make sense.".to_string();
    if !is_version(word(page, "version")) {
        return Err(bad());
    }
    let Some(ours) = page.get(SYSTEM) else { return Ok(Value::Null) };
    let version = word(ours, "version");
    let file = ours.get("dmg").unwrap_or(&Value::Null);
    let (url, sha256) = (word(file, "url"), word(file, "sha256").to_ascii_lowercase());
    // Only a test, whose own address is plain http, may fetch over plain http.
    let safe = url.starts_with("https://") || (address.starts_with("http://127.0.0.1:") && url.starts_with("http://127.0.0.1:"));
    if !is_version(version) || !safe || sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(bad());
    }
    if !genuine(signed_text(version, &sha256).as_bytes(), word(ours, "signature"), key) {
        return Err("The update isn\u{2019}t signed by Drift\u{2019}s maker. It wasn\u{2019}t used.".into());
    }
    let notes = Some(word(ours, "notes")).filter(|notes| notes.starts_with("https://")).unwrap_or("");
    Ok(json!({ "version": version, "notes": notes, "url": url, "sha256": sha256 }))
}

fn unbase64(text: &str) -> Vec<u8> {
    NSData::initWithBase64EncodedString_options(<NSData as objc2::AnyThread>::alloc(), &NSString::from_str(text), NSDataBase64DecodingOptions::empty()).map(|data| data.to_vec()).unwrap_or_default()
}

/// Whether `signature` was made over `signed` with the other half of `key` (ECDSA, P-256).
fn genuine(signed: &[u8], signature: &str, key: &str) -> bool {
    use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
    let (signature, key) = (unbase64(signature), unbase64(key));
    if key.len() != 64 {
        return false;
    }
    // 4 says that both halves of the point follow.
    let Ok(key) = VerifyingKey::from_sec1_bytes(&[&[4], key.as_slice()].concat()) else { return false };
    Signature::from_slice(&signature).is_ok_and(|signature| key.verify(signed, &signature).is_ok())
}

/// Asks which version is the newest. Answers with how things stand, and `error` if it couldn't be
/// asked.
pub fn check(answer: impl FnOnce(Value) + 'static) {
    if bundle().is_none() {
        return answer(state());
    }
    let (address, key) = source();
    net::get(&address.clone(), PAGE_LIMIT, move |page| {
        let found = page.ok_or("The newest version couldn\u{2019}t be looked up. Drift may be offline.".to_string());
        let found = found.and_then(|page| serde_json::from_slice::<Value>(&page).map_err(|_| "The update file couldn\u{2019}t be read.".to_string()));
        answer(match found.and_then(|page| offered(&page, &address, &key)) {
            Ok(offer) => {
                keep(|state| {
                    state["checked"] = json!(now());
                    state["offer"] = offer;
                });
                state_with(None)
            }
            Err(error) => {
                // One that can't be reached is left until tomorrow too.
                keep(|state| state["missed"] = json!(now()));
                state_with(Some(error))
            }
        });
    });
}

/// Whether it's been a day since Drift last looked.
pub fn due() -> bool {
    let state = kept();
    let last = ["checked", "missed"].iter().filter_map(|name| state.get(name).and_then(Value::as_u64)).max().unwrap_or(0);
    // A clock that has been set back would otherwise put it off for good.
    now().checked_sub(last).is_none_or(|since| since > 24 * 60 * 60 * 1000)
}

/// Fetches the newest version, checks it, and leaves it ready to go in.
pub fn fetch(answer: impl FnOnce(Value) + 'static) {
    let kept = kept();
    if ready(&kept).is_some() || bundle().is_none() {
        return answer(state_with(None));
    }
    let offer = kept.get("offer").cloned().unwrap_or(Value::Null);
    if !newer(word(&offer, "version"), CURRENT) {
        return answer(state_with(Some("There\u{2019}s nothing newer.".into())));
    }
    let url = word(&offer, "url").to_string();
    net::get(&url, FILE_LIMIT, move |bytes| {
        let Some(bytes) = bytes else { return answer(state_with(Some("The update couldn\u{2019}t be fetched.".into()))) };
        let answer = Parcel::new(answer);
        std::thread::spawn(move || {
            let saved = save_image(&offer, &bytes);
            from_worker(move || {
                if saved.is_ok() {
                    keep(|state| state["fetched"] = json!(word(&offer, "sha256")));
                }
                answer.open()(state_with(saved.err()));
            });
        });
    });
}

fn save_image(offer: &Value, bytes: &[u8]) -> Result<(), String> {
    if hash_of(bytes) != word(offer, "sha256") {
        return Err("The download doesn\u{2019}t match what was published. It wasn\u{2019}t kept.".into());
    }
    let failed = |_| "The update couldn\u{2019}t be saved.".to_string();
    let _ = std::fs::remove_dir_all(folder());
    std::fs::create_dir_all(folder()).map_err(failed)?;
    let path = image(offer);
    let part = path.with_extension("part");
    std::fs::write(&part, bytes).map_err(failed)?;
    std::fs::rename(&part, &path).map_err(failed)
}

// ---------------------------------------------------------------------------------------------
// Putting it in
// ---------------------------------------------------------------------------------------------

/// Whether an update goes in as Drift quits: because somebody asked, or by itself, with updates set
/// to automatic, unless it keeps failing.
pub fn wanted(asked: bool, settings: &Value) -> bool {
    let state = kept();
    let itself = !matches!(word(settings, "updates"), "ask" | "off") && tries(&state) < TRIES;
    (asked || itself) && ready(&state).is_some() && bundle().is_some()
}

/// Puts in the version that was fetched. Drift waits for it, with its window gone and just before
/// it ends, so nothing of the old app is needed again.
pub fn put_in() {
    let state = kept();
    let (Some(app), Some(file)) = (bundle(), ready(&state)) else { return };
    let offer = &state["offer"];
    let version = word(offer, "version").to_string();
    // It may have waited there for days: it's only used if it's still what was published.
    let whole = std::fs::read(&file).is_ok_and(|bytes| hash_of(&bytes) == word(offer, "sha256"));
    let done = if whole { replace(&file, &version, &app) } else { Err("the image has changed since it was fetched".into()) };
    match &done {
        Ok(()) => log!("updates: {version} is in"),
        Err(error) => log!("updates: {version} not put in: {error}"),
    }
    keep(|state| {
        if done.is_ok() {
            state["from"] = json!(CURRENT);
        } else {
            let times = tries(state) + 1;
            state["tried"] = json!({ "version": version, "times": times });
        }
        if !whole {
            state["fetched"] = json!("");
        }
    });
}

/// Runs one of the system's tools to its end, or stops it when it takes too long. Gives what it
/// wrote.
fn tool(command: &mut Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|error| format!("{name}: {error}"))?;
    let begun = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if begun.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{name}: took too long"));
            }
        }
    };
    if !status.success() {
        return Err(format!("{name}: {status}"));
    }
    let mut said = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = std::io::Read::read_to_string(&mut out, &mut said);
    }
    Ok(said)
}

/// Closes a disk image that's still open at `mount`.
fn let_go(mount: &Path) {
    if mount.join("Drift.app").exists() {
        let _ = tool(Command::new("/usr/bin/hdiutil").args(["detach", "-quiet", "-force"]).arg(mount));
    }
}

/// Puts the app in the disk image in the place of `app`.
fn replace(file: &Path, version: &str, app: &Path) -> Result<(), String> {
    let mount = folder().join("image");
    std::fs::create_dir_all(&mount).map_err(|error| error.to_string())?;
    // In the same folder as the old one, so that they can change places in one step.
    let beside = app.with_file_name(BESIDE);
    let _ = std::fs::remove_dir_all(&beside);
    let_go(&mount);
    // What the image hashes to has just been checked, so hdiutil needn't read it all through again.
    tool(Command::new("/usr/bin/hdiutil").args(["attach", "-quiet", "-noverify", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(file))?;
    let copied = tool(Command::new("/usr/bin/ditto").arg(mount.join("Drift.app")).arg(&beside));
    // On a busy Mac this can take half a minute, so it's left to end by itself, in a group of its own
    // as macOS stops what an app leaves behind. If it fails, `tidy` sees to it.
    let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-quiet", "-force"]).arg(&mount).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let done = copied.and_then(|_| fits(&beside, version)).and_then(|()| swap(&beside, app).map_err(|error| format!("changing places: {error}")));
    // The old app by now, or a new one that didn't go in.
    let _ = std::fs::remove_dir_all(&beside);
    done
}

/// Makes sure that an app is that version of Drift, whole, and runs on this Mac. If it weren't,
/// there'd be no Drift left to put that right.
fn fits(app: &Path, version: &str) -> Result<(), String> {
    let bundle = NSBundle::bundleWithPath(&util::ns(&app.to_string_lossy())).ok_or("the new version isn't an app")?;
    let says = |name: &str| bundle.objectForInfoDictionaryKey(&util::ns(name)).and_then(|value| value.downcast::<NSString>().ok()).map(|value| value.to_string()).unwrap_or_default();
    if says("CFBundleIdentifier") != "io.github.beroris.drift" || says("CFBundleShortVersionString") != version {
        return Err("the new version isn't the one that was named".into());
    }
    let needs = says("LSMinimumSystemVersion");
    let number = |place: usize| parts(&needs).get(place).copied().unwrap_or(0) as isize;
    let system = NSOperatingSystemVersion { majorVersion: number(0), minorVersion: number(1), patchVersion: number(2) };
    if !NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(system) {
        return Err(format!("the new version needs macOS {needs}"));
    }
    tool(Command::new("/usr/bin/codesign").args(["--verify", "--strict", "--deep"]).arg(app))?;
    let said = tool(Command::new(app.join("Contents/MacOS/drift")).arg("--version"))?;
    if said.trim() == format!("Drift {version}") { Ok(()) } else { Err("the new version doesn't run here".into()) }
}

/// Has two folders change places in one step.
fn swap(one: &Path, other: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let name = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes());
    let (from, to) = (name(one)?, name(other)?);
    // SAFETY: two strings that end in a nought, read and not kept.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() != Some(libc::ENOTSUP) {
        return Err(error);
    }
    // A disk that can't do that takes three steps, and the old one goes back if the second fails.
    let aside = other.with_file_name(".Drift-before.app");
    let _ = std::fs::remove_dir_all(&aside);
    std::fs::rename(other, &aside)?;
    if let Err(error) = std::fs::rename(one, other) {
        std::fs::rename(&aside, other)?;
        return Err(error);
    }
    std::fs::rename(&aside, one)
}

/// Clears away the image an update came from, once it's in, and what's left of one that was cut
/// short.
pub fn tidy() {
    let beside = bundle().map(|app| app.with_file_name(BESIDE));
    std::thread::spawn(move || {
        if let Some(beside) = beside {
            let _ = std::fs::remove_dir_all(beside);
        }
        // One that's still open from the last run, which would be in the way of the next try.
        let_go(&folder().join("image"));
        // Asked only now, as one may have been fetched meanwhile.
        if ready(&kept()).is_none() {
            let _ = std::fs::remove_dir_all(folder());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{Signature, SigningKey, signature::Signer};

    /// A key for these tests alone, and its public half as Drift is given it.
    fn keys() -> (SigningKey, String) {
        let key = SigningKey::from_slice(&[7; 32]).unwrap();
        let public = util::base64(&key.verifying_key().to_encoded_point(false).as_bytes()[1..]);
        (key, public)
    }

    fn page(url: &str, key: &SigningKey) -> Value {
        let dmg = "ab".repeat(32);
        let signature: Signature = key.sign(signed_text("9.0.0", &dmg).as_bytes());
        json!({ "version": "9.0.0", SYSTEM: { "version": "9.0.0", "dmg": { "url": url, "sha256": dmg }, "signature": util::base64(&signature.to_bytes()) } })
    }

    #[test]
    fn only_takes_files_over_https() {
        let (key, public) = keys();
        let real = "https://example.com/update.json";
        assert!(offered(&page("https://example.com/a", &key), real, &public).is_ok());
        assert!(offered(&page("http://example.com/a", &key), real, &public).is_err());
        assert!(offered(&page("http://127.0.0.1:1/a", &key), real, &public).is_err());
        assert!(offered(&json!({ "version": "../../x" }), real, &public).is_err());
        // Out for Windows and not yet for the Mac.
        assert_eq!(offered(&json!({ "version": "9.0.0" }), real, &public), Ok(Value::Null));
    }

    #[test]
    fn refuses_what_is_not_signed() {
        let (key, public) = keys();
        let good = page("https://example.com/a", &key);
        let refused = |page: &Value, key: &str| offered(page, "https://example.com/", key).is_err();
        assert!(!refused(&good, &public));
        assert!(refused(&good, KEY));
        // With no key there's nothing to trust.
        assert!(refused(&good, ""));
        for (part, value) in [("version", json!("9.0.1")), ("signature", json!("")), ("dmg", json!({ "url": "https://example.com/a", "sha256": "ee".repeat(32) }))] {
            let mut changed = good.clone();
            changed[SYSTEM][part] = value;
            assert!(refused(&changed, &public), "{part}");
        }
    }

    #[test]
    fn reads_the_signatures_the_release_script_makes() {
        // The key, text and signature from the same test in the Windows host, made with .NET.
        let key = "bmZEelqTgfGqxS8iH7Jqyu7tTGX31y9G/dJGlhcVl5U5bngeZWeAB5Jkqh32FL+3HaKXDswavY0gPLw+3DgAVw==";
        let text = format!("Drift 9.0.0\nsetup {}\nportable {}\n", "ab".repeat(32), "cd".repeat(32));
        let signature = "tuqspjO9Em1izZulId+h3xHKNg8AMZX4JchIFOPJEGdS1LIeZpHXuO2XOUzo3enCeFR+Rw5FU4H/4XAOg1iUsQ==";
        assert!(genuine(text.as_bytes(), signature, key));
        assert!(!genuine(b"Drift 9.0.1", signature, key));
    }

    #[test]
    fn knows_which_is_newer() {
        assert!(newer("1.13.0", "1.12.0"));
        assert!(newer("1.10.0", "1.9.8"));
        assert!(!newer("1.12.0", "1.12.0"));
        assert!(!newer("1.9.9", "1.12.0"));
    }

    #[test]
    fn folders_change_places() {
        let folder = std::env::temp_dir().join(format!("drift-swap-{}", std::process::id()));
        let (old, new) = (folder.join("Drift.app"), folder.join(BESIDE));
        for (path, text) in [(&old, "old"), (&new, "new")] {
            std::fs::create_dir_all(path).unwrap();
            std::fs::write(path.join("is"), text).unwrap();
        }
        swap(&new, &old).unwrap();
        assert_eq!(std::fs::read_to_string(old.join("is")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(new.join("is")).unwrap(), "old");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
