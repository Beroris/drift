//! Mini windows: the small window a website gets when it asks for one of its own.
//!
//! A sign-in pop-up, a player popped out of its page, a link opened with Shift held. Drift has one
//! full window, so these open in a small one with the page, where it is, and a way to make it a
//! tab. It's a window of this process, because the page has to be made by the same browser as the
//! page that asked for it: that's what keeps `window.opener` and a pop-up's own `close()` working.
//!
//! Two WebView2s hang in each. The page is an ordinary one, kept with the tabs' in
//! [`crate::app::App::views`] and set up the same way, so it can be moved to the main window as it
//! is. Under it, as large as the window, is the frame: a page of the interface's own, which the
//! interface opens with `window.open` so that it runs in the process the interface already has.

use crate::app::{self, app, emit, later};
use crate::util::wide;
use crate::view::{self, flag, text};
use crate::{bridge, ext, log};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::sync::Once;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, w};

const CLASS: PCWSTR = w!("DriftMiniWindow");
/// What the interface calls the frames it opens: this, then the page's name.
pub const FRAME: &str = "drift-mini-";
/// The height of the bar, and the margin round the rest of the page, at 100% scale. The frame's
/// style sheet has the same numbers (`ui/chrome/mini.css`).
const BAR: i32 = 40;
const GAP: i32 = 6;
const ROUND: i32 = 9;
/// The page's size when the website doesn't say.
const USUAL: (i32, i32) = (520, 640);

/// What in a mini window the mouse is with.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Frame,
    Page,
}

struct Mini {
    hwnd: HWND,
    /// The page in it, by the name a tab would have.
    id: String,
    /// The page that asked for it.
    opener: String,
    /// Kept so the window stays the visuals' target.
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
    frame: Option<Frame>,
    page_at: RECT,
    hover: Option<Part>,
    capture: Option<Part>,
    tracking: bool,
    /// The window's place before its page took the whole screen.
    restore: Option<(WINDOW_STYLE, WINDOWPLACEMENT)>,
    away: bool,
    /// The window itself holds its last picture: see `away.rs`.
    kept: bool,
    /// The page extensions were told was in front before this window was.
    before: Option<Option<String>>,
}

/// The interface's part of a mini window.
struct Frame {
    controller: ICoreWebView2Controller,
    comp: ICoreWebView2CompositionController,
    visual: IDCompositionVisual2,
    cursor: HCURSOR,
}

thread_local! {
    static MINIS: RefCell<Vec<Mini>> = const { RefCell::new(Vec::new()) };
}

/// As [`app`]: keep it short, and never call WebView2 or Windows from inside.
fn minis<T>(act: impl FnOnce(&mut Vec<Mini>) -> T) -> T {
    MINIS.with(|minis| act(&mut minis.borrow_mut()))
}

fn with<T>(hwnd: HWND, act: impl FnOnce(&mut Mini) -> T) -> Option<T> {
    minis(|minis| minis.iter_mut().find(|mini| mini.hwnd == hwnd).map(act))
}

/// The mini window a page is in, if it's in one.
pub fn window(id: &str) -> Option<HWND> {
    minis(|minis| minis.iter().find(|mini| mini.id == id).map(|mini| mini.hwnd))
}

pub fn has(id: &str) -> bool {
    window(id).is_some()
}

/// The page in a mini window, if that's what a window is.
pub fn page(hwnd: HWND) -> Option<String> {
    with(hwnd, |mini| mini.id.clone())
}

/// Whether a page has a mini window of its making open. It's kept loaded while it has.
pub fn opened_by(id: &str) -> bool {
    minis(|minis| minis.iter().any(|mini| mini.opener == id))
}

/// Whether the mouse is over the page `id` in its mini window.
pub fn over(id: &str) -> bool {
    minis(|minis| minis.iter().any(|mini| mini.id == id && mini.hover == Some(Part::Page)))
}

/// What a website asked its window to be like.
#[derive(Default)]
pub struct Shape {
    size: Option<(i32, i32)>,
    at: Option<(i32, i32)>,
}

