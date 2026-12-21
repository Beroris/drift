//! Finding fonts quickly.
//!
//! For each new size, weight and language, WebKit looks a font up by going through every name the
//! system's font rules give for it. Ubuntu's give over two hundred for plain sans-serif, one for
//! each script Noto covers, which comes to 70 ms a time: Wikipedia's front page, with its 350
//! languages, took minutes. So Drift has rules of its own. They take in the system's and the
//! person's, then drop the names nothing here has and those that only cover one script. Letters
//! in those scripts are still found, by the letter.

use crate::{log, util};
use std::collections::BTreeSet;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const SYSTEM: &str = "/etc/fonts/fonts.conf";
/// What the font rules can turn into a list of names.
const KINDS: [&str; 6] = ["sans-serif", "serif", "monospace", "system-ui", "cursive", "fantasy"];

/// The rules this copy runs with, when they're Drift's.
static RULES: OnceLock<PathBuf> = OnceLock::new();

#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcConfigCreate() -> *mut c_void;
    fn FcConfigDestroy(config: *mut c_void);
    fn FcConfigParseAndLoad(config: *mut c_void, file: *const c_char, complain: c_int) -> c_int;
    fn FcConfigBuildFonts(config: *mut c_void) -> c_int;
    fn FcConfigSubstitute(config: *mut c_void, pattern: *mut c_void, kind: c_int) -> c_int;
    fn FcConfigGetFonts(config: *mut c_void, set: c_int) -> *const FontSet;
    fn FcPatternCreate() -> *mut c_void;
    fn FcPatternDestroy(pattern: *mut c_void);
    fn FcPatternAddString(pattern: *mut c_void, object: *const c_char, value: *const c_char) -> c_int;
    fn FcPatternGetString(pattern: *mut c_void, object: *const c_char, nth: c_int, value: *mut *mut c_char) -> c_int;
}

#[repr(C)]
struct FontSet {
    count: c_int,
    room: c_int,
    fonts: *const *mut c_void,
}

/// The families a pattern or a font names.
///
/// # Safety
/// `pattern` has to be one of fontconfig's, still in being.
unsafe fn families(pattern: *mut c_void) -> Vec<String> {
    let mut found = Vec::new();
    let mut name: *mut c_char = std::ptr::null_mut();
    while unsafe { FcPatternGetString(pattern, c"family".as_ptr(), found.len() as c_int, &raw mut name) } == 0 {
        found.push(unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned());
    }
    found
}

/// Every name the rules give for a general kind of font, and every family that's installed.
fn read() -> Option<(BTreeSet<String>, BTreeSet<String>)> {
    let file = CString::new(SYSTEM).ok()?;
    let (mut given, mut have) = (BTreeSet::new(), BTreeSet::new());
    // SAFETY: the rules and the patterns are made here, looked at here and put away here. A set
    // of fonts belongs to the rules it came from.
    unsafe {
        let config = FcConfigCreate();
        if config.is_null() {
            return None;
        }
        if FcConfigParseAndLoad(config, file.as_ptr(), 0) == 0 || FcConfigBuildFonts(config) == 0 {
            FcConfigDestroy(config);
            return None;
        }
        for kind in KINDS {
            let pattern = FcPatternCreate();
            let kind = CString::new(kind).unwrap_or_default();
            FcPatternAddString(pattern, c"family".as_ptr(), kind.as_ptr());
            FcConfigSubstitute(config, pattern, 0);
            given.extend(families(pattern));
            FcPatternDestroy(pattern);
        }
        // The system's fonts, then those a program added.
        for set in 0..2 {
            let fonts = FcConfigGetFonts(config, set);
            if let Some(fonts) = fonts.as_ref() {
                for nth in 0..fonts.count as usize {
                    have.extend(families(*fonts.fonts.add(nth)).into_iter().map(|name| name.to_lowercase()));
                }
            }
        }
        FcConfigDestroy(config);
    }
    Some((given, have))
}

/// Whether a family is one of Noto's for a single script. Chinese, Japanese and Korean aren't
/// among them: which of those comes first decides how a character is drawn.
fn one_script(name: &str) -> bool {
    let Some(script) = ["Noto Sans ", "Noto Serif ", "Noto Naskh ", "Noto Nastaliq ", "Noto Kufi "].iter().find_map(|start| name.strip_prefix(start)) else { return false };
    !["CJK", "Mono", "Display", "Math", "Symbols"].iter().any(|kept| script.contains(kept))
}

