//! Builds the exe's resources, and packs the interface's files into the exe.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=res/drift.rc");
    println!("cargo:rerun-if-changed=res/drift.manifest");
    println!("cargo:rerun-if-changed=res/drift.ico");
    // The exe's version information, from Cargo.toml, so it's only ever written in one place.
    let version = env!("CARGO_PKG_VERSION");
    let numbers: Vec<&str> = version.split(['.', '-']).take(3).collect();
    let mut macros = vec![format!("DRIFT_VERSION=\"{version}\""), format!("DRIFT_VERSION_NUMBERS={},0", numbers.join(","))];
    if Path::new("res/drift.ico").exists() {
        macros.push("DRIFT_HAS_ICON=1".to_string());
    }
    embed_resource::compile("res/drift.rc", &macros).manifest_required().unwrap();

    // Take every DLL the program names from Windows' own folder. See `src/system.rs`.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo:rustc-link-arg=/DEPENDENTLOADFLAG:0x800");
        // These two name others of Windows' own, which aren't covered by that. They're loaded when they're
        // first used, after `main` has set where DLLs come from.
        for dll in ["dcomp.dll", "wtsapi32.dll"] {
            println!("cargo:rustc-link-arg=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg=delayimp.lib");
        println!("cargo:rustc-link-arg=/IGNORE:4199"); // the tests may use neither
    }

    // Every file of the interface, by its path under `ui/`, and the font it's set in.
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let ui = root.join("ui");
    println!("cargo:rerun-if-changed={}", ui.display());
    let mut files = Vec::new();
    collect(&ui, &ui, &mut files);
    files.sort();
    let font = root.join("assets/fonts/GeistVariable.ttf");
    println!("cargo:rerun-if-changed={}", font.display());
    let mut table = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (name, path) in &files {
        writeln!(table, "    ({name:?}, include_bytes!({:?})),", path.display().to_string()).unwrap();
    }
    writeln!(table, "    (\"fonts/Geist.ttf\", include_bytes!({:?})),", font.canonicalize().unwrap().display().to_string()).unwrap();
    table.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("ui_files.rs");
    std::fs::write(out, table).unwrap();
}

fn collect(root: &Path, folder: &Path, files: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, files);
        } else if let Ok(inside) = path.strip_prefix(root) {
            let name = inside.to_string_lossy().replace('\\', "/");
            files.push((name, path.canonicalize().unwrap()));
        }
    }
}
