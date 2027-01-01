//! Small things everything else leans on: where Drift keeps its files, a log, a few conversions.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

/// A place in the window, in its own units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// A test run, started with `DRIFT_TEST`: its window never asks for the keyboard.
pub fn quiet() -> bool {
    static QUIET: OnceLock<bool> = OnceLock::new();
    *QUIET.get_or_init(|| std::env::var_os("DRIFT_TEST").is_some())
}

/// Where Drift's own program is. It's asked for once, as Drift starts: after an update the system
/// would name the file that was replaced, which is gone.
pub fn exe() -> PathBuf {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| std::env::current_exe().and_then(|exe| exe.canonicalize()).unwrap_or_default()).clone()
}

/// Whether this copy keeps its files where `DRIFT_DATA_DIR` says, apart from the real ones.
pub fn apart() -> bool {
    std::env::var_os("DRIFT_DATA_DIR").is_some()
}

/// One of the folders the desktop sets aside for programs, with Drift's own folder inside.
fn xdg(name: &str, usual: &str) -> PathBuf {
    let base = std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| gtk::glib::home_dir().join(usual));
    base.join("drift")
}

fn made(dir: PathBuf) -> PathBuf {
    use std::os::unix::fs::DirBuilderExt;
    // What's in here says where somebody has been, so it's nobody else's to read.
    let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
    dir
}

/// Where settings, the session and history are kept: `~/.config/drift`.
///
/// `DRIFT_DATA_DIR` moves everything, the browser's own profile included, which is how tests run
/// without touching the real one.
pub fn data_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| made(std::env::var_os("DRIFT_DATA_DIR").map_or_else(|| xdg("XDG_CONFIG_HOME", ".config"), |dir| std::path::absolute(&dir).unwrap_or_else(|_| dir.into())))).clone()
}

/// Where the browser engine keeps cookies and site storage: `~/.local/share/drift/profile`.
pub fn profile_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| made(if apart() { data_dir().join("profile") } else { xdg("XDG_DATA_HOME", ".local/share").join("profile") })).clone()
}

/// Where what can be had again is kept: `~/.cache/drift`.
pub fn cache_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| made(if apart() { data_dir().join("cache") } else { xdg("XDG_CACHE_HOME", ".cache") })).clone()
}

/// Writes a file only its owner can read.
pub fn write(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?.write_all(bytes)
}

/// The folder the desktop keeps downloads in, as `xdg-user-dirs` has it.
pub fn downloads_dir() -> Option<PathBuf> {
    gtk::glib::user_special_dir(gtk::glib::UserDirectory::Downloads).or_else(|| Some(gtk::glib::home_dir().join("Downloads")))
}

/// The folder downloads go to: the one chosen in the settings, or the desktop's own.
pub fn downloads_chosen() -> Option<PathBuf> {
    let chosen = crate::app::app(|app| app.settings.get("downloads").and_then(serde_json::Value::as_str).filter(|folder| !folder.is_empty()).map(PathBuf::from));
    // One that isn't a whole path would be taken from wherever Drift was started.
    if let Some(folder) = chosen.filter(|folder| folder.is_absolute() && folder.is_dir()) {
        return Some(folder);
    }
    let usual = downloads_dir()?;
    let _ = std::fs::create_dir_all(&usual);
    Some(usual)
}

/// Whether `DRIFT_DEV` is set: the interface loads from the `ui` folder on disk and the log is
/// written.
pub fn dev() -> bool {
    static DEV: OnceLock<bool> = OnceLock::new();
    *DEV.get_or_init(|| std::env::var_os("DRIFT_DEV").is_some())
}

/// Adds a line to `drift.log` in the data folder. Only in a debug build or with `DRIFT_DEV`. A
/// private window says it to the terminal instead, as lines can name a site.
pub fn log(line: &str) {
    if !cfg!(debug_assertions) && !dev() {
        return;
    }
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    let since = START.get_or_init(std::time::Instant::now).elapsed().as_millis();
    if crate::private::is() {
        return eprintln!("[{since:>7}] {line}");
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir().join("drift.log")) {
        let _ = writeln!(file, "[{since:>7}] {line}");
    }
}

