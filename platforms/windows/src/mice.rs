//! Whether it was a mouse's wheel that turned.
//!
//! A touchpad's pinch can reach a window looking in every way like a person holding Ctrl and turning
//! a mouse's wheel: named as a mouse's, a whole click at a time, with the Ctrl key down. What a
//! touchpad's software can't do is turn a wheel on a mouse. Windows says which device each real
//! movement came from to a program that asks for it (raw input), so when there's a doubt Drift asks,
//! and only a mouse that's plugged in or paired counts as one.
//!
//! It's asked for only on a computer with a touchpad, and only from a turn with Ctrl until a little
//! after the last: a mouse reports itself thousands of times a second. Nothing is asked of keyboards.

use crate::log;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RID_DEVICE_INFO, RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_DEVICEINFO, RIDI_DEVICENAME,
    RIM_TYPEHID, RIM_TYPEMOUSE, RegisterRawInputDevices,
};

/// How long after the last turn with Ctrl the mice are still listened to.
const LISTEN: Duration = Duration::from_secs(10);
/// Turns closer together than this are one gesture.
const RUN: Duration = Duration::from_millis(400);

#[derive(Default)]
struct State {
    /// When the mice began to be listened to, if they are.
    since: Option<Instant>,
    /// The last turn with Ctrl that was asked about.
    last: Option<Instant>,
    /// When the gesture it's part of began.
    run: Option<Instant>,
    /// A real mouse's wheel was last heard.
    wheel: Option<Instant>,
    /// What the last gesture turned out to be.
    mouse: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Turn {
    Mouse,
    /// A mouse's, though the turns before it were taken for a pinch.
    MouseAfterAll,
    Pinch,
}

impl State {
    /// What a turn of the wheel with Ctrl at `now` is.
    fn judge(&mut self, now: Instant) -> Turn {
        let fresh = self.last.is_none_or(|last| now.duration_since(last) > RUN);
        // A mouse is heard at about the moment its turn arrives, and may be a little before.
        let from = if fresh { now - Duration::from_millis(100).min(now.duration_since(self.since.unwrap_or(now))) } else { self.run.unwrap_or(now) };
        if fresh {
            self.run = Some(from);
        }
        self.last = Some(now);
        let heard = self.wheel.is_some_and(|at| at >= from);
        if heard {
            let new = !self.mouse && !fresh;
            self.mouse = true;
            return if new { Turn::MouseAfterAll } else { Turn::Mouse };
        }
        // Before anything was listening there was nothing to hear: it's taken for what the last was.
        let listening = self.since.is_some_and(|since| now.duration_since(since) > Duration::from_millis(30));
        if listening {
            self.mouse = false;
        }
        if self.mouse { Turn::Mouse } else { Turn::Pinch }
    }
}

/// What a turn of the wheel with Ctrl is, when Windows' word on it isn't to be relied on.
pub fn turned(hwnd: HWND) -> Turn {
    let now = Instant::now();
    let (turn, begin) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let turn = state.judge(now);
        (turn, state.since.is_none())
    });
    if begin && ask(hwnd, true) {
        STATE.with(|state| state.borrow_mut().since = Some(now));
    }
    turn
}

/// Asks Windows to say what each mouse does, or to stop.
fn ask(hwnd: HWND, on: bool) -> bool {
    // 1 and 2 are what a mouse is called among the kinds of device there are.
    let mice = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE }, hwndTarget: if on { hwnd } else { HWND::default() } };
    let done = unsafe { RegisterRawInputDevices(&[mice], size_of::<RAWINPUTDEVICE>() as u32) };
    if let Err(error) = &done {
        log!("mice: {error}");
    }
    done.is_ok()
}

/// Hears what a device did: `WM_INPUT`.
pub fn heard(lparam: LPARAM) {
    let now = Instant::now();
    if STATE.with(|state| state.borrow().last.is_none_or(|last| now.duration_since(last) > LISTEN)) {
        ask(HWND::default(), false);
        return STATE.with(|state| state.borrow_mut().since = None);
    }
    let mut input = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let read = unsafe { GetRawInputData(HRAWINPUT(lparam.0 as *mut _), RID_INPUT, Some((&raw mut input).cast()), &mut size, size_of::<RAWINPUTHEADER>() as u32) };
    const RI_MOUSE_WHEEL: u16 = 0x0400;
    if read == u32::MAX || input.header.dwType != RIM_TYPEMOUSE.0 || unsafe { input.data.mouse.Anonymous.Anonymous.usButtonFlags } & RI_MOUSE_WHEEL == 0 {
        return;
    }
    // One a program made up comes from no device.
    let device = input.header.hDevice;
    let name = if device.is_invalid() { String::new() } else { name(device) };
    let real = outside(&name) && !pads().iter().any(|pad| same(pad, &name));
    crate::touchpad::say(format!("a wheel turned on {}", if real { "a mouse" } else if name.is_empty() { "no device" } else { "something built in" }));
    if real {
        STATE.with(|state| state.borrow_mut().wheel = Some(now));
    }
}

fn name(device: HANDLE) -> String {
    let mut text = [0u16; 512];
    let mut size = text.len() as u32;
    let read = unsafe { GetRawInputDeviceInfoW(Some(device), RIDI_DEVICENAME, Some(text.as_mut_ptr().cast()), &mut size) };
    if read == u32::MAX { String::new() } else { String::from_utf16_lossy(&text).trim_end_matches('\0').to_uppercase() }
}

