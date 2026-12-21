//! Keeping Drift current.
//!
//! Once a day at most, Drift fetches one small file that names the newest version for Linux, where
//! its files are, what they hash to, and a signature over all that. The file for this kind of copy
//! is then fetched and checked. How it goes in depends on where this copy came from:
//!
//! - One unpacked into a folder its owner can write to, such as `~/.local`, has its files replaced
//!   as Drift closes, or at once when somebody presses the button.
//! - One from the `.deb` belongs to the system. Putting a package in takes the administrator's
//!   password, so it only happens when somebody presses the button, and the system asks.
//! - Any other copy, such as one just built, isn't Drift's to replace and never updates.
//!
//! When to look and what to say about it is the interface's business: `ui/chrome/update.js`.

use crate::{bridge, log, net, util};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use serde_json::{Value, json};
use sha2::Digest;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where the newest version is named: the same file every copy of Drift reads.
const ADDRESS: &str = "https://raw.githubusercontent.com/Beroris/drift/main/update.json";
/// The public half of the key releases are signed with: see `platforms/windows/src/update.rs`.
/// A version that isn't signed with the other half is refused.
const KEY: &str = "WawKb742WQ9mZ5ileBArbBSUBfLdWLK14HyJZHeVAqvhHmowPJO5lP1+82kd936BvBlwO37iWqHHBac1U7Wq/A==";
/// The part of the file that's about this system.
const SYSTEM: &str = concat!("linux-", env!("DRIFT_ARCH"));

/// What Drift is started with, as the administrator, to put a package in.
pub const PUT_IN: &str = "--put-in-update";

const PAGE_LIMIT: usize = 64 * 1024;
const FILE_LIMIT: usize = 64 * 1024 * 1024;
/// How many times an update that fails is tried before it's left to the person.
const TRIES: u64 = 2;
const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// Put in by the system, from the `.deb`.
    Package,
    /// Unpacked into a folder its owner can write to.
    Folder,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Package => "deb",
            Kind::Folder => "tar",
        }
    }
}

/// What came of trying to put a version in.
#[derive(PartialEq, Debug)]
enum Outcome {
    Done,
    /// The password was asked for and not given, which is nobody's failure.
    Refused,
    Failed,
}

/// What kind of copy this is, or None for one that isn't Drift's to replace.
fn kind() -> Option<Kind> {
    let exe = util::exe();
    if exe == Path::new("/usr/bin/drift") {
        let ours = Path::new("/var/lib/dpkg/info/drift.list").is_file() && glib::find_program_in_path("pkexec").is_some();
        return ours.then_some(Kind::Package);
    }
    let prefix = prefix(&exe)?;
    let writable = |folder: &str| {
        let folder = gio::File::for_path(prefix.join(folder));
        folder.query_info("access::can-write", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).is_ok_and(|info| info.boolean("access::can-write"))
    };
    let whole = prefix.join(format!("share/applications/{}.desktop", crate::ID)).is_file();
    (whole && writable("bin") && writable("share/applications")).then_some(Kind::Folder)
}

/// The folder a copy was unpacked into, from where its program is: `<folder>/bin/drift`.
fn prefix(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    (exe.file_name()? == "drift" && bin.file_name()? == "bin").then(|| bin.parent().map(Path::to_path_buf))?
}

/// The address and key in use. A copy with a data folder of its own, which is a test, can be
/// pointed somewhere else.
fn source() -> (String, String) {
    if util::apart() && let Ok(address) = std::env::var("DRIFT_UPDATE_FROM") {
        return (address, std::env::var("DRIFT_UPDATE_KEY").unwrap_or_default());
    }
    (ADDRESS.to_string(), KEY.to_string())
}

