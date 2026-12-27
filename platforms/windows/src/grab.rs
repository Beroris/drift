//! Moving the window by a page.
//!
//! A drag that starts on a page with Alt held, or in the top part of the window, moves the window
//! as its title bar would. The press is kept here until it's known which it is. Let go where it
//! went down, it was a click, and the page gets it with everything that waited behind it.
//!
//! In the top part a page has things of its own to drag: a scroll bar, a field, a slider. So the
//! page is asked what's under the press first, and those go to it at once.

use crate::app::{self, Target, app, client, later};
use crate::util::{key_held, wide};
use serde_json::Value;
use std::cell::RefCell;
use webview2_com::ExecuteScriptCompletedHandler;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, SetCapture, VK_LBUTTON, VK_MENU, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

/// A mouse message, as the window got it.
type Message = (u32, WPARAM, LPARAM);

struct Press {
    serial: u32,
    /// Where it went down, in the window.
    down: POINT,
    /// Nothing of the page's is under it, so a drag is the window's.
    free: bool,
    waiting: Vec<Message>,
}

#[derive(Default)]
struct State {
    press: Option<Press>,
    serial: u32,
    /// The messages passing now are ones that waited, on their way to the page.
    replaying: bool,
    /// The window was taken, and the rest of that drag is nobody's.
    taken: bool,
    /// For tests: Alt is taken to be held or not, whatever the keyboard says.
    alt: Option<bool>,
    /// For tests: what became of the last presses.
    said: Vec<&'static str>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

const ASK_TIMER: usize = 0x4c03;
/// How long a page that doesn't answer holds a press up.
const ASK_LIMIT: u32 = 250;
/// The most of the window's height that's the top part, at 96 dots to the inch.
const TOP_MOST: i32 = 120;

const MK_LBUTTON: usize = 0x01;
const MK_SHIFT: usize = 0x04;
const MK_CONTROL: usize = 0x08;
/// The right and middle buttons and the two extra ones.
const MK_OTHERS: usize = 0x02 | 0x10 | 0x20 | 0x40;

fn setting(name: &str) -> bool {
    app(|app| app.settings.get(name).and_then(Value::as_bool).unwrap_or(true))
}

fn point(lparam: LPARAM) -> POINT {
    POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 }
}

/// How far down the window its top part goes: a tenth of it, but no more than a title bar or two.
fn top_part(height: i32, dpi: u32) -> i32 {
    (height / 10).min(TOP_MOST * dpi as i32 / 96)
}

/// Whether the mouse has gone far enough from where it went down to be a drag.
fn dragged(down: POINT, at: POINT) -> bool {
    let (x, y) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
    (at.x - down.x).abs() >= x.max(2) || (at.y - down.y).abs() >= y.max(2)
}

/// Whether what's at a place in the page, given in the window's pixels, is the page's own to drag.
fn script_own(x: i32, y: i32) -> String {
    format!(
        r#"(() => {{
  const eye = visualViewport, scale = devicePixelRatio * (eye ? eye.scale : 1);
  const x = {x} / scale + (eye ? eye.offsetLeft : 0), y = {y} / scale + (eye ? eye.offsetTop : 0);
  // A scroll bar: the strip along the far edge of something that scrolls. One drawn over the
  // page takes no room of its own, so it's taken to be as wide as they come.
  const BAR = 16;
  const onBar = (far, room, most, shown, at) => /auto|scroll/.test(shown) && most > room + 1 && at >= far - BAR && at <= far;
  const root = document.scrollingElement || document.documentElement;
  const whole = getComputedStyle(root).overflowY === 'hidden' ? '' : 'auto';
  if (onBar(innerWidth, root.clientHeight, root.scrollHeight, whole, x) || onBar(innerHeight, root.clientWidth, root.scrollWidth, whole, y)) return true;
  let at = document.elementFromPoint(x, y);
  while (at && at.shadowRoot) {{
    const inner = at.shadowRoot.elementFromPoint(x, y);
    if (!inner || inner === at) break;
    at = inner;
  }}
  if (!at) return false;
  // The page says it's dragged or sized.
  if (/^(grab|grabbing|move|all-scroll|crosshair|.+-resize)$/.test(getComputedStyle(at).cursor)) return true;
  for (let node = at; node; node = node.assignedSlot || node.parentNode || node.host) {{
    if (node.nodeType !== 1 || node === root) continue;
    const style = getComputedStyle(node), box = node.getBoundingClientRect();
    if (onBar(box.right - parseFloat(style.borderRightWidth), node.clientHeight, node.scrollHeight, style.overflowY, x)) return true;
    if (onBar(box.bottom - parseFloat(style.borderBottomWidth), node.clientWidth, node.scrollWidth, style.overflowX, y)) return true;
    if (/^(input|textarea|select|option|video|audio|canvas|iframe|frame|embed|object)$/.test(node.localName)) return true;
    if (node.isContentEditable || node.getAttribute('draggable') === 'true') return true;
    if (/^(slider|scrollbar|separator|textbox)$/.test(node.getAttribute('role') || '')) return true;
  }}
  return false;
}})()"#
    )
}

