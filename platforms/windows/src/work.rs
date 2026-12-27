//! Finding out whether a tab nobody is looking at is in the middle of something, before it's put
//! to sleep or unloaded.
//!
//! A page has no way to say it's busy, and the engine doesn't either, so the page is watched for
//! two minutes and judged by what it does: whether it's sending a file, being sent something bit
//! by bit (an answer being written, say), talking over a socket or hard at work on something of
//! its own. It's also asked whether anything typed into it is still there, unsent, and whether it
//! was given a file.
//!
//! The watching is done with the engine's developer tools, and only for those two minutes. What
//! passes is counted and never kept. A page that won't answer counts as busy.

use crate::app::app;
use crate::log;
use crate::media::call;
use crate::util::wide;
use crate::view::{flag, text};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows::core::{Interface, PCWSTR};

const WATCH: Duration = Duration::from_secs(120);
/// How long a page is given to answer once the watch is up.
const PATIENCE: Duration = Duration::from_secs(15);
const TIMER: usize = 0x574B;
/// One thing sent that's this large is a file, or a piece of one. What pages report about
/// themselves is far smaller.
const PIECE: u64 = 64 * 1024;
/// And this much sent in all is one too, in smaller pieces.
const SENT: u64 = 512 * 1024;
/// This much fetched is a page saving something, unless it's a video going round.
const FETCHED: u64 = 16 * 1024 * 1024;
/// This much over sockets is somebody's session, and not a page keeping in touch.
const TALK: u64 = 256 * 1024;
/// An answer still arriving has brought this much, which a sign of life every so often doesn't.
const ANSWER: u64 = 1024;
/// More of a processor than this, in parts of a hundred, is work.
const HARD: u64 = 10;

/// What a page turned out to be doing.
#[derive(Clone, Copy)]
pub struct Found {
    /// What it's in the middle of, if anything.
    pub doing: Option<&'static str>,
    /// Something typed or chosen in it is still there.
    pub typed: bool,
}

type Then = Box<dyn FnOnce(Option<Found>)>;

/// Something a page asked for while it was watched.
#[derive(Default)]
struct Asked {
    /// How much it sends, where that's known.
    size: Option<u64>,
    sends: bool,
    got: u64,
}

struct Watch {
    webview: ICoreWebView2,
    since: Instant,
    /// The watch is up and the page has been asked.
    judged: bool,
    /// Under way still, by the engine's number for each.
    asked: HashMap<String, Asked>,
    /// Begun before the watching did: how much of each has come since.
    older: HashMap<String, u64>,
    done: HashSet<String>,
    sent: u64,
    fetched: u64,
    talk: u64,
    piece: bool,
    /// How much processor time each of its processes had used at the start.
    used: HashMap<u32, u64>,
    listeners: Vec<(ICoreWebView2DevToolsProtocolEventReceiver, i64)>,
    then: Option<Then>,
}

thread_local! {
    static WATCHES: RefCell<HashMap<String, Watch>> = RefCell::new(HashMap::new());
}

/// Drift is ending: see [`crate::app::ending`].
pub fn ending() {
    let held = WATCHES.with(|watches| watches.take());
    drop(held);
}

fn with<T>(id: &str, act: impl FnOnce(&mut Watch) -> T) -> Option<T> {
    WATCHES.with(|watches| watches.borrow_mut().get_mut(id).map(act))
}

pub fn watching(id: &str) -> bool {
    with(id, |_| ()).is_some()
}

fn watch_for() -> Duration {
    // For tests: how many seconds the watch lasts.
    std::env::var("DRIFT_WATCH").ok().filter(|_| crate::util::dev()).and_then(|value| value.parse().ok()).map_or(WATCH, Duration::from_secs)
}

/// The name the script in the page is asked by, made afresh each run so a page can't use it.
fn word() -> &'static String {
    use std::hash::{BuildHasher, Hasher};
    static WORD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    WORD.get_or_init(|| format!("drift-{}", (0..2).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect::<String>()))
}

/// Has every document a page loads remember the boxes that were typed in.
pub fn setup(webview: &ICoreWebView2) {
    let script = include_str!("typed.js").replace("__WORD__", word());
    unsafe {
        let _ = webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wide(&script).as_ptr()), &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))));
    }
}