/// Where a fetched version waits.
fn folder() -> PathBuf {
    util::cache_dir().join("updates")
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

/// Compares two versions, each numbers with dots between.
fn newer(offered: &str, have: &str) -> bool {
    let parts = |version: &str| version.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(offered) > parts(have)
}

fn hash_of(bytes: &[u8]) -> String {
    util::hex(&sha2::Sha256::digest(bytes))
}

/// Where a fetched file waits, if it's the newest version, and for this kind of copy.
fn ready(state: &Value) -> Option<PathBuf> {
    let offer = state.get("offer")?;
    let path = folder().join(file_name(offer));
    (newer(word(offer, "version"), CURRENT) && word(state, "fetched") == word(offer, "sha256") && kind()?.name() == word(offer, "kind") && path.is_file()).then_some(path)
}

fn file_name(offer: &Value) -> String {
    let end = if word(offer, "kind") == Kind::Package.name() { "deb" } else { "tar.gz" };
    format!("drift-{}.{end}", word(offer, "version"))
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
        "kind": kind().map(Kind::name),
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
fn signed_text(version: &str, deb: &str, tar: &str) -> String {
    format!("Drift {version} {SYSTEM}\ndeb {deb}\ntar {tar}\n")
}

fn is_version(version: &str) -> bool {
    !version.is_empty() && version.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.')
}

/// What the file at the address says, as far as this copy needs it. Null if there's nothing in it
/// for this system.
fn offered(page: &Value, kind: Kind, address: &str, key: &str) -> Result<Value, String> {
    let bad = || "The update file doesn't make sense.".to_string();
    if !is_version(word(page, "version")) {
        return Err(bad());
    }
    let Some(ours) = page.get(SYSTEM) else { return Ok(Value::Null) };
    let version = word(ours, "version");
    let hash = |kind: Kind| ours.get(kind.name()).map_or("", |file| word(file, "sha256")).to_ascii_lowercase();
    let (deb, tar) = (hash(Kind::Package), hash(Kind::Folder));
    let url = ours.get(kind.name()).map_or("", |file| word(file, "url"));
    let whole = |hash: &str| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
    // Only a test, whose own address is plain http, may fetch over plain http.
    let safe = url.starts_with("https://") || (address.starts_with("http://127.0.0.1:") && url.starts_with("http://127.0.0.1:"));
    if !is_version(version) || !safe || !whole(&deb) || !whole(&tar) {
        return Err(bad());
    }
    let signature = word(ours, "signature");
    if !genuine(signed_text(version, &deb, &tar).as_bytes(), signature, key) {
        return Err("The update isn't signed by Drift's maker. It wasn't used.".into());
    }
    let notes = Some(word(ours, "notes")).filter(|notes| notes.starts_with("https://")).unwrap_or("");
    let sha256 = if kind == Kind::Package { &deb } else { &tar };
    Ok(json!({ "version": version, "notes": notes, "url": url, "kind": kind.name(), "sha256": sha256, "deb": deb, "tar": tar, "signature": signature }))
}

/// Whether `signature` was made over `signed` with the other half of `key` (ECDSA, P-256).
fn genuine(signed: &[u8], signature: &str, key: &str) -> bool {
    use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
    let (signature, key) = (glib::base64_decode(signature), glib::base64_decode(key));
    if key.len() != 64 {
        return false;
    }
    // 4 says that both halves of the point follow.
    let Ok(key) = VerifyingKey::from_sec1_bytes(&[&[4], key.as_slice()].concat()) else { return false };
    Signature::from_slice(&signature).is_ok_and(|signature| key.verify(signed, &signature).is_ok())
}

/// Asks which version is the newest. Answers with how things stand, and `error` if it couldn't be
/// asked. Runs on a worker thread.
pub fn check() -> Value {
    let Some(kind) = kind() else { return state() };
    let (address, key) = source();
    let found = net::get(&address, PAGE_LIMIT).and_then(|page| serde_json::from_slice::<Value>(&page).map_err(|_| "The update file couldn't be read.".to_string())).and_then(|page| offered(&page, kind, &address, &key));
    match found {
        Ok(offer) => {
            keep(|state| {
                state["checked"] = json!(util::now());
                state["offer"] = offer;
            });
            state_with(None)
        }
        Err(error) => {
            // One that can't be reached is left until tomorrow too.
            keep(|state| state["missed"] = json!(util::now()));
            state_with(Some(error))
        }
    }
}

/// Whether it's been a day since Drift last looked.
pub fn due() -> bool {
    let state = kept();
    let last = ["checked", "missed"].iter().filter_map(|name| state.get(name).and_then(Value::as_u64)).max().unwrap_or(0);
    // A clock that has been set back would otherwise put it off for good.
    util::now().checked_sub(last).is_none_or(|since| since > 24 * 60 * 60 * 1000)
}

/// Fetches the newest version, checks it, and leaves it ready to go in. Runs on a worker thread.
pub fn fetch() -> Value {
    let kept = kept();
    if ready(&kept).is_some() || kind().is_none() {
        return state_with(None);
    }
    let offer = kept.get("offer").cloned().unwrap_or(Value::Null);
    let fetched = fetch_file(&offer);
    if fetched.is_ok() {
        keep(|state| state["fetched"] = json!(word(&offer, "sha256")));
    }
    state_with(fetched.err())
}

fn fetch_file(offer: &Value) -> Result<(), String> {
    if !newer(word(offer, "version"), CURRENT) {
        return Err("There's nothing newer.".into());
    }
    let bytes = net::get(word(offer, "url"), FILE_LIMIT)?;
    if hash_of(&bytes) != word(offer, "sha256") {
        return Err("The download doesn't match what was published. It wasn't kept.".into());
    }
    let failed = |_| "The update couldn't be saved.".to_string();
    let _ = std::fs::remove_dir_all(folder());
    std::fs::create_dir_all(folder()).map_err(failed)?;
    let path = folder().join(file_name(offer));
    let part = path.with_extension("part");
    util::write(&part, &bytes).map_err(failed)?;
    std::fs::rename(&part, &path).map_err(failed)
}

// ---------------------------------------------------------------------------------------------
// Putting it in
// ---------------------------------------------------------------------------------------------

/// Whether an update goes in by itself as Drift closes: only one that needs no password, with
/// updates set to automatic, and not one that keeps failing.
pub fn wanted(settings: &Value) -> bool {
    let state = kept();
    !matches!(word(settings, "updates"), "ask" | "off") && kind() == Some(Kind::Folder) && ready(&state).is_some() && tries(&state) < TRIES
}

/// Puts in the version that was fetched. A program can be replaced here while it runs, so Drift
/// may be open or closed. Answers None if it's in, or else how things stand. It waits for the
/// password, so it's for a worker thread while there's a window.
pub fn put_in() -> Option<Value> {
    let state = kept();
    let (Some(kind), Some(file)) = (kind(), ready(&state)) else { return Some(state_with(Some("There's no update waiting.".into()))) };
    let offer = &state["offer"];
    let version = word(offer, "version").to_string();
    // It may have waited there for days: it's only used if it's still what was published.
    let whole = std::fs::read(&file).is_ok_and(|bytes| hash_of(&bytes) == word(offer, "sha256"));
    let outcome = match kind {
        _ if !whole => Outcome::Failed,
        Kind::Package => ask_system(offer, &file),
        Kind::Folder => prefix(&util::exe()).map_or(Outcome::Failed, |prefix| match unpack(&file, &version, &prefix) {
            Ok(()) => Outcome::Done,
            Err(error) => {
                log!("updates: {error}");
                Outcome::Failed
            }
        }),
    };
    log!("updates: {version} {outcome:?}");
    if outcome == Outcome::Refused {
        return Some(state_with(None));
    }
    keep(|state| {
        if outcome == Outcome::Done {
            state["from"] = json!(CURRENT);
            // This run is still the old version, and would put it in again as it closes.
            state["fetched"] = json!("");
        } else {
            let times = tries(state) + 1;
            state["tried"] = json!({ "version": version, "times": times });
            if !whole {
                state["fetched"] = json!("");
            }
        }
    });
    (outcome != Outcome::Done).then(|| state_with(Some(format!("Drift {version} couldn’t be put in"))))
}

/// Puts the files of an unpacked version in place of the ones in `prefix`.
fn unpack(archive: &Path, version: &str, prefix: &Path) -> Result<(), String> {
    let into = folder().join("new");
    let _ = std::fs::remove_dir_all(&into);
    std::fs::create_dir_all(&into).map_err(|error| error.to_string())?;
    let done = Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(&into).args(["--no-same-owner", "--strip-components=1"]).stdin(Stdio::null()).status();
    let result = match done {
        Ok(status) if status.success() => replace(&into, version, prefix),
        Ok(status) => Err(format!("tar: {status}")),
        Err(error) => Err(format!("tar: {error}")),
    };
    let _ = std::fs::remove_dir_all(&into);
    result
}

/// Puts every file in `from` at the same place in `prefix`. Each is copied beside the one it
/// replaces first, so nothing has changed if there's no room, and each changes in one step.
fn replace(from: &Path, version: &str, prefix: &Path) -> Result<(), String> {
    // A version made for a newer system than this one wouldn't start, and there'd be no Drift left
    // to put that right.
    let said = Command::new(from.join("bin/drift")).arg("--version").stdin(Stdio::null()).output().map_err(|error| error.to_string())?;
    if !said.status.success() || String::from_utf8_lossy(&said.stdout).trim() != format!("Drift {version}") {
        return Err(format!("the new version doesn't run here: {}", String::from_utf8_lossy(&said.stderr).trim()));
    }
    let mut files = Vec::new();
    list(from, &mut files).map_err(|error| error.to_string())?;
    // The program goes last: until it has, this is still the old version.
    files.sort_by_key(|file| file.ends_with("bin/drift"));
    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
    let copied = files.iter().try_for_each(|file| {
        let place = prefix.join(file.strip_prefix(from).map_err(std::io::Error::other)?);
        if let Some(parent) = place.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut beside = place.clone().into_os_string();
        beside.push(".new");
        moves.push((beside.clone().into(), place));
        std::fs::copy(file, &beside).map(|_| ())
    });
    let moved = copied.and_then(|()| moves.iter().try_for_each(|(beside, place)| std::fs::rename(beside, place)));
    if moved.is_err() {
        for (beside, _) in &moves {
            let _ = std::fs::remove_file(beside);
        }
    }
    moved.map_err(|error| error.to_string())
}

/// The ordinary files under `folder`.
fn list(folder: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(&entry.path(), files)?;
        } else if kind.is_file() {
            files.push(entry.path());
        }
    }
    Ok(())
}

