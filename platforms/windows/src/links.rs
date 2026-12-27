//! Links that open over the page (Glance) or beside it (split view).
//!
//! A click with the chosen key held never reaches the page. It's kept here while the page is asked
//! what link is under it, and either the link is opened or the click is handed on as if nothing
//! had happened. So no script waits in any page for a click that may never come, and nothing a
//! site does with its own clicks can get in first.
//!
//! With no link under the click, the site may still go somewhere from a script of its own. That
//! is caught as it sets off: a page it goes to, a window it opens, or a page it swaps in itself.
//!
//! The settings can give a site's own use of the key the first say instead. Then the page gets
//! the click, and a listener put there for that one click tells whether the site did anything
//! with it.

use crate::app::{self, Target, app, emit, later};
use crate::util::{key_held, wide};
use crate::view::{flag, text};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webview2_com::ExecuteScriptCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR};

/// What's done with a link.
#[derive(Clone, Copy, PartialEq)]
enum Act {
    Glance,
    Split,
}

/// A mouse message, as the window got it.
type Message = (u32, WPARAM, LPARAM);

/// Where a link was found: the page itself, or a frame inside it.
#[derive(Clone)]
enum Place {
    Page(ICoreWebView2),
    Frame(ICoreWebView2Frame2),
}

#[derive(Default)]
struct Found {
    link: Option<(String, Place)>,
    /// Where the link is in the window, if the page could say.
    spot: Option<RECT>,
    /// How long the page's history was, to tell whether the click made it longer.
    history: i64,
}

enum Press {
    /// The page is being asked what's under the click. What the mouse does meanwhile waits.
    Asking { serial: u32, id: String, act: Act, waiting: Vec<Message> },
    /// There's a link, and it opens when the button comes up.
    Held { id: String, act: Act, url: String, down: POINT, spot: RECT },
}

/// A click the site was given first.
struct Offered {
    id: String,
    act: Act,
    url: String,
    place: Place,
    spot: RECT,
    tries: u32,
}

/// A click that had no link under it: where the site goes next is taken for the link.
struct Armed {
    id: String,
    act: Act,
    at: Instant,
    history: i64,
    spot: RECT,
}

/// An ordinary click in a pinned tab or an essential, and what was under it: if its link leaves
/// the site, that's where the glance comes from.
struct Clicked {
    id: String,
    serial: u32,
    at: Instant,
    spot: RECT,
}

#[derive(Default)]
struct State {
    press: Option<Press>,
    offered: Option<Offered>,
    armed: Option<Armed>,
    clicked: Option<Clicked>,
    serial: u32,
    /// The messages passing now are ones that waited, on their way to the page.
    replaying: bool,
    /// Pinned tabs and essentials: a link that leaves their site opens over them.
    kept: HashSet<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

const ASK_TIMER: usize = 0x4c01;
const OFFER_TIMER: usize = 0x4c02;
/// How long a page that doesn't answer holds a click up.
const ASK_LIMIT: u32 = 400;
/// How long after a click a site's own move still counts as its doing.
const SOON: Duration = Duration::from_millis(900);

fn setting(name: &str, default: &str) -> String {
    app(|app| app.settings.get(name).and_then(Value::as_str).unwrap_or(default).to_string())
}

/// What a click with these keys held asks for.
fn wanted(wparam: WPARAM) -> Option<Act> {
    let (ctrl, shift, alt) = (wparam.0 & 0x8 != 0, wparam.0 & 0x4 != 0, key_held(VK_MENU));
    if !ctrl && !shift && !alt {
        return None;
    }
    let held: Vec<&str> = [(ctrl, "ctrl"), (alt, "alt"), (shift, "shift")].iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect();
    let held = held.join("+");
    if setting("glanceKey", "alt") == held {
        Some(Act::Glance)
    } else if setting("splitKey", "ctrl+alt") == held {
        Some(Act::Split)
    } else {
        None
    }
}

fn site_first() -> bool {
    setting("clickFirst", "drift") == "site"
}

fn is_web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

/// Opens a link that's at `spot` in the window, if that's known.
fn open(act: Act, id: &str, url: &str, spot: Option<RECT>) {
    let name = match act {
        Act::Glance => "glance",
        Act::Split => "split",
    };
    emit(json!({ "e": name, "url": url, "id": id, "at": spot.map(sides) }));
}

/// A place in the window as the interface is told it: its corner and its size.
fn sides(spot: RECT) -> [i32; 4] {
    [spot.left, spot.top, spot.right - spot.left, spot.bottom - spot.top]
}

/// Where a link is taken to be when all that's known is where the mouse was.
fn around(at: POINT) -> RECT {
    RECT { left: at.x - 24, top: at.y - 10, right: at.x + 24, bottom: at.y + 10 }
}

// ---------- Asking a page about its links ----------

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
      if (/^(https?|file):$/.test(url.protocol)) return (linkOf.at = node, url.href);
    } catch {}
    return '';
  }
  return '';
};
// Where the link that was found shows, in the window's pixels from the page's corner. One that
// runs over several lines is the line it was clicked on, and one around a picture is the picture.
const spotOf = (hit, x, y) => {
  const eye = visualViewport, scale = devicePixelRatio * (eye ? eye.scale : 1);
  if (!linkOf.at) return null;
  const lines = [...linkOf.at.getClientRects()].filter((each) => each.width > 1 && each.height > 1);
  const box = x === undefined ? lines[0] : lines.find((each) => x >= each.left && x <= each.right && y >= each.top && y <= each.bottom);
  const { left, top, width, height } = box ?? hit.getBoundingClientRect();
  return [(left - (eye ? eye.offsetLeft : 0)) * scale, (top - (eye ? eye.offsetTop : 0)) * scale, width * scale, height * scale];
};"#;