/// Watches a page, and hands what it was found doing to `then`. It gets nothing if the page was
/// shown or closed meanwhile, or is being watched already.
pub fn look(id: &str, webview: &ICoreWebView2, then: impl FnOnce(Option<Found>) + 'static) {
    if watching(id) {
        return then(None);
    }
    let watch = Watch {
        webview: webview.clone(),
        since: Instant::now(),
        judged: false,
        asked: HashMap::new(),
        older: HashMap::new(),
        done: HashSet::new(),
        sent: 0,
        fetched: 0,
        talk: 0,
        piece: false,
        used: HashMap::new(),
        listeners: Vec::new(),
        then: Some(Box::new(then)),
    };
    WATCHES.with(|watches| watches.borrow_mut().insert(id.to_string(), watch));
    for event in [
        "Network.requestWillBeSent",
        "Network.requestWillBeSentExtraInfo",
        "Network.dataReceived",
        "Network.loadingFinished",
        "Network.loadingFailed",
        "Network.webSocketFrameSent",
        "Network.webSocketFrameReceived",
        "Target.attachedToTarget",
    ] {
        listen(id, webview, event);
    }
    enable(webview, None);
    let name = id.to_string();
    processes(webview, move |used| {
        with(&name, |watch| watch.used = used);
    });
    let hwnd = app(|app| app.hwnd);
    unsafe {
        SetTimer(Some(hwnd), TIMER, 1_000, Some(tick));
    }
}

/// Has the engine report what a page, or a worker or frame of it, sends and fetches. Nothing that
/// passes is kept by the engine either.
fn enable(webview: &ICoreWebView2, session: Option<&str>) {
    call(webview, session, "Network.enable", json!({ "maxTotalBufferSize": 0, "maxResourceBufferSize": 0, "maxPostDataSize": 0 }), |_| {});
    call(webview, session, "Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true }), |_| {});
}

fn listen(id: &str, webview: &ICoreWebView2, event: &'static str) {
    let name = id.to_string();
    unsafe {
        let Ok(receiver) = webview.GetDevToolsProtocolEventReceiver(PCWSTR(wide(event).as_ptr())) else { return };
        let heard = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, arguments| {
            if let Some(arguments) = arguments
                && let Ok(about) = serde_json::from_str::<Value>(&text(|value| arguments.ParameterObjectAsJson(value)))
            {
                hear(&name, event, &about);
            }
            Ok(())
        }));
        let mut token = 0i64;
        if receiver.add_DevToolsProtocolEventReceived(&heard, &mut token).is_ok() {
            with(id, |watch| watch.listeners.push((receiver, token)));
        }
    }
}

/// Takes down one thing the engine reported.
fn hear(id: &str, event: &str, about: &Value) {
    if event == "Target.attachedToTarget" {
        let kind = about["targetInfo"]["type"].as_str().unwrap_or("");
        let webview = with(id, |watch| watch.webview.clone()).filter(|_| matches!(kind, "worker" | "iframe" | "shared_worker"));
        if let Some((webview, session)) = webview.zip(about["sessionId"].as_str()) {
            enable(&webview, Some(session));
        }
        return;
    }
    let number = about["requestId"].as_str().unwrap_or("").to_string();
    with(id, |watch| match event {
        "Network.requestWillBeSent" => {
            let asked = watch.asked.entry(number).or_default();
            asked.sends = about["request"]["hasPostData"].as_bool().unwrap_or(false);
        }
        // The size is only in what goes out on the wire, and either may be told of first.
        "Network.requestWillBeSentExtraInfo" => {
            if let Some(size) = length(&about["headers"]) {
                watch.sent += size;
                watch.piece |= size >= PIECE;
                if !watch.done.contains(&number) {
                    watch.asked.entry(number).or_default().size = Some(size);
                }
            }
        }
        "Network.dataReceived" => {
            let size = about["dataLength"].as_u64().unwrap_or(0);
            watch.fetched += size;
            if let Some(asked) = watch.asked.get_mut(&number) {
                asked.got += size;
            } else if !watch.done.contains(&number) {
                *watch.older.entry(number).or_default() += size;
            }
        }
        "Network.loadingFinished" | "Network.loadingFailed" => {
            watch.asked.remove(&number);
            watch.older.remove(&number);
            watch.done.insert(number);
        }
        "Network.webSocketFrameSent" | "Network.webSocketFrameReceived" => {
            watch.talk += about["response"]["payloadData"].as_str().map_or(0, str::len) as u64;
        }
        _ => {}
    });
}

