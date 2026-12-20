//! The menu bar, what Drift's items in right-click menus do, and the list of downloads.

use crate::app::{after, app, emit};
use crate::util::ns;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{NSObject, NSProgressReporting, NSString, NSURL};
use serde_json::{Value, json};
use std::cell::RefCell;

thread_local! {
    static ACTIONS: RefCell<Option<Retained<Actions>>> = const { RefCell::new(None) };
    static WATCHING: RefCell<bool> = const { RefCell::new(false) };
}

define_class!(
    /// Does what the menu bar's items of Drift's own say: each passes the interface the
    /// shortcut it shows.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftActions"]
    pub struct Actions;

    unsafe impl NSObjectProtocol for Actions {}

    impl Actions {
        #[unsafe(method(key:))]
        fn key(&self, item: &NSMenuItem) {
            let Some(name) = item.representedObject().and_then(|object| object.downcast::<NSString>().ok()).map(|text| text.to_string()) else { return };
            let front = app(|app| match &app.focus {
                crate::layout::Target::Page(id) => Some(id.clone()),
                _ => app.front.clone(),
            });
            emit(json!({ "e": "key", "key": name, "id": front }));
        }

        #[unsafe(method(about:))]
        fn about(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                let app = NSApplication::sharedApplication(mtm);
                app.orderFrontStandardAboutPanel(None);
            }
        }

        #[unsafe(method(help:))]
        fn help(&self, _sender: Option<&AnyObject>) {
            if let Some(url) = crate::util::url("https://github.com/Beroris/drift#readme") {
                emit(json!({ "e": "open", "urls": [crate::util::url_text(Some(&url))] }));
            }
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, _item: &NSMenuItem) -> bool {
            app(|app| app.ui_ready)
        }
    }
);

fn actions(mtm: MainThreadMarker) -> Retained<Actions> {
    ACTIONS.with(|kept| kept.borrow_mut().get_or_insert_with(|| unsafe { msg_send![Actions::alloc(mtm), init] }).clone())
}

/// An item that sends `action` up the responder chain (to whatever has the keyboard).
fn system(title: &str, action: Sel, key: &str, mods: NSEventModifierFlags, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &ns(title), Some(action), &ns(key)) };
    item.setKeyEquivalentModifierMask(mods);
    item
}

/// An item of Drift's own: it passes the interface `shortcut`, as the keys it shows would.
fn drift(title: &str, shortcut: &str, key: &str, mods: NSEventModifierFlags, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = system(title, sel!(key:), key, mods, mtm);
    unsafe {
        item.setTarget(Some(&actions(mtm)));
        item.setRepresentedObject(Some(&ns(shortcut)));
    }
    item
}

fn submenu(title: &str, items: Vec<Retained<NSMenuItem>>, mtm: MainThreadMarker) -> (Retained<NSMenuItem>, Retained<NSMenu>) {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns(title));
    for item in items {
        menu.addItem(&item);
    }
    let holder = NSMenuItem::new(mtm);
    holder.setTitle(&ns(title));
    holder.setSubmenu(Some(&menu));
    (holder, menu)
}

fn line(mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    NSMenuItem::separatorItem(mtm)
}

