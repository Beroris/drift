//! Private windows: browsing that leaves nothing behind.
//!
//! A private window is another run of Drift (`drift --private`), not a second window of this one,
//! so nothing it does can reach the ordinary window's tabs, history or settings. In this run the
//! engine keeps cookies and everything else a site stores in memory, and the files Drift keeps
//! are read but never written.

use crate::log;
use gtk::gdk;
use gtk::gio;
use gtk::gio::prelude::*;
use gtk::prelude::*;
use std::sync::OnceLock;

/// Whether this run of Drift is a private window.
pub fn is() -> bool {
    static PRIVATE: OnceLock<bool> = OnceLock::new();
    *PRIVATE.get_or_init(|| std::env::args().skip(1).any(|argument| argument == "--private"))
}

/// Starts another run. If there's one of that kind already, it gets the addresses and the new
/// one goes away again: see `main.rs`.
fn run(arguments: &[String]) {
    let Ok(exe) = std::env::current_exe() else { return };
    let mut command = std::process::Command::new(exe);
    crate::fonts::leave_out(&mut command);
    command.args(arguments);
    // The new window is meant to come to the front, which the one in front has to allow.
    if let Some(token) = gdk::Display::default().and_then(|display| display.app_launch_context().startup_notify_id(None::<&gio::AppInfo>, &[])) {
        command.env("XDG_ACTIVATION_TOKEN", token.as_str()).env("DESKTOP_STARTUP_ID", token.as_str());
    }
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(error) => log!("can't start another: {error}"),
    }
}

/// Opens addresses in the private window, opening that first if it isn't there.
pub fn open(addresses: Vec<String>) {
    run(&[vec!["--private".to_string()], plain(addresses)].concat());
}

/// Opens an address in the ordinary window. For a private window, which has no settings or
/// history pages of its own.
pub fn open_outside(address: String) {
    run(&plain(vec![address]));
}

/// Addresses only: nothing that would be taken for a switch.
fn plain(addresses: Vec<String>) -> Vec<String> {
    addresses.into_iter().filter(|address| !address.starts_with('-')).collect()
}

/// The window's name, which the desktop shows for it.
pub fn title() -> &'static str {
    if is() { "Drift: private window" } else { "Drift" }
}
