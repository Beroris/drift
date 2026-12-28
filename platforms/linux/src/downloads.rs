//! Files on their way down. The interface keeps the list and draws it. Here the engine's
//! downloads are given a place to go, watched and stopped, and the files that came of them opened.
//!
//! The engine can't pause a download or take one up again, so on Linux the interface doesn't
//! offer to.

use crate::app::{self, app, emit};
use crate::stage::Sheet;
use crate::{log, util};
use gtk::gio;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use webkit::prelude::*;

/// How often the interface is told how far a file has got.
const EVERY: Duration = Duration::from_millis(300);

type Then = Box<dyn FnOnce(Option<PathBuf>)>;

/// What's different about a download that wasn't simply come across.
enum Kind {
    /// Saved with "Save as", so the person says where.
    Ask,
    /// Drift's own business, such as a picture on its way to the clipboard: put at this place,
    /// and shown to nobody.
    Own(PathBuf, Option<Then>),
}

thread_local! {
    static GOING: RefCell<Vec<(String, webkit::Download)>> = const { RefCell::new(Vec::new()) };
    static KINDS: RefCell<Vec<(webkit::Download, Kind)>> = const { RefCell::new(Vec::new()) };
}

fn own(download: &webkit::Download) -> bool {
    KINDS.with(|kinds| kinds.borrow().iter().any(|(each, kind)| each == download && matches!(kind, Kind::Own(..))))
}

/// Saves what's at an address where the person says.
pub fn save(sheet: &Sheet, address: &str) {
    if let Some(download) = sheet.download_uri(address) {
        KINDS.with(|kinds| kinds.borrow_mut().push((download, Kind::Ask)));
    }
}

/// Fetches something for Drift itself, with the page's sign-ins, into a file that's gone again
/// once `then` has had it.
pub fn fetch(sheet: &Sheet, address: &str, then: impl FnOnce(Option<PathBuf>) + 'static) {
    let to = util::cache_dir().join(format!("fetched-{}", util::word()));
    match sheet.download_uri(address) {
        Some(download) => KINDS.with(|kinds| kinds.borrow_mut().push((download, Kind::Own(to, Some(Box::new(then)))))),
        None => then(None),
    }
}

/// Whether a page has a file on its way.
pub fn from(id: &str) -> bool {
    let going: Vec<webkit::Download> = GOING.with(|going| going.borrow().iter().map(|(_, download)| download.clone()).collect());
    going.iter().any(|download| tab(download) == id)
}

/// The tab a download came from.
fn tab(download: &webkit::Download) -> String {
    match download.web_view().and_downcast::<Sheet>().and_then(|sheet| sheet.target()) {
        Some(app::Target::Page(id)) => id,
        _ => String::new(),
    }
}

/// Tells the interface how a download stands.
fn report(name: &str, download: &webkit::Download, state: &str) {
    let total = download.response().map_or(0, |response| response.content_length());
    let got = download.received_data_length();
    emit(json!({
        "e": "download", "name": name, "tab": tab(download), "state": state, "got": got, "total": if state == "done" { got } else { total.max(got.min(total)) }, "why": 0,
        "url": download.request().and_then(|request| request.uri()).unwrap_or_default().as_str(), "path": download.destination().unwrap_or_default().as_str(),
    }));
}

/// The engine has started to fetch a file.
pub fn begun(download: &webkit::Download) {
    // An AI tool's tab downloads nothing by itself: it would land in the owner's folder unasked. Nor does one of
    // the owner's come by the file a tool has clicked for there.
    let from = tab(download);
    let over = download.web_view().and_downcast::<Sheet>().is_some_and(|sheet| sheet.over()) || from.is_empty() && crate::agents::parted();
    if !over && (crate::agents::owns(&from) || crate::fetch::expects(&from)) {
        return crate::fetch::started(&from, download);
    }
    // As it sets off: the tab may have closed by the time the site answers.
    let had = !over && crate::agents::had(&from);
    download.connect_decide_destination(move |download, suggested| {
        let kind = KINDS.with(|kinds| {
            kinds.borrow().iter().find(|(each, _)| each == download).map(|(_, kind)| match kind {
                Kind::Ask => None,
                Kind::Own(to, _) => Some(to.clone()),
            })
        });
        match kind {
            Some(Some(to)) => download.set_destination(&to.to_string_lossy()),
            _ if had => {
                // Its tab may have another page by now.
                if !download.web_view().and_downcast::<Sheet>().is_some_and(|sheet| sheet.over()) {
                    crate::agents::withheld(&from, &download.request().and_then(|request| request.uri()).unwrap_or_default());
                }
                download.cancel();
            }
            _ if over => {
                log!("a file from a tool's tab that has closed was stopped");
                download.cancel();
            }
            Some(None) => ask(download, suggested),
            None => settle(download, suggested),
        }
        true
    });
    let failed = Rc::new(Cell::new(false));
    let said = failed.clone();
    download.connect_failed(move |download, error| {
        said.set(true);
        let Some(name) = name_of(download) else { return };
        let stopped = error.matches(webkit::DownloadError::CancelledByUser);
        log!("download {name}: {error}");
        // The interface takes one that was stopped off its list, and offers to try the other again.
        report(&name, download, if stopped { "stopped" } else { "failed" });
    });
    download.connect_finished(move |download| {
        // Said last, after a failure as well.
        if !failed.get()
            && let Some(name) = name_of(download)
        {
            report(&name, download, "done");
        }
        GOING.with(|going| going.borrow_mut().retain(|(_, each)| each != download));
        let kind = KINDS.with(|kinds| {
            let mut kinds = kinds.borrow_mut();
            kinds.iter().position(|(each, _)| each == download).map(|at| kinds.remove(at).1)
        });
        if let Some(Kind::Own(path, then)) = kind {
            if let Some(then) = then {
                then((!failed.get()).then(|| path.clone()));
            }
            let _ = std::fs::remove_file(path);
        }
    });
}

