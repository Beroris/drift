//! Notifications from macOS, for news the interface has found: see `ui/chrome/news.js`.
//!
//! Each list's news replaces the last notification about it, and goes once the list has been
//! looked at in Drift. Clicking one brings Drift to the front and tells the interface which list
//! it was about. macOS asks the person the first time Drift has something to show, and only once
//! they've turned the option on in Drift's settings.
//!
//! macOS only shows notifications from an app: a copy of Drift run from where it was built, and
//! a test run, show none.

use crate::app::{self, emit};
use crate::log;
use crate::util::{self, ns};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSDictionary, NSError, NSString};
use serde_json::json;
use std::cell::OnceCell;

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

/// What Drift asks to be allowed: banners and their sound.
const ALERT_AND_SOUND: usize = (1 << 1) | (1 << 2);
/// What the notification settings say, by `UNAuthorizationStatus`.
const NOT_ASKED: isize = 0;
const DENIED: isize = 1;

/// Whether macOS will hear of Drift's notifications at all here.
fn hushed() -> bool {
    let bundle = objc2_foundation::NSBundle::mainBundle();
    util::quiet() || util::own_profile() || !bundle.bundlePath().to_string().ends_with(".app") || bundle.bundleIdentifier().is_none()
}

fn center() -> Option<Retained<AnyObject>> {
    if hushed() {
        return None;
    }
    let class = AnyClass::get(c"UNUserNotificationCenter")?;
    let center: Option<Retained<AnyObject>> = unsafe { msg_send![class, currentNotificationCenter] };
    let center = center?;
    // Clicks come back through a delegate of Drift's, made once.
    thread_local! {
        static LISTENING: OnceCell<Retained<Listener>> = const { OnceCell::new() };
    }
    if let Some(mtm) = MainThreadMarker::new() {
        LISTENING.with(|listening| {
            let listener = listening.get_or_init(|| unsafe { msg_send![Listener::alloc(mtm), init] });
            unsafe {
                let _: () = msg_send![&*center, setDelegate: &**listener];
            }
        });
    }
    Some(center)
}

define_class!(
    /// Hears of a notification being clicked, and of one arriving while Drift is in front.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftNotifications"]
    struct Listener;

    unsafe impl NSObjectProtocol for Listener {}

    impl Listener {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(&self, _center: &AnyObject, response: &AnyObject, done: &block2::DynBlock<dyn Fn()>) {
            let key: Option<Retained<NSString>> = unsafe {
                let notification: Retained<AnyObject> = msg_send![response, notification];
                let request: Retained<AnyObject> = msg_send![&*notification, request];
                msg_send![&*request, identifier]
            };
            if let Some(key) = key.map(|key| key.to_string()) {
                app::later(move || {
                    crate::host::bring_back();
                    emit(json!({ "e": "news.open", "key": key }));
                });
            }
            done.call(());
        }

        /// While Drift is in front, its own note says it: macOS shows nothing.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn arriving(&self, _center: &AnyObject, _notification: &AnyObject, done: &block2::DynBlock<dyn Fn(usize)>) {
            done.call((0,));
        }
    }
);

/// What macOS says of Drift's notifications: "on", "off", or "unknown" if it hasn't asked yet or
/// can't be asked here.
pub fn allowed(answer: impl FnOnce(serde_json::Value) + 'static) {
    let Some(center) = center() else { return answer(json!("unknown")) };
    let parcel = app::Parcel::new(answer);
    let parcel = std::sync::Mutex::new(Some(parcel));
    let told = RcBlock::new(move |settings: *mut AnyObject| {
        let status: isize = unsafe { settings.as_ref() }.map_or(NOT_ASKED, |settings| unsafe { msg_send![settings, authorizationStatus] });
        let said = match status {
            NOT_ASKED => "unknown",
            DENIED => "off",
            _ => "on",
        };
        if let Some(parcel) = parcel.lock().ok().and_then(|mut parcel| parcel.take()) {
            app::from_worker(move || parcel.open()(json!(said)));
        }
    });
    unsafe {
        let _: () = msg_send![&*center, getNotificationSettingsWithCompletionHandler: &*told];
    }
}

/// Shows a notification about the list `key`, in place of the last one about it.
pub fn show(key: &str, title: &str, body: &str) {
    let Some(center) = center() else { return log!("notification not shown: not an app, or a test") };
    let (key, title, body) = (key.to_string(), title.to_string(), body.to_string());
    let asked = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
        if !granted.as_bool() {
            return;
        }
        let (key, title, body) = (key.clone(), title.clone(), body.clone());
        app::from_worker(move || post(&key, &title, &body));
    });
    unsafe {
        let _: () = msg_send![&*center, requestAuthorizationWithOptions: ALERT_AND_SOUND, completionHandler: &*asked];
    }
}

fn post(key: &str, title: &str, body: &str) {
    let Some(center) = center() else { return };
    let (Some(content), Some(request)) = (AnyClass::get(c"UNMutableNotificationContent"), AnyClass::get(c"UNNotificationRequest")) else { return };
    unsafe {
        let content: Retained<AnyObject> = msg_send![content, new];
        let _: () = msg_send![&*content, setTitle: &*ns(title)];
        let _: () = msg_send![&*content, setBody: &*ns(body)];
        let _: () = msg_send![&*content, setThreadIdentifier: &*ns(key)];
        let empty: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
        let _: () = msg_send![&*content, setUserInfo: &*empty];
        let request: Retained<AnyObject> = msg_send![request, requestWithIdentifier: &*ns(key), content: &*content, trigger: Option::<&AnyObject>::None];
        let key = key.to_string();
        let added = RcBlock::new(move |error: *mut NSError| {
            if let Some(error) = error.as_ref() {
                log!("notification {key}: {}", util::error_text(error));
            }
        });
        let _: () = msg_send![&*center, addNotificationRequest: &*request, withCompletionHandler: &*added];
    }
}

/// The list `key` has been looked at: its notification has nothing left to say.
pub fn seen(key: &str) {
    let Some(center) = center() else { return };
    let keys = objc2_foundation::NSArray::from_retained_slice(&[ns(key)]);
    unsafe {
        let _: () = msg_send![&*center, removeDeliveredNotificationsWithIdentifiers: &*keys];
    }
}

/// Opens the Mac's settings for notifications, at Drift's.
pub fn settings() {
    let bundle = objc2_foundation::NSBundle::mainBundle().bundleIdentifier().map(|id| id.to_string()).unwrap_or_default();
    let address = format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={bundle}");
    if let Some(url) = util::url(&address) {
        objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url);
    }
}
