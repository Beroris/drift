//! Locked workspaces: the PIN, Touch ID, and when to lock again.
//!
//! What's behind the lock is hidden by the interface. This says whether whoever is at the Mac may
//! see it, and tells the interface when to hide it again: as the screen locks or the Mac sleeps,
//! and once nobody has touched the keyboard or mouse for a while. It's a curtain against whoever
//! sits down at the Mac, not encryption: the files on the disk are as they always were.
//!
//! The PIN is kept in `lock.json` as on Windows: a slow, salted hash, and wrong guesses cost a
//! growing wait that closing Drift doesn't shorten.

use crate::app::{Parcel, after, emit, from_worker};
use crate::util::{self, ns};
use crate::log;
use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSError, NSNotification, NSNotificationCenter};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_void};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const ROUNDS: u64 = 300_000;
/// How many wrong guesses are free, and how long the next one waits: twice as long each time.
const FREE: u64 = 5;
const WAIT: u64 = 15_000;
const LONGEST: u64 = 15 * 60_000;

#[link(name = "LocalAuthentication", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
}

unsafe extern "C" {
    fn CCKeyDerivationPBKDF(algorithm: u32, password: *const c_char, password_size: usize, salt: *const u8, salt_size: usize, function: u32, rounds: u32, key: *mut u8, key_size: usize) -> c_int;
    fn arc4random_buf(into: *mut c_void, size: usize);
}

/// Touch ID, a watch, or the Mac's password if there's neither (LAPolicyDeviceOwnerAuthentication).
const OWNER: isize = 2;

type Watch = (u32, Instant);

thread_local! {
    /// How long the Mac may be left alone, in milliseconds, while there's something to lock, and
    /// when that began to count.
    static LIMIT: RefCell<Option<Watch>> = const { RefCell::new(None) };
    /// Goes up each time the timer is set, so one set earlier knows it's out of date.
    static TURN: Cell<u32> = const { Cell::new(0) };
    static HEARING: Cell<bool> = const { Cell::new(false) };
}

fn file() -> PathBuf {
    util::data_dir().join("lock.json")
}

/// What's kept about the PIN. A file that's there but can't be read still counts as a PIN that
/// nothing matches, so damaging it isn't a way in.
fn kept() -> Option<Value> {
    let text = std::fs::read(file()).ok()?;
    Some(serde_json::from_slice(&text).unwrap_or_else(|_| json!({ "digits": 4 })))
}

fn keep(value: &Value) -> bool {
    // Beside it first, so it's never half written.
    let beside = file().with_extension("new");
    std::fs::write(&beside, value.to_string()).and_then(|()| std::fs::rename(&beside, file())).is_ok()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

fn hash(pin: &str, salt: &[u8], rounds: u64) -> Option<String> {
    const PBKDF2: u32 = 2;
    const HMAC_SHA256: u32 = 3;
    let mut key = [0u8; 32];
    let done = unsafe { CCKeyDerivationPBKDF(PBKDF2, pin.as_ptr().cast(), pin.len(), salt.as_ptr(), salt.len(), HMAC_SHA256, rounds as u32, key.as_mut_ptr(), key.len()) };
    (done == 0).then(|| hex(&key))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).filter_map(|at| u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok()).collect()
}

/// Runs something slow away from the interface, then answers with what it found.
fn aside(answer: impl FnOnce(Value) + 'static, work: impl FnOnce() -> Value + Send + 'static) {
    let answer = Parcel::new(answer);
    std::thread::spawn(move || {
        let found = work();
        from_worker(move || answer.open()(found));
    });
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// How long until a PIN may be tried again. A clock that was set back can't make it longer than
/// it ever was.
fn wait(kept: &Value) -> u64 {
    number(kept, "until").saturating_sub(now()).min(LONGEST)
}

fn authenticator() -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"LAContext")?;
    unsafe { msg_send![class, new] }
}

/// Whether Touch ID or the Mac's password can be asked for, how long the PIN is, if there is one,
/// and how long until it may be tried. Asking shows nothing on the screen.
pub fn state(answer: impl FnOnce(Value) + 'static) {
    let hello = !util::quiet()
        && authenticator().is_some_and(|context| {
            let can: Bool = unsafe { msg_send![&*context, canEvaluatePolicy: OWNER, error: std::ptr::null_mut::<*mut NSError>()] };
            can.as_bool()
        });
    let kept = kept();
    answer(json!({ "hello": hello, "pin": kept.as_ref().map(|kept| number(kept, "digits")), "wait": kept.as_ref().map_or(0, wait) }));
}

/// Takes a new PIN. Answers whether it was kept.
pub fn set(pin: String, answer: impl FnOnce(Value) + 'static) {
    if !(4..=12).contains(&pin.len()) || !pin.bytes().all(|byte| byte.is_ascii_digit()) {
        return answer(json!(false));
    }
    aside(answer, move || {
        let mut salt = [0u8; 16];
        unsafe { arc4random_buf(salt.as_mut_ptr().cast(), salt.len()) };
        let Some(hash) = hash(&pin, &salt, ROUNDS) else { return json!(false) };
        json!(keep(&json!({ "salt": hex(&salt), "hash": hash, "rounds": ROUNDS, "digits": pin.len() })))
    });
}

/// How long the next guess waits after this many wrong ones.
fn pause(fails: u64) -> u64 {
    if fails < FREE { 0 } else { (WAIT << (fails - FREE).min(10)).min(LONGEST) }
}