/// Has the system put the package in, which asks for the administrator's password.
fn ask_system(offer: &Value, file: &Path) -> Outcome {
    let mut command = Command::new("pkexec");
    command.arg(util::exe()).arg(PUT_IN).args(["version", "deb", "tar", "signature"].map(|name| word(offer, name))).arg(file);
    match command.stdin(Stdio::null()).status().map(|status| status.code()) {
        Ok(Some(0)) => Outcome::Done,
        // The dialog was shut, or there's nobody who may.
        Ok(Some(126 | 127)) => Outcome::Refused,
        _ => Outcome::Failed,
    }
}

/// The administrator's part, in a process of its own: `drift --put-in-update <version> <hash of
/// the .deb> <hash of the .tar.gz> <signature> <file>`. Whoever started it has only been asked for a
/// password, so nothing they say is believed: the package is copied to where only the
/// administrator can change it, and goes in only if it's signed, newer than this copy, and whole.
pub fn put_in_package(words: &[String]) -> Result<(), String> {
    let [version, deb, tar, signature, file] = words else { return Err("It takes five words.".into()) };
    // /run belongs to the administrator, and goes when the computer is turned off.
    let own = PathBuf::from(format!("/run/drift-update-{}", util::word()));
    let made = std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o755).create(&own);
    made.map_err(|error| format!("{}: {error}", own.display()))?;
    let package = own.join("drift.deb");
    let result = vetted(version, deb, tar, signature, Path::new(file), KEY).and_then(|bytes| std::fs::write(&package, bytes).map_err(|error| error.to_string())).and_then(|()| {
        let mut command = Command::new("/usr/bin/apt-get");
        command.env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").env("DEBIAN_FRONTEND", "noninteractive").env("LC_ALL", "C.UTF-8");
        command.args(["install", "-y", "--no-remove", "-o", "DPkg::Lock::Timeout=60"]).arg(&package).stdin(Stdio::null());
        match command.status() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!("apt-get: {status}")),
            Err(error) => Err(format!("apt-get: {error}")),
        }
    });
    let _ = std::fs::remove_dir_all(&own);
    result
}

