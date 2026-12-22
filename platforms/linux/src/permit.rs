//! What websites may use: the camera, the microphone, where somebody is, notifications. The
//! engine asks each time, so what was answered is kept here, in a file, by site. The interface
//! asks the person (see `ui/chrome/linux.js`).

use crate::app::{app, emit};
use crate::{bridge, jars, log, private, secure};
use gtk::prelude::*;
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use webkit::prelude::*;

const MICROPHONE: i64 = 1;
const CAMERA: i64 = 2;
const LOCATION: i64 = 3;
const NOTIFICATIONS: i64 = 4;
const CLIPBOARD: i64 = 6;
const DRM: i64 = 100;
const SHARING: i64 = 101;

/// The names the settings page shows. The numbers up to 12 are the ones Windows has for them.
const NAMES: &[(i64, &str)] = &[(MICROPHONE, "Microphone"), (CAMERA, "Camera"), (LOCATION, "Location"), (NOTIFICATIONS, "Notifications"), (CLIPBOARD, "Clipboard"), (DRM, "Protected media"), (SHARING, "Sign-in from another site")];

fn name(kind: i64) -> &'static str {
    NAMES.iter().find(|(known, _)| *known == kind).map_or("Other", |(_, name)| name)
}

/// A question that's waiting for a person's answer.
struct Asked {
    serial: u32,
    id: String,
    origin: String,
    kinds: Vec<i64>,
    request: webkit::PermissionRequest,
}

