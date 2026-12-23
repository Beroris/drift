//! Tabs that sleep, and a look at a tab before it's put to sleep or unloaded: see `view.sleep`
//! and `view.unload` in bridge.rs, and the timer in `ui/chrome/app.js`.
//!
//! WebKit can stop a page's scripts and timers and start them again where they were: Safari does
//! it to tabs nobody is looking at. Drift asks for that only after a look at the page finds
//! nothing that would be held up: nothing on its way in or out, no file it was given, and no
//! title changing while it's out of sight, which is how a page says news has come. Something
//! typed in it is safe while it sleeps, and only remembered, so it isn't unloaded later.
//!
//! The look takes two minutes, as the setting says. What WebKit says is still loading is
//! counted, and how much the page has fetched, from the page's own record of it. Nothing of what
//! passes is kept.

use crate::app::{after, app, emit};
use crate::log;
use crate::web::{self, World};
use objc2::runtime::Bool;
use objc2::{msg_send, sel};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long a page is watched before it's judged: in a test run, `DRIFT_REST_WATCH` seconds.
fn watch() -> Duration {
    let asked = std::env::var("DRIFT_REST_WATCH").ok().filter(|_| crate::util::quiet()).and_then(|seconds| seconds.parse().ok());
    Duration::from_secs(asked.unwrap_or(120))
}
/// How often it's looked at meanwhile.
const STEP: u64 = 3000;
/// A page that was found in the middle of something isn't looked at again for this long.
const SPARED: Duration = Duration::from_secs(10 * 60);
/// Out of sight for less than this, a page may only be finishing what it was doing.
const SETTLING: Duration = Duration::from_secs(30);
/// This much fetched while watched is a page being sent something, and not keeping in touch.
const FETCHED: f64 = 1024.0 * 1024.0;

/// What a page turned out to be doing.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    /// What it's in the middle of, if anything: one of the interface's RESTS.
    pub doing: Option<&'static str>,
    /// Something typed or chosen in it is still there.
    pub typed: bool,
}

#[derive(Default)]
struct Page {
    /// Since when it's been out of sight.
    hidden: Option<Instant>,
    /// It has changed its title while out of sight.
    titled: bool,
    /// Something typed in it was still there when it went to sleep.
    typed: bool,
    /// When it was last found in the middle of something, and left as it was.
    spared: Option<Instant>,
    /// The interface has been told how it rests.
    said: bool,
}