fn name_of(download: &webkit::Download) -> Option<String> {
    GOING.with(|going| going.borrow().iter().find(|(_, each)| each == download).map(|(name, _)| name.clone()))
}

/// Puts a download in the folder they go to, under a name nothing there has.
fn settle(download: &webkit::Download, suggested: &str) {
    match util::downloads_chosen() {
        Some(folder) => place(download, &util::free_name(&folder, suggested)),
        None => download.cancel(),
    }
}

fn place(download: &webkit::Download, path: &Path) {
    // From here on it's one the interface knows of.
    if own(download) {
        return;
    }
    let name = format!("d{}", util::word());
    GOING.with(|going| going.borrow_mut().push((name.clone(), download.clone())));
    download.set_destination(&path.to_string_lossy());
    report(&name, download, "going");
    let said = Cell::new(Instant::now());
    download.connect_received_data(move |download, _| {
        if said.get().elapsed() >= EVERY {
            said.set(Instant::now());
            report(&name, download, "going");
        }
    });
}

/// Asks where a file is to go.
fn ask(download: &webkit::Download, suggested: &str) {
    let dialog = gtk::FileDialog::builder().title("Save as").modal(true).initial_name(suggested).build();
    if let Some(folder) = util::downloads_chosen() {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
    let download = download.clone();
    dialog.save(app::window().as_ref(), gio::Cancellable::NONE, move |chosen| match chosen.ok().and_then(|file| file.path()) {
        Some(path) => {
            // The dialog has asked about a file that's there already.
            download.set_allow_overwrite(true);
            place(&download, &path);
        }
        None => download.cancel(),
    });
}

/// Does what the interface asks of a download or of the file it left.
pub fn command(what: &str, message: &Value, answer: impl FnOnce(Value) + 'static) {
    let word = |name: &str| message.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    match what {
        "dl.cancel" => {
            let name = word("name");
            if name.starts_with(crate::fetch::MARK) {
                return answer(json!(crate::fetch::stop(&name)));
            }
            let found = GOING.with(|going| going.borrow().iter().find(|(each, _)| *each == name).map(|(_, download)| download.clone()));
            if let Some(download) = &found {
                download.cancel();
            }
            answer(json!(found.is_some()));
        }
        // Which of these files are still where they were put.
        "dl.there" => answer(json!(message.get("paths").and_then(Value::as_array).into_iter().flatten().map(|path| path.as_str().is_some_and(|path| Path::new(path).exists())).collect::<Vec<_>>())),
        "dl.open" | "dl.show" => {
            let path = PathBuf::from(word("path"));
            let there = path.is_absolute() && path.exists();
            // A program that an AI tool fetched is shown, and never started from here.
            let shown = message.get("ai").and_then(Value::as_bool).unwrap_or(false) && drift_mcp::downloads::program(&path.to_string_lossy());
            if there {
                let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&path)));
                let window = app(|app| app.window.clone());
                let done = |result: Result<(), gtk::glib::Error>| {
                    if let Err(error) = result {
                        log!("opening a file: {error}");
                    }
                };
                if what == "dl.open" && !shown { launcher.launch(window.as_ref(), gio::Cancellable::NONE, done) } else { launcher.open_containing_folder(window.as_ref(), gio::Cancellable::NONE, done) }
            }
            answer(json!(there));
        }
        "dl.pause" | "dl.resume" => answer(json!(false)),
        _ => answer(Value::Null),
    }
}