/// Whether a request for a new window should get a mini one rather than a tab: the website asked
/// for a window by giving it a size, a place or no toolbar, or Shift was held on a link. One
/// nobody clicked for gets a tab, as ever.
pub fn wanted(arguments: &ICoreWebView2NewWindowRequestedEventArgs, by_user: bool, shift: bool) -> Option<Shape> {
    if !by_user {
        return None;
    }
    unsafe {
        let features = arguments.WindowFeatures().ok()?;
        let number = |get: &dyn Fn(*mut u32) -> windows::core::Result<()>| {
            let mut value = 0u32;
            get(&mut value).map_or(0, |()| value as i32)
        };
        let shape = Shape {
            size: flag(|value| features.HasSize(value)).then(|| (number(&|value| features.Width(value)), number(&|value| features.Height(value)))),
            at: flag(|value| features.HasPosition(value)).then(|| (number(&|value| features.Left(value)), number(&|value| features.Top(value)))),
        };
        let bare = !flag(|value| features.ShouldDisplayToolbar(value));
        (shape.size.is_some() || shape.at.is_some() || bare || shift).then_some(shape)
    }
}

fn register(instance: HINSTANCE) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
    });
}

/// Makes a mini window for the page `id`, out of sight until [`show`] is asked for. The page's
/// view is made next, by whoever called, and finds its way here: see [`crate::view::create`].
pub fn open(id: &str, opener: &str, shape: &Shape) -> windows::core::Result<()> {
    let (main, dark, device) = app(|app| (app.hwnd, app.dark, app.device.clone()));
    let Some(device) = device else { return Err(E_FAIL.into()) };
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        register(instance);
        // From another mini window, or from the main one.
        let from = window(opener).unwrap_or(main);
        let dpi = GetDpiForWindow(from);
        let scaled = |value: i32| value * dpi as i32 / 96;
        let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let at = shape.at.map(|(x, y)| POINT { x: scaled(x.clamp(-50_000, 50_000)), y: scaled(y.clamp(-50_000, 50_000)) });
        let screen = at.map_or_else(|| MonitorFromWindow(from, MONITOR_DEFAULTTONEAREST), |at| MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST));
        let _ = GetMonitorInfoW(screen, &mut monitor);
        let room = monitor.rcWork;
        // What isn't said, or is said as nothing, is as usual.
        let (w, h) = shape.size.map_or(USUAL, |(w, h)| (if w > 0 { w } else { USUAL.0 }, if h > 0 { h } else { USUAL.1 }));
        let edge = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        let least = smallest(dpi);
        let w = (scaled(w.min(10_000)) + 2 * scaled(GAP) + 2 * edge).max(least.x).min(room.right - room.left);
        let h = (scaled(h.min(10_000)) + scaled(BAR + GAP) + edge).max(least.y).min(room.bottom - room.top);
        let (x, y) = at.map_or_else(
            || {
                let mut over = RECT::default();
                let _ = GetWindowRect(from, &mut over);
                ((over.left + over.right - w) / 2, (over.top + over.bottom - h) / 2)
            },
            |at| (at.x, at.y),
        );
        let (x, y) = (x.min(room.right - w).max(room.left), y.min(room.bottom - h).max(room.top));
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!("Drift"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, x, y, w, h, None, None, Some(instance), None)?;
        app::tint_frame(hwnd, dark);
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 1, cyBottomHeight: 0 });
        let made = (|| {
            let target = device.CreateTargetForHwnd(hwnd, true)?;
            let root = device.CreateVisual()?;
            target.SetRoot(&root)?;
            device.Commit()?;
            Ok::<_, windows::core::Error>((target, root))
        })();
        let (target, root) = match made {
            Ok(made) => made,
            Err(error) => {
                let _ = DestroyWindow(hwnd);
                return Err(error);
            }
        };
        minis(|minis| {
            minis.push(Mini {
                hwnd,
                id: id.to_string(),
                opener: opener.to_string(),
                _target: target,
                root,
                frame: None,
                page_at: RECT::default(),
                hover: None,
                capture: None,
                tracking: false,
                restore: None,
                away: false,
                kept: false,
                before: None,
            });
        });
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    Ok(())
}

