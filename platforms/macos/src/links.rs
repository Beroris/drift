//! Links that open over the page (Glance) or beside it (split view).
//!
//! Drift's script in each page (`js/page.js`) hears a click before the page does. With the chosen
//! key held over a link, the page never gets it: the script says which link, and it opens here.
//!
//! With no link under the click, the site may still go somewhere from a script of its own. That
//! is caught as it sets off: a page it goes to, a window it opens, or a page it swaps in itself.
//!
//! The settings can give a site's own use of the key the first say instead. Then the page gets
//! the click, and the script looks at whether the site did anything with it.

use crate::app::{app, emit, later};
use crate::layout::Target;
use crate::util;
use crate::web;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// A click that had no link under it: where the site goes next is taken for the link.
struct Armed {
    id: String,
    /// `glance` or `split`.
    act: String,
    at: Instant,
    history: i64,
    /// The only address it's for, when the click did have a link and the site was given it first.
    only: Option<String>,
    /// Where the link was in the window, if the page could say.
    spot: Option<[f64; 4]>,
}

#[derive(Default)]
struct State {
    armed: Option<Armed>,
    /// Pinned tabs and essentials: a link that leaves their site opens over them.
    kept: HashSet<String>,
    /// The page the mouse is over a link in, and the link.
    over: Option<(String, String)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// How long after a click a site's own move still counts as its doing.
const SOON: Duration = Duration::from_millis(900);

/// What the script in each page has to know about the settings.
pub fn clicks() -> Value {
    app(|app| {
        let setting = |name: &str, default: &str| app.settings.get(name).and_then(Value::as_str).unwrap_or(default).to_string();
        json!({ "glance": setting("glanceKey", "alt"), "split": setting("splitKey", "ctrl+alt"), "first": setting("clickFirst", "drift") })
    })
}

/// Tells the pages that are open now that the settings have changed. A frame inside a page hears
/// of it when it next loads.
pub fn tell(pages: &[objc2::rc::Retained<web::WebView>]) {
    let script = format!("window.__driftClicks?.({})", clicks());
    for page in pages {
        web::run_in_drift(page, &script);
    }
}

fn is_web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

fn open(act: &str, id: &str, url: &str, spot: Option<[f64; 4]>) {
    let name = if act == "split" { "split" } else { "glance" };
    emit(json!({ "e": name, "url": url, "id": id, "at": spot }));
}

/// Where a page said its link is, as the interface is told it: in the window, in its pixels, and
/// only what shows of it in the page's pane.
fn spot_in(id: &str, said: &Value) -> Option<[f64; 4]> {
    let side = |at: usize| said["spot"][at].as_f64().filter(|side| side.is_finite());
    let (left, top, width, height) = (side(0)?, side(1)?, side(2)?, side(3)?);
    let ((mut page, zoom, (across, down)), window) = app(|app| app.views.get(id).map(|view| (view.bounds, view.zoom, view.fitted.unwrap_or((1.0, 1.0)))).zip(app.window.clone()))?;
    // One on a card in the brain view is drawn smaller than it is.
    (page.w, page.h) = (page.w * across, page.h * down);
    let zoom = if zoom > 0.0 { zoom * across } else { across };
    let pixels = window.backingScaleFactor();
    let (x, y) = ((page.x + left * zoom).max(page.x), (page.y + top * zoom).max(page.y));
    let (right, bottom) = ((page.x + (left + width) * zoom).min(page.x + page.w), (page.y + (top + height) * zoom).min(page.y + page.h));
    (right > x && bottom > y).then_some([x * pixels, y * pixels, (right - x) * pixels, (bottom - y) * pixels])
}

/// A page's script says there was a click with one of Drift's keys held.
pub fn clicked(id: &str, said: &Value) {
    let word = |name: &str| said.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let (act, url) = (word("act"), word("url"));
    match word("k").as_str() {
        "click" => {
            state(|state| state.armed = None);
            if is_web(&url) || url.starts_with("file:") {
                open(&act, id, &url, spot_in(id, said));
            }
        }
        // The site has dealt with it.
        "disarm" => state(|state| state.armed = None),
        _ => {
            let armed = Armed { id: id.to_string(), act, at: Instant::now(), history: said.get("history").and_then(Value::as_i64).unwrap_or(0), only: Some(url).filter(|url| !url.is_empty()), spot: spot_in(id, said) };
            state(|state| state.armed = Some(armed));
        }
    }
}

fn armed(id: &str) -> Option<Armed> {
    state(|state| if state.armed.as_ref().is_some_and(|armed| armed.id == id && armed.at.elapsed() < SOON) { state.armed.take() } else { None })
}

/// Whether an address is only the page itself again: `#` is a link that's there to run a script.
fn nowhere(address: &str) -> bool {
    address.ends_with('#')
}

/// Takes where a site is going for the link that was clicked, if it was just clicked.
pub fn caught(id: &str, address: &str) -> bool {
    if !is_web(address) || nowhere(address) {
        return false;
    }
    let Some(armed) = armed(id) else { return false };
    if armed.only.as_ref().is_some_and(|only| only != address) {
        return false;
    }
    open(&armed.act, id, address, armed.spot);
    true
}

/// The part of a site's name that's its own: `mail.example.co.uk` is `example.co.uk`.
fn site(address: &str) -> Option<String> {
    let rest = address.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    if host.starts_with('[') {
        return Some(host.split(']').next()?.to_string());
    }
    let host = host.split(':').next()?.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return Some(host);
    }
    let parts: Vec<&str> = host.split('.').collect();
    // Places where everyone has a name under someone else's.
    const SHARED: &[&str] = &["github.io", "gitlab.io", "pages.dev", "workers.dev", "vercel.app", "netlify.app", "web.app", "blogspot.com", "fly.dev", "herokuapp.com"];
    let count = parts.len();
    let last_two = parts[count.saturating_sub(2)..].join(".");
    let country = count >= 3 && parts[count - 1].len() == 2 && ["co", "com", "net", "org", "gov", "edu", "ac", "or", "ne", "go"].contains(&parts[count - 2]);
    Some(if country || SHARED.contains(&last_two.as_str()) { parts[count.saturating_sub(3)..].join(".") } else { last_two })
}

