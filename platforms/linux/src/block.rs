//! Keeping advertisements out.
//!
//! WebKit can't run extensions, so this stands in for the blocker other systems get from a store.
//! It's the same lists, as far as WebKit's own content rules go: see [`crate::lists`]. The engine
//! goes by them itself, in the process that fetches, so nothing here is asked about a request.
//!
//! A copy of the lists is in the program. New ones are fetched every week. Making them into what
//! the engine reads is slow, so it's done once for each set of lists, off to the side. Pages opened
//! meanwhile go by the rules before, or get them once they're ready.

use crate::app::{app, later};
use crate::{lists, log, net, util};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::time::Duration;

/// Changed whenever [`lists::rules`] makes something else of the same lists.
const MAKING: u32 = 1;

/// The lists: what each is kept as, where new ones come from, and the copy in the program.
const LISTS: &[(&str, &str, &[u8])] = &[
    ("easylist", "https://easylist.to/easylist/easylist.txt", include_bytes!("../lists/easylist.txt.gz")),
    ("easyprivacy", "https://easylist.to/easylist/easyprivacy.txt", include_bytes!("../lists/easyprivacy.txt.gz")),
    ("ublock", "https://ublockorigin.github.io/uAssets/filters/filters.min.txt", include_bytes!("../lists/ublock.txt.gz")),
    ("ublock-unbreak", "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt", include_bytes!("../lists/ublock-unbreak.txt.gz")),
];

/// How long lists are good for, and how soon after Drift starts new ones are looked for.
const FRESH: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const SETTLED: Duration = Duration::from_secs(90);

#[derive(Default)]
struct State {
    filter: Option<webkit::UserContentFilter>,
    /// The rules are being read or made.
    busy: bool,
    /// Something went wrong with them. They aren't tried again until Drift starts afresh.
    failed: bool,
    looking: bool,
    /// The hosts that are only refused in a pop-up.
    popups: HashSet<String>,
    /// The pages that have the rules now.
    given: HashSet<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

fn wanted() -> bool {
    app(|app| app.settings.get("blockAds").and_then(Value::as_bool).unwrap_or(true))
}

/// Whether the person lets this site show its ads.
fn allowed(address: &str) -> bool {
    let Some(host) = crate::secure::host_of(address) else { return false };
    let host = host.strip_prefix("www.").unwrap_or(&host);
    app(|app| app.settings.get("adSites").and_then(Value::as_array).is_some_and(|sites| sites.iter().filter_map(Value::as_str).any(|site| host == site || host.strip_suffix(site).is_some_and(|rest| rest.ends_with('.')))))
}

/// The settings may have changed: every page gets the rules or loses them.
pub fn apply() {
    if wanted() && state(|state| state.filter.is_none() && !state.failed) {
        start();
    }
    let pages: Vec<(String, String)> = app(|app| app.views.iter().map(|(id, view)| (id.clone(), view.address.clone())).collect());
    for (id, address) in pages {
        going(&id, &address);
    }
}

/// A page is on its way to `address`: it has the rules there or it doesn't.
pub fn going(id: &str, address: &str) {
    let on = wanted() && !allowed(address);
    let Some(filter) = state(|state| state.filter.clone()) else { return };
    let Some(manager) = app(|app| app.views.get(id).map(|view| view.manager.clone())) else { return };
    if state(|state| if on { state.given.insert(id.to_string()) } else { state.given.remove(id) }) {
        if on { manager.add_filter(&filter) } else { manager.remove_filter(&filter) }
    }
}

/// Whether a load failed because the rules refuse it. The engine has a code for it that the
/// bindings don't name.
pub fn refused(error: &glib::Error) -> bool {
    error.is::<webkit::PolicyError>() && error.message().contains("content blocker")
}

/// Whether an address is one that pop-ups lead to, and the page may not go there. The engine only
/// looks at where a pop-up starts out, not at where it's sent from there.
pub fn is_popup(id: &str, address: &str) -> bool {
    let Some(host) = crate::secure::host_of(address) else { return false };
    if !state(|state| state.given.contains(id)) || !wanted() || allowed(address) {
        return false;
    }
    let host = host.to_ascii_lowercase();
    let mut names = std::iter::successors(Some(host.as_str()), |host| host.split_once('.').map(|(_, rest)| rest));
    state(|state| names.any(|name| state.popups.contains(name)))
}

pub fn closed(id: &str) {
    state(|state| state.given.remove(id));
}

fn folder() -> PathBuf {
    util::cache_dir().join("lists")
}

/// A list as it's kept: the last one fetched, or the one in the program.
fn text(name: &str, packed: &[u8]) -> String {
    std::fs::read_to_string(folder().join(name)).unwrap_or_else(|_| {
        let from = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(packed));
        let read = gio::ConverterInputStream::new(&from, &gio::ZlibDecompressor::new(gio::ZlibCompressorFormat::Gzip));
        let mut text = Vec::new();
        let mut chunk = vec![0; 256 * 1024];
        while let Ok(count @ 1..) = read.read(&mut chunk, gio::Cancellable::NONE) {
            text.extend_from_slice(&chunk[..count]);
        }
        String::from_utf8_lossy(&text).into_owned()
    })
}

/// The lists as they stand, and what the rules made of them are kept as.
fn standing() -> (Vec<String>, String) {
    let all: Vec<String> = LISTS.iter().map(|(name, _, packed)| text(name, packed)).collect();
    let mut hash = DefaultHasher::new();
    (MAKING, webkit_version(), &all).hash(&mut hash);
    (all, format!("ads-{:x}", hash.finish()))
}