/// What's at a place in the page, given in the window's pixels.
fn script_at(x: i32, y: i32) -> String {
    format!(
        r#"(() => {{ {LINK_OF}
  const eye = visualViewport, scale = devicePixelRatio * (eye ? eye.scale : 1);
  const x = {x} / scale + (eye ? eye.offsetLeft : 0), y = {y} / scale + (eye ? eye.offsetTop : 0);
  let at = document.elementFromPoint(x, y);
  while (at && at.shadowRoot) {{
    const inner = at.shadowRoot.elementFromPoint(x, y);
    if (!inner || inner === at) break;
    at = inner;
  }}
  const url = linkOf(at), frame = !!at && /^(iframe|frame|object|embed)$/.test(at.localName);
  if (!frame) return {{ url, history: history.length, spot: url ? spotOf(at, x, y) : null }};
  // Where that is inside the frame, and the frame's size, which is all it can know itself by.
  const box = at.getBoundingClientRect(), style = getComputedStyle(at), by = box.width / at.offsetWidth || 1;
  const px = (name) => parseFloat(style[name]) || 0;
  return {{ url, frame, history: history.length, inside: [
    (x - box.left) / by - px('borderLeftWidth') - px('paddingLeft'), (y - box.top) / by - px('borderTopWidth') - px('paddingTop'),
    at.clientWidth - px('paddingLeft') - px('paddingRight'), at.clientHeight - px('paddingTop') - px('paddingBottom')] }};
}})()"#
    )
}

/// What the mouse is over, for a frame. It's drawn a moment behind the mouse, so a frame of the
/// right size also looks at the place the page gave.
fn script_hovered(inside: &Value) -> String {
    let inside = if inside.is_array() { inside.clone() } else { json!([0, 0, -9, -9]) };
    format!(
        r#"(() => {{ {LINK_OF}
  let at = null;
  for (let root = document; root;) {{
    const over = root.querySelectorAll(':hover');
    const last = over[over.length - 1];
    if (!last || last === at) break;
    at = last;
    root = last.shadowRoot;
  }}
  const [x, y, w, h] = {inside};
  if (!at && Math.abs(innerWidth - w) < 2 && Math.abs(innerHeight - h) < 2) {{
    at = document.elementFromPoint(x, y);
    while (at && at.shadowRoot) {{
      const inner = at.shadowRoot.elementFromPoint(x, y);
      if (!inner || inner === at) break;
      at = inner;
    }}
  }}
  return {{ url: linkOf(at) }};
}})()"#
    )
}

/// The link the keyboard is on.
fn script_focused() -> String {
    format!(
        r#"(() => {{ {LINK_OF}
  let at = document.activeElement;
  while (at && at.shadowRoot && at.shadowRoot.activeElement) at = at.shadowRoot.activeElement;
  const url = linkOf(at);
  return {{ url, spot: url ? spotOf(at) : null, frame: !!at && /^(iframe|frame)$/.test(at.localName) }};
}})()"#
    )
}