/// Whether a device's name is that of one that's plugged in or paired. Those carry a maker's number;
/// a laptop's own touchpad is named after the chip or the port it's on.
fn outside(name: &str) -> bool {
    name.contains("VID_") || name.contains("VID&")
}

/// The part of a device's name that's the same for everything it has in it: its maker and model.
fn model(name: &str) -> &str {
    let name = name.trim_start_matches(r"\\?\");
    let part = name.split('#').nth(1).unwrap_or(name);
    let end = ["&MI_", "&COL"].iter().filter_map(|mark| part.find(mark)).min().unwrap_or(part.len());
    &part[..end]
}

fn same(one: &str, other: &str) -> bool {
    model(one) == model(other)
}

fn devices() -> Vec<RAWINPUTDEVICELIST> {
    let each = size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0;
    unsafe { GetRawInputDeviceList(None, &mut count, each) };
    let mut list = vec![RAWINPUTDEVICELIST::default(); count as usize + 4];
    count = list.len() as u32;
    let got = unsafe { GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut count, each) };
    list.truncate(if got == u32::MAX { 0 } else { got as usize });
    list
}

/// The names of the touchpads that say they're one.
fn pads() -> Vec<String> {
    let told = |device: HANDLE| {
        let mut about = RID_DEVICE_INFO { cbSize: size_of::<RID_DEVICE_INFO>() as u32, ..Default::default() };
        let mut size = about.cbSize;
        let read = unsafe { GetRawInputDeviceInfoW(Some(device), RIDI_DEVICEINFO, Some((&raw mut about).cast()), &mut size) };
        // 0x0d and 5 are a touchpad's, among the kinds of device.
        read != u32::MAX && unsafe { (about.Anonymous.hid.usUsagePage, about.Anonymous.hid.usUsage) } == (0x0d, 5)
    };
    devices().iter().filter(|each| each.dwType == RIM_TYPEHID && told(each.hDevice)).map(|each| name(each.hDevice)).collect()
}

/// Whether the computer has a touchpad: one that says so, or something built in that says it's a mouse.
pub fn has_pad() -> bool {
    !pads().is_empty() || devices().iter().any(|each| each.dwType == RIM_TYPEMOUSE && built_in(&name(each.hDevice)))
}

/// A remote session's mouse, or a virtual one, hangs from the root and isn't there to be touched.
fn built_in(name: &str) -> bool {
    !name.is_empty() && !outside(name) && !name.contains("ROOT#")
}

/// What's there to point with, for the touchpad report. Makers and models, and nothing that tells one
/// of the same kind from another.
pub fn list() -> String {
    let mice: Vec<String> = devices().iter().filter(|each| each.dwType == RIM_TYPEMOUSE).map(|each| model(&name(each.hDevice)).to_string()).collect();
    let pads: Vec<String> = pads().iter().map(|pad| model(pad).to_string()).collect();
    format!("mice: {}\ntouchpads: {}\n", if mice.is_empty() { "none".into() } else { mice.join(", ") }, if pads.is_empty() { "none that say so".into() } else { pads.join(", ") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mouse_is_one_whose_wheel_was_heard() {
        let start = Instant::now() + Duration::from_secs(5);
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut state = State::default();
        // The first turn, with nothing listening yet, and then a pinch going on in silence.
        assert_eq!(state.judge(at(0)), Turn::Pinch);
        state.since = Some(at(0));
        assert_eq!(state.judge(at(40)), Turn::Pinch);
        assert_eq!(state.judge(at(80)), Turn::Pinch);
        // A mouse, later on, is known from its first turn.
        state.wheel = Some(at(1995));
        assert_eq!(state.judge(at(2000)), Turn::Mouse);
        // Nothing is listening any more: it's taken for a mouse again.
        state.since = None;
        assert_eq!(state.judge(at(20_000)), Turn::Mouse);
        // But it was a pinch.
        state.since = Some(at(20_000));
        assert_eq!(state.judge(at(20_050)), Turn::Pinch);
        // And one taken for a pinch that turns out to be a mouse.
        state.since = None;
        assert_eq!(state.judge(at(40_000)), Turn::Pinch);
        state.since = Some(at(40_000));
        state.wheel = Some(at(40_050));
        assert_eq!(state.judge(at(40_051)), Turn::MouseAfterAll);
        assert_eq!(state.judge(at(40_100)), Turn::Mouse);
    }

    #[test]
    fn a_touchpad_isnt_a_mouse_by_its_name() {
        assert!(outside(r"\\?\HID#VID_1532&PID_00C1&MI_00#8&1234&0&0000#{378DE44C}"));
        assert!(outside(r"\\?\HID#{00001812-0000-1000-8000-00805F9B34FB}_DEV_VID&02046D_PID&B034#9&1&0&0000#{378DE44C}"));
        assert!(built_in(r"\\?\HID#ELAN0501&COL01#5&2F&0&0000#{378DE44C}"));
        assert!(built_in(r"\\?\ACPI#SYN1221#4&2F&0#{378DE44C}"));
        assert!(!built_in(r"\\?\ROOT#RDP_MOU#0000#{378DE44C}"));
        assert!(same(r"\\?\HID#VID_045E&PID_09C0&MI_03&COL01#8&1#{A}", r"\\?\HID#VID_045E&PID_09C0&MI_03&COL05#8&2#{B}"));
        assert!(!same(r"\\?\HID#VID_045E&PID_09C0&MI_03#8&1#{A}", r"\\?\HID#VID_1532&PID_00C1#8&2#{B}"));
    }
}