/// Looks at a mouse message before anything else gets it. True if it's kept here.
pub fn mouse(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    if state(|state| state.replaying) || crate::links::replaying() {
        return false;
    }
    if state(|state| std::mem::take(&mut state.taken)) {
        // Windows keeps the mouse to itself while it moves the window. What still gets here is
        // the end of a drag it never began, and the page didn't hear the start of it.
        let rest = message == WM_LBUTTONUP || message == WM_MOUSEMOVE && wparam.0 & MK_LBUTTON != 0;
        state(|state| state.taken = rest && message != WM_LBUTTONUP);
        if rest {
            return true;
        }
    }
    if message == WM_LBUTTONDOWN {
        // One that was never let go, as far as anyone heard.
        state(|state| state.press = None);
        return pressed(hwnd, (message, wparam, lparam));
    }
    if state(|state| state.press.is_none()) {
        return false;
    }
    let at = point(lparam);
    match message {
        WM_MOUSEMOVE if wparam.0 & MK_LBUTTON != 0 => {
            let take = state(|state| {
                let press = state.press.as_mut()?;
                press.waiting.push((message, wparam, lparam));
                (press.free && dragged(press.down, at)).then_some(())
            });
            if take.is_some() {
                take_window(hwnd);
            }
            true
        }
        // Let go somewhere nobody heard it.
        WM_MOUSEMOVE => {
            lost();
            false
        }
        WM_LBUTTONUP => {
            state(|state| state.press.as_mut().map(|press| press.waiting.push((message, wparam, lparam))));
            hand_on(hwnd, "click");
            true
        }
        // Anything else ends it: the page gets what waited, then this.
        _ => {
            hand_on(hwnd, "ended");
            false
        }
    }
}

/// The left button has gone down. True if the press waits here.
fn pressed(hwnd: HWND, message: Message) -> bool {
    let (_, wparam, lparam) = message;
    let at = point(lparam);
    if wparam.0 & (MK_SHIFT | MK_CONTROL | MK_OTHERS) != 0 {
        return false;
    }
    let alt = state(|state| state.alt).unwrap_or_else(|| key_held(VK_MENU));
    // Full screen has nowhere to go, and a window that's held by something else is busy.
    let page = app(|app| if app.capture.is_some() || app.restore.is_some() || app.hwnd != hwnd { None } else { Some(app.at(at.x, at.y)) });
    let Some(Target::Page(id)) = page else { return false };
    // One drawn on a card isn't at the window's top, wherever the card is.
    if app(|app| app.drawn_at(&id) != 1.0) {
        return false;
    }
    let top = !alt && setting("moveTop") && at.y < top_part(client(hwnd).bottom, unsafe { GetDpiForWindow(hwnd) });
    if !(top || alt && setting("moveAlt")) {
        return false;
    }
    let serial = state(|state| {
        state.serial += 1;
        state.press = Some(Press { serial: state.serial, down: at, free: alt, waiting: vec![message] });
        state.serial
    });
    unsafe {
        SetCapture(hwnd);
    }
    if top {
        ask(hwnd, &id, at, serial);
    }
    true
}

