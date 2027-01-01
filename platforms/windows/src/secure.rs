//! Secure connections only, when the setting is on.
//!
//! A page about to load over plain `http` is stopped and asked for over `https` instead. If the
//! site has no secure version, Drift's own page says so and lets the person go on anyway.
//!
//! A site whose certificate can't be trusted isn't opened either. The page that says so is drawn
//! by the interface (`ui/chrome/failed.js`), and going on anyway is remembered here, for that
//! site and that certificate only.
//!
//! Names and addresses of the home network are left alone: what runs there often has no secure
//! version, or has something else answering in its place. Most can be told by looking at them.
//! A name that looks public is looked up first, the way Windows does, since a home network can
//! give ordinary-looking names to its own machines.

use crate::app::{self, app, later};
use crate::util::wide;
use crate::{bridge, log, view};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, ToSocketAddrs};
use std::time::Duration;
use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::{PCWSTR, w};

/// How long a secure version gets to answer before it's taken not to be there.
const PATIENCE: Duration = Duration::from_secs(8);

/// A page that was sent to the secure version of where it was going.
struct Sent {
    /// Where it was going.
    plain: String,
    host: String,
    /// The navigation that's on its way there, once it has started.
    navigation: Option<u64>,
    serial: u32,
}

#[derive(Default)]
struct State {
    /// Hosts that may load over plain `http` until Drift closes: at home, or allowed by hand.
    fine: HashSet<String>,
    sent: HashMap<String, Sent>,
    /// Navigations stopped here, whose end is nobody else's business.
    stopped: HashSet<(String, u64)>,
    serial: u32,
    /// The certificate each site was last turned away for, by host and port.
    doubted: HashMap<String, String>,
    /// Sites the person chose to open all the same, each with the certificate it had then. They
    /// hold until Drift closes.
    trusted: HashSet<(String, String)>,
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

/// An address only reachable from near by: this PC, the local network, or a private one such as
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

/// A page is about to load `address`. True if it has been stopped, to go somewhere else.
pub fn starting(id: &str, arguments: &ICoreWebView2NavigationStartingEventArgs, address: &str, navigation: u64) -> bool {
    if !wanted() {
        return false;
    }
    let Some(host) = host_of(address) else {
        // The secure version, on its way. Anything else means the page has moved on.
        state(|state| {
            if let Some(sent) = state.sent.get_mut(id) {
                if sent.navigation.is_none() {
                    sent.navigation = Some(navigation);
                } else if sent.navigation != Some(navigation) {
                    state.sent.remove(id);
                }
            }
        });
        return false;
    };
    if state(|state| state.fine.contains(&host)) || at_home(&host) == Some(true) {
        state(|state| state.sent.remove(id));
        return false;
    }
    if unsafe { arguments.SetCancel(true) }.is_err() {
        return false;
    }
    // Asked for securely, the site sent us back to the plain version: there is no other.
    let bounced = state(|state| {
        state.stopped.insert((id.to_string(), navigation));
        state.sent.get(id).is_some_and(|sent| sent.host == host && sent.navigation == Some(navigation))
    });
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
                    view::navigate(&id, &address);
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
    let Some(webview) = view::webview(&id) else { return };
    // The usual port for one isn't the usual port for the other.
    let rest = &plain[7..];
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let secure = format!("https://{}{path}", authority.strip_suffix(":80").unwrap_or(authority));
    let serial = state(|state| {
        state.serial += 1;
        state.sent.insert(id.clone(), Sent { plain, host, navigation: None, serial: state.serial });
        state.serial
    });
    unsafe {
        let _ = webview.Navigate(PCWSTR(wide(&secure).as_ptr()));
    }
    std::thread::spawn(move || {
        std::thread::sleep(PATIENCE);
        app::from_worker(move || {
            if state(|state| state.sent.get(&id).is_some_and(|sent| sent.serial == serial)) {
                warn(&id);
            }
        });
    });
}

/// Something has come back from the secure version, so there is one.
pub fn answered(id: &str, navigation: u64) {
    state(|state| {
        if state.sent.get(id).is_some_and(|sent| sent.navigation == Some(navigation)) {
            state.sent.remove(id);
        }
    });
}

/// A page has finished loading, or failed to. True if nobody else needs to hear of it.
pub fn ended(id: &str, navigation: u64, ok: bool, error: COREWEBVIEW2_WEB_ERROR_STATUS) -> bool {
    let (stopped, ours) = state(|state| (state.stopped.remove(&(id.to_string(), navigation)), state.sent.get(id).is_some_and(|sent| sent.navigation == Some(navigation))));
    if stopped {
        return true;
    }
    if !ours {
        return false;
    }
    // With no network, or no such name, the plain version wouldn't have loaded either. Stopped
    // by hand, it was not wanted.
    let elsewhere = [COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED, COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED, COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED];
    if ok || elsewhere.contains(&error) {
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
    view::navigate(id, &format!("{}pages/insecure.html?{}", bridge::SITE, bridge::encoded(&sent.plain)));
}

/// The person chose to go on to a site without a secure version. It holds until Drift closes.
pub fn allow(address: &str) -> bool {
    host_of(address).is_some_and(|host| {
        state(|state| state.fine.insert(host));
        true
    })
}

/// The host and port in a secure address, as written.
fn site_of(address: &str) -> Option<String> {
    let rest = address.get(..8).filter(|start| start.eq_ignore_ascii_case("https://")).map(|_| &address[8..]).or_else(|| address.get(..6).filter(|start| start.eq_ignore_ascii_case("wss://")).map(|_| &address[6..]))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    let authority = authority.strip_suffix(":443").unwrap_or(&authority);
    (!authority.is_empty()).then(|| authority.to_string())
}

/// Something at `address` showed a certificate that can't be trusted. True if the person has
/// chosen to open that site with that very certificate; if not, it's kept in case they do.
pub fn doubted(address: &str, certificate: String) -> bool {
    let Some(site) = site_of(address).filter(|_| !certificate.is_empty()) else { return false };
    state(|state| {
        if state.trusted.contains(&(site.clone(), certificate.clone())) {
            return true;
        }
        // A page can ask for things from any number of sites: the list isn't left to grow.
        if state.doubted.len() >= 256 && !state.doubted.contains_key(&site) {
            state.doubted.clear();
        }
        state.doubted.insert(site, certificate);
        false
    })
}

/// The person chose to open a site whose certificate can't be trusted. False if it hasn't shown
/// one that was turned away.
pub fn trust(address: &str) -> bool {
    let Some(site) = site_of(address) else { return false };
    let trusted = state(|state| match state.doubted.remove(&site) {
        Some(certificate) => {
            log!("secure: {site} is opened with a certificate nobody vouches for");
            state.trusted.insert((site, certificate));
            true
        }
        None => false,
    });
    if trusted {
        app::emit(json!({ "e": "doubted", "names": doubtful() }));
    }
    trusted
}

/// The names of the sites somebody let such a certificate past for, for the interface, which shows none
/// of them as secure.
pub fn doubtful() -> Vec<String> {
    state(|state| state.trusted.iter().map(|(site, _)| name_of(site).to_string()).collect())
}

/// Whether the person has let a certificate past for the site at `address`, whichever it was. The port
/// doesn't come into it: the engine may take the same certificate on another without asking again.
pub fn let_past(address: &str) -> bool {
    let Some(site) = site_of(address) else { return false };
    state(|state| state.trusted.iter().any(|(trusted, _)| name_of(trusted) == name_of(&site)))
}

/// The name in what [`site_of`] gives, without a port or the dot it may end with.
fn name_of(site: &str) -> &str {
    site.rsplit_once(':').filter(|(_, port)| port.chars().all(|each| each.is_ascii_digit())).map_or(site, |(host, _)| host).trim_end_matches('.')
}

/// Whether an address is the page that says a site has no secure version.
fn warning(address: &str) -> bool {
    address.strip_prefix(bridge::SITE).is_some_and(|page| page.starts_with("pages/insecure.html?"))
}

/// The entry to go back to from a warning, in a page's history as the engine tells it: the last
/// one before it that isn't a warning, or the failed try at the secure version that led to one.
fn behind(history: &Value) -> Option<i64> {
    let entries = history["entries"].as_array()?;
    let mut tried = String::new();
    for entry in entries[..=(history["currentIndex"].as_u64()? as usize).min(entries.len().checked_sub(1)?)].iter().rev() {
        let address = entry["url"].as_str().unwrap_or("");
        if warning(address) {
            // The plain address is written so that only what `encoded` leaves alone can be read
            // in it, which a host's name is made of.
            let plain = address.split_once('?').map_or("", |(_, plain)| plain);
            let host = plain.get("http%3A%2F%2F".len()..).unwrap_or("").split('%').next().unwrap_or("");
            tried = format!("https://{host}");
        } else if tried.is_empty() || !address.strip_prefix(tried.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', ':', '?', '#'])) {
            return (address != "about:blank").then(|| entry["id"].as_i64()).flatten();
        }
    }
    None
}

/// Goes back from a warning. With nothing to go back to, the page has done its work and closes.
/// False if the page isn't showing one.
pub fn back(id: &str) -> bool {
    let Some(webview) = view::webview(id).filter(|webview| warning(&unsafe { view::text(|value| webview.Source(value)) })) else { return false };
    let (id, page) = (id.to_string(), webview.clone());
    let told = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, answer| {
        let entry = serde_json::from_str::<Value>(&answer).ok().and_then(|history| behind(&history));
        match entry {
            Some(entry) => unsafe {
                let _ = page.CallDevToolsProtocolMethod(w!("Page.navigateToHistoryEntry"), PCWSTR(wide(&json!({ "entryId": entry }).to_string()).as_ptr()), None);
            },
            None => app::emit(json!({ "e": "closed", "id": id })),
        }
        Ok(())
    }));
    unsafe { webview.CallDevToolsProtocolMethod(w!("Page.getNavigationHistory"), w!("{}"), &told).is_ok() }
}