fn length(headers: &Value) -> Option<u64> {
    headers.as_object()?.iter().find(|(name, _)| name.eq_ignore_ascii_case("content-length")).and_then(|(_, value)| value.as_str()?.parse().ok())
}

/// Once a second while anything is watched: ends the watches that are up, and drops the ones
/// whose page has come back into sight or gone.
extern "system" fn tick(hwnd: HWND, _: u32, _: usize, _: u32) {
    let all: Vec<(String, ICoreWebView2, Duration, bool)> = WATCHES.with(|watches| watches.borrow().iter().map(|(id, watch)| (id.clone(), watch.webview.clone(), watch.since.elapsed(), watch.judged)).collect());
    if all.is_empty() {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER);
        }
        return;
    }
    for (id, webview, passed, judged) in all {
        let there = app(|app| app.views.get(&id).is_some_and(|view| !view.shown && view.webview == webview));
        if !there {
            end(&id, None);
        } else if passed >= watch_for() + PATIENCE {
            // It was asked and hasn't answered: it's stuck in something.
            end(&id, Some(Found { doing: Some("busy"), typed: true }));
        } else if passed >= watch_for() && !judged {
            with(&id, |watch| watch.judged = true);
            judge(&id, &webview);
        }
    }
}

/// Stops watching, and says what came of it.
fn end(id: &str, found: Option<Found>) {
    let Some(watch) = WATCHES.with(|watches| watches.borrow_mut().remove(id)) else { return };
    for (receiver, token) in watch.listeners {
        unsafe {
            let _ = receiver.remove_DevToolsProtocolEventReceived(token);
        }
    }
    call(&watch.webview, None, "Network.disable", json!({}), |_| {});
    // Letting go of the workers and frames ends what was asked of them.
    call(&watch.webview, None, "Target.setAutoAttach", json!({ "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true }), |_| {});
    if let Some(then) = watch.then {
        then(found);
    }
}

/// Weighs up what a page did while it was watched.
fn judge(id: &str, webview: &ICoreWebView2) {
    let name = id.to_string();
    let page = webview.clone();
    processes(webview, move |used| {
        let id = name.clone();
        ask(&id, &page, move |Said { typed, video, files }| {
            let found = with(&name, |watch| {
                // A process it has got since the start is counted from nothing.
                let spent: u64 = used.iter().map(|(process, now)| now.saturating_sub(watch.used.get(process).copied().unwrap_or(0))).sum();
                let share = spent * 100 / ((watch.since.elapsed().as_nanos() / 100).max(1) as u64);
                let sending = watch.piece || watch.sent >= SENT || watch.asked.values().any(|asked| asked.sends && asked.size.is_none());
                let answered = watch.asked.values().any(|asked| asked.got >= ANSWER) || watch.older.values().any(|got| *got >= ANSWER);
                // A video that nobody is hearing or seeing is what makes a page fetch and work.
                let doing = if files {
                    Some("file")
                } else if sending {
                    Some("sending")
                } else if watch.talk >= TALK || (!video && (answered || watch.fetched >= FETCHED)) {
                    Some("receiving")
                } else if !video && (used.is_empty() || share >= HARD) {
                    Some("busy")
                } else {
                    None
                };
                log!("page {name}: watched, sent {} fetched {} talk {} cpu {share}% typed {typed} video {video}: {doing:?}", watch.sent, watch.fetched, watch.talk);
                Found { doing, typed }
            });
            if found.is_some() {
                end(&name, found);
            }
        });
    });
}

/// Every document of a page being asked the same thing.
struct Round {
    left: usize,
    said: Said,
    then: Option<Box<dyn FnOnce(Said)>>,
}

/// What the documents of a page said between them.
#[derive(Clone, Copy, Default)]
struct Said {
    /// Something typed is still there.
    typed: bool,
    /// A video is going.
    video: bool,
    /// Somebody has given it a file since it loaded, which may be on its way still.
    files: bool,
}

/// Takes down what one document answered, and says how it stands once all of them have.
fn heard(round: &RefCell<Round>, answer: &Value) {
    let over = {
        let mut round = round.borrow_mut();
        round.said.typed |= answer["typed"] == true;
        round.said.video |= answer["video"] == true;
        round.said.files |= answer["files"] == true;
        round.left -= 1;
        if round.left == 0 { round.then.take().map(|then| (then, round.said)) } else { None }
    };
    if let Some((then, said)) = over {
        then(said);
    }
}

/// Asks every document of a page what's in it that the watching can't see.
fn ask(id: &str, webview: &ICoreWebView2, then: impl FnOnce(Said) + 'static) {
    let frames: Vec<ICoreWebView2Frame2> = app(|app| app.views.get(id).map(|view| view.frames.clone()).unwrap_or_default());
    let frames: Vec<_> = frames.into_iter().filter(|frame| !flag(|value| unsafe { frame.IsDestroyed(value) })).collect();
    let round = Rc::new(RefCell::new(Round { left: frames.len() + 1, said: Said::default(), then: Some(Box::new(then)) }));
    let said = format!("(() => {{ const box = {{}}; dispatchEvent(new CustomEvent({}, {{ detail: box }})); return box; }})()", json!(word()));
    let script = wide(&said);
    let page = round.clone();
    // Asked quietly: a page that thinks it was clicked in may start to play. One that can't answer
    // is taken to have something typed in it.
    crate::media::quietly(webview, &said, move |answer| heard(&page, &answer.unwrap_or(json!({ "typed": true }))));
    let done = || {
        let round = round.clone();
        ExecuteScriptCompletedHandler::create(Box::new(move |_, answer| {
            heard(&round, &serde_json::from_str(&answer).unwrap_or(Value::Null));
            Ok(())
        }))
    };
    unsafe {
        for frame in frames {
            if frame.ExecuteScript(PCWSTR(script.as_ptr()), &done()).is_err() {
                heard(&round, &Value::Null);
            }
        }
    }
}

/// How much processor time each process that draws a part of a page has used, in 100 ns.
fn processes(webview: &ICoreWebView2, then: impl FnOnce(HashMap<u32, u64>) + 'static) {
    let page = crate::rest::frame_id(webview);
    let environment = app(|app| app.environment.clone()).and_then(|environment| environment.cast::<ICoreWebView2Environment13>().ok());
    let (Some(page), Some(environment)) = (page, environment) else { return then(HashMap::new()) };
    let listed = GetProcessExtendedInfosCompletedHandler::create(Box::new(move |result, list| {
        let mut used = HashMap::new();
        if let Some(list) = list.filter(|_| result.is_ok()) {
            unsafe {
                let mut count = 0u32;
                let _ = list.Count(&mut count);
                for index in 0..count {
                    let Ok(each) = list.GetValueAtIndex(index) else { continue };
                    let Ok(process) = each.ProcessInfo() else { continue };
                    let mut id = 0i32;
                    if process.ProcessId(&mut id).is_ok()
                        && draws(&each, page)
                        && let Some(time) = time(id as u32)
                    {
                        used.insert(id as u32, time);
                    }
                }
            }
        }
        then(used);
        Ok(())
    }));
    unsafe {
        let _ = environment.GetProcessExtendedInfos(&listed);
    }
}

/// Whether a process draws any part of a page.
fn draws(process: &ICoreWebView2ProcessExtendedInfo, page: u32) -> bool {
    unsafe {
        let Ok(frames) = process.AssociatedFrameInfos().and_then(|frames| frames.GetIterator()) else { return false };
        let mut more = windows::core::BOOL::default();
        while frames.HasCurrent(&mut more).is_ok() && more.as_bool() {
            if frames.GetCurrent().ok().and_then(crate::rest::page_of) == Some(page) {
                return true;
            }
            if frames.MoveNext(&mut more).is_err() {
                break;
            }
        }
    }
    false
}

fn time(process: u32) -> Option<u64> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let (mut born, mut gone, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let read = GetProcessTimes(handle, &mut born, &mut gone, &mut kernel, &mut user);
        let _ = CloseHandle(handle);
        read.ok().map(|()| crate::rest::ticks(kernel) + crate::rest::ticks(user))
    }
}
