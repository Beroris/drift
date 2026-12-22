//! Sign-ins kept apart. A workspace can have cookies and site storage of its own, in a jar with a
//! folder of its own. The jar without a name is the one everything else shares.

use crate::app::{self, app};
use crate::{log, private, util, view};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Default)]
struct State {
    /// The jars that have been opened, by name.
    open: HashMap<String, webkit::NetworkSession>,
    /// Which jar each page is in, when it isn't the shared one.
    pages: HashMap<String, String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// A name that can't lead out of the jars' folder.
fn valid(jar: &str) -> bool {
    jar.strip_prefix("space-").is_some_and(|rest| (1..=40).contains(&rest.len()) && rest.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()))
}

/// Says which jar a page that's about to be made belongs in.
pub fn put(id: &str, jar: &str) {
    if valid(jar) {
        state(|state| state.pages.insert(id.to_string(), jar.to_string()));
    }
}

/// The jar a page is in: empty for the shared one.
pub fn of(id: &str) -> String {
    state(|state| state.pages.get(id).cloned()).unwrap_or_default()
}

/// A page has been closed.
pub fn left(id: &str) {
    state(|state| state.pages.remove(id));
}

fn folders() -> PathBuf {
    util::profile_dir().join("jars")
}

/// The engine's side of a jar, opened if it wasn't yet.
pub fn session(jar: &str) -> webkit::NetworkSession {
    if let Some(session) = state(|state| state.open.get(jar).cloned()) {
        return session;
    }
    let session = if private::is() {
        // Kept in memory, and gone with the window.
        webkit::NetworkSession::new_ephemeral()
    } else {
        let (data, cache) = if jar.is_empty() { (util::profile_dir(), util::cache_dir().join("web")) } else { (folders().join(jar), util::cache_dir().join("jars").join(jar)) };
        let session = webkit::NetworkSession::new(data.to_str(), cache.to_str());
        if let Some(cookies) = session.cookie_manager() {
            cookies.set_persistent_storage(&data.join("cookies.sqlite").to_string_lossy(), webkit::CookiePersistentStorage::Sqlite);
        }
        session
    };
    if let Some(data) = session.website_data_manager() {
        data.set_favicons_enabled(true);
        // A page only says it has an icon if WebKit could draw it, and it can't draw an SVG.
        if let Some(icons) = data.favicon_database() {
            let jar = jar.to_string();
            icons.connect_favicon_changed(move |_, page, _| crate::view::icon_came(&jar, page));
        }
    }
    // Signing in to a site is remembered by what the site leaves, not by a list of passwords.
    session.set_persistent_credential_storage_enabled(false);
    dress(&session);
    session.connect_download_started(|_, download| crate::downloads::begun(download));
    state(|state| state.open.insert(jar.to_string(), session.clone()));
    session
}

/// Sets a jar up the way the settings say.
fn dress(session: &webkit::NetworkSession) {
    let tracking = app(|app| app.settings.get("tracking").and_then(Value::as_str).unwrap_or("balanced").to_string());
    // With its own tracking prevention on, WebKit ignores being told to refuse other sites' cookies.
    session.set_itp_enabled(tracking != "none" && tracking != "strict");
    if let Some(cookies) = session.cookie_manager() {
        cookies.set_accept_policy(match tracking.as_str() {
            "strict" => webkit::CookieAcceptPolicy::NoThirdParty,
            _ => webkit::CookieAcceptPolicy::Always,
        });
    }
}

/// The settings have changed: every open jar follows.
pub fn apply() {
    let open: Vec<_> = state(|state| state.open.values().cloned().collect());
    for session in open {
        dress(&session);
    }
}

/// Every jar there is, open or not, the shared one first.
fn known() -> Vec<String> {
    let mut all: Vec<String> = state(|state| state.open.keys().cloned().collect());
    if !private::is() {
        all.extend(std::fs::read_dir(folders()).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok()).filter(|name| valid(name)));
    }
    all.push(String::new());
    all.sort();
    all.dedup();
    all
}

/// Clears `types` of what sites have kept in every jar, from the last `since` seconds, or all of
/// it for 0. Then says whether it all went well. `shared` leaves the shared jar out when false.
pub fn clear(types: webkit::WebsiteDataTypes, since: f64, shared: bool, done: impl FnOnce(bool) + 'static) {
    let jars: Vec<String> = known().into_iter().filter(|jar| shared || !jar.is_empty()).collect();
    if jars.is_empty() {
        return done(true);
    }
    let left = Rc::new(RefCell::new((jars.len(), true, Some(done))));
    let span = gtk::glib::TimeSpan::from_microseconds((since.max(0.0) * 1e6) as i64);
    for jar in jars {
        let Some(data) = session(&jar).website_data_manager() else { continue };
        let left = app::Parcel::new(left.clone());
        data.clear(types, span, gtk::gio::Cancellable::NONE, move |result| {
            if let Err(error) = &result {
                log!("clearing failed: {error}");
            }
            let left = left.into_inner();
            let finished = {
                let mut left = left.borrow_mut();
                left.0 -= 1;
                left.1 &= result.is_ok();
                if left.0 == 0 { left.2.take().map(|done| (done, left.1)) } else { None }
            };
            if let Some((done, all)) = finished {
                done(all);
            }
        });
    }
}

