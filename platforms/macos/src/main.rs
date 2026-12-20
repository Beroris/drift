//! Drift for macOS: a thin host around WKWebView. The interface is the same web page as on
//! Windows (`ui/`), and talks to this host in the same messages.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod bridge;
#[cfg(target_os = "macos")]
mod crx;
#[cfg(target_os = "macos")]
mod door;
#[cfg(target_os = "macos")]
mod ext;
#[cfg(target_os = "macos")]
mod host;
#[cfg(target_os = "macos")]
mod keys;
#[cfg(target_os = "macos")]
mod layout;
#[cfg(target_os = "macos")]
mod menu;
#[cfg(target_os = "macos")]
mod net;
#[cfg(target_os = "macos")]
mod pages;
#[cfg(target_os = "macos")]
mod util;
#[cfg(target_os = "macos")]
mod web;
#[cfg(target_os = "macos")]
mod window;

#[cfg(target_os = "macos")]
fn main() {
    use objc2::MainThreadMarker;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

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
    if path.exists() {
        if let Ok(full) = std::fs::canonicalize(path) {
            return util::url_text(Some(&objc2_foundation::NSURL::fileURLWithPath(&util::ns(&full.to_string_lossy()))));
        }
    }
    word.to_string()
}

/// Another Drift with the same data folder is already running: it's handed what this one was
/// asked to open, and this one stops. macOS does this itself for Drift.app opened from the Finder
/// or with `open`; this covers the program started directly.
#[cfg(target_os = "macos")]
fn handed_over() -> bool {
    use objc2_app_kit::{NSRunningApplication, NSWorkspace};
    if util::own_profile() || util::quiet() {
        return false;
    }
    let bundle = objc2_foundation::NSBundle::mainBundle();
    let Some(identifier) = bundle.bundleIdentifier() else { return false };
    let me = std::process::id() as i32;
    let others = NSRunningApplication::runningApplicationsWithBundleIdentifier(&identifier);
    let Some(other) = others.iter().find(|other| other.processIdentifier() != me) else { return false };
    let urls: Vec<_> = std::env::args().skip(1).filter(|word| !word.starts_with('-')).filter_map(|word| util::url(&address_for(&word))).collect();
    if !urls.is_empty() {
        if let Some(at) = other.bundleURL() {
            let list = objc2_foundation::NSArray::from_retained_slice(&urls);
            let config = objc2_app_kit::NSWorkspaceOpenConfiguration::configuration();
            NSWorkspace::sharedWorkspace().openURLs_withApplicationAtURL_configuration_completionHandler(&list, &at, &config, None);
        }
    }
    #[allow(deprecated)]
    other.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::ActivateAllWindows);
    true
}

#[cfg(not(target_os = "macos"))]
fn main() {}
