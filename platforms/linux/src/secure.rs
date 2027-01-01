//! Secure connections only, when the setting is on.
//!
//! A page about to load over plain `http` is stopped and asked for over `https` instead. If the
//! site has no secure version, Drift's own page says so and lets the person go on anyway.
//!
//! Names and addresses of the home network are left alone: what runs there often has no secure
//! version, or has something else answering in its place. Most can be told by looking at them.
//! A name that looks public is looked up first, the way the desktop does, since a home network can
//! give ordinary-looking names to its own machines.

use crate::app::{self, app, later};
use crate::{bridge, log, view};
use gtk::glib;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::net::{IpAddr, ToSocketAddrs};
use webkit::prelude::*;

/// How long a secure version gets to answer before it's taken not to be there.
const PATIENCE: u64 = 8_000;

/// A page that was sent to the secure version of where it was going.
struct Sent {
    /// Where it was going.
    plain: String,
    host: String,
    /// The secure version has set off.
    begun: bool,
    serial: u32,
}

#[derive(Default)]
struct State {
    /// Hosts that may load over plain `http` until Drift closes: at home, or allowed by hand.
    fine: HashSet<String>,
    /// Hosts whose doubtful certificate the person let past until Drift closes.
    trusted: HashSet<String>,
    sent: HashMap<String, Sent>,
    /// Pages stopped here, the end of whose load is nobody else's business.
    stopped: HashSet<String>,
    serial: u32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

fn wanted() -> bool {
    app(|app| app.settings.get("httpsOnly").and_then(Value::as_bool).unwrap_or(false))
}

/// The part of a host that somebody registered, from the public suffix list the system keeps.
pub fn registered(host: &str) -> Option<String> {
    let host = CString::new(host).ok()?;
    let mut error = std::ptr::null_mut();
    // The crate's own function may only be called on the window's thread, and gives back text that's
    // already gone. The library's has no such rule.
    // SAFETY: the host ends in a zero, and an error is the caller's to let go of.
    unsafe {
        let base = soup::ffi::soup_tld_get_base_domain(host.as_ptr(), &mut error);
        if !error.is_null() {
            glib::ffi::g_error_free(error);
            return None;
        }
        // It points into `host`, so it's copied before that goes.
        (!base.is_null()).then(|| CStr::from_ptr(base).to_string_lossy().into_owned())
    }
}

/// The host in a web address, without its port.
pub fn host_of(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    let host = if authority.starts_with('[') { authority.split(']').next().unwrap_or("").trim_start_matches('[') } else { authority.split(':').next().unwrap_or("") };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The same for a plain `http` address, and nothing for any other.
fn plain_host(address: &str) -> Option<String> {
    address.get(..7).filter(|start| start.eq_ignore_ascii_case("http://")).and_then(|_| host_of(address))
}

/// An address only reachable from near by: this computer, the local network, or a private one such as
/// a VPN's.
fn near(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            // 100.64 to 100.127 is kept for networks inside networks, which VPNs use.
            v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 || v6.to_ipv4_mapped().is_some_and(|v4| near(IpAddr::V4(v4)))
        }
    }
}

/// Whether a host can be told to be at home from its name alone: nothing if it has to be looked up.
fn at_home(host: &str) -> Option<bool> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return Some(near(address));
    }
    let host = host.trim_end_matches('.');
    if !host.contains('.') {
        return Some(true);
    }
    const ENDINGS: &[&str] = &[".localhost", ".local", ".lan", ".home", ".internal", ".intranet", ".home.arpa"];
    ENDINGS.iter().any(|ending| host.ends_with(ending)).then_some(true)
}

/// Whether a page may not load over plain `http` before a secure version has been tried.
fn refused(address: &str) -> Option<String> {
    plain_host(address).filter(|host| wanted() && !state(|state| state.fine.contains(host)) && at_home(host) != Some(true))
}

/// A tab is to go to `address`, and nothing has been asked of the site yet. True if it mustn't,
/// and goes somewhere else instead. For what's known to be about the tab itself, not a frame in it.
pub fn deciding(id: &str, address: &str) -> bool {
    let Some(host) = refused(address) else { return false };
    turn_away(id, host, address);
    true
}