/// Clears `types` of every site but `sites` and the parts of them, in every jar.
pub fn clear_except(types: webkit::WebsiteDataTypes, sites: Rc<Vec<String>>, done: impl FnOnce(bool) + 'static) {
    let mut left = known();
    let Some(jar) = left.pop() else { return done(true) };
    one(jar, left, types, sites, true, Box::new(done));

    fn one(jar: String, mut rest: Vec<String>, types: webkit::WebsiteDataTypes, sites: Rc<Vec<String>>, so_far: bool, done: Box<dyn FnOnce(bool)>) {
        let next = move |ok: bool, sites: Rc<Vec<String>>| match rest.pop() {
            Some(jar) => one(jar, rest, types, sites, so_far && ok, done),
            None => done(so_far && ok),
        };
        let Some(data) = session(&jar).website_data_manager() else { return next(false, sites) };
        let held = app::Parcel::new((data.clone(), next, sites));
        data.fetch(types, gtk::gio::Cancellable::NONE, move |found| {
            let (data, next, sites) = held.into_inner();
            let Ok(found) = found else { return next(false, sites) };
            let going: Vec<webkit::WebsiteData> = found.into_iter().filter(|each| !each.name().is_some_and(|name| kept(&name, &sites))).collect();
            if going.is_empty() {
                return next(true, sites);
            }
            let held = app::Parcel::new((next, sites));
            data.remove(types, &going.iter().collect::<Vec<_>>(), gtk::gio::Cancellable::NONE, move |result| {
                let (next, sites) = held.into_inner();
                next(result.is_ok(), sites);
            });
        });
    }
}

/// Whether what's kept under `name` belongs to one of `sites`. The engine files it by the whole
/// site, so keeping a part of one, such as mail.example.com, keeps the rest of it too.
fn kept(name: &str, sites: &[String]) -> bool {
    let name = name.to_ascii_lowercase();
    let inside = |part: &str, whole: &str| part == whole || part.strip_suffix(whole).is_some_and(|rest| rest.ends_with('.'));
    sites.iter().any(|site| inside(&name, site) || inside(site, &name))
}

/// Forgets the icons of the sites that have been visited.
pub fn forget_icons() {
    for jar in known() {
        if let Some(icons) = session(&jar).website_data_manager().and_then(|data| data.favicon_database()) {
            icons.clear();
        }
    }
}

/// Deletes a jar and everything in it, for a workspace that's been deleted.
pub fn remove(jar: String, answer: impl FnOnce(Value) + 'static) {
    if !valid(&jar) {
        return answer(json!(false));
    }
    let pages: Vec<String> = state(|state| state.pages.iter().filter(|(_, in_it)| **in_it == jar).map(|(id, _)| id.clone()).collect());
    for id in pages {
        view::close(&id);
        app::emit(json!({ "e": "closed", "id": id }));
    }
    let session = session(&jar);
    let Some(data) = session.website_data_manager() else { return answer(json!(false)) };
    let answer = app::Parcel::new(answer);
    // Emptied through the engine first: it may still be writing there for a moment.
    data.clear(webkit::WebsiteDataTypes::ALL, gtk::glib::TimeSpan::from_microseconds(0), gtk::gio::Cancellable::NONE, move |_| {
        let answer = answer.into_inner();
        drop(state(|state| state.open.remove(&jar)));
        app::after(600, move || {
            let gone = [folders().join(&jar), util::cache_dir().join("jars").join(&jar)].iter().all(|folder| private::is() || !folder.exists() || std::fs::remove_dir_all(folder).is_ok());
            answer(json!(gone));
        });
    });
    drop(session);
}

#[cfg(test)]
mod tests {
    #[test]
    fn sites_to_keep_are_kept_whole() {
        let sites = ["example.com".to_string(), "mail.other.org".to_string()];
        assert!(super::kept("example.com", &sites) && super::kept("www.example.com", &sites) && super::kept("other.org", &sites));
        assert!(!super::kept("myexample.com", &sites) && !super::kept("com.example", &sites));
    }

    #[test]
    fn a_jar_stays_in_its_folder() {
        assert!(super::valid("space-a1b2"));
        assert!(!super::valid("space-") && !super::valid("space-../x") && !super::valid("default") && !super::valid("space-A"));
    }
}