/// Builds the menu bar: Drift, File, Edit, View, History, Tabs, Window, Help.
pub fn build(mtm: MainThreadMarker) {
    let cmd = NSEventModifierFlags::Command;
    let shift = NSEventModifierFlags::Shift;
    let alt = NSEventModifierFlags::Option;
    let ctrl = NSEventModifierFlags::Control;
    let none = NSEventModifierFlags::empty();
    let app = NSApplication::sharedApplication(mtm);
    let bar = NSMenu::new(mtm);

    let about = system("About Drift", sel!(about:), "", none, mtm);
    unsafe { about.setTarget(Some(&actions(mtm))) };
    let services = NSMenu::new(mtm);
    let services_item = NSMenuItem::new(mtm);
    services_item.setTitle(&ns("Services"));
    services_item.setSubmenu(Some(&services));
    app.setServicesMenu(Some(&services));
    let (drift_menu, _) = submenu(
        "Drift",
        vec![
            about,
            line(mtm),
            drift("Settings\u{2026}", "ctrl+,", ",", cmd, mtm),
            drift("Extensions", "ctrl+shift+a", "a", cmd | shift, mtm),
            line(mtm),
            services_item,
            line(mtm),
            system("Hide Drift", sel!(hide:), "h", cmd, mtm),
            system("Hide Others", sel!(hideOtherApplications:), "h", cmd | alt, mtm),
            system("Show All", sel!(unhideAllApplications:), "", none, mtm),
            line(mtm),
            system("Quit Drift", sel!(terminate:), "q", cmd, mtm),
        ],
        mtm,
    );
    bar.addItem(&drift_menu);

    let (file, _) = submenu(
        "File",
        vec![
            drift("New Tab", "ctrl+t", "t", cmd, mtm),
            drift("Open Location\u{2026}", "ctrl+l", "l", cmd, mtm),
            drift("Reopen Closed Tab", "ctrl+shift+t", "t", cmd | shift, mtm),
            line(mtm),
            drift("Close Tab", "ctrl+w", "w", cmd, mtm),
            system("Close Window", sel!(performClose:), "w", cmd | shift, mtm),
            line(mtm),
            drift("Print\u{2026}", "ctrl+p", "p", cmd, mtm),
        ],
        mtm,
    );
    bar.addItem(&file);

    let (edit, _) = submenu(
        "Edit",
        vec![
            system("Undo", sel!(undo:), "z", cmd, mtm),
            system("Redo", sel!(redo:), "z", cmd | shift, mtm),
            line(mtm),
            system("Cut", sel!(cut:), "x", cmd, mtm),
            system("Copy", sel!(copy:), "c", cmd, mtm),
            system("Paste", sel!(paste:), "v", cmd, mtm),
            system("Paste and Match Style", sel!(pasteAsPlainText:), "v", cmd | shift | alt, mtm),
            system("Delete", sel!(delete:), "", none, mtm),
            system("Select All", sel!(selectAll:), "a", cmd, mtm),
            line(mtm),
            drift("Copy Page Address", "ctrl+shift+c", "c", cmd | shift, mtm),
            line(mtm),
            drift("Find\u{2026}", "ctrl+f", "f", cmd, mtm),
            drift("Find Next", "ctrl+g", "g", cmd, mtm),
            drift("Find Previous", "ctrl+shift+g", "g", cmd | shift, mtm),
        ],
        mtm,
    );
    bar.addItem(&edit);

    let (view, _) = submenu(
        "View",
        vec![
            drift("Toggle Sidebar", "ctrl+b", "b", cmd, mtm),
            line(mtm),
            drift("Reload Page", "ctrl+r", "r", cmd, mtm),
            line(mtm),
            drift("Actual Size", "ctrl+0", "0", cmd, mtm),
            drift("Zoom In", "ctrl+=", "=", cmd, mtm),
            drift("Zoom Out", "ctrl+-", "-", cmd, mtm),
            line(mtm),
            drift("Split with Next Tab", "ctrl+alt+v", "v", cmd | alt, mtm),
            drift("Close Split", "ctrl+alt+u", "u", cmd | alt, mtm),
            line(mtm),
            drift("Inspect Page", "ctrl+alt+i", "i", cmd | alt, mtm),
            line(mtm),
            system("Enter Full Screen", sel!(toggleFullScreen:), "f", cmd | ctrl, mtm),
        ],
        mtm,
    );
    bar.addItem(&view);

    let (history, _) = submenu(
        "History",
        vec![
            drift("Back", "alt+left", "[", cmd, mtm),
            drift("Forward", "alt+right", "]", cmd, mtm),
            line(mtm),
            drift("Show All History", "ctrl+h", "y", cmd, mtm),
            drift("Downloads", "ctrl+j", "j", cmd, mtm),
        ],
        mtm,
    );
    bar.addItem(&history);

    let (tabs, _) = submenu(
        "Tabs",
        vec![
            drift("Show Next Tab", "ctrl+pagedown", "]", cmd | shift, mtm),
            drift("Show Previous Tab", "ctrl+pageup", "[", cmd | shift, mtm),
            line(mtm),
            drift("Pin Tab", "ctrl+d", "d", cmd, mtm),
            drift("Make Essential", "ctrl+shift+d", "d", cmd | shift, mtm),
            drift("Mute Tab", "ctrl+shift+m", "m", cmd | shift, mtm),
            line(mtm),
            drift("Next Space", "ctrl+alt+right", "\u{f703}", cmd | alt, mtm),
            drift("Previous Space", "ctrl+alt+left", "\u{f702}", cmd | alt, mtm),
        ],
        mtm,
    );
    bar.addItem(&tabs);

    let (window, window_menu) = submenu(
        "Window",
        vec![
            system("Minimize", sel!(performMiniaturize:), "m", cmd, mtm),
            system("Zoom", sel!(performZoom:), "", none, mtm),
            line(mtm),
            system("Bring All to Front", sel!(arrangeInFront:), "", none, mtm),
        ],
        mtm,
    );
    bar.addItem(&window);
    app.setWindowsMenu(Some(&window_menu));

    let help_item = system("Drift Help", sel!(help:), "?", cmd, mtm);
    unsafe { help_item.setTarget(Some(&actions(mtm))) };
    let (help, help_menu) = submenu("Help", vec![help_item], mtm);
    bar.addItem(&help);
    app.setHelpMenu(Some(&help_menu));

    app.setMainMenu(Some(&bar));
}