/// The package in `file`, if Drift's maker signed it and it's newer than this copy.
fn vetted(version: &str, deb: &str, tar: &str, signature: &str, file: &Path, key: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if !is_version(version) || !newer(version, CURRENT) {
        return Err("That isn't newer.".into());
    }
    if !genuine(signed_text(version, deb, tar).as_bytes(), signature, key) {
        return Err("That isn't signed by Drift's maker.".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file).and_then(|file| file.take(FILE_LIMIT as u64 + 1).read_to_end(&mut bytes)).map_err(|error| error.to_string())?;
    if hash_of(&bytes) != deb { Err("That isn't the package that was signed.".into()) } else { Ok(bytes) }
}

/// Clears away the file an update came from, once it's in.
pub fn tidy() {
    if folder().exists() && ready(&kept()).is_none() {
        std::thread::spawn(|| std::fs::remove_dir_all(folder()));
    }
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

    fn sign(key: &SigningKey, version: &str, deb: &str, tar: &str) -> String {
        let signature: Signature = key.sign(signed_text(version, deb, tar).as_bytes());
        util::base64(&signature.to_bytes())
    }

    fn page(url: &str, key: &SigningKey) -> Value {
        let (deb, tar) = ("ab".repeat(32), "cd".repeat(32));
        json!({ "version": "9.0.0", SYSTEM: { "version": "9.0.0", "deb": { "url": url, "sha256": deb }, "tar": { "url": url, "sha256": tar }, "signature": sign(key, "9.0.0", &deb, &tar) } })
    }

    #[test]
    fn only_takes_files_over_https() {
        let (key, public) = keys();
        let real = "https://example.com/update.json";
        assert!(offered(&page("https://example.com/a", &key), Kind::Folder, real, &public).is_ok());
        assert!(offered(&page("http://example.com/a", &key), Kind::Folder, real, &public).is_err());
        assert!(offered(&page("http://127.0.0.1:1/a", &key), Kind::Folder, real, &public).is_err());
        assert!(offered(&json!({ "version": "../../x" }), Kind::Folder, real, &public).is_err());
        // Out for Windows and not yet for Linux.
        assert_eq!(offered(&json!({ "version": "9.0.0" }), Kind::Folder, real, &public), Ok(Value::Null));
    }

    #[test]
    fn refuses_what_is_not_signed() {
        let (key, public) = keys();
        let good = page("https://example.com/a", &key);
        let refused = |page: &Value, key: &str| offered(page, Kind::Package, "https://example.com/", key).is_err();
        assert!(!refused(&good, &public));
        assert!(refused(&good, KEY));
        // With no key there's nothing to trust.
        assert!(refused(&good, ""));
        for (part, value) in [("version", json!("9.0.1")), ("signature", json!("")), ("tar", json!({ "url": "https://example.com/a", "sha256": "ee".repeat(32) }))] {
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
    fn the_administrator_believes_nothing_it_is_told() {
        let (key, public) = keys();
        let file = std::env::temp_dir().join(format!("drift-vetted-{}", std::process::id()));
        std::fs::write(&file, b"package").unwrap();
        let (deb, tar) = (hash_of(b"package"), "cd".repeat(32));
        let signature = sign(&key, "9.0.0", &deb, &tar);
        assert!(vetted("9.0.0", &deb, &tar, &signature, &file, &public).is_ok());
        assert!(vetted("9.0.0", &deb, &tar, &signature, &file, KEY).is_err());
        assert!(vetted("9.0.1", &deb, &tar, &signature, &file, &public).is_err());
        // An old version, though signed, would bring its old faults back.
        assert!(vetted("0.1.0", &deb, &tar, &sign(&key, "0.1.0", &deb, &tar), &file, &public).is_err());
        std::fs::write(&file, b"another").unwrap();
        assert!(vetted("9.0.0", &deb, &tar, &signature, &file, &public).is_err());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn knows_where_it_was_unpacked() {
        assert_eq!(prefix(Path::new("/srv/a/.local/bin/drift")), Some("/srv/a/.local".into()));
        assert_eq!(prefix(Path::new("/srv/a/target/release/drift")), None);
    }
}
