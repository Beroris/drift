//! Locked workspaces: the PIN, and when to lock again.
//!
//! What's behind the lock is hidden by the interface. This says whether whoever is at the
//! computer may see it, and tells the interface when to hide it again: as the screen locks or the
//! computer sleeps, and once nobody has touched the keyboard or mouse for a while. It's a curtain
//! against whoever sits down at it, not encryption: the files on the disk are as they always were.
//!
//! The PIN is kept in `lock.json` only as a slow, salted hash, and wrong guesses cost a growing
//! wait that closing Drift doesn't shorten. Nothing runs here until a workspace is lockable, and
//! then it's one timer, set for when the computer would have been left alone long enough.

use crate::app::{self, emit};
use crate::{log, util};
use gtk::gio;
use gtk::glib;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Instant;

const ROUNDS: u64 = 300_000;
/// How many wrong guesses are free, and how long the next one waits: twice as long each time.
const FREE: u64 = 5;
const WAIT: u64 = 15_000;
const LONGEST: u64 = 15 * 60_000;

thread_local! {
    /// How long the computer may be left alone, in milliseconds, while there's something to lock,
    /// and when that began to count.
    static LIMIT: Cell<Option<(u64, Instant)>> = const { Cell::new(None) };
    static TIMER: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    static LISTENING: Cell<bool> = const { Cell::new(false) };
}

