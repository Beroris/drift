//! Links that open over the page (Glance) or beside it (split view), and the rest of what the
//! mouse does before a page hears of it.
//!
//! The engine says which link is under the mouse as it moves, so a click with the chosen key held
//! on a link never reaches the page: the link opens when the button comes up.
//!
//! With no link under the click, the site may still go somewhere from a script of its own. That
//! is caught as it sets off: a page it goes to, a window it opens, or a page it swaps in itself.
//!
//! The settings can give a site's own use of the key the first say instead. Then the page gets
//! the click, and only if it leaves the link to the browser does the link come here.

use crate::app::{self, Press as Down, Target, app, emit, later};
use crate::util::Rect;
use crate::{bridge, view};
use gtk::gdk;
use gtk::gdk::ModifierType;
use gtk::glib;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use webkit::prelude::*;

/// What's done with a link.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Glance,
    Split,
}

/// A link that opens when the button comes up.
struct Held {
    id: String,
    act: Act,
    url: String,
    x: f64,
    y: f64,
}

/// A click the page was given, and whose outcome is taken for the link.
struct Armed {
    id: String,
    act: Act,
    at: Instant,
    /// The link that was under it, when the site was given the first say.
    url: Option<String>,
    /// How many pages lay behind this one.
    history: usize,
}

/// A press on a page that a link may open from.
struct Pressed {
    id: String,
    serial: u32,
    at: Instant,
    spot: Rect,
}

