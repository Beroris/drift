//! Small things everything else leans on: wide strings, where Drift keeps its files, a log.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SPACE};

/// How long this run has been going. The first call starts the count: see `main`.
pub fn running_for() -> std::time::Duration {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

/// A string as Windows takes it: UTF-16 with a zero on the end.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Whether a key that can press something in a page has gone down since this was last asked, by itself:
/// with Ctrl, Alt or the Windows key it's a shortcut. One that was down already doesn't count. Pages in this app get their keys from another
/// process, which only tells of some of them.
pub fn key_pressed() -> bool {
    // Every one is asked about: that's what has them forgotten.
    let look = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) };
    let gone_down = |key: u16| {
        let now = look(key);
        let before = HELD.with(|held| if now < 0 { !held.borrow_mut().insert(key) } else { held.borrow_mut().remove(&key) });
        now != 0 && !before
    };
    let shortcut = [VK_CONTROL.0, VK_MENU.0, VK_LWIN.0, VK_RWIN.0].into_iter().filter(|key| look(*key) != 0).count() > 0;
    let keys = [VK_RETURN.0, VK_SPACE.0].into_iter().chain(u16::from(b'0')..=u16::from(b'9')).chain(u16::from(b'A')..=u16::from(b'Z'));
    keys.filter(|key| gone_down(*key)).count() > 0 && !shortcut
}

thread_local! {
    /// The keys that were down when [`key_pressed`] last looked.
    static HELD: std::cell::RefCell<std::collections::HashSet<u16>> = std::cell::RefCell::default();
}

pub fn key_held(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

pub fn contains(rect: &RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

/// A portable copy has "Portable" in its file name and keeps everything beside itself.
pub fn is_portable() -> bool {
    static PORTABLE: OnceLock<bool> = OnceLock::new();
    *PORTABLE.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.file_stem().map(|name| name.to_string_lossy().to_ascii_lowercase().contains("portable")))
            .unwrap_or(false)
    })
}

/// A test run, started with `DRIFT_TEST`: its window stays behind every other and must never take
/// the keyboard from whoever is at the PC.
pub fn quiet() -> bool {
    static QUIET: OnceLock<bool> = OnceLock::new();
    *QUIET.get_or_init(|| std::env::var_os("DRIFT_TEST").is_some())
}

/// Where settings, the session, history, filter lists and extensions are kept.
///
/// `DRIFT_DATA_DIR` moves everything, the browser's own profile included, which is how tests run
/// without touching the real one.
pub fn data_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = data_folder();
        let _ = std::fs::create_dir_all(&dir);
        dir
    })
    .clone()
}

/// Where [`data_dir`] is, without making it: `drift mcp` only needs its name.
pub fn data_folder() -> PathBuf {
    if let Some(dir) = std::env::var_os("DRIFT_DATA_DIR") {
        PathBuf::from(dir)
    } else if is_portable() {
        std::env::current_exe().ok().and_then(|exe| exe.parent().map(|folder| folder.join("Drift settings"))).unwrap_or_else(|| PathBuf::from("Drift settings"))
    } else {
        match std::env::var_os("APPDATA") {
            Some(roaming) => PathBuf::from(roaming).join("Drift"),
            None => PathBuf::from("Drift settings"),
        }
    }
}

/// Where the browser engine keeps cookies, cache and site storage. It's large and belongs to
/// this PC, so the installed app keeps it out of the roaming profile.
pub fn profile_dir() -> PathBuf {
    let dir = if std::env::var_os("DRIFT_DATA_DIR").is_some() || is_portable() {
        data_dir().join("profile")
    } else {
        match std::env::var_os("LOCALAPPDATA") {
            Some(local) => PathBuf::from(local).join("Drift").join("profile"),
            None => data_dir().join("profile"),
        }
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// The folder Windows keeps downloads in.
pub fn downloads_dir() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let folder = path.to_string().ok().map(PathBuf::from);
        windows::Win32::System::Com::CoTaskMemFree(Some(path.0 as _));
        folder
    }
}

/// Whether `DRIFT_DEV` is set: the interface loads from the `ui` folder on disk, the browser's
/// developer tools open on the interface, and the log is written.
pub fn dev() -> bool {
    static DEV: OnceLock<bool> = OnceLock::new();
    *DEV.get_or_init(|| std::env::var_os("DRIFT_DEV").is_some())
}

/// Adds a line to `drift.log` in the data folder. Only in a debug build or with `DRIFT_DEV`.
pub fn log(line: &str) {
    if !cfg!(debug_assertions) && !dev() {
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

/// The version of the browser engine in use, such as `159.0.4402.55`, once it has started.
pub static ENGINE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn engine() -> &'static str {
    ENGINE.get().map_or("150.0.0.0", String::as_str)
}

/// Bytes as base64 text.
pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = u32::from(chunk[0]) << 16 | u32::from(*chunk.get(1).unwrap_or(&0)) << 8 | u32::from(*chunk.get(2).unwrap_or(&0));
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
