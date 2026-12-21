//! Asking a service what's new on it, for the cards and the live folders: see `ui/chrome/live.js`.
//!
//! A service that needs a sign-in is asked with the cookies the browser already has for that very
//! address, as opening the address in a tab would. No page is opened for it, so no tab is woken
//! and nothing runs anywhere else. The cookies go to the service that set them and to nobody
//! else: they're never handed to the interface, and a redirect to another site isn't followed.
//!
//! A source the settings don't have turned on is never asked, whatever the interface says.

use crate::app::app;
use crate::util;
use crate::{log, net, web};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_foundation::{NSArray, NSHTTPCookie};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ptr::NonNull;

/// What's asked with the browser's sign-in, by source, and the one place each may be asked at.
const SIGNED_IN: &[(&str, &str)] = &[("gmail", "https://mail.google.com/mail/"), ("github", "https://github.com/")];
/// The sources that are plain files at an address the user gave: no cookies are sent for them.
const PLAIN: &[&str] = &["feeds", "calendar"];
/// The most an answer may be.
const LIMIT: usize = 8 * 1024 * 1024;
const HOPS: u32 = 5;

type Answer = Box<dyn FnOnce(Value)>;

struct Ask {
    url: String,
    /// The address everything sent with a sign-in has to start with, for a source that has one.
    home: Option<&'static str>,
    accept: String,
    /// What the last answer was marked with, so an unchanged file isn't sent again.
    etag: String,
    modified: String,
    hops: u32,
}

/// Asks for `url` on behalf of `source`. Answers `{ status, url, text, etag, modified, cookies }`,
/// with `cookies` the names of those that were sent, or `{ error }`.
pub fn ask(message: &Value, answer: impl FnOnce(Value) + 'static) {
    let word = |name: &str| message.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let (source, url) = (word("source"), word("url"));
    let on = app(|app| app.settings.get("live").and_then(|live| live.get(&source)).and_then(Value::as_bool).unwrap_or(false));
    let home = SIGNED_IN.iter().find(|(name, _)| *name == source).map(|(_, home)| *home);
    let allowed = match home {
        Some(home) => url.starts_with(home),
        None => PLAIN.contains(&source.as_str()) && (url.starts_with("https://") || url.starts_with("http://")),
    };
    if !on || !allowed {
        log!("live: {source} refused");
        return answer(json!({ "error": "off" }));
    }
    go(Ask { url, home, accept: word("accept"), etag: word("etag"), modified: word("modified"), hops: 0 }, Box::new(answer));
}

/// In a test run, where a service's stand-in is: `DRIFT_LIVE_BASE`, an address on this Mac that
/// answers for `https://<host>/<path>` at `<base>/<host>/<path>`.
fn real(url: &str) -> String {
    let base = std::env::var("DRIFT_LIVE_BASE").ok().filter(|base| util::dev() && base.starts_with("http://127.0.0.1:"));
    match (base, url.strip_prefix("https://")) {
        (Some(base), Some(rest)) => format!("{}/{rest}", base.trim_end_matches('/')),
        _ => url.to_string(),
    }
}

fn go(ask: Ask, answer: Answer) {
    if ask.home.is_none() {
        return send(ask, Vec::new(), answer);
    }
    let Some(mtm) = MainThreadMarker::new() else { return answer(json!({ "error": "failed" })) };
    let address = real(&ask.url);
    let waiting = RefCell::new(Some((ask, answer)));
    let got = RcBlock::new(move |list: NonNull<NSArray<NSHTTPCookie>>| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |since| since.as_secs_f64());
        let mut cookies: Vec<(usize, String, String)> = unsafe { list.as_ref() }
            .iter()
            .filter(|cookie| cookie.expiresDate().is_none_or(|date| date.timeIntervalSince1970() > now))
            .filter(|cookie| belongs(&address, &cookie.domain().to_string(), &cookie.path().to_string(), cookie.isSecure()))
            .map(|cookie| (cookie.path().to_string().len(), cookie.name().to_string(), cookie.value().to_string()))
            .collect();
        // The longest path goes first, as every browser sends them.
        cookies.sort_by_key(|cookie| std::cmp::Reverse(cookie.0));
        if let Some((ask, answer)) = waiting.borrow_mut().take() {
            send(ask, cookies.into_iter().map(|(_, name, value)| (name, value)).collect(), answer);
        }
    });
    unsafe { web::data_store(mtm).httpCookieStore().getAllCookies(&got) };
}