/// Asks the page whether what's under the press is its own to drag.
fn ask(hwnd: HWND, id: &str, at: POINT, serial: u32) {
    let page = app(|app| app.views.get(id).map(|view| (view.webview.clone(), view.bounds)));
    let Some((webview, bounds)) = page else { return hand_on(hwnd, "page's") };
    let script = wide(&script_own(at.x - bounds.left, at.y - bounds.top));
    // Anything but a plain no leaves the press with the page.
    let done = ExecuteScriptCompletedHandler::create(Box::new(move |_, answer| {
        let own = answer.trim() != "false";
        later(move || answered(serial, own));
        Ok(())
    }));
    unsafe {
        SetTimer(Some(hwnd), ASK_TIMER, ASK_LIMIT, Some(no_answer));
        let _ = webview.ExecuteScript(PCWSTR(script.as_ptr()), &done);
    }
}

extern "system" fn no_answer(hwnd: HWND, _: u32, timer: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), timer);
    }
    let late = state(|state| state.press.as_ref().filter(|press| !press.free).map(|press| press.serial));
    if let Some(serial) = late {
        answered(serial, true);
    }
}

/// The page has said whether the press numbered `serial` is on something of its own.
fn answered(serial: u32, own: bool) {
    let hwnd = app(|app| app.hwnd);
    let moved = state(|state| {
        let press = state.press.as_mut().filter(|press| press.serial == serial && !press.free)?;
        press.free = !own;
        // The mouse may have gone on while the page was asked.
        Some(press.waiting.last().is_some_and(|last| dragged(press.down, point(last.2))))
    });
    match moved {
        Some(_) if own => hand_on(hwnd, "page's"),
        Some(true) => take_window(hwnd),
        _ => {}
    }
}

/// Gives the page the press after all, with everything that has waited behind it.
fn hand_on(hwnd: HWND, why: &'static str) {
    let Some(press) = state(|state| state.press.take()) else { return };
    say(why);
    state(|state| state.replaying = true);
    for (message, wparam, lparam) in press.waiting {
        app::on_mouse(hwnd, message, wparam, lparam);
    }
    state(|state| state.replaying = false);
}

/// The press was a drag: the window goes with the mouse from here, and the page never hears of it.
fn take_window(hwnd: HWND) {
    let Some(press) = state(|state| state.press.take()) else { return };
    say("window");
    state(|state| state.taken = true);
    let mut at = press.down;
    unsafe {
        let _ = ReleaseCapture();
        // A test's window stays where it is, and behind.
        if crate::util::quiet() {
            return;
        }
        // Let go already, Windows would move the window about until the next click.
        let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        if GetAsyncKeyState(button.0 as i32) >= 0 {
            return;
        }
        // As if the title bar had been pressed where the mouse went down: Windows moves the window
        // itself from there, snapping it to the screen's edges as it does any other.
        let _ = ClientToScreen(hwnd, &mut at);
        let place = ((at.y as u16 as isize) << 16) | (at.x as u16 as isize);
        SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(place)));
    }
}

/// The window has lost the mouse: whatever was kept is off.
pub fn lost() {
    state(|state| state.press = None);
}

fn say(what: &'static str) {
    if crate::util::dev() {
        state(|state| state.said.push(what));
    }
}

/// For tests: takes Alt to be held or not from now on, and says what became of the presses since
/// the last time this was asked.
pub fn tried(alt: Option<bool>) -> Vec<&'static str> {
    state(|state| {
        state.alt = alt;
        std::mem::take(&mut state.said)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_part_is_a_tenth_and_no_more_than_a_title_bar_or_two() {
        assert_eq!(top_part(800, 96), 80);
        assert_eq!(top_part(1400, 96), 120);
        assert_eq!(top_part(1400, 144), 140);
        assert_eq!(top_part(2100, 144), 180);
    }
}
