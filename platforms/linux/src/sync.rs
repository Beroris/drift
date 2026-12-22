//! Settings sync, on Linux: what `drift-sync` needs from this host. All of how it works is in
//! `crates/sync`.
//!
//! The token is in the desktop's keyring, the Secret Service. A desktop without one can't sync:
//! the token is never written to a file.

use crate::{app, bridge, net, private, util};
use drift_sync::{Host, Reply};
use serde_json::Value;
use std::path::PathBuf;

pub use drift_sync::{connect, front, known, now_please, off, saved, seen, state};

struct Linux;

impl Host for Linux {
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
        bridge::stored("settings")
    }

    fn request(&self, verb: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>, limit: usize) -> Result<Reply, String> {
        let reply = net::request(verb, url, None, headers, body, limit)?;
        Ok(Reply { status: reply.status, revision: reply.revision, body: reply.body })
    }

    fn emit(&self, event: Value) {
        app::from_worker(move || app::emit(event));
    }

    fn tell(&self, event: Value) {
        app::from_worker(move || bridge::tell_all(event));
    }

    fn keep_token(&self, token: &str) -> bool {
        keyring::keep(token)
    }

    fn token(&self) -> Option<String> {
        keyring::kept()
    }

    fn forget_token(&self) {
        keyring::forget();
    }
}

/// Says which host this is, and starts. The desktop may ask for the keyring's password before it
/// gives the token out, so nothing here waits for it.
pub fn start() {
    drift_sync::set_host(Linux);
    std::thread::spawn(drift_sync::start);
}

/// The token, in the keyring, through libsecret. The browser engine needs that library as well,
/// so it's always here; it's looked up the first time sync is used.
mod keyring {
    use crate::{log, util};
    use gtk::glib::ffi::{GError, GHashTable, g_error_free, g_hash_table_insert, g_hash_table_new, g_hash_table_unref, g_str_equal, g_str_hash};
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::ptr::{null, null_mut};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Attribute {
        name: *const c_char,
        kind: c_int,
    }

    /// `SecretSchema`, as libsecret has it.
    #[repr(C)]
    struct Schema {
        name: *const c_char,
        flags: c_int,
        attributes: [Attribute; 32],
        reserved: c_int,
        more: [*mut c_void; 7],
    }

    type Store = unsafe extern "C" fn(*const Schema, *mut GHashTable, *const c_char, *const c_char, *const c_char, *mut c_void, *mut *mut GError) -> c_int;
    type Lookup = unsafe extern "C" fn(*const Schema, *mut GHashTable, *mut c_void, *mut *mut GError) -> *mut c_char;
    type Clear = unsafe extern "C" fn(*const Schema, *mut GHashTable, *mut c_void, *mut *mut GError) -> c_int;
    type Free = unsafe extern "C" fn(*mut c_char);

    unsafe extern "C" {
        fn dlopen(name: *const c_char, how: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    fn call(name: &CStr) -> Option<*mut c_void> {
        const NOW: c_int = 2;
        // SAFETY: both names end where they should, and the library stays loaded.
        let found = unsafe {
            let library = dlopen(c"libsecret-1.so.0".as_ptr(), NOW);
            if library.is_null() { null_mut() } else { dlsym(library, name.as_ptr()) }
        };
        if found.is_null() {
            log!("sync: libsecret isn't here");
        }
        (!found.is_null()).then_some(found)
    }

    /// Hands `act` what the token is filed under: Drift, and which of its data folders.
    fn with<T>(act: impl FnOnce(*const Schema, *mut GHashTable) -> T) -> T {
        let mut attributes = [Attribute { name: null(), kind: 0 }; 32];
        attributes[0].name = c"profile".as_ptr();
        let schema = Schema { name: c"io.github.beroris.drift.sync".as_ptr(), flags: 0, attributes, reserved: 0, more: [null_mut(); 7] };
        let profile = CString::new(util::data_dir().to_string_lossy().replace('\0', "")).unwrap_or_default();
        // SAFETY: the table borrows two texts that outlive it, and is let go of here.
        unsafe {
            let table = g_hash_table_new(Some(g_str_hash), Some(g_str_equal));
            g_hash_table_insert(table, c"profile".as_ptr() as *mut c_void, profile.as_ptr() as *mut c_void);
            let came = act(&schema, table);
            g_hash_table_unref(table);
            came
        }
    }

    /// Writes down what went wrong, if anything did. Says whether nothing had.
    fn went(what: &str, error: *mut GError) -> bool {
        if error.is_null() {
            return true;
        }
        // SAFETY: libsecret gave it, and it's let go of once.
        unsafe {
            log!("sync: the keyring wouldn't {what} the token: {}", CStr::from_ptr((*error).message).to_string_lossy());
            g_error_free(error);
        }
        false
    }

    pub fn keep(token: &str) -> bool {
        let (Some(store), Ok(token)) = (call(c"secret_password_storev_sync"), CString::new(token)) else { return false };
        with(|schema, table| {
            let mut error = null_mut();
            // SAFETY: the type is the function's own, and everything handed over is alive.
            let kept = unsafe { std::mem::transmute::<*mut c_void, Store>(store)(schema, table, null(), c"Drift settings sync".as_ptr(), token.as_ptr(), null_mut(), &mut error) };
            went("keep", error) && kept != 0
        })
    }

    pub fn kept() -> Option<String> {
        let (lookup, free) = (call(c"secret_password_lookupv_sync")?, call(c"secret_password_free")?);
        with(|schema, table| {
            let mut error = null_mut();
            // SAFETY: as above. What's found is copied, wiped and let go of.
            unsafe {
                let found = std::mem::transmute::<*mut c_void, Lookup>(lookup)(schema, table, null_mut(), &mut error);
                went("give", error);
                (!found.is_null()).then(|| {
                    let token = CStr::from_ptr(found).to_string_lossy().into_owned();
                    std::mem::transmute::<*mut c_void, Free>(free)(found);
                    token
                })
            }
        })
    }

    pub fn forget() {
        let Some(clear) = call(c"secret_password_clearv_sync") else { return };
        with(|schema, table| {
            let mut error = null_mut();
            // SAFETY: as above.
            unsafe { std::mem::transmute::<*mut c_void, Clear>(clear)(schema, table, null_mut(), &mut error) };
            went("forget", error);
        });
    }
}
