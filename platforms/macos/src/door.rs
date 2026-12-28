//! A door for tests, there only with `DRIFT_DEV` or `DRIFT_TEST`: a socket on 127.0.0.1 that
//! runs scripts in the web views, takes pictures of them and says where things are, so Drift can
//! be tried without anyone's mouse, keyboard or screen.
//!
//! Its port and a word that has to come with every request are written to `door.json` in the
//! data folder, readable only by the person running Drift. One request per line, one JSON answer
//! per line.

use crate::app::{Parcel, after, app, from_worker};
use crate::layout::Target;
use crate::util::{self, ns};
use crate::{log, web, window};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_app_kit::NSUserInterfaceItemIdentification;
use objc2_app_kit::{NSBezierPath, NSBitmapImageRep, NSColor, NSGraphicsContext, NSImage, NSView};
use objc2_foundation::{NSDictionary, NSError, NSPoint, NSRect, NSSize};
use objc2_web_kit::WKContentWorld;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::mpsc;

pub fn start() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) => return log!("test door: {error}"),
    };
    let port = listener.local_addr().map(|address| address.port()).unwrap_or(0);
    let token = web::random_word();
    let path = util::data_dir().join(if crate::private::is() { "door-private.json" } else { "door.json" });
    let written = std::fs::write(&path, json!({ "port": port, "token": token, "pid": std::process::id() }).to_string());
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    if written.is_err() {
        return log!("test door: couldn't write {}", path.display());
    }
    log!("test door on port {port}");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let token = token.clone();
            std::thread::spawn(move || {
                let mut writer = match stream.try_clone() {
                    Ok(writer) => writer,
                    Err(_) => return,
                };
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else { break };
                    let answer = match serde_json::from_str::<Value>(&line) {
                        Ok(asked) if asked.get("token").and_then(Value::as_str) == Some(token.as_str()) => ask(asked),
                        Ok(_) => json!({ "error": "wrong token" }),
                        Err(error) => json!({ "error": error.to_string() }),
                    };
                    if writeln!(writer, "{answer}").is_err() {
                        break;
                    }
                }
            });
        }
    });
}

/// Runs one request on the main thread and waits for its answer.
fn ask(asked: Value) -> Value {
    let (send, receive) = mpsc::channel::<Value>();
    let wait = asked.get("wait").and_then(Value::as_u64).unwrap_or(20_000);
    from_worker(move || {
        let reply = Reply(Rc::new(RefCell::new(Some(Parcel::new(send)))));
        run(&asked, reply);
    });
    receive.recv_timeout(std::time::Duration::from_millis(wait)).unwrap_or_else(|_| json!({ "error": "timed out" }))
}

/// The way back to the request's thread. Answers once.
#[derive(Clone)]
struct Reply(Rc<RefCell<Option<Parcel<mpsc::Sender<Value>>>>>);

impl Reply {
    fn send(&self, value: Value) {
        if let Some(send) = self.0.borrow_mut().take() {
            let _ = send.open().send(value);
        }
    }
}

fn target_web(asked: &Value) -> Option<Retained<web::WebView>> {
    let target = asked.get("target").and_then(Value::as_str).unwrap_or("ui");
    if let Some(id) = target.strip_prefix("mini:") {
        return crate::mini::frame_of(id);
    }
    app(|app| if target == "ui" { app.ui.as_ref().map(|ui| ui.web.clone()) } else { app.views.get(target).map(|view| view.web.clone()) })
}

/// The window something is done in: Drift's own, or with `window`, the mini one with that page.
fn place(asked: &Value) -> Option<(Retained<objc2_app_kit::NSWindow>, Retained<objc2_app_kit::NSView>)> {
    let window = match asked.get("window").and_then(Value::as_str) {
        Some(id) => crate::mini::window_of(id)?,
        None => app(|app| app.window.clone())?,
    };
    let content = window.contentView()?;
    Some((window, content))
}

