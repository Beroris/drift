//! Locked workspaces: the PIN, Windows Hello, and when to lock again.
//!
//! What's behind the lock is hidden by the interface. This says whether whoever is at the PC may
//! see it, and tells the interface when to hide it again: as Windows locks or the PC sleeps, and
//! once nobody has touched the keyboard or mouse for a while. It's a curtain against whoever sits
//! down at the PC, not encryption: the files on the disk are as they always were.
//!
//! The PIN is kept in `lock.json` only as a slow, salted hash, and wrong guesses cost a growing
//! wait that closing Drift doesn't shorten. Nothing runs here until a workspace is lockable, and
//! then it's one timer, set for when the PC would have been left alone long enough.

use crate::app::{Parcel, app, emit, from_worker};
use crate::{away, log, util};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability};
use windows::Win32::Foundation::{HWND, WPARAM};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows::core::HSTRING;

const IDLE: usize = 0x4C4B;
const ROUNDS: u64 = 300_000;
/// How many wrong guesses are free, and how long the next one waits: twice as long each time.
const FREE: u64 = 5;
const WAIT: u64 = 15_000;
const LONGEST: u64 = 15 * 60_000;

const SESSION_LOCK: usize = 7;
const SUSPEND: usize = 4;
const RESUMED: usize = 0x12;

thread_local! {
    /// How long the PC may be left alone, in milliseconds, while there's something to lock, and
    /// when that began to count.
    static LIMIT: RefCell<Option<(u32, u32)>> = const { RefCell::new(None) };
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
    let mut key = [0u8; 32];
    let done = unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(pin.as_bytes()), Some(salt), rounds, &mut key, 0) };
    done.is_ok().then(|| hex(&key))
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

/// Whether Windows Hello can be used here, how long the PIN is, if there is one, and how long
/// until it may be tried.
pub fn state(answer: impl FnOnce(Value) + 'static) {
    aside(answer, || {
        // Asking whether it's there shows nothing on the screen.
        let hello = !util::quiet() && UserConsentVerifier::CheckAvailabilityAsync().and_then(|asked| asked.join()).is_ok_and(|found| found == UserConsentVerifierAvailability::Available);
        let kept = kept();
        json!({
            "hello": hello,
            "pin": kept.as_ref().map(|kept| number(kept, "digits")),
            "wait": kept.as_ref().map_or(0, wait),
        })
    });
}

/// Takes a new PIN. Answers whether it was kept.
pub fn set(pin: String, answer: impl FnOnce(Value) + 'static) {
    if !(4..=12).contains(&pin.len()) || !pin.bytes().all(|byte| byte.is_ascii_digit()) {
        return answer(json!(false));
    }
    aside(answer, move || {
        let mut salt = [0u8; 16];
        if unsafe { BCryptGenRandom(None, &mut salt, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_err() {
            return json!(false);
        }
        let Some(hash) = hash(&pin, &salt, ROUNDS) else { return json!(false) };
        json!(keep(&json!({ "salt": hex(&salt), "hash": hash, "rounds": ROUNDS, "digits": pin.len() })))
    });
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
    let pause = if fails < FREE { 0 } else { (WAIT << (fails - FREE).min(10)).min(LONGEST) };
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

/// Asks Windows Hello who's there. Never from a test: the question takes the whole screen.
pub fn hello(why: String, answer: impl FnOnce(Value) + 'static) {
    if util::quiet() {
        return answer(json!(false));
    }
    let hwnd = app(|app| app.hwnd.0 as isize);
    aside(answer, move || {
        let asked = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()
            .and_then(|verifier| unsafe { verifier.RequestVerificationForWindowAsync::<windows_future::IAsyncOperation<UserConsentVerificationResult>>(HWND(hwnd as _), &HSTRING::from(why)) })
            .and_then(|asked| asked.join());
        if let Err(error) = &asked {
            log!("lock: Windows Hello failed: {error}");
        }
        json!(asked.is_ok_and(|found| found == UserConsentVerificationResult::Verified))
    });
}

/// Forgets the PIN, once nothing is left to lock.
pub fn clear() {
    let _ = std::fs::remove_file(file());
}

/// The interface has hidden what's locked: the window's own last picture of it goes too.
pub fn shut() {
    away::forget_picture();
}

/// Says when nobody has been at the PC for this many minutes, from now until it's told to stop.
/// Zero minutes never says so.
pub fn watch(on: bool, minutes: f64) {
    let limit = (on && minutes > 0.0).then(|| ((minutes.clamp(0.05, 600.0) * 60_000.0) as u32, unsafe { GetTickCount() }));
    LIMIT.with(|kept| *kept.borrow_mut() = limit);
    look();
}

/// How long nobody has used the keyboard or the mouse, in milliseconds.
pub fn idle() -> u32 {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { if GetLastInputInfo(&mut last).as_bool() { GetTickCount().wrapping_sub(last.dwTime) } else { 0 } }
}

/// Locks if the PC has been left alone long enough, or sets the timer for when it would have been.
fn look() {
    let hwnd = app(|app| app.hwnd);
    let limit = LIMIT.with(|limit| *limit.borrow());
    unsafe {
        let _ = KillTimer(Some(hwnd), IDLE);
    }
    let Some((limit, since)) = limit else { return };
    let idle = idle().min(unsafe { GetTickCount() }.wrapping_sub(since));
    let next = if idle >= limit {
        // The interface may have a reason not to, such as a video playing, so it's asked again.
        emit(json!({ "e": "lock", "why": "idle" }));
        limit.clamp(5_000, 60_000)
    } else {
        limit - idle + 50
    };
    unsafe {
        SetTimer(Some(hwnd), IDLE, next, Some(tick));
    }
}

unsafe extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    look();
}

/// Windows was locked or unlocked, or somebody else's session is on the screen.
pub fn session(change: WPARAM) {
    if change.0 == SESSION_LOCK {
        emit(json!({ "e": "lock", "why": "away" }));
    }
}

/// The PC is going to sleep, or has woken without having said so.
pub fn power(what: WPARAM) {
    if what.0 == SUSPEND || what.0 == RESUMED {
        emit(json!({ "e": "lock", "why": "away" }));
    }
}
