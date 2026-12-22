//! Private windows: browsing that leaves nothing behind.
//!
//! As on Windows, a private window is another run of Drift (`drift --private`), not a second
//! window of this one. In that run every page's data store is one WebKit keeps in memory, and
//! the files Drift keeps are read for the settings and never written.
//!
//! The two runs hand addresses to each other through a socket in the person's own temporary
//! folder, which nobody else on the Mac can open.

use crate::app::from_worker;
use crate::util;
use crate::{bridge, log};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

/// Whether this run of Drift is a private window.
pub fn is() -> bool {
    static PRIVATE: OnceLock<bool> = OnceLock::new();
    *PRIVATE.get_or_init(|| std::env::args().any(|argument| argument == "--private"))
}

pub fn title() -> &'static str {
    if is() { "Drift: private window" } else { "Drift" }
}

/// Where the run that keeps its files where this one does is listening.
fn socket(private: bool) -> PathBuf {
    let digest = crate::crx::sha256(&[util::data_folder().to_string_lossy().as_bytes()]);
    let name: String = digest[..6].iter().map(|byte| format!("{byte:02x}")).collect();
    let folder = util::own_folder(libc::_CS_DARWIN_USER_TEMP_DIR).unwrap_or_else(std::env::temp_dir);
    folder.join(format!("drift-{name}-{}.sock", if private { "p" } else { "m" }))
}

/// Whether an ordinary Drift with this one's data folder is running. Says nothing to it.
pub fn main_running() -> bool {
    UnixStream::connect(socket(false)).is_ok()
}

/// Hands addresses to the other kind of run, or to an earlier one of this kind, which opens them
/// and comes to the front. False if there's none.
pub fn hand(private: bool, addresses: &[String]) -> bool {
    let Ok(mut stream) = UnixStream::connect(socket(private)) else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if writeln!(stream, "{}", json!({ "open": addresses })).is_err() {
        return false;
    }
    let mut line = String::new();
    let _ = BufReader::new(stream).read_line(&mut line);
    let Some(process) = line.trim().parse::<i32>().ok() else { return false };
    // Coming to the front is for the one that's there now to grant.
    if !util::quiet()
        && let Some(other) = objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(process)
    {
        other.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::ActivateAllWindows);
    }
    true
}

/// Listens for addresses handed over by the other kind of run.
pub fn listen() {
    let path = socket(is());
    if UnixStream::connect(&path).is_ok() {
        return log!("another run of this kind is listening");
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(error) => return log!("can't listen for other runs: {error}"),
    };
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let Ok(reading) = stream.try_clone() else { continue };
            let mut line = String::new();
            if BufReader::new(reading).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            let addresses: Vec<String> = message.get("open").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            let _ = writeln!(stream, "{}", std::process::id());
            from_worker(move || if addresses.is_empty() { crate::host::bring_back() } else { bridge::open_from_outside(addresses) });
        }
    });
}

/// Stops listening, as this run ends.
pub fn leave() {
    let _ = std::fs::remove_file(socket(is()));
}

fn run(arguments: &[String]) {
    let bundle = objc2_foundation::NSBundle::mainBundle().bundlePath().to_string();
    let started = if bundle.ends_with(".app") && !util::quiet() && !util::own_profile() {
        std::process::Command::new("/usr/bin/open").args(["-n", &bundle, "--args"]).args(arguments).spawn()
    } else {
        std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(arguments).spawn())
    };
    if let Err(error) = started {
        log!("private: can't start: {error}");
    }
}

/// Opens addresses in the private window, opening that first if it isn't there.
pub fn open(addresses: Vec<String>) {
    if !hand(true, &addresses) {
        run(&[vec!["--private".to_string()], addresses].concat());
    }
}

/// Opens addresses in the ordinary window. For a private window, which has no settings or
/// history pages of its own.
pub fn open_outside(addresses: Vec<String>) {
    if !hand(false, &addresses) {
        run(&addresses);
    }
}