fn run(asked: &Value, reply: Reply) {
    let Some(mtm) = MainThreadMarker::new() else { return reply.send(json!({ "error": "not on the main thread" })) };
    let word = |name: &str| asked.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let number = |name: &str| asked.get(name).and_then(Value::as_f64).unwrap_or(0.0);
    match word("cmd").as_str() {
        // Runs a script's body (it may `await`, and `return` what it finds) and answers with
        // what it returned.
        "eval" => {
            let Some(web) = target_web(asked) else { return reply.send(json!({ "error": "no such view" })) };
            let body = format!("const __value = await (async () => {{ {} }})(); return JSON.stringify(__value === undefined ? null : __value);", word("js"));
            let world = if word("world") == "drift" { web::drift_world(mtm) } else { unsafe { WKContentWorld::pageWorld(mtm) } };
            let done = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
                if let Some(error) = unsafe { error.as_ref() } {
                    let info = error.userInfo();
                    let message = info.objectForKey(&ns("WKJavaScriptExceptionMessage")).and_then(|value| value.downcast::<objc2_foundation::NSString>().ok()).map(|value| value.to_string()).unwrap_or_else(|| util::error_text(error));
                    return reply.send(json!({ "error": message }));
                }
                let text = unsafe { value.as_ref() }.and_then(|value| value.downcast_ref::<objc2_foundation::NSString>()).map(|text| text.to_string()).unwrap_or_else(|| "null".to_string());
                reply.send(json!({ "value": serde_json::from_str::<Value>(&text).unwrap_or(Value::Null) }));
            });
            let page = web.clone();
            crate::rest::awake(&web, move || unsafe { page.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(&ns(&body), None, None, &world, Some(&done)) });
        }
        // A picture of one web view, or with no target, of the whole window as it looks.
        "shot" => {
            let path = word("path");
            if path.is_empty() {
                return reply.send(json!({ "error": "no path" }));
            }
            if asked.get("target").is_some() {
                let Some(web) = target_web(asked) else { return reply.send(json!({ "error": "no such view" })) };
                snapshot(&web, move |image| match image {
                    Some(image) => reply.send(save_png(&image, &path)),
                    None => reply.send(json!({ "error": "no snapshot" })),
                });
            } else {
                composite(path, reply);
            }
        }
        "state" => reply.send(state()),
        // The processes Drift's pages run in, for measuring: WebKit's own, which launchd starts,
        // so they can't be told apart from other apps' by their parent.
        "pids" => reply.send(pids()),
        // Takes the window off the screen and puts it back behind the others, to see pages rest
        // without covering anything of the person's.
        "order" => {
            let Some(window) = app(|app| app.window.clone()) else { return reply.send(json!({ "error": "no window" })) };
            if word("to") == "out" {
                window.orderOut(None);
            } else {
                window.orderBack(None);
            }
            reply.send(json!({ "ok": true, "visible": window.isVisible() }));
        }
        // Which view a click at a place in the window (points from the top left) would go to,
        // asked of AppKit as a click would ask it.
        "hit" => {
            let found = window::hit_view(number("x"), number("y"));
            reply.send(json!({ "view": found.as_deref().map_or(Value::Null, window::which), "rule": crate::app::app(|app| match app.at(number("x"), number("y")) { Target::Ui => json!("ui"), Target::Page(id) => json!(id) }) }));
        }
        // A click at a place in the window, given to the view AppKit says it's for, without
        // moving the real mouse or bringing Drift forward.
        "click" => {
            let (x, y) = (number("x"), number("y"));
            let Some((window, content)) = place(asked) else { return reply.send(json!({ "error": "no window" })) };
            let Some(view) = window::hit_in(&content, x, y) else { return reply.send(json!({ "error": "nothing there" })) };
            let at = content.convertPoint_toView(NSPoint::new(x, y), None);
            let mut flags = objc2_app_kit::NSEventModifierFlags::empty();
            for (name, flag) in [("command", objc2_app_kit::NSEventModifierFlags::Command), ("shift", objc2_app_kit::NSEventModifierFlags::Shift), ("alt", objc2_app_kit::NSEventModifierFlags::Option)] {
                if asked.get(name).and_then(Value::as_bool).unwrap_or(false) {
                    flags |= flag;
                }
            }
            let count = asked.get("count").and_then(Value::as_i64).unwrap_or(1) as isize;
            let right = word("button") == "right";
            let (down, up) = if right { (objc2_app_kit::NSEventType::RightMouseDown, objc2_app_kit::NSEventType::RightMouseUp) } else { (objc2_app_kit::NSEventType::LeftMouseDown, objc2_app_kit::NSEventType::LeftMouseUp) };
            let number = window.windowNumber();
            // Made now, as a real press is: the interface goes by when that was.
            let when = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
            let make = |kind| objc2_app_kit::NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(kind, at, flags, when, number, None, 0, count, 1.0);
            let which = window::which(&view);
            if let (Some(press), Some(release)) = (make(down), make(up)) {
                unsafe {
                    if right {
                        let _: () = msg_send![&*view, rightMouseDown: &*press];
                        let _: () = msg_send![&*view, rightMouseUp: &*release];
                    } else {
                        let _: () = msg_send![&*view, mouseDown: &*press];
                        let _: () = msg_send![&*view, mouseUp: &*release];
                    }
                }
            }
            reply.send(json!({ "view": which }));
        }
        // The mouse over a place, as the page there would hear of it.
        "hover" => {
            let (x, y) = (number("x"), number("y"));
            let Some((window, content)) = place(asked) else { return reply.send(json!({ "error": "no window" })) };
            let Some(view) = window::hit_in(&content, x, y) else { return reply.send(json!({ "error": "nothing there" })) };
            let at = content.convertPoint_toView(NSPoint::new(x, y), None);
            let moved = objc2_app_kit::NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                objc2_app_kit::NSEventType::MouseMoved, at, objc2_app_kit::NSEventModifierFlags::empty(), 0.0, window.windowNumber(), None, 0, 0, 0.0,
            );
            if let Some(moved) = moved {
                let _: () = unsafe { msg_send![&*view, mouseMoved: &*moved] };
            }
            reply.send(json!({ "view": window::which(&view) }));
        }
        // A press at one place, a drag in steps, and a release at another, all given to the
        // view under the press, as a real drag is.
        "drag" => {
            let (x, y, to_x, to_y) = (number("x"), number("y"), number("toX"), number("toY"));
            let Some(view) = window::hit_view(x, y) else { return reply.send(json!({ "error": "nothing there" })) };
            let Some(window) = app(|app| app.window.clone()) else { return reply.send(json!({ "error": "no window" })) };
            let Some(content) = window::content_view() else { return reply.send(json!({ "error": "no window" })) };
            let number = window.windowNumber();
            let event = move |kind, x: f64, y: f64| {
                let at = content.convertPoint_toView(NSPoint::new(x, y), None);
                objc2_app_kit::NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(kind, at, objc2_app_kit::NSEventModifierFlags::empty(), 0.0, number, None, 0, 1, 1.0)
            };
            if let Some(press) = event(objc2_app_kit::NSEventType::LeftMouseDown, x, y) {
                let _: () = unsafe { msg_send![&*view, mouseDown: &*press] };
            }
            // The steps go a frame apart, so the page sees a drag rather than a jump.
            let steps = 12;
            for step in 1..=steps {
                let (view, event) = (view.clone(), event.clone());
                let share = step as f64 / steps as f64;
                after(16 * step, move || {
                    if let Some(moved) = event(objc2_app_kit::NSEventType::LeftMouseDragged, x + (to_x - x) * share, y + (to_y - y) * share) {
                        let _: () = unsafe { msg_send![&*view, mouseDragged: &*moved] };
                    }
                });
            }
            let which = window::which(&view);
            after(16 * (steps + 2), move || {
                if let Some(release) = event(objc2_app_kit::NSEventType::LeftMouseUp, to_x, to_y) {
                    let _: () = unsafe { msg_send![&*view, mouseUp: &*release] };
                }
                reply.send(json!({ "view": which }));
            });
        }
        // A shortcut, by the name the interface knows it by, as if pressed.
        "key" => {
            crate::host::press(&word("name"));
            reply.send(json!({ "ok": true }));
        }
        // A key press given to the window, as the keyboard would: through Drift's shortcut
        // handling first.
        "press" => {
            let Some((window, _)) = place(asked) else { return reply.send(json!({ "error": "no window" })) };
            let mut flags = objc2_app_kit::NSEventModifierFlags::empty();
            for (name, flag) in [("command", objc2_app_kit::NSEventModifierFlags::Command), ("shift", objc2_app_kit::NSEventModifierFlags::Shift), ("alt", objc2_app_kit::NSEventModifierFlags::Option), ("ctrl", objc2_app_kit::NSEventModifierFlags::Control)] {
                if asked.get(name).and_then(Value::as_bool).unwrap_or(false) {
                    flags |= flag;
                }
            }
            let chars = word("chars");
            // A dead key, such as Option-E, gives no characters of its own; the key it marks
            // is what it would type without its modifiers.
            let plain = asked.get("plain").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| chars.clone());
            let code = number("code") as u16;
            let make = |kind| {
                objc2_app_kit::NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    kind, NSPoint::new(0.0, 0.0), flags, 0.0, window.windowNumber(), None, &ns(&chars), &ns(&plain), false, code,
                )
            };
            let Some(event) = make(objc2_app_kit::NSEventType::KeyDown) else { return reply.send(json!({ "error": "no event" })) };
            // As AppKit would deliver it: Drift's shortcuts first, then whatever has the keyboard
            // in Drift's window. Straight to the window, since in test mode it's never the key
            // window, and AppKit gives keys only to that.
            // Menu shortcuts come after Drift's own, as AppKit gives them out.
            let menu = || objc2_app_kit::NSApplication::sharedApplication(mtm).mainMenu().is_some_and(|menu| menu.performKeyEquivalent(&event));
            if !crate::host::handle_key(&event) && (flags.is_empty() || !menu()) {
                window.sendEvent(&event);
                // Let go of again. AppKit gives no such event for a key held with Command.
                if let Some(up) = make(objc2_app_kit::NSEventType::KeyUp).filter(|_| !flags.contains(objc2_app_kit::NSEventModifierFlags::Command)) {
                    window.sendEvent(&up);
                }
            }
            let _ = mtm;
            reply.send(json!({ "ok": true }));
        }
        "resize" => {
            let Some(window) = app(|app| app.window.clone()) else { return reply.send(json!({ "error": "no window" })) };
            window.setContentSize(NSSize::new(number("w"), number("h")));
            after(300, move || reply.send(state()));
        }
        "close" => {
            crate::host::close_window();
            after(1200, move || reply.send(state()));
        }
        "reopen" => {
            crate::host::bring_back();
            after(2500, move || reply.send(state()));
        }
        "fullscreen" => {
            if let Some(window) = app(|app| app.window.clone()) {
                window.toggleFullScreen(None);
            }
            after(1500, move || reply.send(state()));
        }
        "quit" => {
            reply.send(json!({ "ok": true }));
            after(50, crate::host::quit_app);
        }
        "open" => {
            let urls: Vec<String> = asked.get("urls").and_then(Value::as_array).map(|urls| urls.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            crate::bridge::open_from_outside(urls);
            reply.send(json!({ "ok": true }));
        }
        "menu" => reply.send(menu_titles()),
        "pdf" => {
            web::print_to(&word("target"), Some(&word("path")));
            after(2500, move || reply.send(json!({ "ok": true })));
        }
        // The sheet over the window (an alert, the print panel): its words, buttons and fields.
        // With `fill`, those go in its fields in order; with `press`, its button with that title
        // is pressed, as a click would.
        "sheet" => {
            let Some((window, _)) = place(asked) else { return reply.send(json!({ "error": "no window" })) };
            let Some(sheet) = window.attachedSheet() else { return reply.send(Value::Null) };
            let Some(content) = sheet.contentView() else { return reply.send(Value::Null) };
            let mut found = (Vec::new(), Vec::new(), Vec::new());
            gather(&content, &mut found);
            let (words, buttons, fields) = found;
            if let Some(values) = asked.get("fill").and_then(Value::as_array) {
                for (field, value) in fields.iter().zip(values) {
                    field.setStringValue(&ns(value.as_str().unwrap_or("")));
                }
            }
            let titles: Vec<String> = buttons.iter().map(|button| button.title().to_string()).collect();
            if let Some(button) = buttons.iter().find(|button| button.title().to_string() == word("press")) {
                unsafe { button.performClick(None) };
            }
            reply.send(json!({ "words": words, "buttons": titles, "fields": fields.len() }));
        }
        // One of the Edit menu's actions (copy:, paste:, selectAll:, undo:), sent where the menu
        // sends it when Drift's window has the keyboard: to what has the keyboard in it.
        "edit" => {
            let Some(window) = app(|app| app.window.clone()) else { return reply.send(json!({ "error": "no window" })) };
            let action = objc2::runtime::Sel::register(&std::ffi::CString::new(word("action")).unwrap_or_default());
            let done = window.firstResponder().is_some_and(|responder| unsafe { responder.tryToPerform_with(action, None) });
            reply.send(json!({ "done": done }));
        }
        "context" => {
            // What Drift does to a page's right-click menu, on a made-up menu with WebKit's
            // items for a link.
            let Some(web) = target_web(asked) else { return reply.send(json!({ "error": "no such view" })) };
            *web.ivars().clicked.borrow_mut() = asked.get("clicked").cloned();
            let menu = objc2_app_kit::NSMenu::new(mtm);
            for name in ["WKMenuItemIdentifierOpenLinkInNewWindow", "WKMenuItemIdentifierDownloadLinkedFile", "WKMenuItemIdentifierCopyLink", "WKMenuItemIdentifierOpenImageInNewWindow", "WKMenuItemIdentifierOpenFrameInNewWindow"] {
                let item = unsafe { objc2_app_kit::NSMenuItem::initWithTitle_action_keyEquivalent(objc2_app_kit::NSMenuItem::alloc(mtm), &ns(name), None, &ns("")) };
                item.setIdentifier(Some(&ns(name)));
                menu.addItem(&item);
            }
            crate::pages::fill_menu(&web, &menu);
            let titles: Vec<String> = menu.itemArray().iter().map(|item| item.title().to_string()).collect();
            if let Some(pick) = asked.get("pick").and_then(Value::as_str)
                && let Some(item) = menu.itemArray().iter().find(|item| item.title().to_string() == pick) {
                    unsafe {
                        if let (Some(target), Some(action)) = (item.target(), item.action()) {
                            let _: () = msg_send![&*target, performSelector: action, withObject: &*item];
                        }
                    }
                }
            reply.send(json!({ "items": titles }));
        }
        other => reply.send(json!({ "error": format!("unknown command {other}") })),
    }
}