#[derive(Default)]
struct State {
    held: Option<Held>,
    armed: Option<Armed>,
    /// Pinned tabs and essentials: a link that leaves their site opens over them.
    kept: HashSet<String>,
    /// Where on the stage the link that was last pressed shows, and in which page.
    pressed: Option<Pressed>,
    serial: u32,
    /// How far a wheel or two fingers have turned with Ctrl held, towards the next zoom step.
    turned: f64,
    /// When something last scrolled, and whether it was a mouse's wheel.
    wheel: Option<(Instant, bool)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// How long after a click a site's own move still counts as its doing.
const SOON: Duration = Duration::from_millis(900);

fn setting(name: &str, default: &str) -> String {
    app(|app| app.settings.get(name).and_then(Value::as_str).unwrap_or(default).to_string())
}

/// What a click with these keys held asks for.
fn wanted(held: ModifierType) -> Option<Act> {
    let held: Vec<&str> = [(ModifierType::CONTROL_MASK, "ctrl"), (ModifierType::ALT_MASK, "alt"), (ModifierType::SHIFT_MASK, "shift")].iter().filter(|(key, _)| held.contains(*key)).map(|(_, name)| *name).collect();
    if held.is_empty() {
        return None;
    }
    let held = held.join("+");
    if setting("glanceKey", "alt") == held {
        Some(Act::Glance)
    } else if setting("splitKey", "ctrl+alt") == held {
        Some(Act::Split)
    } else {
        None
    }
}

pub fn is_web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

/// Opens a link, and says where in the window it is if it was just pressed.
fn open(act: Act, id: &str, url: &str) {
    let name = match act {
        Act::Glance => "glance",
        Act::Split => "split",
    };
    let spot = state(|state| state.pressed.take()).filter(|pressed| pressed.id == id && pressed.at.elapsed() < SOON + SOON).map(|pressed| pressed.spot);
    emit(json!({ "e": name, "url": url, "id": id, "at": spot.map(sides) }));
}

/// A place on the stage as the interface has it: in the screen's pixels.
fn sides(spot: Rect) -> [f64; 4] {
    let scale = app(|app| app.scale);
    [spot.x, spot.y, spot.w, spot.h].map(|side| (side * scale).round())
}

/// Where a link is taken to be when all that's known is where the mouse was.
fn around(x: f64, y: f64) -> Rect {
    Rect { x: x - 24.0, y: y - 10.0, w: 48.0, h: 20.0 }
}

/// Finds where on the stage the link at a place in a page shows, or without a place, the one the
/// keyboard is on.
fn spot_of(id: &str, at: Option<(f64, f64)>, then: impl FnOnce(Option<Rect>) + 'static) {
    let Some((sheet, spot)) = app::sheet(id).and_then(|sheet| sheet.spot().map(|spot| (sheet, spot))) else { return then(None) };
    // One on a card in the brain view is drawn smaller too.
    let zoom = sheet.zoom_level() * spot.scale();
    let place = at.map_or("null".to_string(), |(x, y)| json!([(x - spot.rect.x) / zoom, (y - spot.rect.y) / zoom]).to_string());
    view::run(&sheet, &format!("(({SPOT_OF})({place}))"), Some(view::WORLD), move |found| {
        let side = |at: usize| found.get(at).and_then(Value::as_f64).map(|side| side * zoom);
        then(side(0).zip(side(1)).zip(side(2).zip(side(3))).map(|((x, y), (w, h))| Rect { x: spot.rect.x + x, y: spot.rect.y + y, w, h }))
    });
}

/// Remembers where a press on a page was, in case a link opens because of it.
fn note(id: &str, x: f64, y: f64) {
    let serial = state(|state| {
        state.serial += 1;
        state.pressed = Some(Pressed { id: id.to_string(), serial: state.serial, at: Instant::now(), spot: around(x, y) });
        state.serial
    });
    spot_of(id, Some((x, y)), move |spot| {
        state(|state| {
            if let (Some(pressed), Some(spot)) = (state.pressed.as_mut().filter(|pressed| pressed.serial == serial), spot) {
                pressed.spot = spot;
            }
        })
    });
}

/// The press that was under way is somebody else's after all.
pub fn dropped() {
    state(|state| (state.held, state.armed, state.pressed) = (None, None, None));
}

/// How many pages lie behind the one a tab is showing.
fn behind(id: &str) -> usize {
    app::sheet(id).and_then(|sheet| sheet.back_forward_list()).map_or(0, |list| list.back_list().len())
}

// ---------- The mouse ----------

/// Looks at what the mouse does in a window before anything in it hears.
pub fn saw(window: &gtk::Window, event: &gdk::Event) -> glib::Propagation {
    let on = event.event_type();
    crate::keys::USED.set(Some(Instant::now()));
    match on {
        gdk::EventType::MotionNotify | gdk::EventType::EnterNotify if app(|app| app.window.as_ref() == Some(window)) => {
            let at = app::place(window, event);
            app(|app| app.mouse = at);
        }
        gdk::EventType::LeaveNotify => app(|app| app.mouse = None),
        gdk::EventType::TouchBegin => {
            let on = if app(|app| app.window.as_ref() == Some(window)) { app::place(window, event).map(|(x, y)| app(|app| app.at(x, y))) } else { crate::mini::page_in(window).map(Target::Page) };
            if let Some(Target::Page(id)) = on {
                crate::agents::touched(&id);
            }
        }
        _ => {}
    }
    match on {
        gdk::EventType::ButtonPress => {
            let Some((x, y)) = app::place(window, event) else { return glib::Propagation::Proceed };
            let button = event.downcast_ref::<gdk::ButtonEvent>().map_or(0, |event| event.button());
            if let (Some(device), Some((sx, sy))) = (event.device(), event.position()) {
                app(|app| app.press = Some(Down { device, button, x: sx, y: sy, time: event.time(), event: event.clone(), at: (x, y) }));
            }
            dropped();
            crate::grab::let_go();
            // What has a window of its own is never under anything.
            if app(|app| app.window.as_ref() != Some(window)) {
                if let Some(id) = crate::mini::page_in(window) {
                    crate::agents::touched(&id);
                }
                return glib::Propagation::Proceed;
            }
            let Target::Page(id) = app(|app| app.at(x, y)) else { return glib::Propagation::Proceed };
            crate::agents::touched(&id);
            if matches!(button, 8 | 9) {
                let command = json!({ "c": if button == 8 { "view.back" } else { "view.forward" }, "id": id });
                later(move || bridge::command(&Target::Ui, command));
                return glib::Propagation::Stop;
            }
            let held = event.modifier_state() & (ModifierType::CONTROL_MASK | ModifierType::ALT_MASK | ModifierType::SHIFT_MASK | ModifierType::SUPER_MASK);
            if button == 1 {
                crate::grab::pressed(window, &id, (x, y), held == ModifierType::ALT_MASK, held.is_empty());
            }
            let act = (button == 1).then_some(held).and_then(wanted);
            if act.is_some() || button == 1 && state(|state| state.kept.contains(&id)) {
                note(&id, x, y);
            }
            let Some(act) = act else { return glib::Propagation::Proceed };
            let link = app(|app| app.views.get(&id).map(|view| view.link.clone())).filter(|link| is_web(link) && !nowhere(link));
            let first = setting("clickFirst", "drift") == "site";
            if let Some(url) = link.clone().filter(|_| !first) {
                state(|state| state.held = Some(Held { id: id.clone(), act, url, x, y }));
                app::focus(Target::Page(id));
                return glib::Propagation::Stop;
            }
            if link.is_some() || !first {
                let history = behind(&id);
                state(|state| state.armed = Some(Armed { id, act, at: Instant::now(), url: link, history }));
            }
            glib::Propagation::Proceed
        }
        gdk::EventType::ButtonRelease => {
            crate::grab::let_go();
            let held = state(|state| {
                if let Some(armed) = &mut state.armed {
                    armed.at = Instant::now();
                }
                state.held.take()
            });
            let Some(held) = held else { return glib::Propagation::Proceed };
            // Dragged off the link, it isn't a click.
            if app::place(window, event).is_some_and(|(x, y)| (x - held.x).abs() <= 8.0 && (y - held.y).abs() <= 8.0) {
                open(held.act, &held.id, &held.url);
            }
            glib::Propagation::Stop
        }
        gdk::EventType::MotionNotify if app::place(window, event).is_some_and(|at| crate::grab::moved(window, at)) => glib::Propagation::Stop,
        gdk::EventType::MotionNotify if state(|state| state.held.is_some()) => glib::Propagation::Stop,
        gdk::EventType::Scroll => {
            let Some(scroll) = event.downcast_ref::<gdk::ScrollEvent>() else { return glib::Propagation::Proceed };
            let Target::Page(id) = beneath(window) else {
                tell_wheel(event);
                return glib::Propagation::Proceed;
            };
            if !event.modifier_state().contains(ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            // Over a page on a card, it zooms the canvas the card is on.
            if on_card(&id) {
                tell_wheel(event);
                turn_canvas(scroll);
                return glib::Propagation::Stop;
            }
            let by = match scroll.direction() {
                gdk::ScrollDirection::Up => -1.0,
                gdk::ScrollDirection::Down => 1.0,
                gdk::ScrollDirection::Smooth => scroll.deltas().1 * if scroll.unit() == gdk::ScrollUnit::Surface { 0.02 } else { 1.0 },
                _ => 0.0,
            };
            let steps = state(|state| {
                state.turned += by;
                let steps = state.turned.trunc();
                state.turned -= steps;
                steps as i32
            });
            if steps != 0 {
                view::zoom_step(&id, -steps.signum());
            }
            glib::Propagation::Stop
        }
        gdk::EventType::TouchpadPinch if matches!(beneath(window), Target::Page(id) if !on_card(&id)) => glib::Propagation::Proceed,
        gdk::EventType::TouchpadPinch => {
            if let Some(pinch) = event.downcast_ref::<gdk::TouchpadEvent>() {
                pinched(pinch);
            }
            // The interface keeps its size.
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    }
}

/// What's under the mouse. A turn of the wheel doesn't say where it was, so it's where the mouse was
/// last seen.
fn beneath(window: &gtk::Window) -> Target {
    if app(|app| app.window.as_ref() == Some(window)) { app(|app| app.mouse.map_or(Target::Ui, |(x, y)| app.at(x, y))) } else { crate::mini::page_in(window).map_or(Target::Ui, Target::Page) }
}

/// Whether a page is the one being used on its card in the brain view.
fn on_card(id: &str) -> bool {
    app(|app| app.overlay && app.using.as_deref() == Some(id))
}

/// Gives the interface a turn of the wheel with Ctrl held that was made over a page, as WebKit would
/// have if it had been made over the interface.
fn turn_canvas(scroll: &gdk::ScrollEvent) {
    let Some((ui, (x, y))) = app(|app| app.ui.as_ref().map(|ui| ui.sheet.clone()).zip(app.mouse)) else { return };
    let clicks = match scroll.direction() {
        gdk::ScrollDirection::Up => -1.0,
        gdk::ScrollDirection::Down => 1.0,
        gdk::ScrollDirection::Smooth => scroll.deltas().1 * if scroll.unit() == gdk::ScrollUnit::Surface { 0.025 } else { 1.0 },
        _ => 0.0,
    };
    if clicks == 0.0 {
        return;
    }
    let about = json!({ "bubbles": true, "cancelable": true, "ctrlKey": true, "clientX": x, "clientY": y, "deltaY": clicks * 40.0 });
    view::run(&ui, &format!("document.elementFromPoint({x}, {y})?.dispatchEvent(Object.defineProperty(new WheelEvent('wheel', {about}), 'wheelDeltaY', {{ value: {} }})), 0", clicks * -120.0), None, |_| {});
}

/// WebKit doesn't tell a page whether a mouse's wheel or a touchpad is turning, so the interface is
/// told as each run of turns starts, ahead of the turn itself. X11 doesn't say either, and there the
/// interface judges by how the turns look.
fn tell_wheel(event: &gdk::Event) {
    /// Turns closer together than this are one run.
    const RUN: Duration = Duration::from_millis(250);
    let Some(device) = event.device().filter(|device| device.display().backend().is_wayland()) else { return };
    let mouse = device.source() == gdk::InputSource::Mouse;
    let last = state(|state| state.wheel.replace((Instant::now(), mouse)));
    if last.is_none_or(|(at, was)| was != mouse || at.elapsed() > RUN) {
        // `parts`: a wheel that turns by less than a click says how much less.
        emit(json!({ "e": "wheel", "mouse": mouse, "parts": true }));
    }
}

/// Fingers pinch over the interface. WebKit for GTK would only make all of it larger, so the
/// interface is told as WebKit on a Mac tells a page.
fn pinched(pinch: &gdk::TouchpadEvent) {
    let name = match pinch.gesture_phase() {
        gdk::TouchpadGesturePhase::Begin => "gesturestart",
        gdk::TouchpadGesturePhase::Update => "gesturechange",
        _ => return,
    };
    let Some((ui, (x, y))) = app(|app| app.ui.as_ref().map(|ui| ui.sheet.clone()).zip(app.mouse)) else { return };
    let about = json!({ "scale": pinch.pinch_scale(), "clientX": x, "clientY": y });
    view::run(&ui, &format!("document.elementFromPoint({x}, {y})?.dispatchEvent(Object.assign(new Event('{name}', {{ bubbles: true, cancelable: true }}), {about})), 0"), None, |_| {});
}

// ---------- Where a page goes ----------

fn armed(id: &str) -> Option<Armed> {
    state(|state| if state.armed.as_ref().is_some_and(|armed| armed.id == id && armed.at.elapsed() < SOON) { state.armed.take() } else { None })
}

/// Whether an address is only the page itself again: `#` is a link that's there to run a script.
fn nowhere(address: &str) -> bool {
    address.ends_with('#')
}

/// Takes where a site is going for the link that was clicked, if it was just clicked.
fn caught(id: &str, address: &str) -> bool {
    if !is_web(address) || nowhere(address) {
        return false;
    }
    let Some(armed) = armed(id) else { return false };
    if armed.url.as_ref().is_some_and(|url| url != address) {
        return false;
    }
    open(armed.act, id, address);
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

/// Whether a link followed in a pinned tab or an essential leaves the site it's on.
fn leaves(id: &str, address: &str) -> bool {
    if !is_web(address) || !state(|state| state.kept.contains(id)) || !app(|app| app.settings.get("glanceLeaving").and_then(Value::as_bool).unwrap_or(true)) {
        return false;
    }
    let from = app(|app| app.views.get(id).map(|view| view.address.clone())).unwrap_or_default();
    is_web(&from) && site(&from) != site(address) && !signs_in(address)
}

/// A page is about to go somewhere. True if it opens over the page instead, and mustn't.
pub fn starting(id: &str, action: &webkit::NavigationAction, address: &str) -> bool {
    use webkit::NavigationType::{FormResubmitted, FormSubmitted, BackForward, Reload, LinkClicked};
    // What a form sends would be lost, and back, forward and reload stay where they are.
    let kind = action.navigation_type();
    if !is_web(address) || matches!(kind, FormSubmitted | FormResubmitted | BackForward | Reload) || action.is_redirect() || !action.is_user_gesture() {
        return false;
    }
    if caught(id, address) {
        return true;
    }
    if kind != LinkClicked || !leaves(id, address) {
        return false;
    }
    open(Act::Glance, id, address);
    true
}

/// A page asks for a new window. True if it opens over the page or beside it instead of in a tab.
/// `plain` is for one asked for with neither Ctrl nor Shift held.
pub fn window(id: &str, address: &str, by_user: bool, plain: bool) -> bool {
    if caught(id, address) {
        return true;
    }
    if !by_user || !plain || !leaves(id, address) {
        return false;
    }
    open(Act::Glance, id, address);
    true
}

/// A page has put another in its own place without going anywhere, as many do. If that came of a
/// click meant for Drift, the page is sent back and the link opens where it was asked for.
pub fn swapped(id: &str, address: &str) {
    let Some(armed) = armed(id) else { return };
    // Only one more step in its history is a step that can be taken back.
    if nowhere(address) || armed.url.as_ref().is_some_and(|url| url != address) || behind(id) != armed.history + 1 {
        return;
    }
    let (id, address) = (id.to_string(), address.to_string());
    later(move || {
        if let Some(sheet) = app::sheet(&id) {
            sheet.go_back();
        }
        open(armed.act, &id, &address);
    });
}

// ---------- What the interface asks ----------

/// Which tabs are pinned or essentials.
pub fn keep(ids: HashSet<String>) {
    state(|state| state.kept = ids);
}

/// Finds the link an element belongs to, through any shadow roots it's inside. One that stays
/// where it is (`#`, or a script) isn't a link anyone could open elsewhere.
const LINK_OF: &str = r#"const linkOf = (node) => {
  for (; node; node = node.assignedSlot || node.parentNode || node.host) {
    const name = node.localName;
    if (name !== 'a' && name !== 'area') continue;
    const said = node.getAttribute('href') ?? node.getAttributeNS('http://www.w3.org/1999/xlink', 'href');
    if (said === null || /^\s*(#!?)?\s*$/.test(said)) continue;
    try {
      const url = new URL(said, node.baseURI);
      if (/^(https?|file):$/.test(url.protocol)) return url.href;
    } catch {}
    return '';
  }
  return '';
};"#;

/// Where the link at a place in the page shows, or the one the keyboard is on, from the page's
/// corner. One that runs over a few lines shows on the one that was pressed.
const SPOT_OF: &str = r#"(place) => {
  const eye = visualViewport;
  const [x, y] = place ? [place[0] / eye.scale + eye.offsetLeft, place[1] / eye.scale + eye.offsetTop] : [];
  let hit = place ? document.elementFromPoint(x, y) : document.activeElement;
  while (hit?.shadowRoot) {
    const inner = place ? hit.shadowRoot.elementFromPoint(x, y) : hit.shadowRoot.activeElement;
    if (!inner || inner === hit) break;
    hit = inner;
  }
  let link = hit;
  while (link && !/^(a|area)$/.test(link.localName)) link = link.assignedSlot || link.parentNode || link.host;
  if (!link) return null;
  const lines = [...link.getClientRects()].filter((each) => each.width > 1 && each.height > 1);
  const box = place ? lines.find((each) => x >= each.left && x <= each.right && y >= each.top && y <= each.bottom) : lines[0];
  const { left, top, width, height } = box ?? hit.getBoundingClientRect();
  return [(left - eye.offsetLeft) * eye.scale, (top - eye.offsetTop) * eye.scale, width * eye.scale, height * eye.scale];
}"#;

/// The link the keyboard is on.
fn script_focused() -> String {
    format!(
        r#"(() => {{ {LINK_OF}
  let at = document.activeElement;
  while (at && at.shadowRoot && at.shadowRoot.activeElement) at = at.shadowRoot.activeElement;
  return linkOf(at);
}})()"#
    )
}

/// The link under the mouse, or failing that the one the keyboard is on in the page `id`:
/// `{ url, id, at }`, or null. `at` is where it shows in the window.
pub fn under(id: &str, answer: impl FnOnce(Value) + 'static) {
    let mouse = app(|app| app.mouse);
    let over = mouse.and_then(|(x, y)| match app(|app| app.at(x, y)) {
        Target::Page(id) => app(|app| app.views.get(&id).map(|view| (id.clone(), view.link.clone()))),
        _ => None,
    });
    if let Some((id, link)) = over.filter(|(_, link)| is_web(link) && !nowhere(link)) {
        let (x, y) = mouse.unwrap_or_default();
        let page = id.clone();
        return spot_of(&page, mouse, move |spot| answer(json!({ "url": link, "id": id, "at": sides(spot.unwrap_or(around(x, y))) })));
    }
    let Some(sheet) = app::sheet(id) else { return answer(Value::Null) };
    let id = id.to_string();
    view::run(&sheet, &script_focused(), Some(view::WORLD), move |found| match found.as_str().filter(|url| !url.is_empty()) {
        Some(url) => {
            let (url, page) = (url.to_string(), id.clone());
            spot_of(&page, None, move |spot| answer(json!({ "url": url, "id": id, "at": spot.map(sides) })));
        }
        None => answer(Value::Null),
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
