//! A made-up internet for tests/downloads.py, on this Mac alone. It's only in a Drift built with
//! `--features trial`, which is never packaged, and only once `DRIFT_TRIAL` names a file that describes it:
//!
//! - `names`: the addresses each website's name leads to. Of two lists, the second is for when it has been
//!   looked up before.
//! - `ports`: which port of this Mac stands in for each of those addresses.
//! - `proxy`: the port that pages are fetched through, since WebKit can't be told any of that.
//! - `vouched`: a file with the certificate that vouches for all of them.
//!
//! Nothing outside has to be reached, nor anything changed on the Mac.

use crate::util;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::msg_send;
use objc2_core_foundation::{CFArray, CFData, CFRetained, CFString};
use objc2_foundation::NSArray;
use objc2_security::{SecCertificate, SecPolicy, SecTrust};
use objc2_web_kit::WKWebsiteDataStore;
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::{CString, c_char};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Mutex, OnceLock};

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> *mut AnyObject;
    fn nw_proxy_config_create_http_connect(endpoint: &AnyObject, tls: *mut AnyObject) -> *mut AnyObject;
}

fn world() -> Option<&'static Value> {
    static WORLD: OnceLock<Option<Value>> = OnceLock::new();
    WORLD.get_or_init(|| std::env::var_os("DRIFT_TRIAL").filter(|_| util::quiet()).and_then(|path| serde_json::from_slice(&std::fs::read(path).ok()?).ok())).as_ref()
}

/// Where a name leads, if it's one of the made-up ones.
pub fn look_up(host: &str) -> Option<Vec<IpAddr>> {
    static BEFORE: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
    let lists = world()?["names"].get(host)?.as_array()?;
    let mut before = BEFORE.lock().ok()?;
    let count = before.get_or_insert_default().entry(host.to_string()).or_default();
    let list = lists.get((*count).min(lists.len().saturating_sub(1)))?;
    *count += 1;
    Some(list.as_array()?.iter().filter_map(|each| each.as_str()?.parse().ok()).collect())
}

/// Where an address is stood in for.
pub fn way(at: SocketAddr) -> SocketAddr {
    let port = world().and_then(|world| world["ports"].get(at.ip().to_string())).and_then(Value::as_u64);
    port.map_or(at, |port| SocketAddr::from((Ipv4Addr::LOCALHOST, port as u16)))
}

/// Has a certificate be trusted that the made-up world vouches for.
pub fn vouch(trust: &SecTrust) {
    let Some(path) = world().and_then(|world| world["vouched"].as_str()) else { return };
    let Ok(bytes) = std::fs::read(path) else { return };
    // SAFETY: the lists hold what they say.
    unsafe {
        let Some(certificate) = SecCertificate::with_data(None, &CFData::from_bytes(&bytes)) else { return };
        let all = CFArray::from_retained_objects(&[certificate]);
        trust.set_anchor_certificates(Some(all.as_opaque()));
        trust.set_anchor_certificates_only(false);
    }
}

/// Whether a page's connection to `host` is one it vouches for.
pub fn vouched(trust: *mut std::ffi::c_void, host: &str) -> bool {
    let (Some(trust), Some(_)) = (std::ptr::NonNull::new(trust.cast::<SecTrust>()), world()) else { return false };
    // SAFETY: it's the challenge's own, and held for as long as this takes.
    unsafe {
        let trust = CFRetained::retain(trust);
        vouch(&trust);
        trust.set_policies(SecPolicy::new_ssl(true, Some(&CFString::from_str(host))).as_ref());
        trust.evaluate_with_error(std::ptr::null_mut())
    }
}

/// Has pages that keep things in `store` be fetched from the made-up world.
pub fn furnish(store: &WKWebsiteDataStore) {
    let Some(port) = world().and_then(|world| world["proxy"].as_u64()).and_then(|port| CString::new(port.to_string()).ok()) else { return };
    // SAFETY: each gives what's then this one's, and WebKit takes a list of them.
    unsafe {
        let made = Retained::from_raw(nw_endpoint_create_host(c"127.0.0.1".as_ptr(), port.as_ptr())).and_then(|at| Retained::from_raw(nw_proxy_config_create_http_connect(&at, std::ptr::null_mut())));
        if let Some(made) = made {
            let _: () = msg_send![store, setProxyConfigurations: &*NSArray::from_retained_slice(&[made])];
        }
    }
}
