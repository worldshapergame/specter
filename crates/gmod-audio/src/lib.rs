//! Thin GMod binary module. The adapter lives in the same DLL as the mixer.
//! Only v2 understands both client and local server Lua states. Never run
//! an older client-only script on the server after a launcher rollback.
#![cfg(windows)]
use std::ffi::c_void;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

/// # Safety
/// Called by the game module loader with its current Lua state.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gmod13_open(state: *mut c_void) -> i32 {
    // SAFETY: the exported entry point in capture-d3d9 has this exact ABI.
    unsafe {
        let module = GetModuleHandleA(c"d3d9.dll".as_ptr().cast());
        if !module.is_null()
            && let Some(proc) = GetProcAddress(module, c"specter_gmod_audio_v2".as_ptr().cast())
        {
            let open: unsafe extern "C" fn(*mut c_void) -> i32 = std::mem::transmute(proc);
            return open(state);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn gmod13_close(_: *mut c_void) -> i32 {
    0
}
