//! Drift for macOS: a thin host around WKWebView. The interface is the same web page as on
//! Windows (`ui/`), and talks to this host in the same messages.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

#[cfg(target_os = "macos")]
mod agents;
#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod banners;
#[cfg(target_os = "macos")]
mod bridge;
#[cfg(target_os = "macos")]
mod crx;
#[cfg(target_os = "macos")]
mod door;
#[cfg(target_os = "macos")]
mod downloads;
#[cfg(target_os = "macos")]
mod ext;
#[cfg(target_os = "macos")]
mod fetch;
#[cfg(target_os = "macos")]
mod host;
#[cfg(target_os = "macos")]
mod import;
#[cfg(target_os = "macos")]
mod jars;
#[cfg(target_os = "macos")]
mod keys;
#[cfg(target_os = "macos")]
mod layout;
#[cfg(target_os = "macos")]
mod leave;
#[cfg(target_os = "macos")]
mod line;
#[cfg(target_os = "macos")]
mod links;
#[cfg(target_os = "macos")]
mod live;
#[cfg(target_os = "macos")]
mod lock;
#[cfg(target_os = "macos")]
mod media;
#[cfg(target_os = "macos")]
mod menu;
#[cfg(target_os = "macos")]
mod mini;
#[cfg(target_os = "macos")]
mod net;
#[cfg(target_os = "macos")]
mod notify;
#[cfg(target_os = "macos")]
mod page;
#[cfg(target_os = "macos")]
mod pages;
#[cfg(target_os = "macos")]
mod peek;
#[cfg(target_os = "macos")]
mod pipe;
#[cfg(target_os = "macos")]
mod private;
#[cfg(target_os = "macos")]
mod rest;
#[cfg(target_os = "macos")]
mod secure;
#[cfg(target_os = "macos")]
mod sync;
#[cfg(all(target_os = "macos", feature = "trial"))]
mod trial;
#[cfg(target_os = "macos")]
mod update;
#[cfg(target_os = "macos")]
mod util;
#[cfg(target_os = "macos")]
mod web;
#[cfg(target_os = "macos")]
mod window;
mod wire;

#[cfg(target_os = "macos")]
fn main() {
    use objc2::MainThreadMarker;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

    // For AI tools: words in and out, and no window or Dock icon.
    if std::env::args().nth(1).is_some_and(|first| first == "mcp") {
        return pipe::mcp();
    }
    // An update asks this of a new version before it goes in.
    if std::env::args().nth(1).is_some_and(|first| first == "--version") {
        return println!("Drift {}", env!("CARGO_PKG_VERSION"));
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    if handed_over() {
        return;
    }
    let application = NSApplication::sharedApplication(mtm);
    // A test run never shows in the Dock or takes the keyboard.
    application.setActivationPolicy(if util::quiet() { NSApplicationActivationPolicy::Accessory } else { NSApplicationActivationPolicy::Regular });
    let host = host::delegate(mtm);
    application.setDelegate(Some(ProtocolObject::from_ref(&*host)));
    // Addresses and files named when Drift was started from a shell.
    let named: Vec<String> = std::env::args().skip(1).filter(|word| !word.starts_with('-')).map(|word| address_for(&word)).collect();
    app::app(|app| app.waiting.extend(named));
    application.run();
}

/// An address for something named on the command line: a file that exists, or a web address.
#[cfg(target_os = "macos")]
fn address_for(word: &str) -> String {
    let path = std::path::Path::new(word);
    if path.exists()
        && let Ok(full) = std::fs::canonicalize(path) {
            return util::url_text(Some(&objc2_foundation::NSURL::fileURLWithPath(&util::ns(&full.to_string_lossy()))));
        }
    word.to_string()
}

/// Another Drift of the same kind (ordinary, or a private window) with the same data folder is
/// already running: it's handed what this one was asked to open, and this one stops. macOS does
/// this itself for Drift.app opened from the Finder or with `open`; this covers the program
/// started directly.
#[cfg(target_os = "macos")]
fn handed_over() -> bool {
    let named: Vec<String> = std::env::args().skip(1).filter(|word| !word.starts_with('-')).map(|word| address_for(&word)).collect();
    private::hand(private::is(), &named)
}

#[cfg(not(target_os = "macos"))]
fn main() {}