/// Hangs a page's visual in its mini window, over the frame. False if it isn't in one.
pub fn hang(id: &str, visual: &IDCompositionVisual2) -> bool {
    let Some((root, frame)) = minis(|minis| minis.iter().find(|mini| mini.id == id).map(|mini| (mini.root.clone(), mini.frame.as_ref().map(|frame| frame.visual.clone())))) else { return false };
    unsafe {
        match &frame {
            Some(frame) => root.AddVisual(visual, true, frame).is_ok(),
            None => root.AddVisual(visual, false, None::<&IDCompositionVisual>).is_ok(),
        }
    }
}

/// The interface has opened the frame of a mini window: makes the view for it.
pub fn dress(name: &str, arguments: &ICoreWebView2NewWindowRequestedEventArgs) -> windows::core::Result<()> {
    unsafe {
        arguments.SetHandled(true)?;
        let Some(id) = name.strip_prefix(FRAME).map(str::to_string) else { return Ok(()) };
        let Some(hwnd) = window(&id) else { return Ok(()) };
        let deferral = arguments.GetDeferral()?;
        let arguments = arguments.clone();
        let made = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(move |result, comp| {
            if let Some(comp) = comp.filter(|_| result.is_ok()) {
                match framed(&id, comp) {
                    Ok(webview) => {
                        let _ = arguments.SetNewWindow(&webview);
                    }
                    Err(error) => log!("mini {id}: no frame: {error:?}"),
                }
            }
            let _ = deferral.Complete();
            Ok(())
        }));
        view::make(hwnd, &made)
    }
}