fn state() -> Value {
    let (window, layout, focus) = app(|app| (app.window.clone(), app.layout.clone(), app.focus.clone()));
    let views = app(|app| {
        app.views
            .iter()
            .map(|(id, view)| {
                let web: &NSView = &view.web;
                let frame = web.frame();
                (id.clone(), json!({ "x": frame.origin.x, "y": frame.origin.y, "w": frame.size.width, "h": frame.size.height, "shown": view.shown, "hidden": web.isHidden(), "floating": view.floating, "round": view.round, "dead": view.dead, "zoom": view.zoom }))
            })
            .collect::<serde_json::Map<String, Value>>()
    });
    let pages: Vec<(String, Retained<web::WebView>)> = app(|app| app.views.iter().map(|(id, view)| (id.clone(), view.web.clone())).collect());
    let mut views = views;
    for (id, page) in pages {
        if let Some(Value::Object(entry)) = views.get_mut(&id) {
            entry.insert("url".into(), json!(util::url_text(unsafe { page.URL() }.as_deref())));
            entry.insert("title".into(), json!(unsafe { page.title() }.map(|title| title.to_string())));
            entry.insert("audible".into(), json!(web::is_playing(&page)));
            entry.insert("muted".into(), json!(web::is_muted(&page)));
            entry.insert("zoomed".into(), json!(unsafe { page.pageZoom() }));
        }
    }
    let lights = window.as_ref().map(|window| {
        [objc2_app_kit::NSWindowButton::CloseButton, objc2_app_kit::NSWindowButton::MiniaturizeButton, objc2_app_kit::NSWindowButton::ZoomButton]
            .into_iter()
            .filter_map(|kind| window.standardWindowButton(kind))
            .map(|button| {
                let frame = button.convertRect_toView(button.bounds(), None);
                let height = window.contentView().map_or(0.0, |content| content.frame().size.height);
                json!({ "x": frame.origin.x, "y": height - frame.origin.y - frame.size.height, "w": frame.size.width, "h": frame.size.height, "hidden": button.isHidden() })
            })
            .collect::<Vec<_>>()
    });
    json!({
        "visible": window.as_ref().is_some_and(|window| window.isVisible()),
        "key": window.as_ref().is_some_and(|window| window.isKeyWindow()),
        "fullscreen": window.as_ref().is_some_and(|window| window.styleMask().contains(objc2_app_kit::NSWindowStyleMask::FullScreen)),
        "frame": window.as_ref().map(|window| { let frame = window.frame(); json!({ "x": frame.origin.x, "y": frame.origin.y, "w": frame.size.width, "h": frame.size.height }) }),
        "content": window::content_view().map(|content| { let size = content.bounds().size; json!({ "w": size.width, "h": size.height }) }),
        "scale": window::backing_scale(),
        "ready": app(|app| app.ui_ready),
        "hasUi": app(|app| app.ui.is_some()),
        "focus": match focus { Target::Ui => json!("ui"), Target::Page(id) => json!(id) },
        "order": app(|app| app.order.clone()),
        "panes": layout.panes.iter().map(|pane| json!({ "id": pane.id, "x": pane.rect.x, "y": pane.rect.y, "w": pane.rect.w, "h": pane.rect.h, "round": pane.round })).collect::<Vec<_>>(),
        "overlay": layout.overlay,
        "only": layout.only,
        "covers": layout.covers.len(),
        "lightsAt": layout.lights.map(|(x, y)| json!({ "x": x, "y": y })),
        "lights": lights,
        "views": views,
        "minis": crate::mini::pages(),
        "downloads": crate::downloads::state(),
        "subviews": window::content_view().map(|content| content.subviews().iter().map(|view| window::which(&view)).collect::<Vec<_>>()),
    })
}