/// A tab has set off for `address`. True if it has been stopped, to go somewhere else.
pub fn starting(id: &str, address: &str) -> bool {
    if !wanted() {
        return false;
    }
    let Some(host) = refused(address) else {
        // The secure version, on its way. Anything else means the page has moved on.
        state(|state| {
            let ours = state.sent.get_mut(id).is_some_and(|sent| {
                let ours = !sent.begun || host_of(address).as_ref() == Some(&sent.host);
                sent.begun = true;
                ours && plain_host(address).is_none()
            });
            if !ours {
                state.sent.remove(id);
            }
        });
        return false;
    };
    state(|state| state.stopped.insert(id.to_string()));
    if let Some(sheet) = app::sheet(id) {
        later(move || sheet.stop_loading());
    }
    turn_away(id, host, address);
    true
}

/// Finds out where a page kept from `address` is to go.
fn turn_away(id: &str, host: String, address: &str) {
    // Asked for securely, the site sent us back to the plain version: there is no other.
    let bounced = state(|state| state.sent.get(id).is_some_and(|sent| sent.host == host && sent.begun));
    let (id, address) = (id.to_string(), address.to_string());
    if bounced {
        later(move || warn(&id));
    } else if at_home(&host) == Some(false) {
        later(move || send(id, host, address));
    } else {
        let name = host.clone();
        app::elsewhere(
            move || {
                (name.as_str(), 80).to_socket_addrs().is_ok_and(|found| {
                    let found: Vec<_> = found.collect();
                    !found.is_empty() && found.iter().all(|each| near(each.ip()))
                })
            },
            move |home| {
                if home {
                    log!("secure: {host} is on this network");
                    state(|state| state.fine.insert(host));
                    view::navigate(&id, &address);
                } else {
                    send(id, host, address);
                }
            },
        );
    }
}

/// Sends a page to the secure version of `plain`.
fn send(id: String, host: String, plain: String) {
    // The usual port for one isn't the usual port for the other.
    let rest = &plain[7..];
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let secure = format!("https://{}{path}", authority.strip_suffix(":80").unwrap_or(authority));
    let serial = state(|state| {
        state.serial += 1;
        state.sent.insert(id.clone(), Sent { plain, host, begun: false, serial: state.serial });
        state.serial
    });
    view::navigate(&id, &secure);
    app::after(PATIENCE, move || {
        if state(|state| state.sent.get(&id).is_some_and(|sent| sent.serial == serial)) {
            warn(&id);
        }
    });
}

/// Something has come back from the secure version, so there is one.
pub fn answered(id: &str) {
    state(|state| state.sent.remove(id));
}

/// A page has failed to load. `expected` is for a failure the plain version would have had too,
/// or one asked for by hand. True if nobody else needs to hear of it.
pub fn ended(id: &str, expected: bool) -> bool {
    let (stopped, ours) = state(|state| (state.stopped.remove(id), state.sent.get(id).is_some_and(|sent| sent.begun)));
    if stopped {
        return true;
    }
    if !ours {
        return false;
    }
    if expected {
        state(|state| state.sent.remove(id));
        return false;
    }
    let id = id.to_string();
    later(move || warn(&id));
    true
}

/// Shows the page that says a site has no secure version.
fn warn(id: &str) {
    let Some(sent) = state(|state| state.sent.remove(id)) else { return };
    log!("secure: {} has no secure version", sent.host);
    // Drift's page about that lets a person go on. An AI tool's tab has no such page.
    if crate::agents::owns(id) {
        return view::insecure(id, &sent.plain);
    }
    view::navigate(id, &format!("{}pages/insecure.html?{}", bridge::SITE, bridge::encoded(&sent.plain)));
}

/// The person chose to go on to a site without a secure version. It holds until Drift closes.
pub fn allow(address: &str) -> bool {
    plain_host(address).is_some_and(|host| {
        state(|state| state.fine.insert(host));
        true
    })
}

/// The person chose to open `host` with a certificate nobody vouches for.
pub fn trusted(host: &str) {
    state(|state| state.trusted.insert(host.trim_end_matches('.').to_string()));
    app::emit(serde_json::json!({ "e": "doubted", "names": doubtful() }));
}