fn framed(id: &str, comp: ICoreWebView2CompositionController) -> windows::core::Result<ICoreWebView2> {
    unsafe {
        let controller: ICoreWebView2Controller = comp.cast()?;
        let webview = controller.CoreWebView2()?;
        let Some((hwnd, root)) = minis(|minis| minis.iter().find(|mini| mini.id == id).map(|mini| (mini.hwnd, mini.root.clone()))) else {
            let _ = controller.Close();
            return Err(E_FAIL.into());
        };
        let (device, page) = app(|app| (app.device.clone(), app.views.get(id).map(|view| view.visual.clone())));
        let device = device.ok_or(E_FAIL)?;
        let visual = device.CreateVisual()?;
        comp.SetRootVisualTarget(&visual)?;
        view::setup_frame(&controller, &webview)?;
        let mut token = 0i64;
        comp.add_CursorChanged(
            &CursorChangedEventHandler::create(Box::new(move |comp, _| {
                let Some(comp) = comp else { return Ok(()) };
                let mut cursor = HCURSOR::default();
                comp.Cursor(&mut cursor)?;
                let over = with(hwnd, |mini| {
                    if let Some(frame) = mini.frame.as_mut() {
                        frame.cursor = cursor;
                    }
                    mini.hover == Some(Part::Frame)
                });
                if over == Some(true) && !cursor.is_invalid() {
                    SetCursor(Some(cursor));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let old = with(hwnd, |mini| mini.frame.replace(Frame { controller, comp, visual: visual.clone(), cursor: HCURSOR::default() })).flatten();
        if let Some(old) = old {
            // The interface started afresh and has opened its frames again.
            let _ = root.RemoveVisual(&old.visual);
            let _ = old.controller.Close();
        }
        // Under the page, whichever of the two was made first.
        match &page {
            Some(page) => root.AddVisual(&visual, false, page)?,
            None => root.AddVisual(&visual, false, None::<&IDCompositionVisual>)?,
        }
        device.Commit()?;
        arrange(hwnd, true);
        Ok(webview)
    }
}

/// Puts the frame and the page where they belong. `fresh` is for when one of them is new.
fn arrange(hwnd: HWND, fresh: bool) {
    let Some((frame, id, full, away, was)) = with(hwnd, |mini| (mini.frame.as_ref().map(|frame| frame.controller.clone()), mini.id.clone(), mini.restore.is_some(), mini.away, mini.page_at)) else { return };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return;
        }
        let size = app::client(hwnd);
        let dpi = GetDpiForWindow(hwnd) as i32;
        let scaled = |value: i32| value * dpi / 96;
        let page_at = if full {
            size
        } else {
            let gap = scaled(GAP);
            RECT { left: gap, top: scaled(BAR), right: (size.right - gap).max(gap), bottom: (size.bottom - gap).max(scaled(BAR)) }
        };
        if let Some(frame) = frame {
            let _ = frame.SetBounds(size);
            let _ = frame.SetIsVisible(!away);
        }
        let (page, device) = app(|app| (app.views.get(&id).map(|view| (view.controller.clone(), view.visual.clone())), app.device.clone()));
        let (Some((page, visual)), Some(device)) = (page, device) else { return };
        if !fresh && was == page_at {
            return;
        }
        with(hwnd, |mini| mini.page_at = page_at);
        app(|app| {
            if let Some(view) = app.views.get_mut(&id) {
                view.bounds = page_at;
            }
        });
        let _ = page.SetBounds(page_at);
        let _ = visual.SetOffsetX2(page_at.left as f32);
        let _ = visual.SetOffsetY2(page_at.top as f32);
        app::round_off(&device, &visual, page_at, if full { 0 } else { scaled(ROUND) });
        let _ = page.SetIsVisible(!away);
        let _ = device.Commit();
    }
}

/// The page's view has been made.
pub fn filled(id: &str) {
    if let Some(hwnd) = window(id) {
        arrange(hwnd, true);
    }
}

/// Puts a mini window on the screen, in front, with the keyboard in its page.
fn show(id: &str) {
    let Some(hwnd) = window(id) else { return };
    unsafe {
        if IsWindowVisible(hwnd).as_bool() {
            return;
        }
        // A test run's stays behind every other window and never takes the keyboard.
        if crate::util::quiet() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(hwnd);
        }
    }
    crate::away::check();
}

/// Names the window after its page, for the taskbar and Alt+Tab.
fn name(id: &str, title: &str) {
    if let Some(hwnd) = window(id) {
        unsafe {
            let _ = SetWindowTextW(hwnd, PCWSTR(wide(if title.is_empty() { "Drift" } else { title }).as_ptr()));
        }
    }
}

/// Takes a mini window apart. Its page is left to whoever called.
fn dismantle(id: &str) {
    let Some(mini) = minis(|minis| minis.iter().position(|mini| mini.id == id).map(|at| minis.remove(at))) else { return };
    if let Some(before) = mini.before {
        ext::set_front(before);
    }
    unsafe {
        if let Some(frame) = mini.frame {
            let _ = frame.controller.Close();
        }
        let _ = DestroyWindow(mini.hwnd);
    }
}

/// The page `id` has been closed, and its window goes with it, if it has one.
pub fn closed(id: &str) {
    if has(id) {
        dismantle(id);
        emit(json!({ "e": "mini", "id": id, "closed": true }));
    }
}

/// Moves the page of a mini window to the main window, as it is, where the interface then lists it
/// as a tab. False if there's no such page, or the engine won't have it.
fn keep(id: &str) -> bool {
    let Some(root) = minis(|minis| minis.iter().find(|mini| mini.id == id).map(|mini| mini.root.clone())) else { return false };
    let found = app(|app| {
        let top = app.order.last().and_then(|top| app.views.get(top)).filter(|view| !view.floating).map(|view| view.visual.clone());
        app.views.get(id).map(|view| (view.controller.clone(), view.visual.clone(), app.hwnd, app.pages.clone(), app.device.clone(), top))
    });
    let Some((controller, visual, main, Some(pages), Some(device), top)) = found else { return false };
    unsafe {
        if let Err(error) = controller.SetParentWindow(main) {
            log!("mini {id}: can't be moved: {error:?}");
            return false;
        }
        let _ = controller.SetIsVisible(false);
        let _ = root.RemoveVisual(&visual);
        let _ = visual.SetClip(None::<&IDCompositionClip>);
        let _ = match &top {
            Some(top) => pages.AddVisual(&visual, true, top),
            None => pages.AddVisual(&visual, false, None::<&IDCompositionVisual>),
        };
        let _ = device.Commit();
    }
    app(|app| {
        if let Some(view) = app.views.get_mut(id) {
            view.mini = false;
            view.shown = false;
            view.bounds = RECT::default();
        }
        app.order.push(id.to_string());
    });
    dismantle(id);
    crate::rest::sync();
    front();
    true
}

/// Brings the main window to the front.
pub fn front() {
    if crate::util::quiet() {
        return;
    }
    let hwnd = app(|app| app.hwnd);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Every mini window there is, for an interface that has started afresh.
pub fn tell() {
    let open: Vec<(String, String)> = minis(|minis| minis.iter().map(|mini| (mini.id.clone(), mini.opener.clone())).collect());
    for (id, opener) in open {
        let Some(webview) = view::webview(&id) else { continue };
        let (url, title) = unsafe { (text(|value| webview.Source(value)), text(|value| webview.DocumentTitle(value))) };
        emit(json!({ "e": "mini", "id": id, "opener": opener, "url": url, "title": title, "opened": true }));
    }
}

/// Closes them all, as the main window goes.
pub fn close_all() {
    for id in minis(|minis| minis.iter().map(|mini| mini.id.clone()).collect::<Vec<_>>()) {
        view::close(&id);
        dismantle(&id);
    }
}

/// Drift has gone dark or light.
pub fn set_dark(dark: bool) {
    for hwnd in minis(|minis| minis.iter().map(|mini| mini.hwnd).collect::<Vec<_>>()) {
        app::tint_frame(hwnd, dark);
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
    }
}

/// The page of a mini window takes the whole screen, or gives it back.
pub fn set_fullscreen(id: &str, on: bool) {
    let Some(hwnd) = window(id) else { return };
    let quiet = crate::util::quiet();
    unsafe {
        if on {
            if with(hwnd, |mini| mini.restore.is_some()) != Some(false) {
                return;
            }
            let style = WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32);
            let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(hwnd, &mut placement);
            let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut monitor);
            with(hwnd, |mini| mini.restore = Some((style, placement)));
            SetWindowLongW(hwnd, GWL_STYLE, (style & !WS_OVERLAPPEDWINDOW).0 as i32);
            let area = monitor.rcMonitor;
            let (above, still) = if quiet { (None, SWP_NOZORDER | SWP_NOACTIVATE) } else { (Some(HWND_TOP), SET_WINDOW_POS_FLAGS(0)) };
            let _ = SetWindowPos(hwnd, above, area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER | still);
        } else if let Some((style, mut placement)) = with(hwnd, |mini| mini.restore.take()).flatten() {
            SetWindowLongW(hwnd, GWL_STYLE, style.0 as i32);
            if quiet {
                placement.showCmd = SW_SHOWNOACTIVATE.0 as u32;
            }
            let _ = SetWindowPlacement(hwnd, &placement);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE);
        }
    }
    arrange(hwnd, false);
}