/// Whether a cookie goes along to an address: by its site, its path and whether it's only for
/// secure connections. A domain that begins with a dot takes in what's under it.
fn belongs(address: &str, domain: &str, path: &str, secure: bool) -> bool {
    let Some((scheme, rest)) = address.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").split(':').next().unwrap_or("").to_ascii_lowercase();
    let at = rest.find('/').map_or("/", |at| rest[at..].split(['?', '#']).next().unwrap_or("/"));
    let domain = domain.to_ascii_lowercase();
    let site = match domain.strip_prefix('.') {
        Some(bare) => host == bare || host.ends_with(&domain),
        None => host == domain,
    };
    let within = path == "/" || at == path || at.strip_prefix(path).is_some_and(|rest| path.ends_with('/') || rest.starts_with('/'));
    site && within && (!secure || scheme == "https")
}

/// What the engine calls itself to websites. A service that's shown a sign-in's cookies by some
/// other browser may take them for stolen.
fn agent() -> String {
    format!("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) {}", web::agent_name())
}

fn send(ask: Ask, cookies: Vec<(String, String)>, answer: Answer) {
    let names: Vec<String> = cookies.iter().map(|(name, _)| name.clone()).collect();
    let mut headers = Vec::new();
    if !ask.accept.is_empty() {
        headers.push(("Accept", ask.accept.clone()));
    }
    if !ask.etag.is_empty() {
        headers.push(("If-None-Match", ask.etag.clone()));
    }
    if !ask.modified.is_empty() {
        headers.push(("If-Modified-Since", ask.modified.clone()));
    }
    if !cookies.is_empty() {
        headers.push(("Cookie", cookies.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("; ")));
    }
    // A header with a line break in it would be two.
    headers.retain(|(_, value)| !value.contains(['\r', '\n']));
    if ask.home.is_some() {
        headers.push(("User-Agent", agent()));
    }
    let address = real(&ask.url);
    net::exchange(&address, &headers, LIMIT, move |got| finish(ask, names, got, answer));
}

fn finish(mut ask: Ask, names: Vec<String>, got: Result<net::Reply, String>, answer: Answer) {
    let reply = match got {
        Ok(reply) => reply,
        Err(error) => return answer(json!({ "error": "failed", "text": error })),
    };
    if matches!(reply.status, 301 | 302 | 303 | 307 | 308) && !reply.location.is_empty() {
        let to = joined(&ask.url, &reply.location);
        let stays = match ask.home {
            Some(home) => to.starts_with(home) && !to.starts_with("https://github.com/login"),
            None => to.starts_with("https://") || (to.starts_with("http://") && ask.url.starts_with("http://")),
        };
        if stays && ask.hops < HOPS {
            ask.url = to;
            ask.hops += 1;
            return go(ask, answer);
        }
        // Sent off to sign in, or somewhere a sign-in mustn't follow.
        return answer(json!({ "status": reply.status, "url": ask.url, "moved": to.split(['?', '#']).next().unwrap_or(""), "cookies": names, "text": "" }));
    }
    let mut value = json!({ "status": reply.status, "url": ask.url, "cookies": names, "etag": reply.etag, "modified": reply.modified });
    match String::from_utf8(reply.body) {
        Ok(text) => value["text"] = json!(text),
        // Some other way of writing text: the interface has the means to read it.
        Err(other) => {
            value["bytes"] = json!(util::base64(other.as_bytes()));
            value["kind"] = json!(reply.kind);
        }
    }
    answer(value);
}

/// An address a page gave, which may be short for one on the same site.
fn joined(from: &str, to: &str) -> String {
    if to.contains("://") {
        return to.to_string();
    }
    let (scheme, rest) = from.split_once("://").unwrap_or(("https", from));
    if let Some(rest) = to.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if to.starts_with('/') {
        return format!("{scheme}://{host}{to}");
    }
    let path = rest[host.len()..].split(['?', '#']).next().unwrap_or("");
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    format!("{scheme}://{host}{folder}/{to}")
}

#[cfg(test)]
mod tests {
    use super::{belongs, joined};

    #[test]
    fn cookies_go_where_they_belong() {
        assert!(belongs("https://mail.google.com/mail/u/0", ".google.com", "/", true));
        assert!(belongs("https://mail.google.com/mail/u/0", "mail.google.com", "/mail", true));
        assert!(!belongs("https://mail.google.com/mail/u/0", "google.com", "/", true));
        assert!(!belongs("https://notgoogle.com/", ".google.com", "/", false));
        assert!(!belongs("https://mail.google.com/mailbox", "mail.google.com", "/mail", false));
        assert!(!belongs("http://github.com/", "github.com", "/", true));
    }

    #[test]
    fn addresses_join() {
        assert_eq!(joined("https://a.com/x/y?z", "/feed"), "https://a.com/feed");
        assert_eq!(joined("https://a.com/x/y?z", "feed"), "https://a.com/x/feed");
        assert_eq!(joined("https://a.com", "feed"), "https://a.com/feed");
        assert_eq!(joined("http://a.com/", "//b.com/c"), "http://b.com/c");
        assert_eq!(joined("http://a.com/", "https://b.com/c"), "https://b.com/c");
    }
}