/// Runs a script somewhere and hands over what it gives back.
fn run(place: &Place, script: &str, then: impl FnOnce(Value) + 'static) {
    let script = wide(script);
    let done = ExecuteScriptCompletedHandler::create(Box::new(move |_, answer| {
        then(serde_json::from_str(&answer).unwrap_or(Value::Null));
        Ok(())
    }));
    // Refused outright, the handler is never called: whoever is waiting has a limit of their own.
    unsafe {
        let _ = match place {
            Place::Page(webview) => webview.ExecuteScript(PCWSTR(script.as_ptr()), &done),
            Place::Frame(frame) => frame.ExecuteScript(PCWSTR(script.as_ptr()), &done),
        };
    }
}

fn link_in(answer: &Value) -> Option<String> {
    answer["url"].as_str().filter(|url| !url.is_empty()).map(str::to_string)
}

/// Where a page said its link is, in the window: what shows of it in the page's own part of it. `by` is
/// how large the page is drawn there.
fn spot_in(answer: &Value, page: RECT, by: f32) -> Option<RECT> {
    let side = |at: usize| answer["spot"][at].as_f64().map(|side| (side * f64::from(by)).round() as i32);
    let (left, top) = (page.left + side(0)?, page.top + side(1)?);
    let spot = RECT { left: left.max(page.left), top: top.max(page.top), right: (left + side(2)?).min(page.right), bottom: (top + side(3)?).min(page.bottom) };
    (spot.right > spot.left && spot.bottom > spot.top).then_some(spot)
}

/// Asks a page for the link at `at` (in the window), or with none, the one the keyboard is on.
fn ask(id: &str, at: Option<POINT>, then: impl FnOnce(Found) + 'static) {
    let page = app(|app| app.views.get(id).map(|view| (view.webview.clone(), view.frames.clone(), view.bounds, app.drawn_at(id), at.map(|at| app.inside(&Target::Page(id.to_string()), at)))));
    let Some((webview, frames, bounds, by, inside)) = page else { return then(Found::default()) };
    let script = inside.map_or_else(script_focused, |inside| script_at(inside.x, inside.y));
    let place = Place::Page(webview);
    run(&place.clone(), &script, move |answer| {
        let history = answer["history"].as_i64().unwrap_or(0);
        if let Some(url) = link_in(&answer) {
            return then(Found { link: Some((url, place)), spot: spot_in(&answer, bounds, by), history });
        }
        let frames: Vec<_> = frames.into_iter().filter(|frame| !flag(|value| unsafe { frame.IsDestroyed(value) })).collect();
        if answer["frame"] != json!(true) || frames.is_empty() {
            return then(Found { link: None, spot: None, history });
        }
        // It's in a frame, and only the frame itself can say what's there. The first with a link
        // answers; the rest are not under the mouse.
        let inside = if at.is_some() { script_hovered(&answer["inside"]) } else { script_focused() };
        let left = Rc::new(std::cell::Cell::new(frames.len()));
        let then = Rc::new(RefCell::new(Some(then)));
        for frame in frames {
            let (left, then, place) = (left.clone(), then.clone(), Place::Frame(frame));
            run(&place.clone(), &inside, move |answer| {
                left.set(left.get() - 1);
                let link = link_in(&answer).map(|url| (url, place));
                if link.is_some() || left.get() == 0 {
                    let first = then.borrow_mut().take();
                    if let Some(then) = first {
                        then(Found { link, spot: None, history });
                    }
                }
            });
        }
    });
}

// ---------- The click ----------

fn point(lparam: LPARAM) -> POINT {
    POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 }
}

/// Whether the messages passing now are ones that waited here, on their way to the page.
pub fn replaying() -> bool {
    state(|state| state.replaying)
}

