//! Knowing when nobody can see the window, so nothing is drawn for nobody.
//!
//! The engine stops drawing a page it's told is out of sight, and tells the page so. In a browser
//! of its own it works that out for itself; hosted in Drift's window it has to be told. So Drift
//! works it out: the window is away when it's minimised, on another virtual desktop, wholly
//! behind other windows, or when the screen is locked or off. A window that has lost the keyboard
//! but can still be seen is not away: a video in it has to keep playing.
//!
//! Windows doesn't say when a window is covered or uncovered. It does say when another window
//! comes to the front, is minimised, or starts and stops being dragged, which is nearly always
//! how a window comes to be covered or seen again, so those are listened for. A slow timer
//! catches the rest, and stops altogether while Drift is the window in front.
//!
//! A page that stops drawing takes its picture with it, and Windows still shows a covered
//! window in Alt+Tab and over the taskbar. So before the pages stop, what they last showed is
//! painted onto the window itself, underneath them. A minimised window needs none of that:
//! Windows keeps its own picture of one from the moment it went.

use crate::app::app;
use crate::log;
use serde_json::Value;
use std::cell::RefCell;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::GUID;

/// The timer that looks again in a moment, after something happened, and the slow one that
/// looks now and then in case nothing said so.
const SOON: usize = 0x4157;
const WATCH: usize = 0x4158;
/// The one that clears the last picture off the window, a moment after the pages draw again.
const WIPE: usize = 0x4159;
const WIPE_AFTER: u32 = 1_500;
/// A minimised window slides to the taskbar first, with its pages still drawn.
const SLIDE: u32 = 450;
/// How often the slow one looks while the window is away, and while it's in sight but not in
/// front. Away it's quicker: that's the wait before a window that was uncovered draws again.
const AWAY_EVERY: u32 = 400;
const SEEN_EVERY: u32 = 2_000;

/// Whether the screen is on, off or dimmed: Windows says when this changes.
const DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);

const SESSION_LOCK: usize = 7;
const SESSION_UNLOCK: usize = 8;
const POWER_SETTING_CHANGE: usize = 0x8013;

const EVENT_FOREGROUND: u32 = 0x0003;
const EVENT_MOVE_START: u32 = 0x000A;
const EVENT_MOVE_END: u32 = 0x000B;
const EVENT_MINIMISE_START: u32 = 0x0016;
const EVENT_MINIMISE_END: u32 = 0x0017;
const EVENT_CLOAKED: u32 = 0x8017;
const EVENT_UNCLOAKED: u32 = 0x8018;

#[derive(Default)]
struct State {
    /// The window, once it's being watched.
    hwnd: Option<isize>,
    away: bool,
    locked: bool,
    dark: bool,
    /// Another window is being dragged or resized. It may be uncovering this one, so this one
    /// draws until it stops.
    moving: bool,
    /// How often the slow timer is set to look, so it's only set again when that changes.
    every: u32,
    /// The window itself holds the picture the pages last showed.
    kept: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

fn window() -> Option<HWND> {
    state(|state| state.hwnd).map(|hwnd| HWND(hwnd as *mut _))
}

/// Starts watching, once the window is on the screen. A test run's window sits behind every
/// other on purpose and still has to draw, so it isn't watched unless the test asks for it.
pub fn start(hwnd: HWND) {
    if crate::util::quiet() && std::env::var_os("DRIFT_AWAY").is_none() {
        return;
    }
    state(|state| state.hwnd = Some(hwnd.0 as isize));
    unsafe {
        for (first, last) in [(EVENT_FOREGROUND, EVENT_FOREGROUND), (EVENT_MOVE_START, EVENT_MOVE_END), (EVENT_MINIMISE_START, EVENT_MINIMISE_END), (EVENT_CLOAKED, EVENT_UNCLOAKED)] {
            // Out of context: the events arrive on this thread, between messages.
            let _ = SetWinEventHook(first, last, None, Some(heard), 0, 0, 0);
        }
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), &DISPLAY_STATE, REGISTER_NOTIFICATION_FLAGS(0));
    }
    check();
}

/// Something happened to a window somewhere. This can arrive in the middle of anything, so it
/// only notes what it heard and looks in a moment.
unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, from: HWND, object: i32, child: i32, _: u32, _: u32) {
    // Only whole windows: carets, cursors and the parts of a window say these things too.
    if object != 0 || child != 0 {
        return;
    }
    let Some(hwnd) = window() else { return };
    if from == hwnd {
        return;
    }
    match event {
        EVENT_MOVE_START => state(|state| state.moving = true),
        EVENT_MOVE_END => state(|state| state.moving = false),
        _ => {}
    }
    // A window that starts to move may be showing this one: look at once.
    soon(if event == EVENT_MOVE_START { 1 } else { 120 });
}

