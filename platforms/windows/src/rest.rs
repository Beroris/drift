//! Giving memory back from pages nobody is looking at.
//!
//! A page that has been out of sight for a little while is asked to use less: the engine drops
//! what it can rebuild and lets Windows page the rest out. Its scripts keep running, so nothing
//! about the page changes; it just takes a moment longer to come back. What it gave back creeps
//! back as those scripts run, so it's asked again every couple of minutes.
//!
//! [`sync`] runs after every [`crate::app::arrange`], which is where pages are shown and hidden.
//! Downloads are counted here too, since a tab with one running is not to be unloaded.
//!
//! Pages aren't all the engine holds. Extensions run in processes of their own that belong to
//! no page, and the engine's own processes (the one that draws, the one that fetches, the one
//! that runs the rest) keep what they last needed for as long as they live. So the engine's
//! processes are looked over as well: see [`look_over`]. One that nothing in use needs, and
//! that has been doing next to nothing, has its memory handed back to Windows, which is what
//! the engine itself does to a page asked to use less. Nothing in it stops, and it takes back
//! what it needs the moment it needs it.
//!
//! What counts as in use depends on the window. While Drift is the window being worked in, the
//! page in front and the engine's own processes are in use, and only extensions and whatever
//! else no page needs are rested. Once it has been left alone for a while, in sight or not
//! (another window is in front, or nobody has touched the mouse or the keyboard), everything
//! is fair game: the interface, the page in front and the processes behind them are rested
//! with the others. The page in front is never asked the way a hidden one is, since it may be
//! in the middle of something that makes no sound, a call in a quiet moment say; it is only
//! rested like any other process, when it has been idle.

use crate::app::{app, emit};
use crate::log;
use crate::view::{flag, text};
use crate::work;
use serde_json::json;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND};
use windows::Win32::System::Memory::{SETPROCESSWORKINGSETSIZEEX_FLAGS, SetProcessWorkingSetSizeEx};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, SetTimer};
use windows::core::Interface;

/// How long a page is out of sight before it's asked to use less. Long enough that flicking
/// between two tabs never pays for it.
const LOW_AFTER: Duration = Duration::from_secs(30);
/// How long after a page was asked to use less it's asked again, and how many are asked at
/// once, for the first time or again, so a window full of tabs doesn't have them all at it in
/// the same moment.
const AGAIN: Duration = Duration::from_secs(120);
const AT_ONCE: usize = 2;
/// A page that was found in the middle of something isn't looked at again for this long.
const SPARED: Duration = Duration::from_secs(10 * 60);
/// How often the pages out of sight are looked over.
const EVERY: u32 = 5_000;
const TIMER: usize = 0x5245;
/// How often the engine's processes are looked over.
const PROCESSES_EVERY: Duration = Duration::from_secs(30);
/// A process that has had more of a processor than this since it was last looked at, in parts
/// of a hundred, is at work and left alone.
const BUSY: u64 = 2;
/// A process holding less than this has nothing worth asking for.
const WORTH: usize = 8 * 1024 * 1024;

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
    /// It has changed its title while out of sight, which is how a page says something has come.
    titled: bool,
    /// Something typed in it was still there when it was put to sleep.
    typed: bool,
    /// When it was last found to be in the middle of something, and left as it was.
    spared: Option<Instant>,
    /// The interface has been told how it rests.
    said: bool,
}

/// What's known of one of the engine's processes.
struct Process {
    /// When it started, which with its number tells it from a later process given the same one.
    born: u64,
    /// How much processor time it had used when it was last looked at, in 100 ns, and when
    /// that was.
    used: u64,
    looked: Instant,
    /// When its memory was last handed back.
    rested: Option<Instant>,
}