/// Looks at a mouse message before the page gets it. True if it's dealt with here.
pub fn mouse(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    let down = matches!(message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK);
    let up = message == WM_LBUTTONUP;
    if (!down && !up && message != WM_MOUSEMOVE) || state(|state| state.replaying) {
        return false;
    }
    if down {
        state(|state| {
            state.press = None;
            state.offered = None;
            state.armed = None;
        });
        let Some(act) = wanted(wparam) else {
            note(point(lparam));
            return false;
        };
        let at = point(lparam);
        let page = app(|app| if app.capture.is_some() { None } else { Some(app.at(at.x, at.y)) });
        let Some(Target::Page(id)) = page.filter(|page| matches!(page, Target::Page(id) if !id.starts_with('~'))) else { return false };
        let serial = state(|state| {
            state.serial += 1;
            state.press = Some(Press::Asking { serial: state.serial, id: id.clone(), act, waiting: vec![(message, wparam, lparam)] });
            state.serial
        });
        unsafe {
            SetTimer(Some(hwnd), ASK_TIMER, ASK_LIMIT, Some(no_answer));
        }
        ask(&id, Some(at), move |found| later(move || answered(serial, found)));
        return true;
    }
    let mut opened = None;
    // Let go outside the window, where nobody heard it: the click is off.
    if message == WM_MOUSEMOVE && wparam.0 & 1 == 0 {
        state(|state| if matches!(state.press, Some(Press::Held { .. })) { state.press = None });
    }
    let ours = state(|state| {
        match &mut state.press {
            Some(Press::Asking { waiting, .. }) => {
                waiting.push((message, wparam, lparam));
                return true;
            }
            Some(Press::Held { id, act, url, down, spot }) => {
                if up {
                    // Dragged off the link, it isn't a click.
                    let at = point(lparam);
                    if (at.x - down.x).abs() <= 8 && (at.y - down.y).abs() <= 8 {
                        opened = Some((*act, id.clone(), url.clone(), *spot));
                    }
                    state.press = None;
                }
                return true;
            }
            None => {}
        }
        if up && let Some(armed) = &mut state.armed {
            armed.at = Instant::now();
        }
        if up && let Some(clicked) = &mut state.clicked {
            clicked.at = Instant::now();
        }
        false
    });
    if let Some((act, id, url, spot)) = opened {
        open(act, &id, &url, Some(spot));
    }
    if !ours && up {
        listen(hwnd);
    }
    ours
}

extern "system" fn no_answer(hwnd: HWND, _: u32, timer: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), timer);
    }
    let late = state(|state| if let Some(Press::Asking { serial, .. }) = &state.press { Some(*serial) } else { None });
    if let Some(serial) = late {
        // Asked already, and only the listener is missing: the click goes on without it.
        if state(|state| state.offered.take().is_some()) { pass_on(serial) } else { answered(serial, Found::default()) }
    }
}

/// The page has said what's under the click numbered `serial`.
fn answered(serial: u32, found: Found) {
    let taken = state(|state| match state.press.take() {
        Some(Press::Asking { serial: now, id, act, waiting }) if now == serial => Some((id, act, waiting)),
        other => {
            state.press = other;
            None
        }
    });
    let Some((id, act, waiting)) = taken else { return };
    let site_first = site_first();
    let down = point(waiting[0].2);
    let spot = found.spot.unwrap_or(around(down));
    match found.link {
        Some((url, _)) if !site_first => {
            state(|state| state.press = Some(Press::Held { id, act, url, down, spot }));
            let hwnd = app(|app| app.hwnd);
            for (message, wparam, lparam) in waiting.into_iter().skip(1) {
                mouse(hwnd, message, wparam, lparam);
            }
        }
        Some((url, place)) => {
            // The click still waits while the listener is put in place.
            state(|state| {
                state.press = Some(Press::Asking { serial, id: id.clone(), act, waiting });
                state.offered = Some(Offered { id, act, url, place: place.clone(), spot, tries: 0 });
            });
            run(&place, &offer_script(), move |_| later(move || pass_on(serial)));
        }
        None => {
            state(|state| {
                state.press = Some(Press::Asking { serial, id: id.clone(), act, waiting });
                if !site_first {
                    state.armed = Some(Armed { id, act, at: Instant::now(), history: found.history, spot });
                }
            });
            pass_on(serial);
        }
    }
}

/// Gives the page the click after all, with everything that has waited behind it.
fn pass_on(serial: u32) {
    let hwnd = app(|app| app.hwnd);
    let waiting = state(|state| match state.press.take() {
        Some(Press::Asking { serial: now, waiting, .. }) if now == serial => waiting,
        other => {
            state.press = other;
            Vec::new()
        }
    });
    let up = waiting.iter().any(|(message, ..)| *message == WM_LBUTTONUP);
    state(|state| state.replaying = true);
    for (message, wparam, lparam) in waiting {
        app::on_mouse(hwnd, message, wparam, lparam);
    }
    state(|state| state.replaying = false);
    if up {
        listen(hwnd);
    }
}