#[derive(Default)]
struct State {
    pages: HashMap<String, Page>,
    watching: HashSet<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// Whether WebKit can put a page to sleep here.
fn can(web: &objc2_web_kit::WKWebView) -> bool {
    web::responds(web, sel!(_suspendPage:)) && web::responds(web, sel!(_resumePage:)) && web::responds(web, sel!(_isSuspended))
}

/// Whether a page is asleep.
pub fn asleep(id: &str) -> bool {
    web::web(id).is_some_and(|web| sleeping(&web))
}

/// A page has been shown or hidden.
pub fn shown(id: &str, shown: bool) {
    let told = state(|state| {
        let page = state.pages.entry(id.to_string()).or_default();
        if shown {
            page.hidden = None;
            page.titled = false;
            page.typed = false;
            page.spared = None;
            std::mem::take(&mut page.said)
        } else {
            page.hidden.get_or_insert_with(Instant::now);
            false
        }
    });
    if shown {
        wake(id);
        if told {
            emit(json!({ "e": "view", "id": id, "rest": "" }));
        }
    }
}

/// A page has gone.
pub fn forget(id: &str) {
    state(|state| {
        state.pages.remove(id);
        state.watching.remove(id);
    });
}

/// A web view is being let go of. Says whether it was asleep: WebKit stops Drift if a page that is
/// gets told to stop loading.
pub fn over(web: &objc2_web_kit::WKWebView) -> bool {
    let slept = sleeping(web);
    let held = key(web);
    RESTING.with(|resting| resting.borrow_mut().remove(&held));
    let waiting = WAKING.with(|waking| waking.borrow_mut().remove(&held));
    drop(waiting);
    slept
}

/// Wakes a page that's asleep: a page asleep answers nothing, so anything asked of it wakes it.
pub fn wake(id: &str) {
    if let Some(web) = web::web(id) {
        awake(&web, || {});
    }
}

/// Whether a web view is asleep, or waking. Nothing may be run in one: WebKit stops Drift if it
/// is. Drift keeps this itself, from when it puts a page to sleep until WebKit says it has woken,
/// because `_isSuspended` doesn't follow `_suspendPage:`.
pub fn sleeping(web: &objc2_web_kit::WKWebView) -> bool {
    let key = key(web);
    RESTING.with(|resting| resting.borrow().contains(&key)) || WAKING.with(|waking| waking.borrow().contains_key(&key))
}

/// Whether a web view is asleep and hasn't been told to wake.
pub fn resting(web: &objc2_web_kit::WKWebView) -> bool {
    RESTING.with(|resting| resting.borrow().contains(&key(web)))
}

fn key(web: &objc2_web_kit::WKWebView) -> usize {
    web as *const _ as usize
}

type Task = Box<dyn FnOnce()>;

thread_local! {
    /// The web views put to sleep.
    static RESTING: RefCell<std::collections::HashSet<usize>> = RefCell::new(std::collections::HashSet::new());
    /// What waits for each page that's waking, by its web view.
    static WAKING: RefCell<HashMap<usize, Vec<Task>>> = RefCell::new(HashMap::new());
}

/// Does `task` with the page awake: now, or once it has woken.
pub fn awake(web: &objc2_web_kit::WKWebView, task: impl FnOnce() + 'static) {
    if !sleeping(web) {
        return task();
    }
    let key = key(web);
    WAKING.with(|waking| waking.borrow_mut().entry(key).or_default().push(Box::new(task)));
    // Woken once: the rest wait for it.
    if !RESTING.with(|resting| resting.borrow_mut().remove(&key)) {
        return;
    }
    let id = app(|app| app.id_of(web));
    let name = id.clone().unwrap_or_default();
    let done = block2::RcBlock::new(move |woke: Bool| {
        log!("page {name}: woke {}", woke.as_bool());
        for task in WAKING.with(|waking| waking.borrow_mut().remove(&key)).unwrap_or_default() {
            task();
        }
    });
    unsafe {
        let _: () = msg_send![web, _resumePage: &*done];
    }
    web::woken(web);
    if let Some(id) = id {
        say(&id, "");
    }
}

/// Puts an AI tool's own tab to sleep, now that the tool has left it alone for a while. Unlike
/// [`sleep`] it isn't looked at first: nobody but the tool uses it, and the tool's next call wakes
/// it as it was; `called` says whether one has come while it was falling asleep. Says whether it
/// was asked to sleep, which one in use isn't.
pub fn nap(id: &str, called: impl Fn() -> bool + 'static) -> bool {
    let Some(web) = web::web(id) else { return true };
    if !can(&web) || sleeping(&web) {
        return true;
    }
    if web::busy(id) || shown_now(id) || crate::peek::held(id) || unsafe { web.isLoading() } {
        return false;
    }
    let name = id.to_string();
    let held = key(&web);
    let done = block2::RcBlock::new(move |slept: Bool| {
        log!("page {name}: nap {}", slept.as_bool());
        if !slept.as_bool() {
            RESTING.with(|resting| resting.borrow_mut().remove(&held));
            web::web(&name).inspect(|web| web::woken(web));
        } else if called() || shown_now(&name) {
            // Shown or called on while it was going to sleep: nothing else would wake it.
            wake(&name);
        } else {
            say(&name, "asleep");
        }
    });
    RESTING.with(|resting| resting.borrow_mut().insert(held));
    unsafe {
        let _: () = msg_send![&*web, _suspendPage: &*done];
    }
    true
}

/// Notes that a page has changed its title.
pub fn titled(id: &str) {
    state(|state| {
        if let Some(page) = state.pages.get_mut(id).filter(|page| page.hidden.is_some_and(|since| since.elapsed() >= SETTLING)) {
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

fn shown_now(id: &str) -> bool {
    app(|app| app.views.get(id).is_some_and(|view| view.shown))
}

/// Whether there's no use in looking at a page: it's in use, being looked at already, or was
/// found busy not long ago.
fn passed_over(id: &str) -> bool {
    web::busy(id) || shown_now(id) || crate::peek::held(id) || state(|state| state.watching.contains(id) || state.pages.get(id).is_some_and(|page| page.spared.is_some_and(|spared| spared.elapsed() < SPARED)))
}

/// Leaves a page as it is for a while, and says why.
fn spare(id: &str, why: &str) {
    log!("page {id}: left as it is: {why}");
    state(|state| state.pages.entry(id.to_string()).or_default().spared = Some(Instant::now()));
    say(id, why);
}

/// Puts a tab that's been left alone to sleep, if a look at it finds nothing that would be held
/// up. WebKit has the last word.
pub fn sleep(id: &str) {
    let Some(web) = web::web(id) else { return };
    if !can(&web) || asleep(id) || passed_over(id) {
        return;
    }
    let name = id.to_string();
    look(id, move |found| {
        let Some(found) = found else { return };
        if let Some(why) = found.doing {
            return spare(&name, why);
        }
        if state(|state| state.pages.get(&name).is_some_and(|page| page.titled)) {
            return spare(&name, "notify");
        }
        let Some(web) = web::web(&name).filter(|_| !web::busy(&name) && !shown_now(&name) && !crate::peek::held(&name)) else { return };
        state(|state| state.pages.entry(name.clone()).or_default().typed = found.typed);
        let page = name.clone();
        let held = key(&web);
        let done = block2::RcBlock::new(move |slept: Bool| {
            log!("page {page}: sleep {}", slept.as_bool());
            if !slept.as_bool() {
                RESTING.with(|resting| resting.borrow_mut().remove(&held));
                web::web(&page).inspect(|web| web::woken(web));
                return spare(&page, "engine");
            }
            // Shown while it was going to sleep: nothing else would wake it.
            if shown_now(&page) {
                wake(&page);
            } else {
                say(&page, "asleep");
            }
        });
        RESTING.with(|resting| resting.borrow_mut().insert(held));
        unsafe {
            let _: () = msg_send![&*web, _suspendPage: &*done];
        }
    });
}

/// Unloads a tab that's been left alone, if a look at it finds nothing that would be lost. Says
/// whether it's gone.
pub fn unload(id: &str, then: impl FnOnce(bool) + 'static) {
    if web::web(id).is_none() {
        return then(false);
    }
    // One that's asleep was looked at before it slept, and has done nothing since.
    if asleep(id) {
        let free = !web::busy(id) && state(|state| state.pages.get(id).is_some_and(|page| !page.typed));
        if free {
            web::close(id);
        }
        return then(free);
    }
    if passed_over(id) {
        return then(false);
    }
    let name = id.to_string();
    look(id, move |found| {
        let Some(found) = found.filter(|_| !web::busy(&name)) else { return then(false) };
        if let Some(why) = found.doing.or(found.typed.then_some("typed")) {
            spare(&name, why);
            return then(false);
        }
        web::close(&name);
        then(true);
    });
}

/// What the script in every document of a page (js/page.js) is asked.
const ASK: &str = "window.__driftWork?.() ?? null";

/// Watches a page for a while, and hands what it was found doing to `then`. It gets nothing if the
/// page was shown or closed meanwhile.
fn look(id: &str, then: impl FnOnce(Option<Found>) + 'static) {
    state(|state| state.watching.insert(id.to_string()));
    let Some(web) = web::web(id) else {
        forget(id);
        return then(None);
    };
    let name = id.to_string();
    web::ask(&web, "performance.getEntriesByType('resource').reduce((all, each) => all + (each.transferSize || each.encodedBodySize || 0), 0)", move |before| {
        let before = before.as_f64().unwrap_or(0.0);
        step(name, Instant::now(), before, 0, 0, Box::new(then));
    });
}

type Then = Box<dyn FnOnce(Option<Found>)>;

fn step(id: String, since: Instant, before: f64, looks: u32, loading: u32, then: Then) {
    let Some(web) = web::web(&id).filter(|_| !shown_now(&id)) else {
        state(|state| state.watching.remove(&id));
        return then(None);
    };
    let busy: bool = web::responds(&web, sel!(_networkRequestsInProgress)) && unsafe { msg_send![&*web, _networkRequestsInProgress] };
    let (looks, loading) = (looks + 1, loading + u32::from(busy));
    if since.elapsed() < watch() {
        return after(STEP, move || step(id, since, before, looks, loading, then));
    }
    let page = web.clone();
    web::ask(&page, "performance.getEntriesByType('resource').reduce((all, each) => all + (each.transferSize || each.encodedBodySize || 0), 0)", move |now| {
        let fetched = now.as_f64().unwrap_or(before) - before;
        let asked = id.clone();
        ask_all(&asked, move |said| {
            state(|state| state.watching.remove(&id));
            if web::web(&id).is_none() || shown_now(&id) {
                return then(None);
            }
            // More than half the times it was looked at, it had something on its way.
            let doing = if said.files {
                Some("file")
            } else if loading * 2 > looks || fetched > FETCHED {
                Some("receiving")
            } else {
                None
            };
            log!("page {id}: watched, loading {loading}/{looks}, fetched {fetched:.0}, typed {} video {}: {doing:?}", said.typed, said.video);
            then(Some(Found { doing, typed: said.typed }));
        });
    });
}

/// What the documents of a page said between them.
#[derive(Clone, Copy, Default)]
struct Said {
    typed: bool,
    video: bool,
    files: bool,
}

/// The documents still to answer, what they've said, and who's told once they all have.
type Round = std::rc::Rc<RefCell<(usize, Said, Option<Box<dyn FnOnce(Said)>>)>>;

/// Asks every document of a page what's in it that watching can't see.
fn ask_all(id: &str, then: impl FnOnce(Said) + 'static) {
    let Some(web) = web::web(id) else { return then(Said::default()) };
    let frames = app(|app| app.views.get(id).map(|view| view.frames.clone()).unwrap_or_default());
    let left: Round = std::rc::Rc::new(RefCell::new((frames.len() + 1, Said::default(), Some(Box::new(then) as Box<dyn FnOnce(Said)>))));
    let heard = move |left: &Round, answer: Value| {
        let done = {
            let mut left = left.borrow_mut();
            let truth = |name: &str| answer.get(name).and_then(Value::as_bool).unwrap_or(false);
            left.1.typed |= truth("typed");
            left.1.video |= truth("video");
            left.1.files |= truth("files");
            left.0 -= 1;
            if left.0 == 0 { left.2.take().map(|then| (then, left.1)) } else { None }
        };
        if let Some((then, said)) = done {
            then(said);
        }
    };
    // A page that won't answer counts as busy.
    let waited = left.clone();
    after(15_000, move || {
        let late = waited.borrow_mut().2.take().map(|then| (then, waited.borrow().1));
        if let Some((then, said)) = late {
            then(Said { typed: true, ..said });
        }
    });
    let (main, each) = (left.clone(), heard);
    web::ask_frame(&web, None, World::Drift, ASK, move |answer| each(&main, answer.unwrap_or(Value::Null)));
    for frame in frames {
        let (left, each) = (left.clone(), heard);
        web::ask_frame(&web, Some(&frame), World::Drift, ASK, move |answer| each(&left, answer.unwrap_or(Value::Null)));
    }
}