/// The words, buttons and text fields in a view, from the top.
fn gather(view: &objc2_app_kit::NSView, found: &mut (Vec<String>, Vec<Retained<objc2_app_kit::NSButton>>, Vec<Retained<objc2_app_kit::NSTextField>>)) {
    for child in view.subviews().iter() {
        if child.isHidden() {
            continue;
        }
        if let Some(button) = child.downcast_ref::<objc2_app_kit::NSButton>() {
            if !button.title().is_empty() {
                found.1.push(button.retain());
            }
        } else if let Some(field) = child.downcast_ref::<objc2_app_kit::NSTextField>() {
            if field.isEditable() {
                found.2.push(field.retain());
            } else if !field.stringValue().is_empty() {
                found.0.push(field.stringValue().to_string());
            }
        }
        gather(&child, found);
    }
}

fn menu_titles() -> Value {
    let Some(mtm) = MainThreadMarker::new() else { return Value::Null };
    let Some(bar) = objc2_app_kit::NSApplication::sharedApplication(mtm).mainMenu() else { return Value::Null };
    Value::Array(
        bar.itemArray()
            .iter()
            .map(|top| {
                let items: Vec<Value> = top
                    .submenu()
                    .map(|menu| menu.itemArray().iter().filter(|item| !item.isSeparatorItem() && !item.isHidden() && !item.isAlternate()).map(|item| json!(format!("{}{}", item.title(), shortcut_label(&item)))).collect())
                    .unwrap_or_default();
                json!({ "title": top.title().to_string(), "items": items })
            })
            .collect(),
    )
}