fn soon(after: u32) {
    if let Some(hwnd) = window() {
        unsafe {
            SetTimer(Some(hwnd), SOON, after, Some(tick));
        }
    }
}

unsafe extern "system" fn tick(hwnd: HWND, _: u32, id: usize, _: u32) {
    if id == WIPE {
        wipe(hwnd);
        return;
    }
    if id == SOON {
        unsafe {
            let _ = KillTimer(Some(hwnd), SOON);
        }
    }
    check();
}

/// The window's size changed: minimised, brought back, or resized.
pub fn sized(minimised: bool) {
    let Some(hwnd) = window() else { return };
    if minimised {
        soon(SLIDE);
    } else {
        // A picture of another size is no use, and the new size has to be painted plain.
        wipe(hwnd);
        check();
    }
}

/// The window is about to come back from the taskbar: its pages draw before it gets there.
pub fn returning() {
    if window().is_some() {
        apply(false);
    }
}

/// Whether the window holds the last picture, which painting its plain colour would rub out.
pub fn kept() -> bool {
    state(|state| state.kept)
}

/// Paints the window itself with what it shows now. The pages are drawn over the window, so
/// this is only seen once they stop.
pub fn paint(hwnd: HWND) -> bool {
    unsafe {
        let mut size = RECT::default();
        if IsIconic(hwnd).as_bool() || GetClientRect(hwnd, &mut size).is_err() || size.right <= 0 || size.bottom <= 0 {
            return false;
        }
        let onto = GetDC(Some(hwnd));
        let memory = CreateCompatibleDC(Some(onto));
        let picture = CreateCompatibleBitmap(onto, size.right, size.bottom);
        let before = SelectObject(memory, picture.into());
        // The client area, with everything drawn over it by the engine.
        let taken = PrintWindow(hwnd, memory, PRINT_WINDOW_FLAGS(1 | 2)).as_bool() && BitBlt(onto, 0, 0, size.right, size.bottom, Some(memory), 0, 0, SRCCOPY).is_ok();
        SelectObject(memory, before);
        let _ = DeleteObject(picture.into());
        let _ = DeleteDC(memory);
        ReleaseDC(Some(hwnd), onto);
        taken
    }
}

/// Does that for the main window, and remembers it.
fn keep(hwnd: HWND) {
    if unsafe { IsIconic(hwnd).as_bool() } {
        return;
    }
    unsafe {
        let _ = KillTimer(Some(hwnd), WIPE);
    }
    let taken = paint(hwnd);
    state(|state| state.kept = taken);
}

/// Rubs out the last picture: what it shows has been locked away.
pub fn forget_picture() {
    if let Some(hwnd) = window() {
        wipe(hwnd);
    }
}

/// Back to the window's plain colour, which is what shows at its edge while it's resized.
fn wipe(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), WIPE);
        if state(|state| std::mem::replace(&mut state.kept, false)) {
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
    }
}

/// The window has been made the one in front, or stopped being it.
pub fn activated(active: bool) {
    if window().is_none() {
        return;
    }
    if active {
        // It may not be counted as the window in front for a moment yet, and it is about to be
        // looked at: it draws now.
        apply(false);
    }
    soon(60);
}

/// The screen was locked or unlocked.
pub fn session(change: WPARAM) {
    match change.0 {
        SESSION_LOCK => state(|state| state.locked = true),
        SESSION_UNLOCK => state(|state| state.locked = false),
        _ => return,
    }
    soon(1);
}

/// The screen went off or came back on.
pub fn power(what: WPARAM, about: LPARAM) {
    if what.0 != POWER_SETTING_CHANGE || about.0 == 0 {
        return;
    }
    unsafe {
        let setting = &*(about.0 as *const POWERBROADCAST_SETTING);
        if setting.PowerSetting != DISPLAY_STATE || setting.DataLength < 1 {
            return;
        }
        // 0 is off; dimmed still shows.
        let dark = setting.Data[0] == 0;
        state(|state| state.dark = dark);
    }
    soon(1);
}