#[derive(Default)]
struct State {
    pages: HashMap<String, Rest>,
    ticking: bool,
    /// When they were last looked over.
    looked: Option<Instant>,
    /// When the window was last worked in: in front with the mouse or keyboard being touched,
    /// or with the mouse over it.
    used: Option<Instant>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The engine's processes, by number. They're rested on a thread of their own: handing back a
/// large process's memory takes Windows a moment, and the window shouldn't wait for it.
static PROCESSES: Mutex<Option<HashMap<u32, Process>>> = Mutex::new(None);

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
    let mut told = Vec::new();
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
                    page.titled = false;
                    page.typed = false;
                    page.spared = None;
                    if std::mem::take(&mut page.said) {
                        told.push(id.clone());
                    }
                    if page.asked.is_some() {
                        back.push((id.clone(), view.webview.clone()));
                    }
                }
            }
            (app.hwnd, !std::mem::replace(&mut state.ticking, true))
        })
    });
    for id in told {
        emit(json!({ "e": "view", "id": id, "rest": "" }));
    }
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
        // One that's asleep has given back what it can, and is left to it.
        if asleep(&webview) {
            continue;
        }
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
    let worked = worked_in();
    state(|state| match worked {
        Some(when) => state.used = state.used.max(Some(when)),
        // One that has never been worked in has been left alone since it was first looked at.
        None => {
            state.used.get_or_insert_with(Instant::now);
        }
    });
    if state(|state| state.looked.is_none_or(|looked| looked.elapsed() >= PROCESSES_EVERY)) {
        state(|state| state.looked = Some(Instant::now()));
        look_over();
    }
}

/// Notes that the window is being worked in: the mouse is over it, or it has come to the front.
pub fn used() {
    state(|state| state.used = Some(Instant::now()));
}

/// How long it has been since anyone touched the mouse or the keyboard, in any window.
fn untouched() -> Duration {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut last).as_bool() {
            return Duration::ZERO;
        }
        Duration::from_millis(u64::from(GetTickCount().wrapping_sub(last.dwTime)))
    }
}

/// When the window was last worked in, if it's the one in front: the last time the mouse or
/// the keyboard was touched. Being in front isn't being used: someone reading a page, or gone
/// to make tea, touches nothing, and what they're looking at can rest until they do. A page
/// that's playing is another matter, and [`look_over`] keeps what it needs.
///
/// A test run's window is never in front and still stands for one that's being worked in,
/// unless the test is about a window left alone: it says so with `DRIFT_AWAY`, as it does for
/// one that's covered. With `DRIFT_FRONT` as well, its window stands for the one in front, and
/// only the mouse and the keyboard decide.
fn worked_in() -> Option<Instant> {
    let now = Instant::now();
    let quiet = crate::util::quiet();
    if quiet && std::env::var_os("DRIFT_AWAY").is_none() {
        return Some(now);
    }
    let (hwnd, away, interface) = app(|app| (app.hwnd, app.away, app.ui.as_ref().map(|ui| ui.webview.clone())));
    let front = in_front(hwnd, interface.as_ref()) || (quiet && std::env::var_os("DRIFT_FRONT").is_some());
    (!away && front).then(|| now.checked_sub(untouched()).unwrap_or(now))
}

/// Whether the window in front is Drift's: its own, or one that belongs to it or to its engine,
/// such as a box for choosing a file, the print dialog or the developer tools.
fn in_front(hwnd: HWND, interface: Option<&ICoreWebView2>) -> bool {
    unsafe {
        let front = GetForegroundWindow();
        if front == hwnd {
            return true;
        }
        let mut owner = 0u32;
        GetWindowThreadProcessId(front, Some(&mut owner));
        let mut engine = 0u32;
        if let Some(interface) = interface {
            let _ = interface.BrowserProcessId(&mut engine);
        }
        owner != 0 && (owner == GetCurrentProcessId() || owner == engine)
    }
}

/// Whether the window has been left alone for long enough that nothing in it is in use.
fn left_alone() -> bool {
    state(|state| state.used.is_some_and(|used| used.elapsed() >= LOW_AFTER))
}

pub fn frame_id(webview: &ICoreWebView2) -> Option<u32> {
    let mut id = 0u32;
    unsafe { webview.cast::<ICoreWebView2_20>().ok()?.FrameId(&mut id).ok()? };
    Some(id)
}

