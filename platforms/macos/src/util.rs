//! Small things everything else leans on: where Drift keeps its files, a log, strings.

use objc2::rc::Retained;
use objc2_foundation::{NSString, NSURL};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

/// A test run, started with `DRIFT_TEST`: the window stays behind every other and Drift never
/// takes the keyboard from whoever is at the Mac.
pub fn quiet() -> bool {
    static QUIET: OnceLock<bool> = OnceLock::new();
    *QUIET.get_or_init(|| std::env::var_os("DRIFT_TEST").is_some())
}

/// Whether `DRIFT_DEV` is set: the interface loads from the `ui` folder on disk, it can be
/// inspected, and the log is written.
pub fn dev() -> bool {
    static DEV: OnceLock<bool> = OnceLock::new();
    *DEV.get_or_init(|| std::env::var_os("DRIFT_DEV").is_some())
}

/// A copy with a data folder of its own is a browser of its own: no handing over to the copy
/// that's running, and a website data store of its own.
pub fn own_profile() -> bool {
    std::env::var_os("DRIFT_DATA_DIR").is_some()
}

/// Where settings, the session, history and extensions are kept: `~/Library/Application
/// Support/Drift`, or `DRIFT_DATA_DIR`. Made if it isn't there.
pub fn data_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = data_folder();
        let _ = std::fs::create_dir_all(&dir);
        dir
    })
    .clone()
}

/// The same, only named: nothing is made.
pub fn data_folder() -> PathBuf {
    match std::env::var_os("DRIFT_DATA_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => match std::env::home_dir() {
            Some(home) => home.join("Library/Application Support/Drift"),
            None => PathBuf::from("Drift settings"),
        },
    }
}

/// A folder macOS keeps for this user alone: `name` is one of `confstr`'s. It's the same whatever
/// the environment says, for a program started by another with an environment of its own.
pub fn own_folder(name: libc::c_int) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut path = vec![0u8; libc::PATH_MAX as usize];
    let length = unsafe { libc::confstr(name, path.as_mut_ptr().cast(), path.len()) };
    path.truncate(length.checked_sub(1).filter(|length| *length > 0)?);
    Some(PathBuf::from(std::ffi::OsString::from_vec(path)))
}

/// The folder files are downloaded to unless the settings name another.
pub fn downloads_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Downloads")).filter(|folder| folder.is_dir())
}

/// Adds a line to `drift.log` in the data folder. Only in a debug build, or with `DRIFT_DEV` or
/// `DRIFT_TEST`.
pub fn log(line: &str) {
    if !cfg!(debug_assertions) && !dev() && !quiet() {
        return;
    }
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    let since = START.get_or_init(std::time::Instant::now).elapsed().as_millis();
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir().join("drift.log")) {
        let _ = writeln!(file, "[{since:>7}] {line}");
    }
}

#[macro_export]
macro_rules! log {
    ($($part:tt)*) => { $crate::util::log(&format!($($part)*)) };
}

/// Text with `%20` and the like put back.
pub fn decoded(text: &str) -> String {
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

/// Bytes as base64 text.
pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for place in 0..4 {
            if place <= chunk.len() {
                text.push(LETTERS[(group >> (18 - 6 * place) & 63) as usize] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// The system and its version alone, such as "macOS 15.4".
pub fn system() -> String {
    let now = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    let patch = if now.patchVersion > 0 { format!(".{}", now.patchVersion) } else { String::new() };
    format!("macOS {}.{}{patch}", now.majorVersion, now.minorVersion)
}

pub fn ns(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

/// An address as Foundation takes it, or None if it isn't one.
pub fn url(address: &str) -> Option<Retained<NSURL>> {
    NSURL::URLWithString(&ns(address))
}

pub fn url_text(url: Option<&NSURL>) -> String {
    url.and_then(|url| url.absoluteString()).map(|text| text.to_string()).unwrap_or_default()
}

/// Text made safe to put in an address's query.
pub fn encoded(text: &str) -> String {
    text.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) { (byte as char).to_string() } else { format!("%{byte:02X}") }).collect()
}

/// Text made safe to put in HTML.
pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// A name for a downloaded file that's safe to use in a folder: no slashes, no leading dot, not
/// empty, not too long.
pub fn safe_file_name(suggested: &str) -> String {
    let cleaned: String = suggested.chars().map(|letter| if letter == '/' || letter == ':' || letter == '\\' || letter.is_control() { '_' } else { letter }).collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    let mut name = if cleaned.is_empty() { "download".to_string() } else { cleaned };
    while name.len() > 200 {
        name.pop();
    }
    name
}

/// A path in `folder` for `name` that nothing is at yet: "name.zip", then "name 2.zip", and so on.
pub fn free_path(folder: &std::path::Path, name: &str) -> PathBuf {
    let first = folder.join(name);
    if !first.exists() {
        return first;
    }
    (2..10_000).map(|number| folder.join(numbered(name, number))).find(|path| !path.exists()).unwrap_or(first)
}

/// "name 2.zip" for "name.zip".
pub fn numbered(name: &str, number: u32) -> String {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_string(), format!(".{extension}")),
        _ => (name.to_string(), String::new()),
    };
    format!("{stem} {number}{extension}")
}

/// What an error says, asked without objc2's debug checks: some of WebKit's errors are proxies
/// (WKNSError) that answer `localizedDescription` without the class saying it has it.
pub fn error_text(error: &objc2_foundation::NSError) -> String {
    let send: unsafe extern "C-unwind" fn(*const objc2_foundation::NSError, objc2::runtime::Sel) -> *mut NSString = unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as unsafe extern "C-unwind" fn()) };
    let text = unsafe { send(error, objc2::sel!(localizedDescription)) };
    unsafe { text.as_ref() }.map(|text| text.to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        assert_eq!(safe_file_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_file_name(".hidden"), "hidden");
        assert_eq!(safe_file_name("  "), "download");
        assert_eq!(safe_file_name("report: final.pdf"), "report_ final.pdf");
        assert!(safe_file_name(&"a".repeat(500)).len() <= 200);
    }

    #[test]
    fn free_paths() {
        let folder = std::env::temp_dir().join(format!("drift-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(free_path(&folder, "a.zip"), folder.join("a.zip"));
        std::fs::write(folder.join("a.zip"), b"").unwrap();
        assert_eq!(free_path(&folder, "a.zip"), folder.join("a 2.zip"));
        std::fs::write(folder.join("noext"), b"").unwrap();
        assert_eq!(free_path(&folder, "noext"), folder.join("noext 2"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn base64_and_escaping() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(escape_html("<a href=\"x\">'&'</a>"), "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;");
        assert_eq!(encoded("a b/ü"), "a%20b%2F%C3%BC");
    }
}
