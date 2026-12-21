//! Packs the interface's files into the program.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    // Which files of a release are for this processor: see `update.rs`.
    println!("cargo:rustc-env=DRIFT_ARCH={}", std::env::var("CARGO_CFG_TARGET_ARCH").unwrap());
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
            files.push((inside.to_string_lossy().into_owned(), path.canonicalize().unwrap()));
        }
    }
}
