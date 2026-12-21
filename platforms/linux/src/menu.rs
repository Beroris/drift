//! A right click on a page. What was clicked goes to the interface, which draws the menu, with
//! what there is to do about it; the interface says which was picked.

use crate::app::{self, Target, app, emit};
use crate::stage::Sheet;
use crate::{downloads, links, log, mini, util, view};
use gtk::gio;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::RefCell;
use webkit::ContextMenuAction as Stock;
use webkit::prelude::*;

/// Something in the menu, and what picking it does.
#[derive(Clone)]
enum Act {
    /// One of the engine's editing commands.
    Edit(&'static str),
    /// A word in place of one that's spelt wrong.
    Spell(String),
    Copy(String),
    CopyPicture(String),
    Save(String),
    SavePage,
    Print,
    Inspect,
}

struct Open {
    serial: u32,
    id: String,
    acts: Vec<Act>,
}

thread_local! {
    static OPEN: RefCell<(u32, Option<Open>)> = const { RefCell::new((0, None)) };
}

/// The items of a menu as it's put together.
#[derive(Default)]
struct Items {
    list: Vec<Value>,
    acts: Vec<Act>,
}

impl Items {
    fn add(&mut self, name: &str, label: &str, keys: &str, enabled: bool, act: Act) {
        self.list.push(json!({ "name": name, "label": label, "keys": keys, "kind": "command", "command": self.acts.len(), "enabled": enabled, "checked": false }));
        self.acts.push(act);
    }