/// The rules, as fontconfig reads them.
fn rules(given: &BTreeSet<String>, have: &BTreeSet<String>) -> String {
    let mut text = format!("<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<!-- Made by Drift each time it starts. -->\n<fontconfig>\n<include>{SYSTEM}</include>\n");
    for name in given.iter().filter(|name| !KINDS.contains(&name.as_str()) && (one_script(name) || !have.contains(&name.to_lowercase()))) {
        let name = name.replace('&', "&amp;").replace('<', "&lt;");
        // One that was asked for by name comes first, and stays.
        text.push_str(&format!("<match target=\"pattern\"><test qual=\"any\" name=\"family\"><string>{name}</string></test><test qual=\"first\" name=\"family\" compare=\"not_eq\"><string>{name}</string></test><edit name=\"family\" mode=\"delete\"/></match>\n"));
    }
    text.push_str("</fontconfig>\n");
    text
}

fn make(path: &Path) -> bool {
    let Some((given, have)) = read() else { return false };
    let text = rules(&given, &have);
    if std::fs::read_to_string(path).is_ok_and(|kept| kept == text) {
        return true;
    }
    // Moved into place whole, as a page's process may be reading the old one.
    let fresh = path.with_extension("new");
    util::write(&fresh, text.as_bytes()).and_then(|()| std::fs::rename(&fresh, path)).inspect_err(|error| log!("fonts: {error}")).is_ok()
}

/// Has this copy, and the pages it makes, find fonts by Drift's rules. Called before anything
/// else is running. Somebody who set rules for programs themselves keeps theirs.
pub fn start() {
    if ["FONTCONFIG_FILE", "FONTCONFIG_PATH", "FONTCONFIG_SYSROOT"].iter().any(|name| std::env::var_os(name).is_some()) || !Path::new(SYSTEM).is_file() {
        return;
    }
    let path = util::cache_dir().join("fonts.conf");
    if path.is_file() {
        // Fonts come and go. What's found now holds from the next start, so this one isn't kept
        // waiting.
        let path = path.clone();
        std::thread::spawn(move || make(&path));
    } else if !make(&path) {
        return;
    }
    // SAFETY: at the start of `main`. The one thread there is by now doesn't look at these.
    unsafe { std::env::set_var("FONTCONFIG_FILE", &path) };
    let _ = RULES.set(path);
}

/// The file pages have to be let read, if there is one.
pub fn file() -> Option<&'static Path> {
    RULES.get().map(PathBuf::as_path)
}

/// Lets another copy of Drift make its own.
pub fn leave_out(command: &mut std::process::Command) {
    if file().is_some() {
        command.env_remove("FONTCONFIG_FILE");
    }
}

/// Has a page with very many languages find its fonts as if it had few. Each language is one more
/// lookup, and it only changes how Chinese, Japanese and Korean are drawn. A sheet put in like
/// this is let through whatever the page says about styles.
pub const TONGUES: &str = r#"(() => {
  const most = 40;
  const eyes = new MutationObserver(look);
  function look() {
    const seen = document.querySelectorAll('[lang]');
    if (seen.length < most || new Set(Array.from(seen, (each) => each.lang)).size < most) return;
    eyes.disconnect();
    const sheet = new CSSStyleSheet();
    sheet.replaceSync('[lang]:not(:lang(zh), :lang(ja), :lang(ko)) { -webkit-locale: auto !important; }');
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  }
  eyes.observe(document, { childList: true, subtree: true });
  addEventListener('DOMContentLoaded', () => { look(); eyes.disconnect(); }, { once: true });
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn names_that_help_nobody_go() {
        let text = rules(&set(&["Noto Sans", "Noto Sans Adlam", "Noto Sans CJK JP", "Verdana", "A&B", "sans-serif"]), &set(&["noto sans", "noto sans adlam", "noto sans cjk jp"]));
        let gone = |name: &str| text.contains(&format!("<string>{name}</string>"));
        assert!(gone("Noto Sans Adlam") && gone("Verdana") && gone("A&amp;B"));
        assert!(!gone("Noto Sans") && !gone("Noto Sans CJK JP") && !gone("sans-serif"));
    }

    #[test]
    fn this_system_can_be_read() {
        let Some((given, have)) = read() else { return };
        assert!(given.contains("sans-serif") && !have.is_empty());
    }
}
