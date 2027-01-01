//! Where Windows' own DLLs come from: always Windows' own folder, and never the one Drift is in.
//! `build.rs` sees to the DLLs the program names, `only_system_dlls` to those loaded later, and
//! `load_library` to those loaded by hand.

use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_USER_DIRS, LoadLibraryExW, SetDefaultDllDirectories};
use windows::core::PCWSTR;

/// Loads a DLL that comes with Windows.
pub fn load_library(name: PCWSTR) -> windows::core::Result<HMODULE> {
    unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
}

/// From here on, a DLL asked for by name alone comes from Windows' folder. WebView2 is asked for by its
/// full path, so it's still found.
pub fn only_system_dlls() {
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::core::w;

    /// The linker writes what `build.rs` asked for into the program, at this place in its load
    /// configuration.
    #[test]
    #[cfg(all(target_env = "msvc", target_pointer_width = "64"))]
    fn dlls_the_program_names_come_from_the_system_folder() {
        unsafe {
            let base = GetModuleHandleW(None).unwrap().0 as *const u8;
            let long = |at: usize| (base.add(at) as *const u32).read_unaligned() as usize;
            // The optional header starts 24 bytes past the signature. Its tenth directory is this one.
            let config = long(long(0x3C) + 24 + 112 + 10 * 8);
            assert!(config != 0 && long(config) >= 80, "no load configuration");
            assert_eq!((base.add(config + 78) as *const u16).read_unaligned() as u32, LOAD_LIBRARY_SEARCH_SYSTEM32.0);
        }
    }

    #[test]
    fn a_dll_beside_the_program_is_not_found_by_name() {
        assert!(load_library(w!("winsqlite3.dll")).is_ok());
        let mut folder = [0u16; 260];
        let length = unsafe { GetSystemDirectoryW(Some(&mut folder)) } as usize;
        let system = std::path::PathBuf::from(String::from_utf16_lossy(&folder[..length]));
        let beside = std::env::current_exe().unwrap().with_file_name("drift-test-beside.dll");
        std::fs::copy(system.join("version.dll"), &beside).unwrap();
        let by_hand = load_library(w!("drift-test-beside.dll")).is_ok();
        only_system_dlls();
        let by_name = unsafe { LoadLibraryW(w!("drift-test-beside.dll")) }.is_ok();
        let path = crate::util::wide(&beside.to_string_lossy());
        let by_path = unsafe { LoadLibraryW(PCWSTR(path.as_ptr())) };
        let found = by_path.is_ok();
        if let Ok(library) = by_path {
            let _ = unsafe { windows::Win32::Foundation::FreeLibrary(library) };
        }
        let _ = std::fs::remove_file(&beside);
        assert!(!by_hand && !by_name && found);
    }
}