/// Looks at whether the window can be seen, and tells the pages if that has changed.
pub fn check() {
    let Some(hwnd) = window() else { return };
    let wanted = app(|app| app.settings.get("restCovered").and_then(Value::as_bool).unwrap_or(true));
    let (locked, dark, moving) = state(|state| (state.locked, state.dark, state.moving));
    let front = unsafe { GetForegroundWindow() == hwnd };
    // A test's window is behind every other and may need to count as seen all the same.
    let open = std::env::var_os("DRIFT_AWAY").is_some_and(|value| value == "open");
    let hidden = |hwnd: HWND, front: bool| wanted && unsafe { IsIconic(hwnd).as_bool() || locked || dark || cloaked(hwnd) || (!front && !moving && !open && covered(hwnd)) };
    let away = hidden(hwnd, front);
    apply(away);
    crate::mini::look(|mini| hidden(mini, unsafe { GetForegroundWindow() == mini }));
    // In front, nothing can cover it without coming to the front first, and that is heard.
    let every = if away { AWAY_EVERY } else if !wanted || (front && !crate::mini::watching()) { 0 } else { SEEN_EVERY };
    if state(|state| std::mem::replace(&mut state.every, every)) != every {
        unsafe {
            if every == 0 {
                let _ = KillTimer(Some(hwnd), WATCH);
            } else {
                SetTimer(Some(hwnd), WATCH, every, Some(tick));
            }
        }
    }
}

fn apply(away: bool) {
    if state(|state| std::mem::replace(&mut state.away, away)) == away {
        return;
    }
    let Some(hwnd) = window() else { return };
    if away {
        keep(hwnd);
    }
    log!("window: {}", if away { "away" } else { "in sight" });
    crate::app::set_away(away);
    if !away && kept() {
        unsafe {
            SetTimer(Some(hwnd), WIPE, WIPE_AFTER, Some(tick));
        }
    }
}

/// On another virtual desktop, or otherwise kept off the screen by Windows.
unsafe fn cloaked(hwnd: HWND) -> bool {
    let mut value = 0u32;
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut value as *mut u32 as *mut _, size_of::<u32>() as u32).is_ok() && value != 0 }
}

/// Whether a window hides what's behind it, all over.
unsafe fn solid(hwnd: HWND, scratch: HRGN) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || cloaked(hwnd) {
            return false;
        }
        let style = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        if style.contains(WS_EX_TRANSPARENT) {
            return false;
        }
        if style.contains(WS_EX_LAYERED) {
            // One drawn with its own see-through pixels can't be asked how see-through it is.
            let mut alpha = 0u8;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
            if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_err() {
                return false;
            }
            if flags.contains(LWA_COLORKEY) || (flags.contains(LWA_ALPHA) && alpha < 255) {
                return false;
            }
        }
        // One cut to a shape of its own may have holes.
        GetWindowRgn(hwnd, scratch) == RGN_ERROR
    }
}

/// Whether other windows hide every part of this one that is on a screen.
unsafe fn covered(hwnd: HWND) -> bool {
    unsafe {
        let mut ours = RECT::default();
        if GetClientRect(hwnd, &mut ours).is_err() {
            return false;
        }
        let mut corners = [POINT { x: ours.left, y: ours.top }, POINT { x: ours.right, y: ours.bottom }];
        MapWindowPoints(Some(hwnd), None, &mut corners);
        let screens = RECT {
            left: GetSystemMetrics(SM_XVIRTUALSCREEN),
            top: GetSystemMetrics(SM_YVIRTUALSCREEN),
            right: GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: GetSystemMetrics(SM_YVIRTUALSCREEN) + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        };
        let ours = RECT { left: corners[0].x.max(screens.left), top: corners[0].y.max(screens.top), right: corners[1].x.min(screens.right), bottom: corners[1].y.min(screens.bottom) };
        // Wholly off every screen.
        if ours.right <= ours.left || ours.bottom <= ours.top {
            return true;
        }
        let left = CreateRectRgnIndirect(&ours);
        let scratch = CreateRectRgn(0, 0, 0, 0);
        let mut hidden = false;
        // Up through the windows above this one, taking away what each hides.
        let mut above = GetWindow(hwnd, GW_HWNDPREV);
        let mut walked = 0;
        while let Ok(window) = above {
            walked += 1;
            if window.is_invalid() || walked > 2_000 {
                break;
            }
            if solid(window, scratch) {
                let mut frame = RECT::default();
                let known = DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut frame as *mut RECT as *mut _, size_of::<RECT>() as u32).is_ok() || GetWindowRect(window, &mut frame).is_ok();
                if known && frame.right > frame.left && frame.bottom > frame.top {
                    let piece = CreateRectRgnIndirect(&frame);
                    let kind = CombineRgn(Some(left), Some(left), Some(piece), RGN_DIFF);
                    let _ = DeleteObject(piece.into());
                    if kind == NULLREGION {
                        hidden = true;
                        break;
                    }
                }
            }
            above = GetWindow(window, GW_HWNDPREV);
        }
        let _ = DeleteObject(left.into());
        let _ = DeleteObject(scratch.into());
        hidden
    }
}