    fn rule(&mut self) {
        if self.list.last().is_some_and(|last| last["kind"] != "rule") {
            self.list.push(json!({ "name": "", "label": "", "kind": "rule", "enabled": true }));
        }
    }
}

/// A page has been right clicked. False leaves the engine to show a menu of its own.
pub fn asked(id: &str, sheet: &Sheet, menu: &webkit::ContextMenu, hit: &webkit::HitTestResult) -> bool {
    // The interface's menu would be under a page that floats, or in another window.
    if app(|app| app.views.get(id).is_some_and(|view| view.floating)) || mini::has(id) {
        return false;
    }
    // Where it was, unless it was asked for with the keyboard.
    let at = app(|app| app.press.as_ref().filter(|press| press.button == 3).map(|press| press.at)).filter(|(x, y)| app(|app| app.at(*x, *y)) == Target::Page(id.to_string()));
    let at = at.or_else(|| sheet.spot().map(|spot| (spot.rect.x + 24.0, spot.rect.y + 24.0))).unwrap_or_default();
    let string = |text: Option<gtk::glib::GString>| text.map(|text| text.to_string()).unwrap_or_default();
    let (link, picture, media) = (string(hit.link_uri()), string(hit.image_uri()), string(hit.media_uri()));
    let editable = hit.context_is_editable();
    let items = menu.items();
    let offered = |action: Stock| items.iter().any(|item| item.stock_action() == action);
    let sound = offered(Stock::DownloadAudioToDisk) || offered(Stock::CopyAudioLinkToClipboard);
    let guesses: Vec<String> = items.iter().filter(|item| item.stock_action() == Stock::SpellingGuess).filter_map(|item| item.title()).map(|title| title.to_string()).collect();
    let (id, sheet) = (id.to_string(), sheet.clone());
    let page = sheet.clone();
    // The engine says that something is selected, but not what. Asked in Drift's own world.
    view::run(&page.clone(), "String(getSelection()).slice(0, 2000)", Some(view::WORLD), move |said| {
        let selection = said.as_str().unwrap_or("").to_string();
        let mut menu = Items::default();
        for guess in guesses {
            menu.add("spelling", &guess, "", true, Act::Spell(guess.clone()));
        }
        menu.rule();
        if !link.is_empty() {
            menu.add("saveLinkAs", "Save link as", "", links::is_web(&link), Act::Save(link.clone()));
            menu.add("copyLinkLocation", "Copy link", "", true, Act::Copy(link.clone()));
            menu.rule();
        }
        if !picture.is_empty() {
            menu.add("saveImageAs", "Save image as", "", true, Act::Save(picture.clone()));
            menu.add("copyImage", "Copy image", "", true, Act::CopyPicture(picture.clone()));
            menu.add("copyImageLocation", "Copy image link", "", !picture.starts_with("data:"), Act::Copy(picture.clone()));
            menu.rule();
        }
        // A video made by the page itself, as most sites' are, has no address anyone else could use.
        if links::is_web(&media) {
            let (save, copy) = if sound { (("saveAudioAs", "Save audio as"), ("copyAudioLocation", "Copy audio link")) } else { (("saveVideoAs", "Save video as"), ("copyVideoLocation", "Copy video link")) };
            menu.add(save.0, save.1, "", true, Act::Save(media.clone()));
            menu.add(copy.0, copy.1, "", true, Act::Copy(media.clone()));
            menu.rule();
        }
        let editor = page.editor_state();
        let can = |of: fn(&webkit::EditorState) -> bool| editor.as_ref().is_none_or(of);
        if editable {
            menu.add("undo", "Undo", "Ctrl+Z", can(webkit::EditorState::is_undo_available), Act::Edit("Undo"));
            menu.add("redo", "Redo", "Ctrl+Shift+Z", can(webkit::EditorState::is_redo_available), Act::Edit("Redo"));
            menu.rule();
            menu.add("cut", "Cut", "Ctrl+X", can(webkit::EditorState::is_cut_available), Act::Edit("Cut"));
            menu.add("copy", "Copy", "Ctrl+C", can(webkit::EditorState::is_copy_available), Act::Edit("Copy"));
            menu.add("paste", "Paste", "Ctrl+V", can(webkit::EditorState::is_paste_available), Act::Edit("Paste"));
            menu.add("pasteAndMatchStyle", "Paste as plain text", "Ctrl+Shift+V", can(webkit::EditorState::is_paste_available), Act::Edit("PasteAsPlainText"));
            menu.add("selectAll", "Select all", "Ctrl+A", true, Act::Edit("SelectAll"));
            menu.rule();
        } else if !selection.trim().is_empty() {
            menu.add("copy", "Copy", "Ctrl+C", true, Act::Edit("Copy"));
            menu.add("print", "Print", "Ctrl+P", true, Act::Print);
            menu.rule();
        } else if link.is_empty() && picture.is_empty() && media.is_empty() {
            menu.add("saveAs", "Save as", "", true, Act::SavePage);
            menu.add("print", "Print", "Ctrl+P", true, Act::Print);
            menu.rule();
        }
        menu.add("inspectElement", "Inspect", "", true, Act::Inspect);
        let serial = OPEN.with(|open| {
            let mut open = open.borrow_mut();
            open.0 += 1;
            open.1 = Some(Open { serial: open.0, id: id.clone(), acts: menu.acts });
            open.0
        });
        let kind = if !picture.is_empty() { "image" } else if !media.is_empty() { if sound { "audio" } else { "video" } } else if !selection.trim().is_empty() { "text" } else { "page" };
        let scale = app(|app| app.scale);
        emit(json!({
            "e": "context", "id": id, "serial": serial, "x": at.0 * scale, "y": at.1 * scale, "kind": kind, "editable": editable, "page": view::address(&page),
            "link": link, "source": if picture.is_empty() { media } else { picture }, "selection": selection, "items": menu.list,
        }));
    });
    true
}

/// The menu has been shut: with one of its items picked, or none.
pub fn picked(serial: u32, command: Option<usize>) {
    let Some(open) = OPEN.with(|open| open.borrow_mut().1.take_if(|open| open.serial == serial)) else { return };
    let Some(sheet) = app::sheet(&open.id) else { return };
    app::focus(Target::Page(open.id.clone()));
    let Some(act) = command.and_then(|command| open.acts.get(command).cloned()) else { return };
    match act {
        Act::Edit(command) => sheet.execute_editing_command(command),
        Act::Spell(word) => sheet.execute_editing_command_with_argument("InsertText", &word),
        Act::Copy(text) => {
            copy(&text);
        }
        Act::CopyPicture(address) => downloads::fetch(&sheet, &address, |path| match path.map(gtk::gdk::Texture::from_filename) {
            Some(Ok(picture)) => {
                if let Some(display) = gtk::gdk::Display::default() {
                    display.clipboard().set_texture(&picture);
                }
            }
            other => log!("no picture to copy: {other:?}"),
        }),
        Act::Save(address) => downloads::save(&sheet, &address),
        Act::SavePage => save_page(&sheet),
        Act::Print => print(&sheet),
        Act::Inspect => {
            if let Some(inspector) = sheet.inspector() {
                inspector.show();
            }
        }
    }
}

/// Puts text on the clipboard.
pub fn copy(text: &str) -> bool {
    let Some(display) = gtk::gdk::Display::default() else { return false };
    display.clipboard().set_text(text);
    true
}

/// Shows the desktop's print dialog.
pub fn print(sheet: &Sheet) {
    let operation = webkit::PrintOperation::new(sheet);
    let window = sheet.root().and_downcast::<gtk::Window>();
    operation.run_dialog(window.as_ref());
}

/// Saves a page as one file, with its pictures in it.
fn save_page(sheet: &Sheet) {
    let title = sheet.title().unwrap_or_default();
    let name = util::free_name(std::path::Path::new("/"), if title.is_empty() { "page" } else { &title });
    let name = format!("{}.mhtml", name.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
    let dialog = gtk::FileDialog::builder().title("Save page as").modal(true).initial_name(name).build();
    if let Some(folder) = util::downloads_chosen() {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
    let page = sheet.clone();
    dialog.save(app::window().as_ref(), gio::Cancellable::NONE, move |chosen| {
        let Ok(file) = chosen else { return };
        page.save_to_file(&file, webkit::SaveMode::Mhtml, gio::Cancellable::NONE, |result| {
            if let Err(error) = result {
                log!("saving a page: {error}");
            }
        });
    });
}

/// A page has gone, and its menu with it.
pub fn closed(id: &str) {
    if let Some(open) = OPEN.with(|open| open.borrow_mut().1.take_if(|open| open.id == id)) {
        emit(json!({ "e": "context", "serial": open.serial, "gone": true }));
    }
}