/// The shortcuts of Drift's own that mean something in a mini window. The interface does what
/// they stand for, as it does for a tab.
const KEYS: &[&str] = &["ctrl+w", "ctrl+f4", "ctrl+shift+c", "ctrl+t", "ctrl+n", "f11"];

/// A key pressed in the page of a mini window. Nothing if it isn't a shortcut here.
pub fn shortcut(key: u16, ctrl: bool, shift: bool, alt: bool) -> Option<String> {
    if key == u16::from(b'O') && ctrl && !shift && !alt {
        return Some("ctrl+o".to_string());
    }
    bridge::shortcut(key, ctrl, shift, alt).map(|(name, _)| name).filter(|name| KEYS.contains(&name.as_str()))
}

/// Does what the interface asks of a mini window. Gives back an answer if there's one to give.
pub fn command(name: &str, id: &str, message: &Value) -> Value {
    let hwnd = window(id);
    match (name, hwnd) {
        ("mini.show", _) => show(id),
        ("mini.title", _) => self::name(id, message.get("title").and_then(Value::as_str).unwrap_or("")),
        ("mini.min", Some(hwnd)) => unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        },
        ("mini.max", Some(hwnd)) => unsafe {
            let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            if crate::util::quiet() {
                let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        },
        ("mini.full", Some(hwnd)) => set_fullscreen(id, with(hwnd, |mini| mini.restore.is_none()).unwrap_or(false)),
        ("mini.keep", _) => return json!(keep(id)),
        _ => {}
    }
    Value::Null
}

