//! Specter's DXVK build, loaded at the game's first Direct3D call.

use specter_core::{home, say};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};

const FILE: &str = "specter_dxvk.dll";

struct Library(*mut c_void);
// SAFETY: a module handle is an address that stays valid for the life of the process; it is never freed here.
unsafe impl Send for Library {}
// SAFETY: as above.
unsafe impl Sync for Library {}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn library() -> Option<*mut c_void> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY.get_or_init(load).as_ref().map(|library| library.0)
}

fn load() -> Option<Library> {
    say!("Specter {} in {}", specter_core::VERSION, home::dir().display());
    std::panic::set_hook(Box::new(|what| say!("Specter broke: {what}")));
    // Install Windows audio capture before games open their menu and world streams.
    specter_audio::start();
    if std::env::var_os("DXVK_LOG_PATH").is_none() {
        // SAFETY: Rust sets it through SetEnvironmentVariableW, which Windows guards itself.
        unsafe { std::env::set_var("DXVK_LOG_PATH", home::dir()) };
    }
    // Specter reads the game's textures through views, which DXVK makes none of in its other way of handing them over;
    // and keeps some of those for longer than a frame, so they must not move to another place in memory meanwhile
    let mut config = std::env::var("DXVK_CONFIG").unwrap_or_default();
    config.push_str(";dxvk.enableDescriptorHeap=False;dxvk.enableMemoryDefrag=False");
    // SAFETY: as above.
    unsafe { std::env::set_var("DXVK_CONFIG", config.trim_start_matches(';')) };
    let path = home::dir().join(FILE);
    // SAFETY: `path` is a zero-ended wide string; the setter has the signature DXVK's patch gives it.
    unsafe {
        let module = LoadLibraryExW(
            wide(&path).as_ptr(),
            std::ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        );
        if module.is_null() {
            say!("{} does not load (Windows error {})", path.display(), GetLastError());
            return None;
        }
        type Setter = unsafe extern "system" fn(ash::vk::PFN_vkGetInstanceProcAddr);
        match GetProcAddress(module, c"specter_set_vulkan_loader".as_ptr().cast()) {
            Some(setter) => std::mem::transmute::<unsafe extern "system" fn() -> isize, Setter>(
                setter,
            )(specter_vk::get_instance_proc_addr),
            None => say!("{FILE} is not Specter's build: no ray tracing"),
        }
        Some(Library(module))
    }
}

/// A function DXVK exports; `name` ends with a zero.
pub fn function(name: &str) -> Option<*const c_void> {
    debug_assert!(name.ends_with('\0'));
    let library = library()?;
    // SAFETY: `name` is zero-ended and the module stays loaded.
    unsafe { GetProcAddress(library, name.as_ptr()).map(|at| at as *const c_void) }
}
