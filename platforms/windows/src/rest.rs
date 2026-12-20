//! Giving memory back from pages nobody is looking at.
//!
//! A page that has been out of sight for a little while is asked to use less: the engine drops
//! what it can rebuild and lets Windows page the rest out. Its scripts keep running, so nothing
//! about the page changes; it just takes a moment longer to come back. What it gave back creeps
//! back as those scripts run, so it's asked again every couple of minutes.
//!
//! [`sync`] runs after every [`crate::app::arrange`], which is where pages are shown and hidden.
//! Downloads are counted here too, since a tab with one running is not to be unloaded.

use crate::app::{app, emit};
use crate::log;
use crate::view::flag;
use serde_json::json;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::SetTimer;
use windows::core::Interface;

/// How long a page is out of sight before it's asked to use less. Long enough that flicking
/// between two tabs never pays for it.
const LOW_AFTER: Duration = Duration::from_secs(30);
/// How long after a page was asked to use less it's asked again, and how many are asked at
/// once, for the first time or again, so a window full of tabs doesn't have them all at it in
/// the same moment.
const AGAIN: Duration = Duration::from_secs(120);
const AT_ONCE: usize = 2;
/// How often the pages out of sight are looked over.
const EVERY: u32 = 5_000;
const TIMER: usize = 0x5245;

#[derive(Default)]
struct Rest {
    /// Which view this is about. A tab that's unloaded and opened again keeps its name but gets
    /// a new view, and nothing known about the old one holds for it.
    view: usize,
    /// When it went out of sight.
    hidden: Option<Instant>,
    /// When it was last asked to use less, if it's still held to that.
    asked: Option<Instant>,
    /// Downloads it started that are still running.
    downloads: u32,
    /// The navigation it has under way, if there is one.
    going: Option<u64>,
}

#[derive(Default)]
struct State {
    pages: HashMap<String, Rest>,
    ticking: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

fn identity(webview: &ICoreWebView2) -> usize {
    webview.as_raw() as usize
}

/// Says whether the engine took it.
fn set_level(webview: &ICoreWebView2, level: COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL) -> bool {
    webview.cast::<ICoreWebView2_19>().is_ok_and(|webview| unsafe { webview.SetMemoryUsageTargetLevel(level).is_ok() })
}

fn audible(webview: &ICoreWebView2) -> bool {
    webview.cast::<ICoreWebView2_8>().is_ok_and(|webview| unsafe { flag(|value| webview.IsDocumentPlayingAudio(value)) })
}

/// Notes which pages have come into sight and which have left, and lets the ones that are back
/// use what they like again.
pub fn sync() {
    let mut back = Vec::new();
    let (hwnd, start) = app(|app| {
        state(|state| {
            state.pages.retain(|id, _| app.views.contains_key(id));
            for (id, view) in &app.views {
                // The helper's page and pop-ups are never tabs: they stay as they are.
                // Nor is a mini window's page, which is in sight for as long as it's there.
                if id.starts_with('~') || view.mini {
                    continue;
                }
                let page = state.pages.entry(id.clone()).or_default();
                if page.view != identity(&view.webview) {
                    *page = Rest { view: identity(&view.webview), ..Rest::default() };
                }
                if !view.shown {
                    page.hidden.get_or_insert_with(Instant::now);
                } else {
                    page.hidden = None;
                    if page.asked.is_some() {
                        back.push((id.clone(), view.webview.clone()));
                    }
                }
            }
            (app.hwnd, !std::mem::replace(&mut state.ticking, true))
        })
    });
    for (id, webview) in back {
        // One the engine won't let off is tried again the next time the pages are arranged.
        if set_level(&webview, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL) {
            mark(&id, &webview, false);
        }
    }
    if start {
        unsafe {
            SetTimer(Some(hwnd), TIMER, EVERY, Some(tick));
        }
    }
}

/// Asks the pages that have been out of sight for long enough to use less, and asks again the
/// ones last asked a while ago.
extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    // Every page that's been out of sight long enough, and when it was last asked.
    let mut hidden: Vec<(String, ICoreWebView2, Option<Instant>)> = app(|app| {
        state(|state| {
            let ready = |page: &Rest| page.hidden.is_some_and(|since| since.elapsed() >= LOW_AFTER);
            let known = |id: &String, view: &crate::app::View| state.pages.get(id).filter(|page| page.view == identity(&view.webview) && ready(page)).map(|page| page.asked);
            app.views.iter().filter(|(_, view)| !view.shown).filter_map(|(id, view)| known(id, view).map(|asked| (id.clone(), view.webview.clone(), asked))).collect()
        })
    });
    // The ones never asked come first, then the ones asked longest ago, so that with more tabs
    // than can be asked in the time, none is passed over for good.
    hidden.sort_by_key(|(_, _, asked)| *asked);
    let mut turns = 0;
    for (id, webview, asked) in hidden {
        // One that's playing is in use, sight or no sight: it isn't asked, and one that started
        // playing after it was asked is let off.
        let playing = audible(&webview);
        match asked {
            None if !playing && turns < AT_ONCE => {
                // One the engine refuses is tried again next time, without taking a turn from
                // the rest.
                if let Some(resting) = rest(&id, &webview) {
                    turns += 1;
                    if resting {
                        log!("page {id}: low");
                    }
                }
            }
            Some(_) if playing => {
                if set_level(&webview, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL) {
                    mark(&id, &webview, false);
                    log!("page {id}: playing");
                }
            }
            Some(asked) if asked.elapsed() >= AGAIN && turns < AT_ONCE => {
                // What it gave back creeps back while its scripts run. Lifted first, in case
                // the engine takes no notice of being asked for what it already has.
                if set_level(&webview, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL) {
                    mark(&id, &webview, false);
                }
                if rest(&id, &webview).is_some() {
                    turns += 1;
                }
            }
            _ => {}
        }
    }
}