/// Tries a PIN. Answers whether it's the one, and how long until another may be tried.
pub fn attempt(pin: String, answer: impl FnOnce(Value) + 'static) {
    let Some(mut kept) = kept() else { return answer(json!({ "ok": false, "wait": 0 })) };
    let left = wait(&kept);
    if left > 0 {
        return answer(json!({ "ok": false, "wait": left }));
    }
    // It counts as wrong before it's looked at, so ending Drift in the middle gains nothing.
    let fails = number(&kept, "fails") + 1;
    let pause = pause(fails);
    kept["fails"] = json!(fails);
    kept["until"] = json!(if pause > 0 { now() + pause } else { 0 });
    if !keep(&kept) {
        return answer(json!({ "ok": false, "wait": 1_000 }));
    }
    aside(answer, move || {
        let text = |key: &str| kept.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let known = text("hash");
        let ok = !known.is_empty() && hash(&pin, &unhex(&text("salt")), number(&kept, "rounds").clamp(1, 5_000_000)).is_some_and(|hash| hash == known);
        if ok {
            kept["fails"] = json!(0);
            kept["until"] = json!(0);
            keep(&kept);
        }
        json!({ "ok": ok, "wait": if ok { 0 } else { pause } })
    });
}

/// Asks who's there, with Touch ID or the Mac's password. Never from a test.
pub fn hello(why: String, answer: impl FnOnce(Value) + 'static) {
    let Some(context) = authenticator().filter(|_| !util::quiet()) else { return answer(json!(false)) };
    let parcel = std::sync::Mutex::new(Some(Parcel::new((answer, context.clone()))));
    let told = RcBlock::new(move |ok: Bool, _error: *mut NSError| {
        let ok = ok.as_bool();
        if let Some(parcel) = parcel.lock().ok().and_then(|mut parcel| parcel.take()) {
            from_worker(move || parcel.open().0(json!(ok)));
        }
    });
    // macOS puts "Drift is trying to" in front of the reason.
    unsafe {
        let _: () = msg_send![&*context, evaluatePolicy: OWNER, localizedReason: &*ns(&why), reply: &*told];
    }
}

/// Forgets the PIN, once nothing is left to lock.
pub fn clear() {
    let _ = std::fs::remove_file(file());
}

/// Says when nobody has been at the Mac for this many minutes, from now until it's told to stop.
/// Zero minutes never says so.
pub fn watch(on: bool, minutes: f64) {
    let limit = (on && minutes > 0.0).then(|| ((minutes.clamp(0.05, 600.0) * 60_000.0) as u32, Instant::now()));
    LIMIT.with(|kept| *kept.borrow_mut() = limit);
    if on {
        hear();
    }
    look();
}

/// Milliseconds since the last key, click or movement anywhere on the Mac.
fn idle() -> u32 {
    const SESSION: i32 = 0;
    const ANY: u32 = u32::MAX;
    let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(SESSION, ANY) };
    if seconds.is_finite() { (seconds.max(0.0) * 1000.0).min(f64::from(u32::MAX)) as u32 } else { 0 }
}

/// Locks if the Mac has been left alone long enough, or sets the timer for when it would have been.
fn look() {
    let turn = TURN.with(|turn| {
        turn.set(turn.get().wrapping_add(1));
        turn.get()
    });
    let Some((limit, since)) = LIMIT.with(|limit| *limit.borrow()) else { return };
    let idle = idle().min(since.elapsed().as_millis().min(u128::from(u32::MAX)) as u32);
    let next = if idle >= limit {
        // The interface may have a reason not to, such as a video playing, so it's asked again.
        emit(json!({ "e": "lock", "why": "idle" }));
        limit.clamp(5_000, 60_000)
    } else {
        limit - idle + 50
    };
    after(u64::from(next), move || {
        if TURN.with(Cell::get) == turn {
            look();
        }
    });
}

/// Hears of the screen locking and the Mac going to sleep.
fn hear() {
    if HEARING.with(|hearing| hearing.replace(true)) {
        return;
    }
    let away = RcBlock::new(|_: NonNull<NSNotification>| {
        log!("lock: the Mac was locked or put to sleep");
        emit(json!({ "e": "lock", "why": "away" }));
    });
    let everyone: Option<Retained<NSNotificationCenter>> = AnyClass::get(c"NSDistributedNotificationCenter").and_then(|class| unsafe { msg_send![class, defaultCenter] });
    let queue = objc2_foundation::NSOperationQueue::mainQueue();
    unsafe {
        if let Some(everyone) = everyone {
            let _ = everyone.addObserverForName_object_queue_usingBlock(Some(&ns("com.apple.screenIsLocked")), None, Some(&queue), &away);
        }
        let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace().notificationCenter();
        for name in ["NSWorkspaceWillSleepNotification", "NSWorkspaceSessionDidResignActiveNotification"] {
            let _ = workspace.addObserverForName_object_queue_usingBlock(Some(&ns(name)), None, Some(&queue), &away);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_hash() {
        // PBKDF2-HMAC-SHA256, "password", "salt", one round.
        assert_eq!(hash("password", b"salt", 1).as_deref(), Some("120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"));
        assert_eq!(unhex(&hex(&[0, 7, 255])), [0, 7, 255]);
    }

    #[test]
    fn guesses_cost_more_each_time() {
        assert_eq!(pause(4), 0);
        assert_eq!(pause(5), 15_000);
        assert_eq!(pause(6), 30_000);
        assert_eq!(pause(50), LONGEST);
    }
}