/// The names of the sites somebody let such a certificate past for, for the interface, which shows none
/// of them as secure.
pub fn doubtful() -> Vec<String> {
    state(|state| state.trusted.iter().cloned().collect())
}

/// Whether the person has let a certificate past for the host in `address`, whichever it was.
pub fn let_past(address: &str) -> bool {
    host_of(address).is_some_and(|host| state(|state| state.trusted.contains(host.trim_end_matches('.'))))
}

/// Whether an address is the page that says a site has no secure version.
fn warning(address: &str) -> bool {
    address.strip_prefix(bridge::SITE).is_some_and(|page| page.starts_with("pages/insecure.html?"))
}

/// How many steps back from a warning lead somewhere else: to the last page before it that isn't
/// a warning, or the failed try at the secure version that led to one. `pages` are the address of
/// the warning and those before it, the latest first.
fn behind(pages: &[String]) -> Option<i32> {
    let mut tried = String::new();
    for (steps, address) in pages.iter().enumerate() {
        if warning(address) {
            // The plain address is written so that only what `encoded` leaves alone can be read
            // in it, which a host's name is made of.
            let plain = address.split_once('?').map_or("", |(_, plain)| plain);
            let host = plain.get("http%3A%2F%2F".len()..).unwrap_or("").split('%').next().unwrap_or("");
            tried = format!("https://{host}");
        } else if tried.is_empty() || !address.strip_prefix(tried.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', ':', '?', '#'])) {
            return (address != "about:blank").then_some(steps as i32);
        }
    }
    None
}

/// Goes back from a warning. With nothing to go back to, the page has done its work and closes.
/// False if the page isn't showing one.
pub fn back(id: &str) -> bool {
    let Some(sheet) = app::sheet(id).filter(|sheet| warning(&view::address(sheet))) else { return false };
    let Some(list) = sheet.back_forward_list() else { return false };
    let mut pages = vec![view::address(&sheet)];
    pages.extend(list.back_list().iter().map(|item| item.uri().unwrap_or_default().to_string()));
    match behind(&pages).and_then(|steps| list.nth_item(-steps)) {
        Some(item) => sheet.go_to_back_forward_list_item(&item),
        None => app::emit(serde_json::json!({ "e": "closed", "id": id })),
    }
    true
}

/// A page has gone.
pub fn forget(id: &str) {
    state(|state| {
        state.sent.remove(id);
        state.stopped.remove(id);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_read() {
        assert_eq!(plain_host("http://Example.com:8080/a?b").as_deref(), Some("example.com"));
        assert_eq!(plain_host("http://me:pw@nas.lan/").as_deref(), Some("nas.lan"));
        assert_eq!(plain_host("http://[fe80::1]:80/").as_deref(), Some("fe80::1"));
        assert_eq!(plain_host("https://example.com/"), None);
        assert_eq!(host_of("https://Example.com/").as_deref(), Some("example.com"));
        assert_eq!(host_of("mailto:a@b.c"), None);
    }

    #[test]
    fn back_passes_over_the_failed_try() {
        let warned = format!("{}pages/insecure.html?{}", bridge::SITE, bridge::encoded("http://old.example/a"));
        let steps = |before: &[&str]| behind(&[&[warned.as_str()], before].concat().iter().map(|page| page.to_string()).collect::<Vec<_>>());
        assert_eq!(steps(&["https://old.example/a", "https://a.example/"]), Some(2));
        assert_eq!(steps(&["https://a.example/"]), Some(1));
        assert_eq!(steps(&["https://old.example.org/"]), Some(1));
        assert_eq!(steps(&["https://old.example/a"]), None);
        assert_eq!(steps(&[]), None);
    }

    #[test]
    fn home_is_told_from_away() {
        for host in ["localhost", "nas", "router.lan", "box.home.arpa", "192.168.1.4", "10.0.0.1", "100.100.4.2", "127.0.0.1", "::1", "fd12::1", "fe80::1"] {
            assert_eq!(at_home(host), Some(true), "{host}");
        }
        for host in ["8.8.8.8", "100.128.0.1", "172.32.0.1", "2606:4700::1111"] {
            assert_eq!(at_home(host), Some(false), "{host}");
        }
        assert_eq!(at_home("media.home.example.com"), None);
    }
}
