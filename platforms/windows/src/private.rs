//! Private windows: browsing that leaves nothing behind.
//!
//! A private window is another run of Drift (`drift --private`), not a second window of this one.
//! Both are served by the same browser engine, since they ask for the same profile folder with
//! the same switches, so what a private window adds is its own small host and its own pages. In
//! exchange nothing it does can reach the ordinary window's tabs, history or settings: in this
//! run every view is made in the engine's InPrivate mode, which keeps cookies and everything else
//! a site stores in memory, and the files Drift keeps are read but never written.
//!
//! Extensions don't run here: the engine keeps them out of InPrivate pages, and has no setting to
//! let one in.

use crate::app::{self, COPY_OPEN};
use crate::util::{self, wide};
use crate::{bridge, log};
use serde_json::{Map, Value};
use std::sync::OnceLock;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

/// The window's class has a name of its own, so that a link clicked in another app is never
/// handed to a private window.
pub const CLASS: PCWSTR = w!("DriftPrivateWindow");
/// Marks a Drift window with the data folder it belongs to, so copies that run side by side
/// don't take each other's windows for their own.
const MARK: PCWSTR = w!("DriftData");

/// Whether this run of Drift is a private window.
pub fn is() -> bool {
    static PRIVATE: OnceLock<bool> = OnceLock::new();
    *PRIVATE.get_or_init(|| std::env::args().any(|argument| argument == "--private"))
}

pub fn class() -> PCWSTR {
    if is() { CLASS } else { app::CLASS }
}

fn mark() -> HANDLE {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    util::data_dir().hash(&mut hash);
    HANDLE((hash.finish() as u32 as usize | 1) as *mut _)
}

pub fn marked(hwnd: HWND) {
    unsafe {
        let _ = SetPropW(hwnd, MARK, Some(mark()));
    }
}

/// The window of `class` that keeps its files where this run does.
fn find(class: PCWSTR) -> Option<HWND> {
    let mut after = None;
    loop {
        let found = unsafe { FindWindowExW(None, after, class, None) }.ok().filter(|found| !found.is_invalid())?;
        if unsafe { GetPropW(found, MARK) } == mark() {
            return Some(found);
        }
        after = Some(found);
    }
}

/// The private window, if one is open.
pub fn window() -> Option<HWND> {
    find(CLASS)
}

/// Hands addresses to another run's window, which opens them and comes to the front.
fn hand(to: HWND, addresses: &[String]) {
    let text: Vec<u16> = addresses.join("\n").encode_utf16().collect();
    let data = COPYDATASTRUCT { dwData: COPY_OPEN, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as *mut _ };
    unsafe {
        let mut process = 0u32;
        GetWindowThreadProcessId(to, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        let mut result = 0usize;
        let _ = SendMessageTimeoutW(to, WM_COPYDATA, WPARAM(0), LPARAM(&data as *const _ as isize), SMTO_ABORTIFHUNG, 3_000, Some(&mut result));
    }
}

fn run(arguments: &[String]) {
    let Ok(exe) = std::env::current_exe() else { return };
    match std::process::Command::new(exe).args(arguments).spawn() {
        // The new window is meant to come to the front, which Windows lets the one in front grant.
        Ok(child) => unsafe {
            let _ = AllowSetForegroundWindow(child.id());
        },
        Err(error) => log!("private: can't start: {error}"),
    }
}

/// Opens addresses in the private window, opening that first if it isn't there.
pub fn open(addresses: Vec<String>) {
    match window() {
        Some(window) => hand(window, &addresses),
        None => run(&[vec!["--private".to_string()], addresses].concat()),
    }
}

/// Opens an address in the ordinary window. For a private window, which has no settings or
/// history pages of its own.
pub fn open_outside(address: String) {
    match find(app::CLASS) {
        Some(window) => hand(window, &[address]),
        None => run(&[address]),
    }
}

/// The engine runs with one set of switches for as long as anything uses it. The run that
/// started it writes down which settings they came from, and a later one that joins it uses the
/// same.
pub fn note_switches(started: &Value) {
    if !is() {
        bridge::keep("engine", started);
    }
}

/// `settings`, with the ones the engine was started with in place of any changed since.
pub fn with_running(settings: &Value) -> Value {
    let mut all = settings.as_object().cloned().unwrap_or_else(Map::new);
    if let Value::Object(running) = bridge::stored("engine") {
        all.extend(running);
    }
    Value::Object(all)
}

/// Asks every private window of this copy to close, and waits a moment for it to go. For a
/// restart that changes the engine's switches, which can't happen while one holds it open.
pub fn close() {
    let Some(window) = window() else { return };
    unsafe {
        let _ = PostMessageW(Some(window), app::WM_APP_QUIT, WPARAM(0), LPARAM(0));
        for _ in 0..30 {
            if IsWindow(Some(window)) == BOOL(0) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

/// The window's name, which the taskbar and Alt+Tab show.
pub fn title() -> Vec<u16> {
    wide(if is() { "Drift: private window" } else { "Drift" })
}
