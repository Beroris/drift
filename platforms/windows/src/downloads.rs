//! Files on their way down. The interface keeps the list and draws it; the engine's own pop-up
//! for them is put away. Here the engine's downloads are watched, paused and stopped, and the
//! files that came of them are opened.

use crate::app::{app, emit};
use crate::util::wide;
use crate::view::text;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Interface, PCWSTR, w};

/// How often the interface is told how far a file has got.
const EVERY: Duration = Duration::from_millis(300);

thread_local! {
    /// The downloads still under way, or stopped and able to go on, and which go at it each is.
    /// When a connection breaks off, the engine starts the same file again by itself as a new
    /// download and says no more about the old one. The new one takes over its name, and the old are held on to
    /// until it's over: let go of sooner, they take the new one's reports with them.
    static GOING: RefCell<HashMap<String, (u64, Vec<ICoreWebView2DownloadOperation>)>> = RefCell::new(HashMap::new());
}

/// Drift is ending: see [`crate::app::ending`].
pub fn ending() {
    let held = GOING.with(|going| going.take());
    drop(held);
}

fn going(name: &str) -> Option<ICoreWebView2DownloadOperation> {
    GOING.with(|going| going.borrow().get(name).and_then(|(_, goes)| goes.last().cloned()))
}

/// The name a download goes by: a new one, or that of the one it carries on from. The engine never
/// gives two files one path, so a path that's already being written to is the same file.
fn take(download: &ICoreWebView2DownloadOperation) -> (String, u64) {
    let turn = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_nanos() as u64).unwrap_or(0);
    let path = |download: &ICoreWebView2DownloadOperation| unsafe { text(|value| download.ResultFilePath(value)) };
    let mine = path(download);
    GOING.with(|going| {
        let mut going = going.borrow_mut();
        let name = going.iter().find(|(_, (_, other))| !mine.is_empty() && other.last().is_some_and(|other| path(other) == mine)).map(|(name, _)| name.clone()).unwrap_or_else(|| format!("d{turn:x}"));
        let entry = going.entry(name.clone()).or_default();
        entry.0 = turn;
        entry.1.push(download.clone());
        (name, turn)
    })
}

/// Whether this is still the go that a name stands for.
fn still(name: &str, turn: u64) -> bool {
    GOING.with(|going| going.borrow().get(name).is_some_and(|(now, _)| *now == turn))
}

/// Tells the interface how a download stands.
fn report(name: &str, from: &str, download: &ICoreWebView2DownloadOperation) -> &'static str {
    let (mut state, mut why, mut got, mut total) = (COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE, 0i64, 0i64);
    unsafe {
        let _ = download.State(&mut state);
        let _ = download.InterruptReason(&mut why);
        let _ = download.BytesReceived(&mut got);
        let _ = download.TotalBytesToReceive(&mut total);
    }
    let state = match state {
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => "done",
        COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED if why == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => "paused",
        COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED if why == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => "stopped",
        COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => "failed",
        _ => "going",
    };
    emit(json!({
        "e": "download", "name": name, "tab": from, "state": state, "got": got, "total": total.max(0), "why": why.0,
        "url": unsafe { text(|value| download.Uri(value)) }, "path": unsafe { text(|value| download.ResultFilePath(value)) },
    }));
    state
}