#[macro_export]
macro_rules! log {
    ($($part:tt)*) => { $crate::util::log(&format!($($part)*)) };
}

/// The version of the browser engine in use, such as `2.52.6`.
pub fn engine() -> String {
    unsafe { format!("{}.{}.{}", webkit::ffi::webkit_get_major_version(), webkit::ffi::webkit_get_minor_version(), webkit::ffi::webkit_get_micro_version()) }
}

/// The system and its version alone, such as "Ubuntu 24.04.1 LTS".
pub fn system() -> String {
    pretty(&std::fs::read_to_string("/etc/os-release").unwrap_or_default())
}

fn pretty(release: &str) -> String {
    let name = release.lines().find_map(|line| line.trim().strip_prefix("PRETTY_NAME=")).map(|name| name.trim_matches(['"', '\'']));
    name.filter(|name| !name.is_empty()).unwrap_or("Linux").chars().take(60).collect()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).filter_map(|at| u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok()).collect()
}

/// Bytes nobody could guess, from the system.
pub fn random<const N: usize>() -> Option<[u8; N]> {
    use std::io::Read;
    let mut bytes = [0u8; N];
    std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes)).ok()?;
    Some(bytes)
}

/// A word a page can't know: what Drift's own scripts are spoken to with.
pub fn word() -> String {
    // Without random bytes there would be a word anyone could say.
    hex(&random::<16>().expect("the system has no random bytes"))
}

/// Bytes as base64 text.
pub fn base64(bytes: &[u8]) -> String {
    gtk::glib::base64_encode(bytes).to_string()
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

/// A name for a file in `folder` that nothing there has: `name`, or `stem (2).ext` and on.
pub fn free_name(folder: &std::path::Path, name: &str) -> PathBuf {
    let plain: String = name.chars().map(|each| if each.is_control() || each == '/' || each == '\\' { '_' } else { each }).collect();
    let mut plain = plain.trim().trim_start_matches('.').to_string();
    // The longest name a file can have here is 255 bytes, and a number may yet be added.
    while plain.len() > 200 {
        let cut = plain.rfind('.').filter(|dot| plain.len() - dot < 20 && *dot > 0).unwrap_or(plain.len());
        let at = plain[..cut].char_indices().next_back().map_or(0, |(at, _)| at);
        plain.remove(at);
    }
    if plain.is_empty() {
        plain = "download".into();
    }
    let dot = plain.rfind('.').filter(|dot| *dot > 0).map(|dot| if plain[..dot].ends_with(".tar") { dot - 4 } else { dot }).unwrap_or(plain.len());
    let (stem, ending) = plain.split_at(dot);
    (1..).map(|nth| folder.join(if nth == 1 { plain.clone() } else { format!("{stem} ({nth}){ending}") })).find(|path| std::fs::symlink_metadata(path).is_err()).unwrap_or_else(|| folder.join(&plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_is_named_by_its_version_alone() {
        assert_eq!(pretty("NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n"), "Ubuntu 24.04.1 LTS");
        assert_eq!(pretty("NAME=x"), "Linux");
    }

    #[test]
    fn names_stay_in_the_folder() {
        let folder = std::env::temp_dir().join(format!("drift-names-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(free_name(&folder, "../../.bashrc"), folder.join("_.._.bashrc"));
        assert_eq!(free_name(&folder, "  "), folder.join("download"));
        std::fs::write(folder.join("a.tar.gz"), "").unwrap();
        assert_eq!(free_name(&folder, "a.tar.gz"), folder.join("a (2).tar.gz"));
        let long = free_name(&folder, &format!("{}.pdf", "é".repeat(300)));
        assert!(long.file_name().unwrap().len() <= 200 && long.extension().unwrap() == "pdf");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn edges_belong_to_one_side() {
        let rect = Rect { x: 1.0, y: 1.0, w: 2.0, h: 2.0 };
        assert!(rect.contains(1.0, 1.0) && !rect.contains(3.0, 1.0));
    }
}