// ---------- Being out of sight ----------

/// Tells the pages of the mini windows whether they can be seen. `hidden` decides, for a window.
pub fn look(hidden: impl Fn(HWND) -> bool) {
    for (hwnd, id, was) in minis(|minis| minis.iter().map(|mini| (mini.hwnd, mini.id.clone(), mini.away)).collect::<Vec<_>>()) {
        if unsafe { !IsWindowVisible(hwnd).as_bool() } {
            continue;
        }
        let away = hidden(hwnd);
        if away == was {
            continue;
        }
        // Its last picture is painted on the window itself, for Alt+Tab and the taskbar. It stays
        // there when the page draws again, over it, until the window is resized.
        let kept = away && crate::away::paint(hwnd);
        let frame = with(hwnd, |mini| {
            mini.away = away;
            mini.kept |= kept;
            mini.frame.as_ref().map(|frame| frame.controller.clone())
        })
        .flatten();
        let page = app(|app| app.views.get(&id).map(|view| view.controller.clone()));
        for controller in [frame, page].into_iter().flatten() {
            unsafe {
                let _ = controller.SetIsVisible(!away);
            }
        }
        log!("mini {id}: {}", if away { "away" } else { "in sight" });
    }
}

/// Whether there's a mini window that isn't the one in front, so may be covered or uncovered
/// without anything saying so.
pub fn watching() -> bool {
    let front = unsafe { GetForegroundWindow() };
    minis(|minis| minis.iter().any(|mini| mini.hwnd != front))
}

// ---------- The window ----------

/// The least a mini window may be, in pixels, edges and all.
fn smallest(dpi: u32) -> POINT {
    POINT { x: 300 * dpi as i32 / 96, y: 200 * dpi as i32 / 96 }
}

/// The view a part of the window shows, and where in the window it is.
fn view_of(hwnd: HWND, part: Part) -> Option<(ICoreWebView2CompositionController, POINT)> {
    let (id, frame, at) = with(hwnd, |mini| (mini.id.clone(), mini.frame.as_ref().map(|frame| frame.comp.clone()), mini.page_at))?;
    match part {
        Part::Frame => frame.map(|frame| (frame, POINT::default())),
        Part::Page => app(|app| app.views.get(&id).map(|view| view.comp.clone())).map(|comp| (comp, POINT { x: at.left, y: at.top })),
    }
}

/// Tells a part of the window that the mouse has left it.
fn leave(hwnd: HWND, part: Part) {
    if let Some((comp, _)) = view_of(hwnd, part) {
        unsafe {
            let _ = comp.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE, 0, POINT::default());
        }
    }
}