/// One of Drift's items in a page's right-click menu was chosen.
pub fn picked(act: Value) {
    let word = |name: &str| act.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let (what, url, id) = (word("do"), word("url"), word("id"));
    // A glance's page opens things for the tab under it.
    match what.as_str() {
        "tab" => crate::pages::open_tab_for(&id, &url, false),
        "background" => crate::pages::open_tab_for(&id, &url, true),
        "glance" => emit(json!({ "e": "glance", "url": url, "id": id })),
        "split" => emit(json!({ "e": "mac", "do": "split", "url": url, "id": id })),
        _ => {}
    }
}

// ---------- Downloads ----------

fn list() -> Value {
    app(|app| {
        Value::Array(
            app.downloads
                .iter()
                .rev()
                .map(|each| {
                    json!({
                        "n": each.number, "name": each.name, "source": each.source,
                        "path": each.path.as_ref().map(|path| path.to_string_lossy().into_owned()),
                        "done": each.done, "failed": each.failed, "running": each.task.is_some(),
                        "bytes": each.bytes, "total": each.total,
                    })
                })
                .collect(),
        )
    })
}

/// Tells the interface where the downloads are.
pub fn report_downloads() {
    emit(json!({ "e": "downloads", "list": list() }));
}

/// Shows the list of downloads: the interface was asked for it.
pub fn show_downloads() {
    emit(json!({ "e": "downloads", "list": list(), "asked": true }));
}

/// Keeps the interface told how downloads are going, every half second while any runs.
pub fn watch_downloads() {
    report_downloads();
    if WATCHING.with(|watching| watching.replace(true)) {
        return;
    }
    after(500, tick);
}

fn tick() {
    let running = app(|app| {
        let mut running = false;
        for each in app.downloads.iter_mut() {
            if let Some(task) = &each.task {
                let progress = task.progress();
                each.bytes = progress.completedUnitCount();
                each.total = progress.totalUnitCount();
                running = true;
            }
        }
        running
    });
    report_downloads();
    if running {
        after(500, tick);
    } else {
        WATCHING.with(|watching| *watching.borrow_mut() = false);
    }
}

fn path_of(number: u32) -> Option<std::path::PathBuf> {
    app(|app| app.downloads.iter().find(|each| each.number == number).and_then(|each| each.path.clone()))
}

/// Shows a downloaded file in the Finder.
pub fn show_download(number: u32) {
    let Some(path) = path_of(number) else { return };
    let url = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
    let list = objc2_foundation::NSArray::from_retained_slice(&[url]);
    objc2_app_kit::NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&list);
}

/// Opens a downloaded file with the app that opens it.
pub fn open_download(number: u32) {
    let Some(path) = path_of(number).filter(|path| path.exists()) else { return };
    let url = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
    objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url);
}

pub fn cancel_download(number: u32) {
    let task = app(|app| app.downloads.iter().find(|each| each.number == number).and_then(|each| each.task.clone()));
    if let Some(task) = task {
        unsafe { task.cancel(None) };
    }
}