fn hash(pin: &str, salt: &[u8], rounds: u64) -> String {
    util::hex(&pbkdf2::pbkdf2_hmac_array::<sha2::Sha256, 32>(pin.as_bytes(), salt, rounds as u32))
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
    util::write(&beside, value.to_string().as_bytes()).and_then(|()| std::fs::rename(&beside, file())).is_ok()
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// How long until a PIN may be tried again. A clock that was set back can't make it longer than
/// it ever was.
fn wait(kept: &Value) -> u64 {
    number(kept, "until").saturating_sub(util::now()).min(LONGEST)
}

/// How long the PIN is, if there is one, and how long until it may be tried. Nothing here can
/// stand in for Windows Hello, so it's never offered.
pub fn state() -> Value {
    let kept = kept();
    json!({ "hello": false, "pin": kept.as_ref().map(|kept| number(kept, "digits")), "wait": kept.as_ref().map_or(0, wait) })
}

/// Takes a new PIN. Answers whether it was kept.
pub fn set(pin: String, answer: impl FnOnce(Value) + 'static) {
    if !(4..=12).contains(&pin.len()) || !pin.bytes().all(|byte| byte.is_ascii_digit()) {
        return answer(json!(false));
    }
    app::elsewhere(
        move || {
            let Some(salt) = util::random::<16>() else { return json!(false) };
            json!(keep(&json!({ "salt": util::hex(&salt), "hash": hash(&pin, &salt, ROUNDS), "rounds": ROUNDS, "digits": pin.len() })))
        },
        answer,
    );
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
    kept["until"] = json!(if pause > 0 { util::now() + pause } else { 0 });
    if !keep(&kept) {
        return answer(json!({ "ok": false, "wait": 1_000 }));
    }
    app::elsewhere(
        move || {
            let text = |key: &str| kept.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
            let known = text("hash");
            let ok = !known.is_empty() && hash(&pin, &util::unhex(&text("salt")), number(&kept, "rounds").clamp(1, 5_000_000)) == known;
            if ok {
                kept["fails"] = json!(0);
                kept["until"] = json!(0);
                keep(&kept);
            }
            json!({ "ok": ok, "wait": if ok { 0 } else { pause } })
        },
        answer,
    );
}

/// Forgets the PIN, once nothing is left to lock.
pub fn clear() {
    let _ = std::fs::remove_file(file());
}

/// Says when nobody has been at the computer for this many minutes, from now until it's told to
/// stop. Zero minutes never says so.
pub fn watch(on: bool, minutes: f64) {
    if on {
        listen();
    }
    LIMIT.set((on && minutes > 0.0).then(|| ((minutes.clamp(0.05, 600.0) * 60_000.0) as u64, Instant::now())));
    look();
}

/// How long since the keyboard or mouse was last used, from whichever part of the desktop knows.
/// Without one, it's since Drift itself was: nothing else can be told here.
fn idle(then: impl FnOnce(Option<u64>) + 'static) {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return then(None) };
    let ask = |name: &'static str, path: &'static str, face: &'static str, method: &'static str| (name, path, face, method);
    let first = ask("org.gnome.Mutter.IdleMonitor", "/org/gnome/Mutter/IdleMonitor/Core", "org.gnome.Mutter.IdleMonitor", "GetIdletime");
    let second = ask("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver", "org.freedesktop.ScreenSaver", "GetSessionIdleTime");
    let call = move |bus: &gio::DBusConnection, (name, path, face, method): (&str, &str, &str, &str), done: Box<dyn FnOnce(Option<u64>)>| {
        bus.call(Some(name), path, face, method, None, None, gio::DBusCallFlags::NO_AUTO_START, 2_000, gio::Cancellable::NONE, move |answer| {
            done(answer.ok().and_then(|answer| answer.try_child_value(0)).and_then(|value| value.get::<u64>().or_else(|| value.get::<u32>().map(u64::from))));
        });
    };
    let again = bus.clone();
    call(&bus, first, Box::new(move |found| match found {
        Some(found) => then(Some(found)),
        None => call(&again, second, Box::new(then)),
    }));
}

/// Locks if the computer has been left alone long enough, or sets the timer for when it would
/// have been.
fn look() {
    if let Some(timer) = TIMER.take() {
        timer.remove();
    }
    if LIMIT.get().is_none() {
        return;
    }
    idle(|idle| {
        let Some((limit, since)) = LIMIT.get() else { return };
        let since = since.elapsed().as_millis() as u64;
        let idle = idle.unwrap_or_else(|| crate::keys::USED.get().map_or(since, |used| used.elapsed().as_millis() as u64)).min(since);
        let next = if idle >= limit {
            // The interface may have a reason not to, such as a video playing, so it's asked again.
            emit(json!({ "e": "lock", "why": "idle" }));
            limit.clamp(5_000, 60_000)
        } else {
            limit - idle + 50
        };
        let timer = app::after(next, || {
            TIMER.take();
            look();
        });
        if let Some(old) = TIMER.replace(Some(timer)) {
            old.remove();
        }
    });
}

/// Hears of the screen locking and the computer going to sleep, once there's something to lock.
fn listen() {
    if LISTENING.replace(true) {
        return;
    }
    let away = || emit(json!({ "e": "lock", "why": "away" }));
    let hear = |bus: gio::BusType, face: &'static str, signal: &'static str, sent: Option<bool>| {
        gio::bus_get(bus, gio::Cancellable::NONE, move |bus| {
            let Ok(bus) = bus else { return log!("lock: no bus for {face}") };
            let heard = bus.subscribe_to_signal(None, Some(face), Some(signal), None, None, gio::DBusSignalFlags::NONE, move |signal| {
                if sent.is_none() || signal.parameters.try_child_value(0).and_then(|value| value.get::<bool>()) == sent {
                    away();
                }
            });
            // For as long as Drift runs.
            std::mem::forget((heard, bus));
        });
    };
    hear(gio::BusType::Session, "org.gnome.ScreenSaver", "ActiveChanged", Some(true));
    hear(gio::BusType::Session, "org.freedesktop.ScreenSaver", "ActiveChanged", Some(true));
    hear(gio::BusType::System, "org.freedesktop.login1.Manager", "PrepareForSleep", Some(true));
    hear(gio::BusType::System, "org.freedesktop.login1.Session", "Lock", None);
}

#[cfg(test)]
mod tests {
    /// The one everybody checks PBKDF2 with SHA-256 against, so a PIN set anywhere means the same.
    #[test]
    fn pins_are_hashed_the_usual_way() {
        assert_eq!(super::hash("password", b"salt", 4096), "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a");
    }
}
