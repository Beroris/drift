//! Settings sync, on a Mac: what `drift-sync` needs from this host. All of how it works is in
//! `crates/sync`.

use crate::{app, bridge, net, private, util};
use drift_sync::{Host, Reply};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;

pub use drift_sync::{front, known, now_please, saved, seen, state};

struct Mac;

/// The settings as they were when sync began to start, while it does.
static STARTING: Mutex<Option<Value>> = Mutex::new(None);
/// Held while the token is being read, or a new one kept: each waits for the other.
static ONE: Mutex<()> = Mutex::new(());

impl Host for Mac {
    fn data_dir(&self) -> PathBuf {
        util::data_dir()
    }

    fn dev(&self) -> bool {
        util::dev()
    }

    fn private(&self) -> bool {
        private::is()
    }

    fn settings(&self) -> Value {
        STARTING.lock().ok().and_then(|starting| starting.clone()).unwrap_or_else(|| bridge::stored("settings"))
    }

    fn request(&self, verb: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>, limit: usize) -> Result<Reply, String> {
        let reply = net::request(verb, url, headers, body, limit)?;
        Ok(Reply { status: reply.status as u32, revision: reply.revision, body: reply.body })
    }

    fn emit(&self, event: Value) {
        app::from_worker(move || app::emit(event));
    }

    fn tell(&self, event: Value) {
        app::from_worker(move || bridge::tell_all(event));
    }

    fn keep_token(&self, token: &str) -> bool {
        secret::keep(token)
    }

    fn token(&self) -> Option<String> {
        secret::read()
    }

    fn forget_token(&self) {
        secret::forget();
    }
}

/// Says which host this is. Nothing in sync works until it has.
pub fn init() {
    drift_sync::set_host(Mac);
}

/// Starts keeping settings in step, if it has been set up. Away from the window: macOS may ask
/// the person whether Drift can have the token, as it does after an update to a copy that isn't
/// signed by a known developer, and waits for the answer.
pub fn start() {
    if private::is() || !util::data_dir().join("sync.json").is_file() {
        return;
    }
    let before = bridge::stored("settings");
    if let Ok(mut starting) = STARTING.lock() {
        *starting = Some(before);
    }
    std::thread::spawn(|| {
        let one = ONE.lock();
        drift_sync::start();
        drop(one);
        if let Ok(mut starting) = STARTING.lock() {
            *starting = None;
        }
        app::from_worker(|| {
            // What was changed while it waited is noted now.
            saved(&bridge::stored("settings"));
            bridge::tell_all(json!({ "e": "sync", "state": state() }));
        });
    });
}

/// Sets sync up. Not for the main thread.
pub fn connect(server: &str, token: &str) -> Value {
    let _one = ONE.lock();
    drift_sync::connect(server, token)
}

/// Turns it off, and forgets the token.
pub fn off() {
    drift_sync::off();
}

/// The token, in the person's login keychain, which gives it to Drift alone. Each data folder has
/// an item of its own, so a copy with its own settings has nothing to do with the installed one's.
mod secret {
    use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType, kCFBooleanTrue};
    use objc2_security::*;
    use std::ptr::null_mut;

    const SERVICE: &str = "Drift settings sync";

    /// What picks this copy's item out.
    fn item(more: &[(&CFString, &CFType)]) -> CFRetained<CFDictionary<CFString, CFType>> {
        let (service, account) = (CFString::from_str(SERVICE), CFString::from_str(&crate::web::profile_uuid()));
        let mut keys: Vec<&CFString> = unsafe { vec![kSecClass, kSecAttrService, kSecAttrAccount] };
        let mut values: Vec<&CFType> = unsafe { vec![kSecClassGenericPassword, &service, &account] };
        for (key, value) in more {
            keys.push(key);
            values.push(value);
        }
        CFDictionary::from_slices(&keys, &values)
    }

    /// A test run has nobody to answer macOS, and puts nothing on their screen.
    fn hush() {
        if crate::util::quiet() {
            #[allow(deprecated)]
            unsafe {
                SecKeychainSetUserInteractionAllowed(false as _);
            }
        }
    }

    pub fn keep(token: &str) -> bool {
        hush();
        // A new item each time, which is this Drift's own from the start.
        forget();
        let secret = CFData::from_bytes(token.as_bytes());
        let status = unsafe { SecItemAdd(item(&[(kSecValueData, &secret)]).as_opaque(), null_mut()) };
        crate::log!("sync: token kept: {status}");
        status == errSecSuccess
    }

    pub fn read() -> Option<String> {
        hush();
        let yes: &CFBoolean = unsafe { kCFBooleanTrue }?;
        let mut found: *const CFType = std::ptr::null();
        let status = unsafe { SecItemCopyMatching(item(&[(kSecReturnData, yes), (kSecMatchLimit, kSecMatchLimitOne)]).as_opaque(), &mut found) };
        if status != errSecSuccess {
            crate::log!("sync: token not read: {status}");
            return None;
        }
        let found = unsafe { CFRetained::from_raw(std::ptr::NonNull::new(found.cast_mut())?) };
        String::from_utf8(found.downcast_ref::<CFData>()?.to_vec()).ok()
    }

    pub fn forget() {
        hush();
        unsafe { SecItemDelete(item(&[]).as_opaque()) };
    }
}
