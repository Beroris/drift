//! Secure connections only, when the setting is on.
//!
//! A page about to load over plain `http` is stopped and asked for over `https` instead. If the
//! site has no secure version, Drift's own page says so and lets the person go on anyway.
//!
//! Names and addresses of the home network are left alone: what runs there often has no secure
//! version, or has something else answering in its place. Most can be told by looking at them.
//! A name that looks public is looked up first, the way macOS does, since a home network can
//! give ordinary-looking names to its own machines.

use crate::app::{self, after, app, later};
use crate::util;
use crate::web::{self, SITE};
use crate::log;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, ToSocketAddrs};

/// How long a secure version gets to answer before it's taken not to be there, in milliseconds.
const PATIENCE: u64 = 8_000;

/// A page that was sent to the secure version of where it was going.
struct Sent {
    /// Where it was going.
    plain: String,
    host: String,
    serial: u32,
}

#[derive(Default)]
struct State {
    /// Hosts that may load over plain `http` until Drift closes: at home, or allowed by hand.
    fine: HashSet<String>,
    sent: HashMap<String, Sent>,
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

/// The host in a plain `http` address, without its port, or nothing for any other address.
fn host_of(address: &str) -> Option<String> {
    let rest = address.get(..7).filter(|start| start.eq_ignore_ascii_case("http://")).map(|_| &address[7..])?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    let host = if authority.starts_with('[') { authority.split(']').next().unwrap_or("").trim_start_matches('[') } else { authority.split(':').next().unwrap_or("") };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// An address only reachable from near by: this Mac, the local network, or a private one such as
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

/// A page is about to load `address`, by a click or otherwise. True if it mustn't, because it goes
/// somewhere else instead.
pub fn starting(id: &str, address: &str, by_click: bool) -> bool {
    if !wanted() {
        return false;
    }
    let Some(host) = host_of(address) else {
        // The secure version, on its way, or a page that has moved on.
        if by_click {
            forget(id);
        }
        return false;
    };
    if state(|state| state.fine.contains(&host)) || at_home(&host) == Some(true) {
        forget(id);
        return false;
    }
    // Asked for securely, the site sent us back to the plain version: there is no other.
    let bounced = !by_click && state(|state| state.sent.get(id).is_some_and(|sent| sent.host == host));
    let (id, address) = (id.to_string(), address.to_string());
    if bounced {
        later(move || warn(&id));
    } else if at_home(&host) == Some(false) {
        later(move || send(id, host, address));
    } else {
        std::thread::spawn(move || {
            let home = (host.as_str(), 80).to_socket_addrs().is_ok_and(|found| {
                let found: Vec<_> = found.collect();
                !found.is_empty() && found.iter().all(|each| near(each.ip()))
            });
            app::from_worker(move || {
                if home {
                    log!("secure: {host} is on this network");
                    state(|state| state.fine.insert(host));
                    web::navigate(&id, &address);
                } else {
                    send(id, host, address);
                }
            });
        });
    }
    true
}

/// Sends a page to the secure version of `plain`.
fn send(id: String, host: String, plain: String) {
    let Some(page) = web::web(&id) else { return };
    // The usual port for one isn't the usual port for the other.
    let rest = &plain[7..];
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let secure = format!("https://{}{path}", authority.strip_suffix(":80").unwrap_or(authority));
    let serial = state(|state| {
        state.serial += 1;
        state.sent.insert(id.clone(), Sent { plain, host, serial: state.serial });
        state.serial
    });
    web::load(&page, &secure);
    after(PATIENCE, move || {
        if state(|state| state.sent.get(&id).is_some_and(|sent| sent.serial == serial)) {
            warn(&id);
        }
    });
}

/// A page has begun to show what it was sent for, so there's a secure version.
pub fn answered(id: &str) {
    state(|state| state.sent.remove(id));
}

/// A page has failed to load. True if nobody else needs to hear of it.
pub fn failed(id: &str, code: isize) -> bool {
    if !state(|state| state.sent.contains_key(id)) {
        return false;
    }
    // With no network, or no such name, the plain version wouldn't have loaded either. Stopped
    // by hand, it was not wanted.
    const ELSEWHERE: &[isize] = &[-999, -1003, -1009];
    if ELSEWHERE.contains(&code) {
        forget(id);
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
    web::navigate(id, &format!("{SITE}pages/insecure.html?{}", util::encoded(&sent.plain)));
}

/// The person chose to go on to a site without a secure version. It holds until Drift closes.
pub fn allow(address: &str) -> bool {
    host_of(address).is_some_and(|host| {
        state(|state| state.fine.insert(host));
        true
    })
}

/// Whether an address is the page that says a site has no secure version.
fn warning(address: &str) -> bool {
    address.strip_prefix(SITE).is_some_and(|page| page.starts_with("pages/insecure.html?"))
}

/// Goes back from a warning, past any others behind it. With nothing to go back to, the page has
/// done its work and closes. False if the page isn't showing one.
pub fn back(id: &str) -> bool {
    let Some(page) = web::web(id) else { return false };
    if !warning(&util::url_text(unsafe { page.URL() }.as_deref())) {
        return false;
    }
    let behind = unsafe { page.backForwardList().backList() };
    let entry = behind.to_vec().into_iter().rev().find(|entry| {
        let address = util::url_text(Some(&*unsafe { entry.URL() }));
        !warning(&address) && address != "about:blank"
    });
    match entry {
        Some(entry) => drop(unsafe { page.goToBackForwardListItem(&entry) }),
        None => app::emit(json!({ "e": "closed", "id": id })),
    }
    true
}

/// A page has gone, or has gone elsewhere.
pub fn forget(id: &str) {
    state(|state| state.sent.remove(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_read() {
        assert_eq!(host_of("http://Example.com:8080/a?b").as_deref(), Some("example.com"));
        assert_eq!(host_of("http://me:pw@nas.lan/").as_deref(), Some("nas.lan"));
        assert_eq!(host_of("http://[fe80::1]:80/").as_deref(), Some("fe80::1"));
        assert_eq!(host_of("https://example.com/"), None);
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
