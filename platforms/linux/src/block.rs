//! Keeping advertisements out, and cookie banners.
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
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::time::Duration;

/// Changed whenever [`lists::rules`] makes something else of the same lists.
const MAKING: u32 = 1;

/// A list: what it's kept as, where new ones come from, and the copy in the program.
type List = (&'static str, &'static str, &'static [u8]);
/// Rules that are made together and turned on or off by one setting.
struct Set {
    name: &'static str,
    setting: &'static str,
    lists: &'static [List],
}

const SETS: [Set; 2] = [Set { name: "ads", setting: "blockAds", lists: ADS }, Set { name: "cookies", setting: "hideCookies", lists: COOKIES }];

const ADS: &[List] = &[
    ("easylist", "https://easylist.to/easylist/easylist.txt", include_bytes!("../lists/easylist.txt.gz")),
    ("easyprivacy", "https://easylist.to/easylist/easyprivacy.txt", include_bytes!("../lists/easyprivacy.txt.gz")),
    ("ublock", "https://ublockorigin.github.io/uAssets/filters/filters.min.txt", include_bytes!("../lists/ublock.txt.gz")),
    ("ublock-unbreak", "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt", include_bytes!("../lists/ublock-unbreak.txt.gz")),
];
const COOKIES: &[List] = &[
    ("easylist-cookie", "https://secure.fanboy.co.nz/fanboy-cookiemonster_ubo.txt", include_bytes!("../lists/easylist-cookie.txt.gz")),
    ("ublock-cookie", "https://ublockorigin.github.io/uAssets/filters/annoyances-cookies.txt", include_bytes!("../lists/ublock-cookie.txt.gz")),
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
    /// There are newer lists than the ones the rules were made of.
    stale: bool,
    /// The hosts that are only refused in a pop-up.
    popups: HashSet<String>,
    /// What undoes a page's being held still under a banner that's hidden.
    styles: Vec<webkit::UserStyleSheet>,
    /// The pages that have the rules now.
    given: HashSet<String>,
}

thread_local! {
    static STATE: RefCell<[State; SETS.len()]> = RefCell::default();
    static LOOKING: Cell<bool> = const { Cell::new(false) };
}

fn state<T>(set: usize, act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()[set]))
}

fn wanted(set: usize) -> bool {
    app(|app| app.settings.get(SETS[set].setting).and_then(Value::as_bool).unwrap_or(true))
}

/// Whether the person lets this site be as it is.
fn allowed(address: &str) -> bool {
    let Some(host) = crate::secure::host_of(address) else { return false };
    let host = host.strip_prefix("www.").unwrap_or(&host);
    app(|app| app.settings.get("adSites").and_then(Value::as_array).is_some_and(|sites| sites.iter().filter_map(Value::as_str).any(|site| host == site || host.strip_suffix(site).is_some_and(|rest| rest.ends_with('.')))))
}

/// The settings may have changed: every page gets the rules or loses them.
pub fn apply() {
    // One at a time: making them takes a good deal of memory.
    let next = (0..SETS.len()).find(|set| wanted(*set) && state(*set, |state| state.stale || (state.filter.is_none() && !state.failed)));
    if let Some(set) = next {
        start(set);
    }
    let pages: Vec<(String, String)> = app(|app| app.views.iter().map(|(id, view)| (id.clone(), view.address.clone())).collect());
    for (id, address) in pages {
        going(&id, &address);
    }
}

/// A page is on its way to `address`: it has the rules there or it doesn't.
pub fn going(id: &str, address: &str) {
    let allowed = allowed(address);
    for set in 0..SETS.len() {
        let on = wanted(set) && !allowed;
        let Some(filter) = state(set, |state| state.filter.clone()) else { continue };
        let Some(manager) = app(|app| app.views.get(id).map(|view| view.manager.clone())) else { return };
        if state(set, |state| if on { state.given.insert(id.to_string()) } else { state.given.remove(id) }) {
            give(&manager, &filter, &state(set, |state| state.styles.clone()), on);
        }
    }
}