/// Remembers what an ordinary click in a pinned tab or an essential was on. The page still gets
/// the click, and is asked meanwhile.
fn note(at: POINT) {
    state(|state| state.clicked = None);
    if state(|state| state.kept.is_empty()) || !leaving() {
        return;
    }
    let Target::Page(id) = app(|app| app.at(at.x, at.y)) else { return };
    if !state(|state| state.kept.contains(&id)) {
        return;
    }
    let serial = state(|state| {
        state.serial += 1;
        state.clicked = Some(Clicked { id: id.clone(), serial: state.serial, at: Instant::now(), spot: around(at) });
        state.serial
    });
    ask(&id, Some(at), move |found| {
        state(|state| {
            if let (Some(clicked), Some(spot)) = (state.clicked.as_mut().filter(|clicked| clicked.serial == serial), found.spot) {
                clicked.spot = spot;
            }
        })
    });
}

/// Where the click was that's taking the page `id` away, if there just was one.
fn clicked(id: &str) -> Option<RECT> {
    state(|state| state.clicked.take()).filter(|clicked| clicked.id == id && clicked.at.elapsed() < SOON).map(|clicked| clicked.spot)
}

// ---------- A click the site was given first ----------

/// The name the listener is kept under, made afresh each run so a page can't say it.
fn word() -> &'static String {
    use std::hash::{BuildHasher, Hasher};
    static WORD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    WORD.get_or_init(|| format!("drift-{}", (0..2).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect::<String>()))
}

/// Waits for one click and sees whether the site answers it. It did if it stopped what the engine
/// would have done. If not, that's stopped here, and Drift opens the link.
fn offer_script() -> String {
    format!(
        r#"((name) => {{
  let said = 'wait';
  const decide = (event) => {{
    if (said !== 'wait') return;
    said = event.defaultPrevented ? 'site' : 'take';
    event.preventDefault();
  }};
  const hear = (event) => {{
    for (const way of ['stopPropagation', 'stopImmediatePropagation']) {{
      const real = event[way];
      event[way] = function () {{ real.call(event); queueMicrotask(() => decide(event)); }};
    }}
    addEventListener('click', decide, {{ once: true }});
  }};
  addEventListener('click', hear, {{ capture: true, once: true }});
  Object.defineProperty(window, name, {{ configurable: true, value: (last) => {{
    if (said !== 'wait' || last) {{
      removeEventListener('click', hear, true);
      removeEventListener('click', decide);
      delete window[name];
    }}
    return said;
  }} }});
}})({})"#,
        json!(word())
    )
}

/// Starts asking what came of it, once the button is up.
fn listen(hwnd: HWND) {
    if state(|state| state.offered.is_some()) {
        unsafe {
            SetTimer(Some(hwnd), OFFER_TIMER, 30, Some(offered));
        }
    }
}

