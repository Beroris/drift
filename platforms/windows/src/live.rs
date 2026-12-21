//! Asking a service what's new on it, for the cards and the live folders: see `ui/chrome/live.js`.
//!
//! A service that needs a sign-in is asked with the cookies the browser already has for that very
//! address, as opening the address in a tab would. No page is opened for it, so no tab is woken
//! and nothing runs anywhere else. The cookies go to the service that set them and to nobody
//! else: they're never handed to the interface, and a redirect to another site isn't followed.
//!
//! Outlook can't be asked that way, and has a file of its own: see outlook.rs.
//!
//! A source the settings don't have turned on is never asked, whatever the interface says.

use crate::app::{self, Parcel, app};
use crate::util::{self, wide};
use crate::{log, net, view};
use serde_json::{Value, json};
use webview2_com::GetCookiesCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::{Interface, PCWSTR};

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

/// Whether the settings have a source turned on.
pub fn is_on(source: &str) -> bool {
    app(|app| app.settings.get("live").and_then(|live| live.get(source)).and_then(Value::as_bool).unwrap_or(false))
}

/// Asks for `url` on behalf of `source`. Answers `{ status, url, text, etag, modified, cookies }`,
/// with `cookies` the names of those that were sent, or `{ error }`.
pub fn ask(message: &Value, answer: impl FnOnce(Value) + 'static) {
    let word = |name: &str| message.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let (source, url) = (word("source"), word("url"));
    let on = is_on(&source);
    if on && source == "outlook" {
        return crate::outlook::ask(message, answer);
    }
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

/// In a test run, where a service's stand-in is: `DRIFT_LIVE_BASE`, an address on this PC that
/// answers for `https://<host>/<path>` at `<base>/<host>/<path>`.
pub fn real(url: &str) -> String {
    match (stand_in(), url.strip_prefix("https://")) {
        (Some(base), Some(rest)) => format!("{}/{rest}", base.trim_end_matches('/')),
        _ => url.to_string(),
    }
}

/// The address a stand-in answers for, given the stand-in's own.
pub fn unreal(url: &str) -> String {
    match stand_in().and_then(|base| url.strip_prefix(base.trim_end_matches('/')).and_then(|rest| rest.strip_prefix('/')).map(str::to_string)) {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    }
}

fn stand_in() -> Option<String> {
    std::env::var("DRIFT_LIVE_BASE").ok().filter(|base| util::dev() && base.starts_with("http://127.0.0.1:"))
}

fn go(ask: Ask, answer: Answer) {
    if ask.home.is_none() {
        return send(ask, Vec::new(), answer);
    }
    cookies(&ask.url.clone(), move |found| match found {
        Some(cookies) => send(ask, cookies, answer),
        None => answer(json!({ "error": "failed" })),
    });
}

/// The cookies the browser would send to an address, as names and values.
pub fn cookies(url: &str, then: impl FnOnce(Option<Vec<(String, String)>>) + 'static) {
    let manager = view::profile::<ICoreWebView2Profile5>().and_then(|profile| unsafe { profile.CookieManager().ok() });
    let Some(manager) = manager else { return then(None) };
    let address = wide(&real(url));
    let waiting = std::rc::Rc::new(std::cell::Cell::new(Some(then)));
    let inside = waiting.clone();
    let got = GetCookiesCompletedHandler::create(Box::new(move |_, list| {
        let mut cookies = Vec::new();
        if let Some(list) = list {
            unsafe {
                let mut count = 0u32;
                let _ = list.Count(&mut count);
                for index in 0..count {
                    let Ok(cookie) = list.GetValueAtIndex(index) else { continue };
                    cookies.push((view::text(|value| cookie.Name(value)), view::text(|value| cookie.Value(value))));
                }
            }
        }
        if let Some(then) = inside.take() {
            then(Some(cookies));
        }
        Ok(())
    }));
    if unsafe { manager.GetCookies(PCWSTR(address.as_ptr()), &got) }.is_err()
        && let Some(then) = waiting.take()
    {
        then(None);
    }
}

/// Cookies as they're sent.
pub fn joined_cookies(cookies: &[(String, String)]) -> String {
    cookies.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("; ")
}

/// What the engine calls itself to websites. A service that's shown a sign-in's cookies by some
/// other browser may take them for stolen.
pub fn agent() -> Option<String> {
    let webview = app(|app| app.ui.as_ref().map(|ui| ui.webview.clone()))?;
    let agent = unsafe { webview.Settings().ok()?.cast::<ICoreWebView2Settings2>().ok().map(|settings| view::text(|value| settings.UserAgent(value)))? };
    (!agent.is_empty()).then_some(agent)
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
        headers.push(("Cookie", joined_cookies(&cookies)));
    }
    // A header with a line break in it would be two.
    headers.retain(|(_, value)| !value.contains(['\r', '\n']));
    let agent = ask.home.and_then(|_| agent());
    let address = real(&ask.url);
    let carried = Parcel::new((ask, answer));
    std::thread::spawn(move || {
        let got = net::exchange(&address, agent.as_deref(), &headers, None, LIMIT);
        app::from_worker(move || {
            let (ask, answer) = carried.open();
            finish(ask, names, got, answer);
        });
    });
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
    use super::joined;

    #[test]
    fn addresses_join() {
        assert_eq!(joined("https://a.com/x/y?z", "/feed"), "https://a.com/feed");
        assert_eq!(joined("https://a.com/x/y?z", "feed"), "https://a.com/x/feed");
        assert_eq!(joined("https://a.com", "feed"), "https://a.com/feed");
        assert_eq!(joined("http://a.com/", "//b.com/c"), "http://b.com/c");
        assert_eq!(joined("http://a.com/", "https://b.com/c"), "https://b.com/c");
    }
}
