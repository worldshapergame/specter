//! The folder Specter's own DLL sits in. Everything Specter loads or writes is found from here.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folder of the module this code is linked into.
pub fn dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| find().unwrap_or_else(|| PathBuf::from(".")))
}

#[cfg(windows)]
fn find() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let mut path = vec![0u16; 32768];
    // SAFETY: `find` is an address inside this module, and the buffer length is passed with it.
    let length = unsafe {
        let flags =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, find as *const u16, &mut module) == 0 {
            return None;
        }
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32)
    };
    path.truncate(length as usize);
    let file = PathBuf::from(std::ffi::OsString::from_wide(&path));
    file.parent().map(Path::to_path_buf)
}

#[cfg(not(windows))]
fn find() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}