/// The page a frame is part of, as the number of that page's own frame.
pub fn page_of(frame: ICoreWebView2FrameInfo) -> Option<u32> {
    let mut frame = frame.cast::<ICoreWebView2FrameInfo2>().ok()?;
    for _ in 0..64 {
        match unsafe { frame.ParentFrameInfo() }.ok().and_then(|parent| parent.cast::<ICoreWebView2FrameInfo2>().ok()) {
            Some(parent) => frame = parent,
            None => break,
        }
    }
    let mut id = 0u32;
    unsafe { frame.FrameId(&mut id).ok()? };
    Some(id)
}

pub fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// How much one of the engine's page processes is wanted.
#[derive(Clone, Copy, PartialEq)]
enum Wanted {
    /// It draws a page that's in use.
    Yes,
    /// It draws a tab's page that isn't on the screen, which is asked to use less in its own
    /// time: see [`tick`].
    Asked,
    /// Nothing that's in use needs it.
    No,
}

/// Looks over the engine's processes, and hands back to Windows the memory of each one that
/// nothing in use needs and that has been idle since it was last looked at.
///
/// A process that draws a page in use, or one that's playing, is in use. So are the two the
/// engine draws and runs everything with, while the window is being worked in or anything is
/// playing or being fetched. An extension's process and the helper's page never are, and once
/// the window has been left alone, neither is the interface or the page in front.
///
/// The small processes that play sound and fetch files are never touched: there's little in
/// them, and they are the ones that must not miss a beat.
fn look_over() {
    let (environment, views, away) = app(|app| {
        let views: Vec<(ICoreWebView2, bool, bool)> = app.ui.iter().map(|ui| (ui, false)).chain(app.views.iter().map(|(id, view)| (view, !id.starts_with('~')))).map(|(view, tab)| (view.webview.clone(), view.shown, tab)).collect();
        (app.environment.clone(), views, app.away)
    });
    let Some(environment) = environment.and_then(|environment| environment.cast::<ICoreWebView2Environment13>().ok()) else { return };
    let alone = left_alone();
    let mut playing = false;
    // Each page's own frame, and how much the page is wanted.
    let mut pages: HashMap<u32, Wanted> = HashMap::new();
    for (webview, shown, tab) in &views {
        let sounding = audible(webview);
        playing |= sounding;
        // On the screen, it's in use while the window is in sight and being worked in. With the
        // window out of sight or left alone it's nobody's, and a tab off the screen is asked
        // to use less by other means.
        let wanted = if sounding || (*shown && !away && !alone) {
            Wanted::Yes
        } else if *tab && !*shown {
            Wanted::Asked
        } else {
            Wanted::No
        };
        if let Some(frame) = frame_id(webview) {
            pages.insert(frame, wanted);
        }
    }
    let fetching = state(|state| state.pages.values().any(|page| page.downloads > 0));
    let shared = !alone || playing || fetching;
    let listed = GetProcessExtendedInfosCompletedHandler::create(Box::new(move |result, list| {
        let Some(list) = list.filter(|_| result.is_ok()) else { return Ok(()) };
        let mut free = Vec::new();
        unsafe {
            let mut count = 0u32;
            let _ = list.Count(&mut count);
            for index in 0..count {
                let Ok(each) = list.GetValueAtIndex(index) else { continue };
                let Ok(process) = each.ProcessInfo() else { continue };
                let (mut id, mut kind) = (0i32, COREWEBVIEW2_PROCESS_KIND_UTILITY);
                if process.ProcessId(&mut id).is_err() || process.Kind(&mut kind).is_err() || id <= 0 {
                    continue;
                }
                let wanted = match kind {
                    COREWEBVIEW2_PROCESS_KIND_RENDERER => {
                        // As wanted as the most wanted page it draws a part of. A frame of no
                        // page Drift knows, or no frame at all (an extension at work in the
                        // background), is nobody's.
                        let mut wanted = Wanted::No;
                        if let Ok(frames) = each.AssociatedFrameInfos().and_then(|frames| frames.GetIterator()) {
                            let mut more = windows::core::BOOL::default();
                            while wanted != Wanted::Yes && frames.HasCurrent(&mut more).is_ok() && more.as_bool() {
                                match frames.GetCurrent().ok().and_then(page_of).and_then(|page| pages.get(&page).copied()) {
                                    Some(Wanted::Yes) => wanted = Wanted::Yes,
                                    Some(Wanted::Asked) => wanted = Wanted::Asked,
                                    _ => {}
                                }
                                if frames.MoveNext(&mut more).is_err() {
                                    break;
                                }
                            }
                        }
                        wanted
                    }
                    COREWEBVIEW2_PROCESS_KIND_BROWSER | COREWEBVIEW2_PROCESS_KIND_GPU if !shared => Wanted::No,
                    _ => Wanted::Yes,
                };
                if wanted == Wanted::No {
                    free.push(id as u32);
                }
            }
        }
        std::thread::spawn(move || rest_processes(&free));
        Ok(())
    }));
    unsafe {
        let _ = environment.GetProcessExtendedInfos(&listed);
    }
}