/// Watches what a tab downloads.
pub fn watch(id: &str, webview: &ICoreWebView2) {
    let Ok(webview) = webview.cast::<ICoreWebView2_4>() else { return };
    let mut token = 0i64;
    // The engine asks by itself before a page's second file. In a tool's tab, or where a tool had the page, no file
    // gets past what's below, so there the engine is told to go on. A no would keep every later file of the tab
    // from being heard of, the owner's too. Said for this once: kept, it would hold for the site's other pages.
    let from = id.to_string();
    let several = PermissionRequestedEventHandler::create(Box::new(move |webview, arguments| {
        let Some(arguments) = arguments else { return Ok(()) };
        // Its tab has let it go, and nobody is there to be asked anything.
        if webview.is_some_and(|webview| crate::view::closing(&webview)) {
            return crate::view::refuse(&arguments);
        }
        unsafe {
            if crate::view::wanted(&arguments) == COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS && (crate::agents::owns(&from) || crate::agents::had(&from)) {
                arguments.cast::<ICoreWebView2PermissionRequestedEventArgs3>()?.SetSavesInProfile(false)?;
                arguments.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
            }
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_PermissionRequested(&several, &mut token) };
    let from = id.to_string();
    let starting = DownloadStartingEventHandler::create(Box::new(move |webview, arguments| {
        let Some(arguments) = arguments else { return Ok(()) };
        // Whether a tool had the page is forgotten as its tab lets it go, and the page is there for a while yet.
        if webview.is_none_or(|webview| crate::view::closing(&webview)) {
            return unsafe { arguments.SetCancel(true) };
        }
        let address = unsafe { arguments.DownloadOperation().map(|download| text(|value| download.Uri(value))) }.unwrap_or_default();
        // An AI tool's tab downloads nothing by itself: it would land in the owner's folder unasked. Nor does
        // one of the owner's come by the file a tool has clicked for there.
        if crate::agents::owns(&from) || crate::fetch::expects(&from, &address) {
            return crate::fetch::started(&from, &arguments);
        }
        if crate::agents::had(&from) {
            crate::agents::withheld(&from, &address);
            return unsafe { arguments.SetCancel(true) };
        }
        let download = unsafe { arguments.DownloadOperation()? };
        let (name, turn) = take(&download);
        let mut token = 0i64;
        unsafe {
            let (who, whose) = (name.clone(), from.clone());
            let mut said = Instant::now();
            download.add_BytesReceivedChanged(
                &BytesReceivedChangedEventHandler::create(Box::new(move |download, _| {
                    if let Some(download) = download.filter(|_| said.elapsed() >= EVERY && still(&who, turn)) {
                        said = Instant::now();
                        report(&who, &whose, &download);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let (who, whose) = (name.clone(), from.clone());
            download.add_StateChanged(
                &StateChangedEventHandler::create(Box::new(move |download, _| {
                    let Some(download) = download.filter(|_| still(&who, turn)) else { return Ok(()) };
                    let state = report(&who, &whose, &download);
                    if state == "done" || state == "stopped" {
                        // Let go of once this has returned: the engine is still in the middle of it.
                        let who = who.clone();
                        crate::app::later(move || {
                            if still(&who, turn) {
                                drop(GOING.with(|going| going.borrow_mut().remove(&who)));
                            }
                        });
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            // Drift shows it from here on. Only said once it's being watched, so a download is
            // never shown by nobody.
            arguments.SetHandled(true)?;
        }
        report(&name, &from, &download);
        Ok(())
    }));
    unsafe {
        let _ = webview.add_DownloadStarting(&starting, &mut token);
    }
}

/// Does what the interface asks of a download or of the file it left.
pub fn command(what: &str, message: &Value, answer: impl FnOnce(Value) + 'static) {
    let word = |name: &str| message.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    match what {
        "dl.pause" | "dl.resume" | "dl.cancel" => {
            // One that's fetched for an AI tool can be stopped, and not paused.
            if word("name").starts_with(crate::fetch::MARK) {
                return answer(json!(what == "dl.cancel" && crate::fetch::stop(&word("name"))));
            }
            let done = going(&word("name")).is_some_and(|download| unsafe {
                match what {
                    "dl.pause" => download.Pause().is_ok(),
                    "dl.resume" => download.Resume().is_ok(),
                    _ => download.Cancel().is_ok(),
                }
            });
            answer(json!(done));
        }
        // Which of these files are still where they were put.
        "dl.there" => answer(json!(message.get("paths").and_then(Value::as_array).into_iter().flatten().map(|path| path.as_str().is_some_and(|path| Path::new(path).exists())).collect::<Vec<_>>())),
        "dl.open" | "dl.show" => {
            let path = word("path");
            let there = Path::new(&path).is_absolute() && Path::new(&path).exists();
            // A program that an AI tool fetched is shown, and never started from here.
            let shown = message.get("ai").and_then(Value::as_bool).unwrap_or(false) && drift_mcp::downloads::program(&path);
            if there {
                let hwnd = app(|app| app.hwnd);
                let path = wide(&path);
                unsafe {
                    if what == "dl.open" && !shown {
                        ShellExecuteW(Some(hwnd), w!("open"), PCWSTR(path.as_ptr()), None, None, SW_SHOWNORMAL);
                    } else {
                        let item = ILCreateFromPathW(PCWSTR(path.as_ptr()));
                        if !item.is_null() {
                            let _ = SHOpenFolderAndSelectItems(item, None, 0);
                            ILFree(Some(item));
                        }
                    }
                }
            }
            answer(json!(there));
        }
        _ => answer(Value::Null),
    }
}