fn shortcut_label(item: &objc2_app_kit::NSMenuItem) -> String {
    let key = item.keyEquivalent().to_string();
    if key.is_empty() {
        return String::new();
    }
    let mods = item.keyEquivalentModifierMask();
    let mut label = String::from("  ");
    for (flag, sign) in [(objc2_app_kit::NSEventModifierFlags::Control, "\u{2303}"), (objc2_app_kit::NSEventModifierFlags::Option, "\u{2325}"), (objc2_app_kit::NSEventModifierFlags::Shift, "\u{21e7}"), (objc2_app_kit::NSEventModifierFlags::Command, "\u{2318}")] {
        if mods.contains(flag) {
            label.push_str(sign);
        }
    }
    label.push_str(&key.to_uppercase());
    label
}

fn snapshot(web: &web::WebView, then: impl FnOnce(Option<Retained<NSImage>>) + 'static) {
    let then = RefCell::new(Some(then));
    let done = RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
        let image = unsafe { image.as_ref() }.map(|image| image.retain());
        if let Some(then) = then.borrow_mut().take() {
            then(image);
        }
    });
    let page = web.retain();
    crate::rest::awake(web, move || unsafe { page.takeSnapshotWithConfiguration_completionHandler(None, &done) });
}

fn save_png(image: &NSImage, path: &str) -> Value {
    let Some(tiff) = image.TIFFRepresentation() else { return json!({ "error": "no image" }) };
    let Some(rep) = NSBitmapImageRep::imageRepWithData(&tiff) else { return json!({ "error": "no image" }) };
    write_rep(&rep, path)
}