#[derive(Default)]
struct State {
    /// By jar, then by site, then by kind: whether it's allowed.
    kept: Option<Map<String, Value>>,
    asked: Vec<Asked>,
    serial: u32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

fn kept<T>(act: impl FnOnce(&mut Map<String, Value>) -> T) -> T {
    state(|state| act(state.kept.get_or_insert_with(|| if private::is() { Map::new() } else { bridge::stored("permissions").as_object().cloned().unwrap_or_default() })))
}

fn write() {
    let all = kept(|kept| Value::Object(kept.clone()));
    bridge::save("permissions", &all);
}

fn answered(jar: &str, origin: &str, kind: i64) -> Option<bool> {
    kept(|kept| kept.get(jar)?.get(origin)?.get(kind.to_string())?.as_bool())
}

fn keep(jar: &str, origin: &str, kind: i64, allowed: bool) {
    kept(|kept| {
        let jar = kept.entry(jar).or_insert_with(|| json!({}));
        let site = &mut jar[origin];
        if !site.is_object() {
            *site = json!({});
        }
        site[kind.to_string()] = json!(allowed);
    });
    write();
}

/// The site a page is on, as `https://example.com`.
fn origin(address: &str) -> Option<String> {
    secure::host_of(address)?;
    let (scheme, rest) = address.split_once("://")?;
    let place = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    Some(format!("{}://{}", scheme.to_ascii_lowercase(), place.to_ascii_lowercase()))
}

/// A page wants to use something. Always answered here, now or once the person has said.
pub fn asked(id: &str, request: &webkit::PermissionRequest) -> bool {
    // Nobody is there to answer for an AI tool's tab. In one of the owner's, a tool's click isn't
    // theirs: what's allowed there without asking isn't then.
    let unasked = request.is::<webkit::PointerLockPermissionRequest>() || request.downcast_ref::<webkit::UserMediaPermissionRequest>().is_some_and(webkit::functions::user_media_permission_is_for_display_device);
    if crate::agents::owns(id) || (unasked && crate::agents::keeps(id, "the mouse or the screen")) {
        request.deny();
        return true;
    }
    // The mouse is given back with Esc, and which screen is shared is asked by the desktop itself.
    if request.is::<webkit::PointerLockPermissionRequest>() {
        request.allow();
        return true;
    }
    let mut kinds = Vec::new();
    if let Some(media) = request.downcast_ref::<webkit::UserMediaPermissionRequest>() {
        if webkit::functions::user_media_permission_is_for_display_device(media) {
            request.allow();
            return true;
        }
        if media.is_for_video_device() {
            kinds.push(CAMERA);
        }
        if media.is_for_audio_device() {
            kinds.push(MICROPHONE);
        }
    } else if request.is::<webkit::GeolocationPermissionRequest>() {
        kinds.push(LOCATION);
    } else if request.is::<webkit::NotificationPermissionRequest>() {
        kinds.push(NOTIFICATIONS);
    } else if request.is::<webkit::ClipboardPermissionRequest>() {
        kinds.push(CLIPBOARD);
    } else if request.is::<webkit::MediaKeySystemPermissionRequest>() {
        kinds.push(DRM);
    } else if request.is::<webkit::WebsiteDataAccessPermissionRequest>() {
        kinds.push(SHARING);
    } else if request.is::<webkit::DeviceInfoPermissionRequest>() {
        // What the microphones are called: told to a site that may use one.
        let address = app(|app| app.views.get(id).map(|view| view.address.clone())).unwrap_or_default();
        let known = origin(&address).is_some_and(|origin| [CAMERA, MICROPHONE].iter().any(|kind| answered(&jars::of(id), &origin, *kind) == Some(true)));
        if known { request.allow() } else { request.deny() }
        return true;
    }
    let address = app(|app| app.views.get(id).map(|view| view.address.clone())).unwrap_or_default();
    let Some(origin) = origin(&address).filter(|_| !kinds.is_empty()) else {
        request.deny();
        return true;
    };
    let jar = jars::of(id);
    let known: Vec<Option<bool>> = kinds.iter().map(|kind| answered(&jar, &origin, *kind)).collect();
    if known.contains(&Some(false)) {
        request.deny();
    } else if known.iter().all(|known| *known == Some(true)) {
        request.allow();
    } else {
        let serial = state(|state| {
            state.serial += 1;
            state.asked.push(Asked { serial: state.serial, id: id.to_string(), origin: origin.clone(), kinds: kinds.clone(), request: request.clone() });
            state.serial
        });
        log!("page {id} asks for {kinds:?}");
        let names: Vec<&str> = kinds.iter().map(|kind| name(*kind)).collect();
        emit(json!({ "e": "ask", "id": id, "serial": serial, "kind": kinds[0], "name": names.join(" and "), "origin": origin }));
    }
    true
}

/// The person has answered: allowed or not, and whether that's to be kept.
pub fn answer(message: &Value) {
    let serial = message.get("serial").and_then(Value::as_u64).unwrap_or(0) as u32;
    let is = |name: &str| message.get(name).and_then(Value::as_bool).unwrap_or(false);
    let Some(asked) = state(|state| state.asked.iter().position(|asked| asked.serial == serial).map(|at| state.asked.remove(at))) else { return };
    if is("keep") {
        let jar = jars::of(&asked.id);
        for kind in &asked.kinds {
            keep(&jar, &asked.origin, *kind, is("allow"));
        }
    }
    if is("allow") { asked.request.allow() } else { asked.request.deny() }
}

/// A page looks up whether it may use something, without asking the person.
pub fn queried(id: &str, query: &webkit::PermissionStateQuery) -> bool {
    let kind = match query.name().as_deref() {
        Some("microphone") => MICROPHONE,
        Some("camera") => CAMERA,
        Some("geolocation") => LOCATION,
        Some("notifications") => NOTIFICATIONS,
        Some("clipboard-read") => CLIPBOARD,
        _ => return false,
    };
    let from = query.security_origin().map(|origin| origin.to_str().to_string()).unwrap_or_default();
    if crate::agents::owns(id) {
        query.finish(webkit::PermissionState::Denied);
        return true;
    }
    query.finish(match answered(&jars::of(id), &from, kind) {
        Some(true) => webkit::PermissionState::Granted,
        Some(false) => webkit::PermissionState::Denied,
        None => webkit::PermissionState::Prompt,
    });
    true
}

/// A page has gone, or gone elsewhere, and what it asked with it.
pub fn closed(id: &str) {
    let gone: Vec<Asked> = state(|state| state.asked.extract_if(.., |asked| asked.id == id).collect());
    for asked in gone {
        asked.request.deny();
        emit(json!({ "e": "ask", "id": id, "serial": asked.serial, "gone": true }));
    }
}

/// What websites have been allowed or refused: `[{ kind, name, origin, allowed }]`.
pub fn list(jar: &str) -> Value {
    let sites = kept(|kept| kept.get(jar).and_then(Value::as_object).cloned()).unwrap_or_default();
    let mut found = Vec::new();
    for (origin, kinds) in &sites {
        for (kind, allowed) in kinds.as_object().into_iter().flatten() {
            let Ok(kind) = kind.parse::<i64>() else { continue };
            found.push(json!({ "kind": kind, "name": name(kind), "origin": origin, "allowed": allowed }));
        }
    }
    Value::Array(found)
}

pub fn reset(jar: &str, origin: &str, kind: i64) -> bool {
    let had = kept(|kept| kept.get_mut(jar).and_then(|jar| jar.get_mut(origin)).and_then(Value::as_object_mut).is_some_and(|site| site.remove(&kind.to_string()).is_some()));
    write();
    had
}

pub fn clear() {
    kept(Map::clear);
    write();
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_site_is_its_origin() {
        assert_eq!(super::origin("https://me@Example.com:8443/a?b").as_deref(), Some("https://example.com:8443"));
        assert_eq!(super::origin("drift://app/pages/x"), None);
        assert_eq!(super::origin("about:blank"), None);
    }
}
