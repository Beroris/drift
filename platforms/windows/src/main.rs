//! Drift: a light web browser. A Win32 window, WebView2 for the pages, and one more WebView2
//! over them for the interface.
//!
//! One copy runs at a time. Starting Drift again hands any addresses to the copy that's running,
//! and `drift --quit` asks it to close, which the installer uses.

#![windows_subsystem = "windows"]

mod agents;
mod app;
mod away;
mod bridge;
mod downloads;
mod ext;
mod fetch;
mod grab;
mod import;
mod jars;
mod leave;
mod links;
mod live;
mod lock;
mod media;
mod mice;
mod mini;
mod net;
mod notify;
mod outlook;
mod page;
mod peek;
mod pipe;
mod pinch;
mod png;
mod private;
mod rest;
mod secure;
mod swipe;
mod sync;
mod system;
mod touchpad;
mod update;
mod util;
mod view;
mod work;

use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::{CreateMutexW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR, w};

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

/// The file a process was started from.
unsafe fn exe_of(process: HANDLE) -> Option<PathBuf> {
    let mut path = [0u16; 1024];
    let mut size = path.len() as u32;
    unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut size).ok()? };
    Some(PathBuf::from(String::from_utf16_lossy(&path[..size as usize])))
}

/// Asks every copy running from the file `exe` to close, and waits until they have: the installer
/// replaces that file straight after. Copies of Drift kept anywhere else are left alone.
/// With `helpers`, ends the `drift mcp` ones too, which have no window to ask.
fn quit_running(exe: &Path, helpers: bool) {
    let name = |path: &Path| path.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
    let wanted = name(exe);
    unsafe {
        let mut closing = Vec::new();
        let mut windowed = Vec::new();
        // A private window is a copy of its own, and holds the file as much as any.
        for class in [app::CLASS, private::CLASS] {
            let mut last = None;
            while let Ok(window) = FindWindowExW(None, last, class, None) {
                last = Some(window);
                let mut process = 0u32;
                GetWindowThreadProcessId(window, Some(&mut process));
                windowed.push(process);
                let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, process) else { continue };
                if exe_of(handle).is_some_and(|path| name(&path) == wanted) {
                    let _ = PostMessageW(Some(window), app::WM_APP_QUIT, WPARAM(0), LPARAM(0));
                    closing.push(handle);
                } else {
                    let _ = CloseHandle(handle);
                }
            }
        }
        for handle in closing {
            WaitForSingleObject(handle, 15_000);
            let _ = CloseHandle(handle);
        }
        if helpers {
            pipe::end_helpers(exe, &windowed);
        }
    }
}

/// Hands addresses to the copy that's running. Returns true if there was one.
fn pass_to_running(addresses: &[String]) -> bool {
    let Ok(running) = (unsafe { FindWindowW(app::CLASS, None) }) else { return false };
    if running.is_invalid() {
        return false;
    }
    unsafe {
        let mut result = 0usize;
        let text: Vec<u16> = addresses.join("\n").encode_utf16().collect();
        let data = COPYDATASTRUCT { dwData: app::COPY_OPEN, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as *mut _ };
        // The running copy brings itself forward, which Windows allows the one that was clicked.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = SendMessageTimeoutW(running, WM_COPYDATA, WPARAM(0), LPARAM(&data as *const _ as isize), SMTO_NORMAL, 5_000, Some(&mut result));
    }
    true
}

fn main() {
    // Before anything has Windows look for a DLL: a portable Drift runs from wherever it was put, such as
    // a folder full of downloads.
    system::only_system_dlls();
    // `drift mcp` serves an AI tool on standard input and output. It opens no window and never
    // hands over to the running Drift: it only talks to it through `pipe.rs`.
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        pipe::mcp();
        return;
    }
    // `--quit` closes the copies running from this file, and `--quit=<file>` those from another.
    for argument in std::env::args_os().skip(1) {
        let argument = argument.to_string_lossy();
        if let Some(rest) = argument.strip_prefix("--quit") {
            let own = std::env::current_exe().unwrap_or_default();
            quit_running(&rest.strip_prefix('=').map_or(own, PathBuf::from), std::env::args().any(|each| each == "--helpers"));
            return;
        }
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
    // Started while an update is going in: the new version starts when it's done.
    if update::wait_for_update() {
        return;
    }
    // A copy with its own data folder is its own browser: tests run beside the real one.
    // So is a private window, which runs beside the window it was opened from.
    let own = std::env::var_os("DRIFT_DATA_DIR").is_some() || private::is();
    if !own {
        unsafe {
            let _mutex = CreateMutexW(None, true, w!("Local\\DriftBrowserRunning"));
            if GetLastError() == ERROR_ALREADY_EXISTS && pass_to_running(&startup_addresses()) {
                return;
            }
        }
    }
    std::panic::set_hook(Box::new(|panic| {
        let _ = std::fs::write(util::data_dir().join("crash.txt"), panic.to_string());
        util::log(&format!("PANIC {panic}"));
    }));
    log!("start {}", env!("CARGO_PKG_VERSION"));
    util::running_for();
    sync::init();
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
            update::tidy();
            sync::start();
        }
        view::start();
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let _ = PCWSTR::null();
        let _ = HWND::default();
        app::ending();
        OleUninitialize();
    }
    // A new version goes in now that the window has closed, unless it was the installer that
    // closed it.
    let (asked, replacing, settings) = app::app(|app| (app.update, app.replacing, app.settings.clone()));
    if !replacing && !private::is() && update::wanted(asked, &settings) {
        update::put_in();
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
