//! Drift: a light web browser. A Win32 window, WebView2 for the pages, and one more WebView2
//! over them for the interface.
//!
//! One copy runs at a time. Starting Drift again hands any addresses to the copy that's running,
//! and `drift --quit` asks it to close, which the installer uses.

#![windows_subsystem = "windows"]

mod app;
mod away;
mod bridge;
mod downloads;
mod ext;
mod jars;
mod leave;
mod links;
mod live;
mod lock;
mod media;
mod mini;
mod net;
mod page;
mod private;
mod rest;
mod secure;
mod util;
mod view;

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::{CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// What was asked for on the command line: addresses and files to open.
pub fn startup_addresses() -> Vec<String> {
    std::env::args().skip(1).filter(|argument| !argument.starts_with("--")).collect()
}

/// Whether Windows is set to dark apps.
pub fn system_dark() -> bool {
    let mut light = 1u32;
    let mut size = 4u32;
    let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut light as *mut u32 as _), Some(&mut size)) };
    read.is_ok() && light == 0
}

/// Hands addresses to the copy that's running, or asks it to quit. Returns true if there was one.
fn pass_to_running(addresses: &[String], quit: bool) -> bool {
    let find = |class| unsafe { FindWindowW(class, None) }.ok();
    // Private windows are only looked for to be closed: nothing else is theirs to be handed.
    let Some(running) = find(app::CLASS).or_else(|| if quit { find(private::CLASS) } else { None }) else { return false };
    if running.is_invalid() {
        return false;
    }
    unsafe {
        let mut result = 0usize;
        if quit {
            // Wait until it has really gone: the installer replaces the exe straight after.
            let mut process = 0u32;
            GetWindowThreadProcessId(running, Some(&mut process));
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, false, process);
            let _ = SendMessageTimeoutW(running, app::WM_APP_QUIT, WPARAM(0), LPARAM(0), SMTO_NORMAL, 15_000, Some(&mut result));
            if let Ok(handle) = handle {
                WaitForSingleObject(handle, 15_000);
                let _ = CloseHandle(handle);
            }
            return true;
        }
        let text: Vec<u16> = addresses.join("\n").encode_utf16().collect();
        let data = COPYDATASTRUCT { dwData: app::COPY_OPEN, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as *mut _ };
        // The running copy brings itself forward, which Windows allows the one that was clicked.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = SendMessageTimeoutW(running, WM_COPYDATA, WPARAM(0), LPARAM(&data as *const _ as isize), SMTO_NORMAL, 5_000, Some(&mut result));
    }
    true
}

fn main() {
    if std::env::args().any(|argument| argument == "--quit") {
        // Every copy closes, whichever data folder it uses, so the exe is free to replace.
        for _ in 0..8 {
            if !pass_to_running(&[], true) {
                break;
            }
        }
        return;
    }
    // Started by a copy that's restarting: wait until it has gone, so its place is free.
    if let Some(process) = std::env::args().find_map(|argument| argument.strip_prefix("--after=").and_then(|id| id.parse::<u32>().ok())) {
        unsafe {
            if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) {
                WaitForSingleObject(handle, 10_000);
                let _ = CloseHandle(handle);
            }
        }
    }
    // A copy with its own data folder is its own browser: tests run beside the real one.
    // So is a private window, which runs beside the window it was opened from.
    let own = std::env::var_os("DRIFT_DATA_DIR").is_some() || private::is();
    if !own {
        unsafe {
            let _mutex = CreateMutexW(None, true, w!("Local\\DriftBrowserRunning"));
            if GetLastError() == ERROR_ALREADY_EXISTS && pass_to_running(&startup_addresses(), false) {
                return;
            }
        }
    }
    std::panic::set_hook(Box::new(|panic| {
        let _ = std::fs::write(util::data_dir().join("crash.txt"), panic.to_string());
        util::log(&format!("PANIC {panic}"));
    }));
    log!("start {}", env!("CARGO_PKG_VERSION"));
    unsafe {
        let _ = OleInitialize(None);
        let hwnd = match app::create_window(system_dark()) {
            Ok(hwnd) => hwnd,
            Err(error) => {
                log!("no window: {error:?}");
                return;
            }
        };
        bridge::show_window(hwnd);
        if !private::is() {
            ext::tidy();
        }
        view::start();
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let _ = PCWSTR::null();
        let _ = HWND::default();
        OleUninitialize();
    }
    // Some settings only take hold when the engine starts, so Drift starts again for them.
    if app::app(|app| app.restart) {
        // Not while a private window holds it open with the old ones.
        private::close();
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg(format!("--after={}", std::process::id())).spawn();
        }
    }
}