/// A page has gone.
pub fn forget(id: &str) {
    state(|state| {
        state.sent.remove(id);
        state.stopped.retain(|(page, _)| page != id);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doubted_certificate_is_trusted_only_as_it_was() {
        assert_eq!(site_of("https://Router.Home:8443/admin?x"), Some("router.home:8443".to_string()));
        assert_eq!(site_of("https://example.com:443/"), Some("example.com".to_string()));
        assert_eq!(site_of("http://example.com/"), None);
        // Nothing was turned away yet, so there is nothing to trust.
        assert!(!trust("https://router.home:8443/"));
        assert!(!doubted("https://router.home:8443/", "one".to_string()));
        assert!(trust("https://router.home:8443/admin"));
        assert!(doubted("https://router.home:8443/again", "one".to_string()));
        // Another certificate, another port or another site is asked about afresh.
        assert!(!doubted("https://router.home:8443/", "two".to_string()));
        assert!(!doubted("https://router.home/", "one".to_string()));
        assert!(!doubted("https://other.home:8443/", "one".to_string()));
        // What an AI tool may fetch goes by the name alone.
        assert!(let_past("https://router.home/x") && let_past("https://ROUTER.home.:8443/") && !let_past("https://other.home:8443/"));
        assert_eq!(doubtful(), ["router.home"]);
    }

    #[test]
    fn hosts_are_read() {
        assert_eq!(host_of("http://Example.com:8080/a?b").as_deref(), Some("example.com"));
        assert_eq!(host_of("http://me:pw@nas.lan/").as_deref(), Some("nas.lan"));
        assert_eq!(host_of("http://[fe80::1]:80/").as_deref(), Some("fe80::1"));
        assert_eq!(host_of("https://example.com/"), None);
    }

    #[test]
    fn back_passes_over_the_failed_try() {
        let warned = format!("{}pages/insecure.html?{}", bridge::SITE, bridge::encoded("http://old.example/a"));
        let history = |before: &[&str]| {
            let mut entries: Vec<Value> = before.iter().enumerate().map(|(at, url)| json!({ "id": at, "url": url })).collect();
            entries.push(json!({ "id": 99, "url": warned }));
            json!({ "currentIndex": before.len(), "entries": entries })
        };
        assert_eq!(behind(&history(&["https://a.example/", "https://old.example/a"])), Some(0));
        assert_eq!(behind(&history(&["https://a.example/"])), Some(0));
        assert_eq!(behind(&history(&["https://old.example.org/"])), Some(0));
        assert_eq!(behind(&history(&["https://old.example/a"])), None);
        assert_eq!(behind(&history(&[])), None);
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
