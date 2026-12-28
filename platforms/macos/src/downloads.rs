//! Files on their way down. The interface keeps the list and draws it; here WebKit's downloads
//! are watched, paused and stopped, and the files that came of them are opened.
//!
//! WebKit has no pause of its own. A download is stopped and what WebKit gives back to carry on
//! from is kept, which is how Safari pauses one too. A server that can't carry on from the middle
//! gives nothing back, and then the pause has ended it.

use crate::app::{after, app, emit};
use crate::util::{self, ns};
use crate::{fetch, log, pages, web};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, Message};
use objc2_foundation::{NSArray, NSData, NSProgressReporting, NSURL, NSURLResponse};
use objc2_web_kit::{WKDownload, WKWebView};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// How often the interface is told how far a file has got, in milliseconds.
const EVERY: u64 = 300;

struct Going {
    name: String,
    /// The tab that started it.
    tab: String,
    url: String,
    path: Option<PathBuf>,
    task: Option<Retained<WKDownload>>,
    /// What WebKit needs to carry on, once it has been stopped.
    rest: Option<Retained<NSData>>,
    state: &'static str,
    got: i64,
    total: i64,
}

thread_local! {
    static GOING: RefCell<Vec<Going>> = const { RefCell::new(Vec::new()) };
    static TICKING: RefCell<bool> = const { RefCell::new(false) };
    static COUNT: RefCell<u32> = const { RefCell::new(0) };
}

/// Keep it short, and never call WebKit from inside.
fn going<T>(act: impl FnOnce(&mut Vec<Going>) -> T) -> T {
    GOING.with(|going| act(&mut going.borrow_mut()))
}

fn same(each: &Going, download: &WKDownload) -> bool {
    each.task.as_ref().is_some_and(|task| std::ptr::eq(Retained::as_ptr(task), download))
}

fn named<T>(name: &str, act: impl FnOnce(&mut Going) -> T) -> Option<T> {
    going(|going| going.iter_mut().find(|each| each.name == name).map(act))
}

/// How many are under way.
pub fn running() -> usize {
    going(|going| going.iter().filter(|each| each.task.is_some()).count())
}

/// Whether a tab is fetching a file.
pub fn busy(tab: &str) -> bool {
    going(|going| going.iter().any(|each| each.tab == tab && each.task.is_some()))
}

/// Tells the interface how a download stands. One whose file has no name yet isn't shown.
fn report(name: &str) {
    let said = named(name, |each| {
        let path = each.path.as_ref()?;
        Some(json!({ "e": "download", "name": each.name, "tab": each.tab, "state": each.state, "got": each.got, "total": each.total.max(0), "why": 0, "url": each.url, "path": path.to_string_lossy() }))
    });
    if let Some(message) = said.flatten() {
        emit(message);
    }
}

fn tell_tab(tab: &str) {
    emit(json!({ "e": "view", "id": tab, "downloading": busy(tab) }));
}

fn tick() {
    let tasks: Vec<(String, Retained<WKDownload>)> = going(|going| going.iter().filter_map(|each| Some((each.name.clone(), each.task.clone()?))).collect());
    if tasks.is_empty() {
        TICKING.with(|ticking| *ticking.borrow_mut() = false);
        return;
    }
    for (name, task) in tasks {
        let progress = task.progress();
        let (got, total) = (progress.completedUnitCount(), progress.totalUnitCount());
        let moved = named(&name, |each| {
            let moved = each.got != got || each.total != total;
            (each.got, each.total) = (got, total);
            moved
        });
        if moved == Some(true) {
            report(&name);
        }
    }
    after(EVERY, tick);
}