fn give(manager: &webkit::UserContentManager, filter: &webkit::UserContentFilter, styles: &[webkit::UserStyleSheet], on: bool) {
    if on {
        manager.add_filter(filter);
        styles.iter().for_each(|sheet| manager.add_style_sheet(sheet));
    } else {
        manager.remove_filter(filter);
        styles.iter().for_each(|sheet| manager.remove_style_sheet(sheet));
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
    if !state(0, |state| state.given.contains(id)) || !wanted(0) || allowed(address) {
        return false;
    }
    let host = host.to_ascii_lowercase();
    let mut names = std::iter::successors(Some(host.as_str()), |host| host.split_once('.').map(|(_, rest)| rest));
    state(0, |state| names.any(|name| state.popups.contains(name)))
}

pub fn closed(id: &str) {
    for set in 0..SETS.len() {
        state(set, |state| state.given.remove(id));
    }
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
fn standing(set: usize) -> (Vec<String>, String) {
    let all: Vec<String> = SETS[set].lists.iter().map(|(name, _, packed)| text(name, packed)).collect();
    let mut hash = DefaultHasher::new();
    (MAKING, webkit_version(), &all).hash(&mut hash);
    (all, format!("{}-{:x}", SETS[set].name, hash.finish()))
}

fn place() -> PathBuf {
    let place = util::cache_dir().join("filters");
    let _ = std::fs::create_dir_all(&place);
    place
}

/// Gets the rules ready: the ones made earlier, if they're from these lists, or new ones.
fn start(set: usize) {
    if (0..SETS.len()).any(|each| state(each, |state| state.busy)) {
        return;
    }
    state(set, |state| (state.busy, state.stale) = (true, false));
    let kind = SETS[set].name;
    glib::spawn_future_local(async move {
        let given_up = || {
            state(set, |state| (state.busy, state.failed) = (false, true));
            later(apply);
        };
        let standing = gio::spawn_blocking(move || {
            let (all, name) = standing(set);
            let all: Vec<&str> = all.iter().map(String::as_str).collect();
            (name, lists::popups(&all), lists::styles(&all))
        });
        let Ok((name, popups, styles)) = standing.await else { return given_up() };
        state(set, |state| state.popups = popups);
        let styles: Vec<_> = styles.iter().map(|(css, sites)| webkit::UserStyleSheet::new(css, webkit::UserContentInjectedFrames::TopFrame, webkit::UserStyleLevel::User, &sites.iter().map(String::as_str).collect::<Vec<_>>(), &[])).collect();
        let store = webkit::UserContentFilterStore::new(&place().to_string_lossy());
        if let Ok(filter) = store.load_future(&name).await {
            return ready(set, filter, styles);
        }
        let began = std::time::Instant::now();
        // It takes over a minute of work and most of a gigabyte, which a program of its own hands
        // back when it's done. Nothing on the computer has to wait for it.
        let made = gio::spawn_blocking(move || {
            std::process::Command::new("nice").args(["-n", "15"]).arg(util::exe()).args([MAKE, kind]).stdin(std::process::Stdio::null()).status()
        });
        if !matches!(made.await, Ok(Ok(status)) if status.success()) {
            log!("{kind}: the rules couldn't be made");
            return given_up();
        }
        match store.load_future(&name).await {
            Ok(filter) => {
                log!("{kind}: rules made in {:?}", began.elapsed());
                // Each has its name in its file's.
                let others = format!("{kind}-");
                for old in std::fs::read_dir(place()).into_iter().flatten().flatten().filter(|file| file.file_name().to_string_lossy().contains(&others) && !file.file_name().to_string_lossy().contains(&name)) {
                    let _ = std::fs::remove_file(old.path());
                }
                ready(set, filter, styles);
            }
            Err(error) => {
                log!("{kind}: {error}");
                given_up();
            }
        }
    });
}

/// What Drift is started with to make the rules and do nothing else.
pub const MAKE: &str = "--make-rules";

/// Makes the rules and keeps them where the copy that asked looks for them. True if it went well.
pub fn make(kind: &str) -> bool {
    let Some(set) = SETS.iter().position(|set| set.name == kind) else { return false };
    // Nothing here draws, but the bindings won't have WebKit used before GTK has started.
    if let Err(error) = gtk::init() {
        log!("ads: {error}");
        return false;
    }
    let (all, name) = standing(set);
    let (rules, count) = lists::rules(&all.iter().map(String::as_str).collect::<Vec<_>>());
    drop(all);
    let store = webkit::UserContentFilterStore::new(&place().to_string_lossy());
    match glib::MainContext::default().block_on(store.save_future(&name, &glib::Bytes::from_owned(rules))) {
        Ok(_) => log!("{kind}: {count} rules"),
        Err(ref error) => {
            log!("{kind}: {error}");
            return false;
        }
    }
    true
}

fn webkit_version() -> (u32, u32, u32) {
    (webkit::functions::major_version(), webkit::functions::minor_version(), webkit::functions::micro_version())
}

fn ready(set: usize, filter: webkit::UserContentFilter, styles: Vec<webkit::UserStyleSheet>) {
    log!("{}: rules ready", SETS[set].name);
    let (old, was, given) = state(set, |state| {
        state.busy = false;
        (state.filter.replace(filter), std::mem::replace(&mut state.styles, styles), std::mem::take(&mut state.given))
    });
    if let Some(old) = old {
        for id in given {
            if let Some(manager) = app(|app| app.views.get(&id).map(|view| view.manager.clone())) {
                give(&manager, &old, &was, false);
            }
        }
    }
    apply();
    // A test isn't to ask anybody for anything it wasn't told to.
    if !util::quiet() && !LOOKING.replace(true) {
        crate::app::after(SETTLED.as_millis() as u64, look);
    }
}

/// Fetches new lists if the ones there have grown old, and looks again after a while.
fn look() {
    let again = || {
        crate::app::after(6 * 60 * 60 * 1000, look);
    };
    let fresh = std::fs::metadata(folder().join("looked")).and_then(|file| file.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age < FRESH));
    if fresh || !(0..SETS.len()).any(wanted) {
        return again();
    }
    glib::spawn_future_local(async move {
        let changed = gio::spawn_blocking(fetch).await.unwrap_or_default();
        for set in changed {
            // The ones there stay in use until the new ones are made.
            state(set, |state| state.stale = true);
        }
        later(apply);
        again();
    });
}

/// Fetches every list, and keeps the ones that look like lists. Gives the sets that one of them is
/// new in.
fn fetch() -> HashSet<usize> {
    let _ = std::fs::create_dir_all(folder());
    let mut changed = HashSet::new();
    for (set, (name, url, packed)) in SETS.iter().enumerate().flat_map(|(at, set)| set.lists.iter().map(move |list| (at, list))) {
        let was = text(name, packed);
        match net::get(url, 12 * 1024 * 1024).map(String::from_utf8) {
            // A page that says the server is down isn't a list, nor is half of one.
            Ok(Ok(now)) if now.starts_with(['!', '[']) && now.len() > was.len() / 2 => {
                if now != was && util::write(&folder().join(name), now.as_bytes()).is_ok() {
                    changed.insert(set);
                }
            }
            Ok(_) => log!("lists: {name} didn't look like a list"),
            Err(error) => log!("lists: {name}: {error}"),
        }
    }
    let _ = util::write(&folder().join("looked"), b"");
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(lists: &[List]) -> (Vec<String>, String, usize) {
        let all: Vec<String> = lists.iter().map(|(name, _, packed)| text(&format!("{name}-none"), packed)).collect();
        assert!(all.iter().all(|list| list.starts_with(['!', '['])));
        let (rules, count) = lists::rules(&all.iter().map(String::as_str).collect::<Vec<_>>());
        (all, rules, count)
    }

    #[test]
    fn the_lists_in_the_program_make_rules() {
        let (_, rules, count) = made(ADS);
        assert!((60_000..=150_000).contains(&count), "{count}");
        if let Some(to) = std::env::var_os("DRIFT_RULES_TO") {
            std::fs::write(to, rules).unwrap();
        }
    }

    #[test]
    fn the_cookie_lists_make_rules() {
        let (all, _, count) = made(COOKIES);
        assert!((5_000..=60_000).contains(&count), "{count}");
        let styles = lists::styles(&all.iter().map(String::as_str).collect::<Vec<_>>());
        assert!((20..=250).contains(&styles.len()), "{}", styles.len());
    }
}