fn write_rep(rep: &NSBitmapImageRep, path: &str) -> Value {
    let properties = NSDictionary::new();
    let Some(png) = (unsafe { rep.representationUsingType_properties(objc2_app_kit::NSBitmapImageFileType::PNG, &properties) }) else { return json!({ "error": "no png" }) };
    match std::fs::write(path, png.to_vec()) {
        Ok(()) => json!({ "path": path, "w": rep.pixelsWide(), "h": rep.pixelsHigh() }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

/// The window as it looks: the pages, the interface over them, the pages that float, and the
/// window's own buttons, drawn together from each web view's snapshot. Nothing is read from
/// the screen.
fn composite(path: String, reply: Reply) {
    let Some(content) = window::content_view() else { return reply.send(json!({ "error": "no window" })) };
    // The views in the order they're drawn, back to front, that are showing.
    let views: Vec<(Retained<web::WebView>, NSRect, f64)> = content
        .subviews()
        .iter()
        .filter(|view| !view.isHidden())
        .filter_map(|view| {
            let pointer = Retained::as_ptr(&view).cast::<objc2_web_kit::WKWebView>();
            app(|app| app.ui.iter().chain(app.views.values()).find(|each| std::ptr::eq(Retained::as_ptr(&each.web).cast(), pointer)).map(|each| (each.web.clone(), view.frame(), each.round)))
        })
        .collect();
    let images: Rc<RefCell<Vec<Option<Retained<NSImage>>>>> = Rc::new(RefCell::new(vec![None; views.len()]));
    let left = Rc::new(RefCell::new(views.len()));
    if views.is_empty() {
        return reply.send(json!({ "error": "nothing showing" }));
    }
    let views = Rc::new(views);
    for (index, (web, _, _)) in views.iter().enumerate() {
        let (images, left, views, path, reply) = (images.clone(), left.clone(), views.clone(), path.clone(), reply.clone());
        snapshot(web, move |image| {
            images.borrow_mut()[index] = image;
            *left.borrow_mut() -= 1;
            if *left.borrow() == 0 {
                reply.send(draw(&views, &images.borrow(), &path));
            }
        });
    }
}

fn draw(views: &[(Retained<web::WebView>, NSRect, f64)], images: &[Option<Retained<NSImage>>], path: &str) -> Value {
    let Some(content) = window::content_view() else { return json!({ "error": "no window" }) };
    let Some(window) = app(|app| app.window.clone()) else { return json!({ "error": "no window" }) };
    let size = content.bounds().size;
    let scale = window.backingScaleFactor();
    let (wide, high) = ((size.width * scale) as isize, (size.height * scale) as isize);
    let rep: Option<Retained<NSBitmapImageRep>> = unsafe {
        msg_send![NSBitmapImageRep::alloc(), initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(), pixelsWide: wide, pixelsHigh: high, bitsPerSample: 8isize, samplesPerPixel: 4isize, hasAlpha: true, isPlanar: false, colorSpaceName: &*ns("NSDeviceRGBColorSpace"), bytesPerRow: 0isize, bitsPerPixel: 0isize]
    };
    let Some(rep) = rep else { return json!({ "error": "no bitmap" }) };
    rep.setSize(size);
    let Some(context) = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep) else { return json!({ "error": "no context" }) };
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    // The window's own colour, under everything.
    if let Some(colour) = window.backgroundColor().into() {
        let colour: Retained<NSColor> = colour;
        colour.setFill();
        NSBezierPath::fillRect(NSRect::new(NSPoint::new(0.0, 0.0), size));
    }
    let flip = |frame: NSRect| NSRect::new(NSPoint::new(frame.origin.x, size.height - frame.origin.y - frame.size.height), frame.size);
    for ((_, frame, round), image) in views.iter().zip(images) {
        let Some(image) = image else { continue };
        let place = flip(*frame);
        NSGraphicsContext::saveGraphicsState_class();
        if *round > 0.0 {
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(place, *round, *round).addClip();
        }
        image.drawInRect(place);
        NSGraphicsContext::restoreGraphicsState_class();
    }
    // The window's three buttons are drawn by macOS, out of WebKit's reach: they're marked
    // here by circles where they are, coloured as in a window in front.
    let key_colours = [(1.0, 0.373, 0.341), (0.996, 0.737, 0.18), (0.157, 0.784, 0.251)];
    for (kind, (red, green, blue)) in [objc2_app_kit::NSWindowButton::CloseButton, objc2_app_kit::NSWindowButton::MiniaturizeButton, objc2_app_kit::NSWindowButton::ZoomButton].into_iter().zip(key_colours) {
        let Some(button) = window.standardWindowButton(kind) else { continue };
        if button.isHidden() {
            continue;
        }
        let at = button.convertRect_toView(button.bounds(), None);
        let circle = NSRect::new(NSPoint::new(at.origin.x + 1.0, at.origin.y + 1.0), NSSize::new(at.size.width - 2.0, at.size.height - 2.0));
        NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0).setFill();
        NSBezierPath::bezierPathWithOvalInRect(circle).fill();
    }
    NSGraphicsContext::restoreGraphicsState_class();
    write_rep(&rep, path)
}

/// A process number WebKit gives for testing, if this WebKit has the selector.
fn pid_of(object: &objc2::runtime::AnyObject, selector: objc2::runtime::Sel) -> Option<i32> {
    if !web::responds(object, selector) {
        return None;
    }
    let send: unsafe extern "C-unwind" fn(*const objc2::runtime::AnyObject, objc2::runtime::Sel) -> i32 = unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as unsafe extern "C-unwind" fn()) };
    Some(unsafe { send(object, selector) }).filter(|pid| *pid > 0)
}

fn pids() -> Value {
    let webs: Vec<(String, Retained<web::WebView>)> = app(|app| app.ui.iter().map(|ui| ("ui".to_string(), ui.web.clone())).chain(app.views.iter().map(|(id, view)| (id.clone(), view.web.clone()))).collect());
    let mut views = serde_json::Map::new();
    let mut gpu = None;
    let mut network = None;
    for (id, web) in &webs {
        let object: &objc2::runtime::AnyObject = web;
        views.insert(id.clone(), json!(pid_of(object, objc2::sel!(_webProcessIdentifier))));
        gpu = gpu.or_else(|| pid_of(object, objc2::sel!(_gpuProcessIdentifier)));
        network = network.or_else(|| pid_of(object, objc2::sel!(_networkProcessIdentifier)));
    }
    json!({ "main": std::process::id(), "views": views, "gpu": gpu, "network": network })
}