/// Whether an address is somewhere to sign in. Those have to happen in the tab that sent you.
fn signs_in(address: &str) -> bool {
    let rest = address.split_once("://").map_or("", |(_, rest)| rest).to_ascii_lowercase();
    let (host, path) = rest.split_once('/').unwrap_or((rest.as_str(), ""));
    let path = path.split(['?', '#']).next().unwrap_or("");
    const HOSTS: &[&str] = &["accounts", "account", "login", "signin", "auth", "sso", "id", "idp", "appleid", "oauth", "identity", "passport"];
    const PATHS: &[&str] = &["oauth", "oauth2", "authorize", "saml", "saml2", "sso", "login", "signin", "sign-in", "log-in"];
    HOSTS.contains(&host.split('.').next().unwrap_or("")) || path.split('/').any(|part| PATHS.contains(&part))
}

/// Whether a link followed in a pinned tab or an essential leaves the site it's on. If it does,
/// it's opened over the page.
pub fn leaves(id: &str, address: &str) -> bool {
    if !is_web(address) || !state(|state| state.kept.contains(id)) || !app(|app| app.settings.get("glanceLeaving").and_then(Value::as_bool).unwrap_or(true)) {
        return false;
    }
    let Some(page) = web::web(id) else { return false };
    let from = util::url_text(unsafe { page.URL() }.as_deref());
    if !is_web(&from) || site(&from) == site(address) || signs_in(address) {
        return false;
    }
    open("glance", id, address, None);
    true
}

/// A page has put another in its own place without going anywhere, as many do. If that came of a
/// click meant for Drift, the page is sent back and the link opens where it was asked for.
pub fn swapped(id: &str) {
    let Some(page) = web::web(id) else { return };
    // One that's on its way somewhere hasn't swapped anything.
    if unsafe { page.isLoading() } {
        return;
    }
    let Some(armed) = armed(id) else { return };
    let id = id.to_string();
    web::ask(&page.clone(), "history.length", move |length| {
        // Only one more step in its history is a step that can be taken back.
        if armed.history == 0 || length.as_i64() != Some(armed.history + 1) {
            return;
        }
        let address = util::url_text(unsafe { page.URL() }.as_deref());
        if nowhere(&address) {
            return;
        }
        later(move || {
            unsafe { page.goBack() };
            open(&armed.act, &id, &address, armed.spot);
        });
    });
}

/// Which tabs are pinned or essentials.
pub fn keep(ids: HashSet<String>) {
    state(|state| state.kept = ids);
}

/// The mouse has gone over a link in a page, or off one.
pub fn hovered(id: &str, url: &str) {
    state(|state| state.over = (!url.is_empty()).then(|| (id.to_string(), url.to_string())));
}

/// A page has gone somewhere else, or closed: what was under the mouse went with it.
pub fn forget(id: &str) {
    state(|state| {
        if state.over.as_ref().is_some_and(|(page, _)| page == id) {
            state.over = None;
        }
    });
}

/// The link under the mouse, or failing that the one the keyboard is on in the page `id`:
/// `{ url, id }`, or null.
pub fn under(id: &str, answer: impl FnOnce(Value) + 'static) {
    let over = state(|state| state.over.clone()).filter(|(page, _)| crate::window::mouse_target() == Some(Target::Page(page.clone())));
    if let Some((page, url)) = over {
        return answer(json!({ "url": url, "id": page }));
    }
    let Some(page) = web::web(id) else { return answer(Value::Null) };
    let id = id.to_string();
    web::ask(&page, "window.__driftFocused?.() ?? ''", move |url| {
        answer(match url.as_str() {
            Some(url) if !url.is_empty() => json!({ "url": url, "id": id }),
            _ => Value::Null,
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_are_told_apart() {
        let same = |a: &str, b: &str| site(a) == site(b);
        assert!(same("https://mail.google.com/mail/u/0", "https://www.google.com/search?q=a.b"));
        assert!(same("https://example.com", "http://www.example.com:8080/x"));
        assert!(!same("https://news.bbc.co.uk/", "https://www.gov.co.uk/"));
        assert!(!same("https://one.github.io/", "https://two.github.io/"));
        assert!(!same("http://127.0.0.1:9000/", "http://127.0.0.2:9000/"));
        assert!(same("http://127.0.0.1:9000/a", "http://127.0.0.1:9001/"));
        assert!(!same("http://localhost:1/", "http://127.0.0.1:1/"));
    }

    #[test]
    fn signing_in_stays_in_its_tab() {
        assert!(signs_in("https://accounts.google.com/v3/signin"));
        assert!(signs_in("https://github.com/login/oauth/authorize?client_id=1"));
        assert!(!signs_in("https://example.com/blog/why-login-matters"));
        assert!(!signs_in("https://idaho.gov/"));
    }
}