/// WebKit has begun to download something for a page.
pub fn started(web: &WKWebView, download: &WKDownload) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    unsafe { download.setDelegate(Some(ProtocolObject::from_ref(&*pages::delegate(mtm)))) };
    let tab = app(|app| app.id_of(web)).unwrap_or_default();
    // An AI tool's tab downloads nothing by itself: it would land in the owner's folder unasked. Nor does one of
    // the owner's come by the file a tool has clicked for there.
    if crate::agents::owns(&tab) || fetch::expects(&tab) {
        return fetch::started(&tab, download);
    }
    let url = unsafe { download.originalRequest() }.map(|request| util::url_text(request.URL().as_deref())).unwrap_or_default();
    if crate::agents::had(&tab) {
        crate::agents::withheld(&tab, &url);
        return unsafe { download.cancel(None) };
    }
    let count = COUNT.with(|count| count.replace_with(|count| *count + 1));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis()).unwrap_or(0);
    going(|going| going.push(Going { name: format!("d{now:x}{count}"), tab: tab.clone(), url, path: None, task: Some(download.retain()), rest: None, state: "going", got: 0, total: -1 }));
    tell_tab(&tab);
    if !TICKING.with(|ticking| ticking.replace(true)) {
        after(EVERY, tick);
    }
}

/// Where a download's file goes: the chosen folder, under a name nothing there has.
pub fn destination(download: &WKDownload, response: &NSURLResponse, suggested: &str) -> Option<PathBuf> {
    if fetch::has(download) {
        return fetch::destination(response, suggested);
    }
    // One that carries on keeps its file.
    if let Some(path) = going(|going| going.iter().find(|each| same(each, download)).and_then(|each| each.path.clone())) {
        return Some(path);
    }
    let taken: Vec<PathBuf> = going(|going| going.iter().filter_map(|each| each.path.clone()).collect());
    let folder = folder()?;
    let name = util::safe_file_name(suggested);
    let mut path = util::free_path(&folder, &name);
    // Another that's on its way may not have made its file yet.
    let mut number = 2;
    while taken.contains(&path) && number < 10_000 {
        path = util::free_path(&folder, &util::numbered(&name, number));
        number += 1;
    }
    let found = going(|going| {
        going.iter_mut().find(|each| same(each, download)).map(|each| {
            each.path = Some(path.clone());
            each.name.clone()
        })
    });
    if let Some(name) = found {
        report(&name);
    }
    Some(path)
}

/// The folder downloads go to: the one chosen in the settings, if it's there.
pub fn folder() -> Option<PathBuf> {
    let chosen = app(|app| app.settings.get("downloads").and_then(Value::as_str).unwrap_or("").to_string());
    Some(PathBuf::from(chosen)).filter(|folder| folder.is_absolute() && folder.is_dir()).or_else(util::downloads_dir)
}

/// A download has come to its end: all there, or with an error and perhaps the means to carry on.
pub fn ended(download: &WKDownload, error: Option<isize>, rest: Option<&NSData>) {
    if fetch::has(download) {
        return fetch::over(error);
    }
    let progress = download.progress();
    let (got, total) = (progress.completedUnitCount(), progress.totalUnitCount());
    let found = going(|going| {
        let each = going.iter_mut().find(|each| same(each, download))?;
        each.task = None;
        (each.got, each.total) = (got.max(each.got), total);
        each.state = match error {
            None => "done",
            // Stopped here, rather than broken off.
            Some(_) if each.state == "paused" || each.state == "stopped" => each.state,
            Some(_) => "failed",
        };
        if let Some(rest) = rest {
            each.rest = Some(rest.retain());
        }
        Some((each.name.clone(), each.tab.clone(), each.state))
    });
    let Some((name, tab, state)) = found else { return };
    log!("download {name} {state} {error:?}");
    report(&name);
    tell_tab(&tab);
    if state == "done" || state == "stopped" {
        going(|going| going.retain(|each| each.name != name));
    }
}

