//! Notifications from Windows, for news the interface has found: see news.js.
//!
//! Windows shows a notification under the name and picture of an app it knows by an id. A program
//! that isn't from the Store says who it is in the registry, under its own user, which is done
//! here the first time there's something to show: the installer takes it out again.
//!
//! Clicking one brings Drift to the front and tells the interface which list it was about. That
//! only works while Drift is running, which it is: it's Drift that found the news.

use crate::app::{app, emit, from_worker};
use crate::util::{data_dir, wide};
use serde_json::json;
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
use windows::core::{HSTRING, PCWSTR, Result};

/// Who Drift is to Windows' notifications. The installer knows it by the same name.
const ID: &str = "Beroris.Drift";
const GROUP: &str = "news";
const ICON: &[u8] = include_bytes!("../../../assets/icon.png");

thread_local! {
    /// The ones on show: let go of, a notification can't say it was clicked.
    static SHOWN: RefCell<Vec<(String, ToastNotification)>> = const { RefCell::new(Vec::new()) };
}

/// Drift is ending: see [`crate::app::ending`].
pub fn ending() {
    let held = SHOWN.with(|shown| shown.take());
    drop(held);
}

/// A test's news is nobody's, and a test leaves Windows as it was.
fn hushed() -> bool {
    crate::util::quiet() && std::env::var_os("DRIFT_NOTIFY").is_none()
}

/// Tells Windows what Drift is called and what it looks like.
fn introduce() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let icon = data_dir().join("icon.png");
        if !icon.exists() {
            let _ = std::fs::write(&icon, ICON);
        }
        let key = wide(&format!("Software\\Classes\\AppUserModelId\\{ID}"));
        let set = |name: &str, value: &str| {
            let (name, value) = (wide(name), wide(value));
            unsafe {
                let _ = RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), REG_SZ.0, Some(value.as_ptr() as _), (value.len() * 2) as u32);
            }
        };
        set("DisplayName", "Drift");
        set("IconUri", &icon.to_string_lossy());
    });
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A list's name as a notification is filed under: short, and with nothing odd in it.
fn tag(key: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// What Windows is asked to show: a title, and a line for each thing that has come.
fn picture(title: &str, body: &str) -> String {
    let lines: String = body.lines().take(3).map(|line| format!("<text>{}</text>", escaped(line))).collect();
    format!(r#"<toast><visual><binding template="ToastGeneric"><text>{}</text>{lines}</binding></visual></toast>"#, escaped(title))
}

/// Shows a notification about the list `key`, in place of the last one about it.
pub fn show(key: &str, title: &str, body: &str) -> Result<()> {
    if hushed() {
        return Ok(());
    }
    introduce();
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(picture(title, body)))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    toast.SetTag(&HSTRING::from(tag(key)))?;
    toast.SetGroup(&HSTRING::from(GROUP))?;
    let about = key.to_string();
    // Windows says so on a thread of its own.
    toast.Activated(&TypedEventHandler::new(move |_, _| {
        let about = about.clone();
        from_worker(move || clicked(&about));
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))?.Show(&toast)?;
    SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        shown.retain(|(each, _)| each != key);
        shown.push((key.to_string(), toast));
    });
    Ok(())
}

/// Whether Windows would show one: "on", "off" when the person has turned them off for Windows
/// or for Drift, or "unknown".
pub fn allowed() -> &'static str {
    use windows::UI::Notifications::NotificationSetting;
    if hushed() {
        return "unknown";
    }
    introduce();
    match ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID)).and_then(|notifier| notifier.Setting()) {
        Ok(NotificationSetting::Enabled) => "on",
        Ok(_) => "off",
        Err(_) => "unknown",
    }
}

/// The list `key` has been looked at: its notification has nothing left to say.
pub fn seen(key: &str) {
    let had = SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        let before = shown.len();
        shown.retain(|(each, _)| each != key);
        shown.len() != before
    });
    if had && let Ok(history) = ToastNotificationManager::History() {
        let _ = history.RemoveGroupedTagWithId(&HSTRING::from(tag(key)), &HSTRING::from(GROUP), &HSTRING::from(ID));
    }
}

fn clicked(key: &str) {
    let hwnd = app(|app| app.hwnd);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    emit(json!({ "e": "news.open", "key": key }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_site_wrote_stays_words() {
        let made = picture("Gmail", "A & B: <b>hi</b>\nsecond\nthird\nfourth");
        assert!(made.contains("<text>A &amp; B: &lt;b&gt;hi&lt;/b&gt;</text>"));
        assert!(made.contains("<text>third</text>") && !made.contains("fourth"));
        assert_eq!(tag("gmail|0").len(), 16);
    }
}