/// Asks a page to use less: nothing if the engine refused, or else whether the page now is.
/// Asking can let other things happen before it returns: a page that was shown in that time is
/// let off again, and if the engine won't have that, [`sync`] tries again.
fn rest(id: &str, webview: &ICoreWebView2) -> Option<bool> {
    if !set_level(webview, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW) {
        return None;
    }
    if mark(id, webview, true) {
        return Some(true);
    }
    if set_level(webview, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL) {
        mark(id, webview, false);
    }
    Some(false)
}

/// Remembers that a page was just asked to use less, or was let off, if it's still the same
/// page. Says whether it's out of sight.
fn mark(id: &str, webview: &ICoreWebView2, asked: bool) -> bool {
    state(|state| {
        let page = state.pages.get_mut(id).filter(|page| page.view == identity(webview));
        page.is_some_and(|page| {
            page.asked = asked.then(Instant::now);
            page.hidden.is_some()
        })
    })
}

/// Notes a navigation a page has started, and [`arrived`] that one has ended. Only the end of
/// the latest counts, so an earlier one that was overtaken doesn't speak for it.
pub fn going(id: &str, navigation: u64) {
    state(|state| {
        if let Some(page) = state.pages.get_mut(id) {
            page.going = Some(navigation);
        }
    });
}

pub fn arrived(id: &str, navigation: u64) {
    state(|state| {
        if let Some(page) = state.pages.get_mut(id).filter(|page| page.going == Some(navigation)) {
            page.going = None;
        }
    });
}

/// A page whose process has gone has nothing under way any more, whether or not the engine
/// says how its navigation ended.
pub fn stopped(id: &str) {
    state(|state| {
        if let Some(page) = state.pages.get_mut(id) {
            page.going = None;
        }
    });
}

/// Forgets a page that's being closed, so nothing known about it is taken for the next one's.
pub fn forget(id: &str) {
    state(|state| state.pages.remove(id));
}

/// Whether a page is in use: in sight, still being made, or with something going on that closing
/// it would cut off.
pub fn busy(id: &str) -> bool {
    app(|app| app.pending.contains_key(id) || app.views.get(id).is_some_and(|view| view.shown))
        || crate::mini::opened_by(id)
        || state(|state| state.pages.get(id).is_some_and(|page| page.downloads > 0 || page.going.is_some()))
        || crate::view::webview(id).is_some_and(|webview| audible(&webview))
}

/// Keeps count of a page's downloads, and tells the interface while there are any: a tab that's
/// fetching a file is left alone.
pub fn watch(id: &str, webview: &ICoreWebView2) {
    let Ok(downloads) = webview.cast::<ICoreWebView2_4>() else { return };
    let name = id.to_string();
    let view = identity(webview);
    let mut token = 0i64;
    unsafe {
        let _ = downloads.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, arguments| {
                let Some(download) = arguments.and_then(|arguments| arguments.DownloadOperation().ok()) else { return Ok(()) };
                count(&name, view, 1);
                let name = name.clone();
                let mut counted = true;
                let mut token = 0i64;
                let watched = download.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |download, _| {
                        let Some(download) = download else { return Ok(()) };
                        let (mut state, mut why) = (COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE);
                        // If the engine won't say how it stands, it stands as it did.
                        if download.State(&mut state).is_err() {
                            return Ok(());
                        }
                        // One that's been paused is still going, as far as its tab is concerned:
                        // it may be carried on with at any time. Stopped for a reason the engine
                        // won't give counts as paused.
                        let paused = download.InterruptReason(&mut why).is_err() || why == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED;
                        let going = state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS || (state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED && paused);
                        if going != counted {
                            counted = going;
                            count(&name, view, if going { 1 } else { -1 });
                        }
                        Ok(())
                    })),
                    &mut token,
                );
                if watched.is_err() {
                    // Nothing will say when it ends, so its tab is left alone for good.
                    log!("can't watch a download");
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

fn count(id: &str, view: usize, by: i32) {
    let now = state(|state| {
        let page = state.pages.get_mut(id).filter(|page| page.view == view)?;
        page.downloads = page.downloads.saturating_add_signed(by);
        Some(page.downloads)
    });
    if now == Some(0) || (now == Some(1) && by > 0) {
        emit(json!({ "e": "view", "id": id, "downloading": now != Some(0) }));
    }
}