/// Stops a download, to carry on later or for good.
fn stop(name: &str, pause: bool) -> bool {
    let Some(task) = named(name, |each| {
        each.state = if pause { "paused" } else { "stopped" };
        each.task.take()
    }) else {
        return false;
    };
    let settle = |name: String, rest: Option<Retained<NSData>>| {
        let about = named(&name, |each| {
            if each.state == "paused" && rest.is_none() {
                each.state = "failed";
            }
            each.rest = rest;
            (each.tab.clone(), each.state, each.path.clone())
        });
        report(&name);
        let Some((tab, state, path)) = about else { return };
        tell_tab(&tab);
        if state == "stopped" {
            going(|going| going.retain(|each| each.name != name));
            // Half a file is no use to anyone.
            if let Some(path) = path {
                let _ = std::fs::remove_file(path);
            }
        }
    };
    let Some(task) = task else {
        // It was paused, or had broken off.
        settle(name.to_string(), None);
        return !pause;
    };
    let name = name.to_string();
    let told = RcBlock::new(move |rest: *mut NSData| settle(name.clone(), unsafe { rest.as_ref() }.map(|rest| rest.retain())));
    unsafe { task.cancel(Some(&told)) };
    true
}

/// Carries on with one that was paused or broke off.
fn resume(name: &str) -> bool {
    let Some(Some((rest, tab))) = named(name, |each| each.rest.clone().map(|rest| (rest, each.tab.clone()))) else { return false };
    // Any web view can fetch it. Its own tab has the sign-ins it began with.
    let Some(view) = web::web(&tab).or_else(|| app(|app| app.ui.as_ref().map(|ui| ui.web.clone()))) else { return false };
    let name = name.to_string();
    let begun = RcBlock::new(move |download: std::ptr::NonNull<WKDownload>| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let download = unsafe { download.as_ref() };
        unsafe { download.setDelegate(Some(ProtocolObject::from_ref(&*pages::delegate(mtm)))) };
        let tab = named(&name, |each| {
            each.task = Some(download.retain());
            each.rest = None;
            each.state = "going";
            each.tab.clone()
        });
        report(&name);
        if let Some(tab) = tab {
            tell_tab(&tab);
        }
        if !TICKING.with(|ticking| ticking.replace(true)) {
            after(EVERY, tick);
        }
    });
    unsafe { view.resumeDownloadFromResumeData_completionHandler(&rest, &begun) };
    true
}

/// Does what the interface asks of a download or of the file it left.
pub fn command(what: &str, message: &Value, answer: impl FnOnce(Value)) {
    let word = |name: &str| message.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    match what {
        "dl.pause" => answer(json!(stop(&word("name"), true))),
        "dl.cancel" if word("name").starts_with(fetch::MARK) => answer(json!(fetch::stop(&word("name")))),
        "dl.cancel" => answer(json!(stop(&word("name"), false))),
        "dl.resume" => answer(json!(resume(&word("name")))),
        // Which of these files are still where they were put.
        "dl.there" => answer(json!(message.get("paths").and_then(Value::as_array).into_iter().flatten().map(|path| path.as_str().is_some_and(|path| Path::new(path).exists())).collect::<Vec<_>>())),
        "dl.open" | "dl.show" => {
            let path = word("path");
            let there = Path::new(&path).is_absolute() && Path::new(&path).exists();
            // A program that an AI tool fetched is shown, and never started from here.
            let shown = message.get("ai").and_then(Value::as_bool).unwrap_or(false) && drift_mcp::downloads::program(&path);
            let open = what == "dl.open" && !shown;
            log!("a file is to be {}", if open { "opened" } else { "shown" });
            // A test run doesn't bring other apps to the front.
            if there && !util::quiet() {
                let url = NSURL::fileURLWithPath(&ns(&path));
                let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
                if open {
                    workspace.openURL(&url);
                } else {
                    workspace.activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
                }
            }
            answer(json!(there));
        }
        _ => answer(Value::Null),
    }
}

/// How they stand, for the test door.
pub fn state() -> Value {
    going(|going| json!(going.iter().map(|each| json!({ "name": each.name, "state": each.state, "got": each.got, "total": each.total, "path": each.path.as_ref().map(|path| path.to_string_lossy().into_owned()) })).collect::<Vec<_>>()))
}