/// Hands back the memory of each of the processes in `free` that has been idle since it was
/// last looked at and wasn't asked a moment ago. Runs on a thread of its own.
fn rest_processes(free: &[u32]) {
    let mut rested = Vec::new();
    let Ok(mut known) = PROCESSES.lock() else { return };
    let known = known.get_or_insert_with(HashMap::new);
    // One that's wanted again is forgotten, so its next rest starts from a fresh look at it.
    known.retain(|id, _| free.contains(id));
    for &id in free {
        unsafe {
            // The engine's processes are this user's own, so they can be asked; one that can't
            // be is left as it is.
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, id) else { continue };
            let (mut born, mut gone, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetProcessTimes(handle, &mut born, &mut gone, &mut kernel, &mut user).is_ok() {
                let (born, used) = (ticks(born), ticks(kernel) + ticks(user));
                let now = Instant::now();
                // Whether it has been idle since the last look, if it's the process that was
                // looked at then, and when it was last rested. One seen for the first time
                // waits for the next look.
                let before = known.get(&id).filter(|before| before.born == born).map(|before| {
                    let spent = used.saturating_sub(before.used);
                    let passed = ((now - before.looked).as_nanos() / 100).max(1) as u64;
                    (spent.saturating_mul(100) / passed < BUSY, before.rested)
                });
                let mut process = Process { born, used, looked: now, rested: before.and_then(|(_, rested)| rested) };
                if let Some((true, last)) = before {
                    let mut memory = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
                    let holds = if K32GetProcessMemoryInfo(handle, &mut memory, memory.cb).as_bool() { memory.WorkingSetSize } else { 0 };
                    if holds >= WORTH && last.is_none_or(|last| last.elapsed() >= AGAIN) && SetProcessWorkingSetSizeEx(handle, usize::MAX, usize::MAX, SETPROCESSWORKINGSETSIZEEX_FLAGS(0)).is_ok() {
                        process.rested = Some(now);
                        rested.push(format!("{id} ({} MB, {} ms)", holds / 1024 / 1024, now.elapsed().as_millis()));
                    }
                }
                known.insert(id, process);
            }
            let _ = CloseHandle(handle);
        }
    }
    if !rested.is_empty() {
        log!("processes rested: {}", rested.join(", "));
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

fn asleep(webview: &ICoreWebView2) -> bool {
    webview.cast::<ICoreWebView2_3>().is_ok_and(|webview| unsafe { flag(|value| webview.IsSuspended(value)) })
}

/// Wakes a page that's asleep and still out of sight, since a page that's asleep answers
/// nothing. One that's shown is woken by the engine. Says whether it was asleep.
pub fn wake(id: &str) -> bool {
    let Some(webview) = crate::view::webview(id).filter(asleep).and_then(|webview| webview.cast::<ICoreWebView2_3>().ok()) else { return false };
    unsafe {
        let _ = webview.Resume();
    }
    say(id, "");
    true
}

/// Puts an AI tool's own tab to sleep, now that the tool has left it alone for a while. Unlike
/// [`sleep`] it isn't looked at first: nobody but the tool uses it, and the tool's next call wakes
/// it as it was; `called` says whether one has come while it was falling asleep. Says whether it
/// was asked to sleep, which one in use isn't.
pub fn nap(id: &str, called: impl Fn() -> bool + 'static) -> bool {
    let Some(webview) = crate::view::webview(id) else { return true };
    if asleep(&webview) {
        return true;
    }
    if busy(id) || crate::peek::held(id) {
        return false;
    }
    let Ok(sleeper) = webview.cast::<ICoreWebView2_3>() else { return true };
    let name = id.to_string();
    let slept = TrySuspendCompletedHandler::create(Box::new(move |result, slept| {
        log!("page {name}: nap {result:?} {slept}");
        if result.is_ok() && slept {
            // Shown or called on while it was going to sleep: nothing else would wake it.
            if !crate::view::shows(&name, &webview) {
                // Its tab has another page by now.
            } else if called() || app(|app| app.views.get(&name).is_some_and(|view| view.shown)) {
                wake(&name);
            } else {
                mark(&name, &webview, true);
                say(&name, "asleep");
            }
        }
        Ok(())
    }));
    unsafe { sleeper.TrySuspend(&slept).is_ok() }
}

/// Notes that a page has changed its title.
pub fn titled(id: &str) {
    state(|state| {
        // Straight after it's left, it may only be finishing what it was doing.
        if let Some(page) = state.pages.get_mut(id).filter(|page| page.hidden.is_some_and(|since| since.elapsed() >= LOW_AFTER)) {
            page.titled = true;
        }
    });
}

/// Tells the interface how a page rests: "asleep", what keeps it awake, or nothing.
fn say(id: &str, how: &str) {
    state(|state| {
        if let Some(page) = state.pages.get_mut(id) {
            page.said = !how.is_empty();
        }
    });
    emit(json!({ "e": "view", "id": id, "rest": how }));
}

/// Whether there's no use in finding out what a page is doing: it's in use, being looked at
/// already, or was found busy not long ago.
fn passed_over(id: &str) -> bool {
    busy(id) || work::watching(id) || state(|state| state.pages.get(id).is_none_or(|page| page.spared.is_some_and(|spared| spared.elapsed() < SPARED)))
}

/// Leaves a page as it is for a while, and says why.
fn spare(id: &str, why: &str) {
    log!("page {id}: left as it is: {why}");
    state(|state| {
        if let Some(page) = state.pages.get_mut(id) {
            page.spared = Some(Instant::now());
        }
    });
    say(id, why);
}

/// Unloads a tab that's been left alone, if a good look at it finds nothing that would be lost.
/// Says whether it's gone.
pub fn unload(id: &str, then: impl FnOnce(bool) + 'static) {
    let Some(webview) = crate::view::webview(id) else { return then(false) };
    // One that's asleep was looked at before it slept, and has done nothing since.
    if asleep(&webview) {
        let free = !busy(id) && state(|state| state.pages.get(id).is_some_and(|page| !page.typed));
        if free {
            crate::view::close(id);
        }
        return then(free);
    }
    if passed_over(id) {
        return then(false);
    }
    let name = id.to_string();
    work::look(id, &webview, move |found| {
        let Some(found) = found.filter(|_| !busy(&name)) else { return then(false) };
        if let Some(why) = found.doing.or(found.typed.then_some("typed")) {
            spare(&name, why);
            return then(false);
        }
        crate::view::close(&name);
        then(true);
    });
}

/// Puts a tab that's been left alone to sleep, which stops its scripts until it's shown, if a
/// good look at it finds nothing that would be held up. What's typed in a page is safe while it
/// sleeps, and only remembered, so that it isn't unloaded later. The engine has the last word: it
/// refuses a page that's using a camera, holding a lock or joined to another page.
pub fn sleep(id: &str) {
    let Some(webview) = crate::view::webview(id) else { return };
    if passed_over(id) || asleep(&webview) {
        return;
    }
    let name = id.to_string();
    let page = webview.clone();
    work::look(id, &webview, move |found| {
        let Some(found) = found else { return };
        if let Some(why) = found.doing {
            return spare(&name, why);
        }
        notifiers(&page.clone(), move |sites| {
            let here = site(&unsafe { text(|value| page.Source(value)) });
            let titled = state(|state| state.pages.get(&name).is_none_or(|page| page.titled));
            if titled || sites.is_none_or(|sites| sites.contains(&here)) {
                return spare(&name, "notify");
            }
            let same = crate::view::webview(&name).is_some_and(|webview| identity(&webview) == identity(&page));
            if !same || busy(&name) {
                return;
            }
            let Ok(sleeper) = page.cast::<ICoreWebView2_3>() else { return };
            let slept = TrySuspendCompletedHandler::create(Box::new(move |result, slept| {
                log!("page {name}: sleep {result:?} {slept}");
                if result.is_err() || !slept {
                    if !busy(&name) {
                        spare(&name, "engine");
                    }
                    return Ok(());
                }
                // Its tab has another page by now.
                if !crate::view::shows(&name, &page) {
                    return Ok(());
                }
                // Shown while it was going to sleep: nothing else would wake it.
                if app(|app| app.views.get(&name).is_some_and(|view| view.shown)) {
                    wake(&name);
                    return Ok(());
                }
                state(|state| {
                    if let Some(page) = state.pages.get_mut(&name) {
                        page.typed = found.typed;
                    }
                });
                // Sleeping lowers what it may use, so that's there to lift when it's shown.
                mark(&name, &page, true);
                say(&name, "asleep");
                Ok(())
            }));
            unsafe {
                let _ = sleeper.TrySuspend(&slept);
            }
        });
    });
}

/// The site an address is on: `https://example.com`. The port is left off where it's the usual
/// one, since the engine names a site either way.
fn site(address: &str) -> String {
    let end = address.find("://").and_then(|start| address[start + 3..].find('/').map(|slash| start + 3 + slash)).unwrap_or(address.len());
    let site = address[..end].to_ascii_lowercase();
    let usual = if site.starts_with("https:") { ":443" } else { ":80" };
    site.strip_suffix(usual).map(str::to_string).unwrap_or(site)
}

/// The sites allowed to show notifications, handed to `then`: a mail or chat tab that's asleep
/// couldn't say that something has arrived. `None` if the engine won't say.
fn notifiers(webview: &ICoreWebView2, then: impl FnOnce(Option<Vec<String>>) + 'static) {
    let profile = webview.cast::<ICoreWebView2_13>().and_then(|webview| unsafe { webview.Profile() }).and_then(|profile| profile.cast::<ICoreWebView2Profile4>());
    let Ok(profile) = profile else { return then(None) };
    let listed = GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(move |result, settings| {
        let mut sites = None;
        if let Some(settings) = settings.filter(|_| result.is_ok()) {
            let sites = sites.insert(Vec::new());
            unsafe {
                let mut count = 0u32;
                let _ = settings.Count(&mut count);
                for index in 0..count {
                    let Ok(setting) = settings.GetValueAtIndex(index) else { continue };
                    let (mut kind, mut allowed) = (COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION, COREWEBVIEW2_PERMISSION_STATE_DEFAULT);
                    let _ = setting.PermissionKind(&mut kind);
                    let _ = setting.PermissionState(&mut allowed);
                    if kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS && allowed == COREWEBVIEW2_PERMISSION_STATE_ALLOW {
                        sites.push(site(&text(|value| setting.PermissionOrigin(value))));
                    }
                }
            }
        }
        then(sites);
        Ok(())
    }));
    unsafe {
        if profile.GetNonDefaultPermissionSettings(&listed).is_err() {
            log!("can't list permissions");
        }
    }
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