fn place() -> PathBuf {
    let place = util::cache_dir().join("filters");
    let _ = std::fs::create_dir_all(&place);
    place
}

/// Gets the rules ready: the ones made earlier, if they're from these lists, or new ones.
fn start() {
    if state(|state| std::mem::replace(&mut state.busy, true)) {
        return;
    }
    glib::spawn_future_local(async {
        let given_up = || state(|state| (state.busy, state.failed) = (false, true));
        let standing = gio::spawn_blocking(|| {
            let (all, name) = standing();
            (name, lists::popups(&all.iter().map(String::as_str).collect::<Vec<_>>()))
        });
        let Ok((name, popups)) = standing.await else { return given_up() };
        state(|state| state.popups = popups);
        let store = webkit::UserContentFilterStore::new(&place().to_string_lossy());
        if let Ok(filter) = store.load_future(&name).await {
            return ready(filter);
        }
        let began = std::time::Instant::now();
        // It takes over a minute of work and most of a gigabyte, which a program of its own hands
        // back when it's done. Nothing on the computer has to wait for it.
        let made = gio::spawn_blocking(|| {
            let exe = std::env::current_exe()?;
            std::process::Command::new("nice").args(["-n", "15"]).arg(exe).arg(MAKE).stdin(std::process::Stdio::null()).status()
        });
        if !matches!(made.await, Ok(Ok(status)) if status.success()) {
            log!("ads: the rules couldn't be made");
            return given_up();
        }
        match store.load_future(&name).await {
            Ok(filter) => {
                log!("ads: rules made in {:?}", began.elapsed());
                // Each has its name in its file's.
                for old in std::fs::read_dir(place()).into_iter().flatten().flatten().filter(|file| !file.file_name().to_string_lossy().contains(&name)) {
                    let _ = std::fs::remove_file(old.path());
                }
                ready(filter);
            }
            Err(error) => {
                log!("ads: {error}");
                given_up();
            }
        }
    });
}

/// What Drift is started with to make the rules and do nothing else.
pub const MAKE: &str = "--make-rules";

/// Makes the rules and keeps them where the copy that asked looks for them. True if it went well.
pub fn make() -> bool {
    // Nothing here draws, but the bindings won't have WebKit used before GTK has started.
    if let Err(error) = gtk::init() {
        log!("ads: {error}");
        return false;
    }
    let (all, name) = standing();
    let (rules, count) = lists::rules(&all.iter().map(String::as_str).collect::<Vec<_>>());
    drop(all);
    let store = webkit::UserContentFilterStore::new(&place().to_string_lossy());
    match glib::MainContext::default().block_on(store.save_future(&name, &glib::Bytes::from_owned(rules))) {
        Ok(_) => log!("ads: {count} rules"),
        Err(ref error) => {
            log!("ads: {error}");
            return false;
        }
    }
    true
}

fn webkit_version() -> (u32, u32, u32) {
    (webkit::functions::major_version(), webkit::functions::minor_version(), webkit::functions::micro_version())
}

fn ready(filter: webkit::UserContentFilter) {
    log!("ads: rules ready");
    let (old, given) = state(|state| {
        state.busy = false;
        (state.filter.replace(filter), std::mem::take(&mut state.given))
    });
    if let Some(old) = old {
        for id in given {
            if let Some(manager) = app(|app| app.views.get(&id).map(|view| view.manager.clone())) {
                manager.remove_filter(&old);
            }
        }
    }
    apply();
    // A test isn't to ask anybody for anything it wasn't told to.
    if !util::quiet() && !state(|state| std::mem::replace(&mut state.looking, true)) {
        crate::app::after(SETTLED.as_millis() as u64, look);
    }
}

/// Fetches new lists if the ones there have grown old, and looks again after a while.
fn look() {
    let again = || {
        crate::app::after(6 * 60 * 60 * 1000, look);
    };
    let fresh = std::fs::metadata(folder().join("looked")).and_then(|file| file.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age < FRESH));
    if fresh || !wanted() {
        return again();
    }
    glib::spawn_future_local(async move {
        let changed = gio::spawn_blocking(fetch).await.unwrap_or(false);
        if changed && !state(|state| state.busy) {
            later(start);
        }
        again();
    });
}

/// Fetches every list, and keeps the ones that look like lists. True if one of them is new.
fn fetch() -> bool {
    let _ = std::fs::create_dir_all(folder());
    let mut changed = false;
    for (name, url, packed) in LISTS {
        let was = text(name, packed);
        match net::get(url, 12 * 1024 * 1024).map(String::from_utf8) {
            // A page that says the server is down isn't a list, nor is half of one.
            Ok(Ok(now)) if now.starts_with(['!', '[']) && now.len() > was.len() / 2 => {
                if now != was && util::write(&folder().join(name), now.as_bytes()).is_ok() {
                    changed = true;
                }
            }
            Ok(_) => log!("ads: {name} didn't look like a list"),
            Err(error) => log!("ads: {name}: {error}"),
        }
    }
    let _ = util::write(&folder().join("looked"), b"");
    changed
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_lists_in_the_program_make_rules() {
        let all: Vec<String> = super::LISTS.iter().map(|(name, _, packed)| super::text(&format!("{name}-none"), packed)).collect();
        assert!(all.iter().all(|list| list.starts_with(['!', '['])));
        let (rules, count) = crate::lists::rules(&all.iter().map(String::as_str).collect::<Vec<_>>());
        assert!((60_000..=150_000).contains(&count), "{count}");
        if let Some(to) = std::env::var_os("DRIFT_RULES_TO") {
            std::fs::write(to, rules).unwrap();
        }
    }
}