extern "system" fn offered(hwnd: HWND, _: u32, timer: usize, _: u32) {
    let place = state(|state| {
        state.offered.as_mut().map(|offered| {
            offered.tries += 1;
            (offered.place.clone(), offered.tries > 15)
        })
    });
    unsafe {
        let _ = KillTimer(Some(hwnd), timer);
    }
    let Some((place, last)) = place else { return };
    run(&place, &format!("window[{}]?.({last}) ?? ''", json!(word())), move |answer| {
        later(move || match answer.as_str().unwrap_or("") {
            "wait" if !last => listen(app(|app| app.hwnd)),
            said => {
                let taken = state(|state| state.offered.take());
                if let Some(offered) = taken.filter(|_| said == "take") {
                    open(offered.act, &offered.id, &offered.url, Some(offered.spot));
                }
            }
        });
    });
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
    open(armed.act, id, address, Some(armed.spot));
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

/// Whether links that leave a pinned tab's site open over it.
fn leaving() -> bool {
    app(|app| app.settings.get("glanceLeaving").and_then(Value::as_bool).unwrap_or(true))
}

/// Whether a link followed in a pinned tab or an essential leaves the site it's on.
fn leaves(id: &str, address: &str) -> bool {
    if !is_web(address) || !state(|state| state.kept.contains(id)) || !leaving() {
        return false;
    }
    let Some(webview) = crate::view::webview(id) else { return false };
    let from = text(|value| unsafe { webview.Source(value) });
    is_web(&from) && site(&from) != site(address) && !signs_in(address)
}

/// A page is about to go somewhere. True if it opens over the page instead, and mustn't.
pub fn starting(id: &str, arguments: &ICoreWebView2NavigationStartingEventArgs, address: &str) -> bool {
    if !is_web(address) {
        return false;
    }
    unsafe {
        // What a form sends would be lost.
        let mut sends = windows::core::BOOL::default();
        if let Ok(headers) = arguments.RequestHeaders() {
            let _ = headers.Contains(PCWSTR(wide("Content-Type").as_ptr()), &mut sends);
        }
        if sends.as_bool() {
            return false;
        }
        // Back, forward and reload stay where they are.
        if let Ok(arguments) = arguments.cast::<ICoreWebView2NavigationStartingEventArgs3>() {
            let mut kind = COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT;
            if arguments.NavigationKind(&mut kind).is_ok() && kind != COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT {
                return false;
            }
        }
        if caught(id, address) {
            return true;
        }
        if !flag(|value| arguments.IsUserInitiated(value)) || flag(|value| arguments.IsRedirected(value)) || !leaves(id, address) {
            return false;
        }
    }
    open(Act::Glance, id, address, clicked(id));
    true
}

/// A page asks for a new window. True if it opens over the page or beside it instead of in a tab.
/// `plain` is for one asked for with neither Ctrl nor Shift held.
pub fn window(id: &str, arguments: &ICoreWebView2NewWindowRequestedEventArgs, address: &str, by_user: bool, plain: bool) -> bool {
    if caught(id, address) {
        return true;
    }
    // A window asked for at a size of its own is a pop-up the page means to talk to.
    let sized = unsafe { arguments.WindowFeatures() }.is_ok_and(|features| flag(|value| unsafe { features.HasSize(value) }));
    if !by_user || !plain || sized || !leaves(id, address) {
        return false;
    }
    open(Act::Glance, id, address, clicked(id));
    true
}

/// A page has put another in its own place without going anywhere, as many do. If that came of a
/// click meant for Drift, the page is sent back and the link opens where it was asked for.
pub fn swapped(id: &str, webview: &ICoreWebView2) {
    let Some(armed) = armed(id) else { return };
    let (id, page) = (id.to_string(), webview.clone());
    run(&Place::Page(webview.clone()), "history.length", move |length| {
        // Only one more step in its history is a step that can be taken back.
        if armed.history == 0 || length.as_i64() != Some(armed.history + 1) {
            return;
        }
        let address = text(|value| unsafe { page.Source(value) });
        if nowhere(&address) {
            return;
        }
        later(move || {
            unsafe {
                let _ = page.GoBack();
            }
            open(armed.act, &id, &address, Some(armed.spot));
        });
    });
}

// ---------- What the interface asks ----------

/// Which tabs are pinned or essentials.
pub fn keep(ids: HashSet<String>) {
    state(|state| state.kept = ids);
}

/// The link under the mouse, or failing that the one the keyboard is on in the page `id`:
/// `{ url, id, at }`, or null.
pub fn under(id: &str, answer: impl FnOnce(Value) + 'static) {
    let hwnd = app(|app| app.hwnd);
    let mut at = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut at);
        let _ = ScreenToClient(hwnd, &mut at);
    }
    let over = match app(|app| app.at(at.x, at.y)) {
        Target::Page(id) if !id.starts_with('~') => Some(id),
        _ => None,
    };
    let id = id.to_string();
    let focused = move |answer: Box<dyn FnOnce(Value)>| {
        let page = id.clone();
        ask(&id, None, move |found| answer(found.link.map_or(Value::Null, |(url, _)| json!({ "url": url, "id": page, "at": found.spot.map(sides) }))));
    };
    let answer: Box<dyn FnOnce(Value)> = Box::new(answer);
    match over {
        Some(over) => {
            let page = over.clone();
            ask(&over, Some(at), move |found| match found.link {
                Some((url, _)) => answer(json!({ "url": url, "id": page, "at": sides(found.spot.unwrap_or(around(at))) })),
                None => focused(answer),
            });
        }
        None => focused(answer),
    }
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