/// Gives the page the keyboard. The frame has nothing to type in, so it never has it.
fn focus(hwnd: HWND) {
    if crate::util::quiet() && std::env::var_os("DRIFT_TEST_FOCUS").is_none() {
        return;
    }
    let page = with(hwnd, |mini| mini.id.clone()).and_then(|id| app(|app| app.views.get(&id).map(|view| view.controller.clone())));
    if let Some(page) = page {
        unsafe {
            let _ = page.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }
}

/// Hands a mouse message to the part of the window it's meant for, as the main window does.
fn on_mouse(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) {
    if message == app::WM_MOUSELEAVE {
        let left = with(hwnd, |mini| {
            mini.tracking = false;
            mini.hover.take()
        });
        if let Some(part) = left.flatten() {
            leave(hwnd, part);
        }
        return;
    }
    let mut at = app::point(lparam);
    if message == WM_MOUSEWHEEL || message == WM_MOUSEHWHEEL {
        unsafe {
            let _ = ScreenToClient(hwnd, &mut at);
        }
    }
    let down = matches!(message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN);
    let up = matches!(message, WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP);
    let found = with(hwnd, |mini| {
        let under = if crate::util::contains(&mini.page_at, at.x, at.y) { Part::Page } else { Part::Frame };
        let part = mini.capture.unwrap_or(under);
        let left = mini.hover.filter(|old| *old != part);
        mini.hover = Some(part);
        if down && mini.capture.is_none() {
            mini.capture = Some(part);
        }
        (part, left, !std::mem::replace(&mut mini.tracking, true))
    });
    let Some((part, left, track)) = found else { return };
    unsafe {
        if let Some(left) = left {
            leave(hwnd, left);
        }
        if track {
            let mut event = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut event);
        }
        if down && GetCapture() != hwnd {
            SetCapture(hwnd);
        }
        if down && part == Part::Page {
            if let Some(id) = with(hwnd, |mini| mini.id.clone()) {
                crate::agents::touched(&id);
            }
            focus(hwnd);
        }
        let Some((comp, origin)) = view_of(hwnd, part) else { return };
        let data = match message {
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => ((wparam.0 >> 16) & 0xffff) as i16 as i32 as u32,
            WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK => ((wparam.0 >> 16) & 0xffff) as u32,
            _ => 0,
        };
        let keys = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS((wparam.0 & 0xffff) as i32);
        let _ = comp.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND(message as i32), keys, data, POINT { x: at.x - origin.x, y: at.y - origin.y });
        const BUTTONS: usize = 0x01 | 0x02 | 0x10 | 0x20 | 0x40;
        if up && wparam.0 & BUTTONS == 0 {
            with(hwnd, |mini| mini.capture = None);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
    }
}

fn hit_test(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let hit = DefWindowProcW(hwnd, WM_NCHITTEST, wparam, lparam);
        if hit.0 != HTCLIENT as isize {
            return hit;
        }
        let mut at = app::point(lparam);
        let _ = ScreenToClient(hwnd, &mut at);
        let found = with(hwnd, |mini| (mini.restore.is_some(), mini.capture.is_none(), crate::util::contains(&mini.page_at, at.x, at.y), mini.frame.as_ref().map(|frame| frame.comp.clone())));
        let Some((false, free, over_page, comp)) = found else { return hit };
        if !IsZoomed(hwnd).as_bool()
            && let Some(edge) = app::top_edge(hwnd, at)
        {
            return edge;
        }
        if over_page || !free {
            return hit;
        }
        // The frame marks what the window is dragged by, in its style sheet.
        let Some(regions) = comp.and_then(|comp| comp.cast::<ICoreWebView2CompositionController4>().ok()) else { return hit };
        let mut kind = COREWEBVIEW2_NON_CLIENT_REGION_KIND_CLIENT;
        if regions.GetNonClientRegionAtPoint(at, &mut kind).is_ok() && kind == COREWEBVIEW2_NON_CLIENT_REGION_KIND_CAPTION {
            return LRESULT(HTCAPTION as isize);
        }
        hit
    }
}

extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_NCCALCSIZE if wparam.0 != 0 => app::no_title_bar(hwnd, wparam, lparam),
            WM_NCHITTEST => hit_test(hwnd, wparam, lparam),
            WM_SIZE => {
                let minimised = wparam.0 == SIZE_MINIMIZED as usize;
                if !minimised && with(hwnd, |mini| std::mem::replace(&mut mini.kept, false)) == Some(true) {
                    let _ = InvalidateRect(Some(hwnd), None, true);
                }
                arrange(hwnd, false);
                if let Some(id) = with(hwnd, |mini| mini.id.clone()) {
                    let maximised = IsZoomed(hwnd).as_bool();
                    later(move || emit(json!({ "e": "mini", "id": id, "maximised": maximised })));
                }
                later(crate::away::check);
                LRESULT(0)
            }
            WM_ERASEBKGND => {
                if with(hwnd, |mini| mini.kept) != Some(true) {
                    let brush = CreateSolidBrush(app::colorref(app::ground(app(|app| app.dark))));
                    FillRect(HDC(wparam.0 as *mut _), &app::client(hwnd), brush);
                    let _ = DeleteObject(brush.into());
                }
                LRESULT(1)
            }
            WM_MOVE | WM_MOVING => {
                let page = with(hwnd, |mini| mini.id.clone()).and_then(|id| app(|app| app.views.get(&id).map(|view| view.controller.clone())));
                if let Some(page) = page {
                    let _ = page.NotifyParentWindowPositionChanged();
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_GETMINMAXINFO => {
                (*(lparam.0 as *mut MINMAXINFO)).ptMinTrackSize = smallest(GetDpiForWindow(hwnd));
                LRESULT(0)
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MBUTTONDBLCLK | WM_XBUTTONDOWN
            | WM_XBUTTONUP | WM_XBUTTONDBLCLK | WM_MOUSEWHEEL | WM_MOUSEHWHEEL | app::WM_MOUSELEAVE => {
                on_mouse(hwnd, message, wparam, lparam);
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                with(hwnd, |mini| mini.capture = None);
                LRESULT(0)
            }
            WM_SETCURSOR if (lparam.0 & 0xffff) as u32 == HTCLIENT => {
                let found = with(hwnd, |mini| (mini.hover, mini.id.clone(), mini.frame.as_ref().map(|frame| frame.cursor)));
                let cursor = match found {
                    Some((Some(Part::Page), id, _)) => app(|app| app.views.get(&id).map(|view| view.cursor)),
                    Some((_, _, frame)) => frame,
                    None => None,
                };
                match cursor.filter(|cursor| !cursor.is_invalid()) {
                    Some(cursor) => {
                        SetCursor(Some(cursor));
                        LRESULT(1)
                    }
                    None => DefWindowProcW(hwnd, message, wparam, lparam),
                }
            }
            WM_SETFOCUS => {
                focus(hwnd);
                LRESULT(0)
            }
            WM_ACTIVATE => {
                let active = (wparam.0 & 0xffff) != 0;
                if crate::util::quiet() && active {
                    later(move || app::step_back(hwnd));
                }
                activated(hwnd, active);
                later(crate::away::check);
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_DPICHANGED => {
                let to = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, to.left, to.top, to.right - to.left, to.bottom - to.top, SWP_NOZORDER | SWP_NOACTIVATE);
                LRESULT(0)
            }
            WM_CLOSE => {
                if let Some(id) = with(hwnd, |mini| mini.id.clone()) {
                    later(move || {
                        view::close(&id);
                        // The page may never have been made.
                        closed(&id);
                    });
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

/// The window has come to the front, or left it. Extensions that ask which page is in front are
/// told of this one for as long as it is.
fn activated(hwnd: HWND, active: bool) {
    let Some((id, before)) = with(hwnd, |mini| (mini.id.clone(), mini.before.take())) else { return };
    if active {
        let front = before.unwrap_or_else(|| app(|app| app.front.clone()));
        with(hwnd, |mini| mini.before = Some(front));
        let name = id.clone();
        later(move || {
            if has(&name) {
                ext::set_front(Some(name));
            }
        });
    } else if let Some(front) = before {
        later(move || ext::set_front(front));
    }
    later(move || emit(json!({ "e": "mini", "id": id, "active": active })));
}
