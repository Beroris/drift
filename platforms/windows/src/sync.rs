//! Settings sync, on Windows: what `drift-sync` needs from this host. All of how it works is in
//! `crates/sync`.

use crate::{app, bridge, net, private, util};
use drift_sync::{Host, Reply};
use serde_json::Value;
use std::path::PathBuf;

pub use drift_sync::{connect, front, known, now_please, off, saved, seen, start, state};

struct Windows;

fn token_path() -> PathBuf {
    util::data_dir().join("sync-token.bin")
}

impl Host for Windows {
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
        let reply = net::request(verb, url, None, headers, body, limit, &["Sync-Revision"])?;
        Ok(Reply { status: reply.status, revision: reply.named.into_iter().next().unwrap_or_default(), body: reply.body })
    }

    fn emit(&self, event: Value) {
        app::from_worker(move || app::emit(event));
    }

    fn tell(&self, event: Value) {
        app::from_worker(move || bridge::tell_all(event));
    }

    fn keep_token(&self, token: &str) -> bool {
        secret::seal(token.as_bytes()).is_some_and(|sealed| drift_sync::write(&token_path(), &sealed))
    }

    fn token(&self) -> Option<String> {
        std::fs::read(token_path()).ok().and_then(|sealed| secret::open(&sealed)).and_then(|token| String::from_utf8(token).ok())
    }

    fn forget_token(&self) {
        let _ = std::fs::remove_file(token_path());
    }
}

/// Says which host this is. Nothing in sync works until it has.
pub fn init() {
    drift_sync::set_host(Windows);
}

/// The token, sealed for this Windows user alone with DPAPI, so the file is no use elsewhere.
mod secret {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::*;
    use windows::core::w;

    fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 }
    }

    fn taken(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        unsafe {
            let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
            bytes
        }
    }

    pub fn seal(bytes: &[u8]) -> Option<Vec<u8>> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe { CryptProtectData(&blob(bytes), w!("Drift sync"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()? };
        Some(taken(out))
    }

    pub fn open(sealed: &[u8]) -> Option<Vec<u8>> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe { CryptUnprotectData(&blob(sealed), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()? };
        Some(taken(out))
    }
}
