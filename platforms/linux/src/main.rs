//! Drift: a light web browser. A GTK window, WebKitGTK for the pages, and one more web view over
//! them for the interface.
//!
//! One copy runs at a time. Starting Drift again hands any addresses to the copy that's running,
//! and `drift --quit` asks it to close.

#![cfg(target_os = "linux")]

mod agents;
mod app;
mod block;
mod bridge;
mod door;
mod downloads;
mod fetch;
mod fonts;
mod grab;
mod import;
mod jars;
mod keys;
mod leave;
mod links;
mod lists;
mod live;
mod lock;
mod look;
mod media;
mod menu;
mod mini;
mod net;
mod notify;
mod onepassword;
mod outlook;
mod page;
mod peek;
mod permit;
mod pipe;
mod private;
mod rest;
mod secure;
mod stage;
mod sync;
mod update;
mod util;
mod view;

use gtk::gio;
use gtk::gio::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::path::Path;

/// What the desktop knows Drift by: the name of its `.desktop` file and its icon.
pub const ID: &str = "io.github.beroris.drift";

thread_local! {
    static OPENING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// What was asked for as Drift started: addresses and files to open.
pub fn startup_addresses() -> Vec<String> {
    OPENING.take()
}

/// The addresses among a command's words. A file is named from the folder the command ran in.
fn addresses(words: &[String], folder: Option<&Path>) -> Vec<String> {
    let whole = |word: &String| {
        if word.contains("://") {
            return word.clone();
        }
        let path = folder.map_or_else(|| word.into(), |folder| folder.join(word));
        if path.is_absolute() && path.exists() { gio::File::for_path(path).uri().to_string() } else { word.clone() }
    };
    words.iter().filter(|word| !word.starts_with('-') && !word.trim().is_empty()).map(whole).collect()
}

/// The name this copy holds on the desktop's bus, which only one can. A copy with its own data
/// folder is its own browser: tests run beside the real one. So is a private window.
fn name() -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut name = ID.to_string();
    if util::apart() {
        let mut hash = DefaultHasher::new();
        util::data_dir().hash(&mut hash);
        name.push_str(&format!(".at{:x}", hash.finish()));
    }
    if private::is() {
        name.push_str(".private");
    }
    name
}

/// Whether a copy of Drift with this data folder is running, asked without starting one.
pub fn running() -> bool {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return false };
    let asked = (name(),).to_variant();
    let kind = glib::VariantTy::new("(b)").ok();
    let answer = bus.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", Some(&asked), kind, gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE);
    answer.ok().and_then(|answer| answer.get::<(bool,)>()).is_some_and(|(has,)| has)
}

unsafe extern "C" {
    /// GLib's own. The Rust crate no longer has it.
    fn g_unix_signal_add(signal: libc::c_int, call: extern "C" fn(*mut libc::c_void) -> libc::c_int, data: *mut libc::c_void) -> libc::c_uint;
}

extern "C" fn asked_to_end(_: *mut libc::c_void) -> libc::c_int {
    bridge::quit();
    1
}

/// Takes the name, or finds the copy that has it. One that's just closing may hold it and not
/// answer, so it's asked for again until that one has gone.
fn held() -> gtk::Application {
    let make = || gtk::Application::builder().application_id(name()).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    let mut application = make();
    for _ in 0..20 {
        let Err(error) = application.register(gio::Cancellable::NONE) else { break };
        log!("name: {error}");
        std::thread::sleep(std::time::Duration::from_millis(150));
        application = make();
    }
    application
}

fn main() -> glib::ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.first().map(String::as_str) {
        Some("--version") => {
            println!("Drift {}", env!("CARGO_PKG_VERSION"));
            return glib::ExitCode::SUCCESS;
        }
        // The side of an AI tool's connection that the tool starts. It opens no window.
        Some("mcp") => {
            pipe::mcp();
            return glib::ExitCode::SUCCESS;
        }
        // Run as the administrator, so it comes before anything that reads or writes elsewhere.
        Some(update::PUT_IN) => {
            return match update::put_in_package(&words[1..]) {
                Ok(()) => glib::ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("drift: {error}");
                    glib::ExitCode::FAILURE
                }
            };
        }
        _ => {}
    }
    util::exe();
    std::panic::set_hook(Box::new(|panic| {
        let _ = util::write(&util::data_dir().join("crash.txt"), panic.to_string().as_bytes());
        util::log(&format!("PANIC {panic}"));
        eprintln!("{panic}");
    }));
    if words.first().map(String::as_str) == Some(block::MAKE) {
        return if block::make(words.get(1).map_or("", String::as_str)) { glib::ExitCode::SUCCESS } else { glib::ExitCode::FAILURE };
    }
    fonts::start();
    // GTK looks for every Vulkan driver there is, which on a laptop with two graphics cards wakes
    // the one that sleeps, and holds the first window back by seconds. OpenGL does all Drift draws.
    if std::env::var_os("GDK_DISABLE").is_none() && std::env::var_os("GSK_RENDERER").is_none() {
        // SAFETY: nothing that reads this is running yet.
        unsafe { std::env::set_var("GDK_DISABLE", "vulkan") };
    }
    glib::set_application_name("Drift");
    // The desktop finds the icon for a window by this.
    glib::set_prgname(Some(ID));
    let application = held();
    application.connect_command_line(|application, command| {
        let words: Vec<String> = command.arguments().into_iter().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
        let running = app::window().is_some();
        if words.iter().any(|word| word == "--quit") {
            if running {
                bridge::quit();
            }
            return glib::ExitCode::SUCCESS;
        }
        let asked = addresses(&words, command.cwd().as_deref());
        if running {
            bridge::open_from_outside(asked);
        } else {
            OPENING.replace(asked);
            log!("start {}", env!("CARGO_PKG_VERSION"));
            look::watch();
            app::app(|app| app.dark = look::system_dark());
            app::create_window(application);
            view::start();
            door::open();
            sync::start();
            bridge::show_window();
            // Logging out asks programs to end this way, and history may not be written down yet.
            for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                // SAFETY: `asked_to_end` takes nothing and lives as long as Drift. GLib calls it
                // from the main loop, not from inside the signal.
                unsafe { g_unix_signal_add(signal, asked_to_end, std::ptr::null_mut()) };
            }
            if !private::is() {
                update::tidy();
            }
        }
        glib::ExitCode::SUCCESS
    });
    let code = application.run();
    // A new version goes in now that the window has closed, if it needs nobody to say so.
    let settings = app::app(|app| std::mem::take(&mut app.settings));
    if !private::is() && app::app(|app| app.leaving) && update::wanted(&settings) {
        update::put_in();
    }
    // Some settings only take hold when the engine starts, so Drift starts again for them, and for
    // a new version.
    if app::app(|app| app.restart) {
        use std::os::unix::process::CommandExt;
        let mut again = std::process::Command::new(util::exe());
        again.args(private::is().then_some("--private"));
        fonts::leave_out(&mut again);
        let error = again.exec();
        log!("can't start again: {error}");
    }
    code
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_is_opened_from_where_the_command_ran() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let found = super::addresses(&["--private".into(), "https://example.com/".into(), "build.rs".into(), "example.org".into()], Some(folder));
        assert_eq!(found[0], "https://example.com/");
        assert!(found[1].starts_with("file:///") && found[1].ends_with("/platforms/linux/build.rs"));
        assert_eq!(found[2], "example.org");
    }
}
