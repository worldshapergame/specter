//! Specter's `d3d9.dll`. The game loads this file as Direct3D 9; every function comes from Specter's DXVK build
//! (`specter_dxvk.dll`, next to it), whose Vulkan calls go through `specter_vk`. The objects the game gets are DXVK's
//! own, with a few of their functions replaced, so whatever Specter does not look at runs as fast as plain DXVK.
#![cfg(windows)]

mod camera;
mod catch;
mod com;
mod device;
mod dxvk;
mod live;
mod mean;
mod rest;
mod scene;
mod shader;
mod sky;
mod spent;
mod sun;
mod through;
mod trace;

use std::ffi::c_void;

/// # Safety
/// The optional adapter passes its active client or local server Lua state.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn specter_gmod_audio_v2(state: *mut c_void) -> i32 {
    unsafe { game_gmod::audio::open(state) }
}

// Only local file I/O under the loader lock. The shell, panic hook and crash watcher
// wait for the first Direct3D call, before even loading DXVK.
#[unsafe(no_mangle)]
extern "system" fn DllMain(_: *mut c_void, reason: u32, _: *mut c_void) -> i32 {
    match reason {
        1 => specter_core::log::attach(),
        0 => specter_core::log::detach(),
        _ => {}
    }
    1
}

const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const D3DERR_NOTAVAILABLE: i32 = 0x8876_086A_u32 as i32;

/// Functions handed on to DXVK as they are: the name, the arguments, and the answer if DXVK is not there.
macro_rules! hand_on {
    ($( $name:ident ( $($arg:ident : $type:ty),* ) -> $answer:ty = $missing:expr; )+) => { $(
        /// # Safety
        /// As Direct3D 9 asks of the function of this name.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: $type),*) -> $answer {
            type Function = unsafe extern "system" fn($($type),*) -> $answer;
            match dxvk::function(concat!(stringify!($name), "\0")) {
                // SAFETY: DXVK's function of this name has this signature.
                Some(at) => unsafe { std::mem::transmute::<*const c_void, Function>(at)($($arg),*) },
                None => $missing,
            }
        }
    )+ };
}

#[allow(non_snake_case)]
mod exports {
    use super::*;

    hand_on! {
        Direct3DShaderValidatorCreate9() -> *mut c_void = std::ptr::null_mut();
        PSGPError(a: *mut c_void, b: u32, c: u32) -> () = ();
        PSGPSampleTexture(a: *mut c_void, b: u32, c: *const c_void, d: u32, e: *mut c_void) -> () = ();
        DebugSetLevel() -> () = ();
        DebugSetMute() -> () = ();
        D3DPERF_BeginEvent(color: u32, name: *const u16) -> i32 = 0;
        D3DPERF_EndEvent() -> i32 = 0;
        D3DPERF_SetMarker(color: u32, name: *const u16) -> () = ();
        D3DPERF_SetRegion(color: u32, name: *const u16) -> () = ();
        D3DPERF_QueryRepeatFrame() -> i32 = 0;
        D3DPERF_SetOptions(options: u32) -> () = ();
        D3DPERF_GetStatus() -> u32 = 0;
    }

    /// # Safety
    /// As Direct3D 9's `Direct3DCreate9`.
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn Direct3DCreate9(version: u32) -> *mut c_void {
        type Function = unsafe extern "system" fn(u32) -> *mut c_void;
        let Some(at) = dxvk::function("Direct3DCreate9\0") else {
            return std::ptr::null_mut();
        };
        // SAFETY: DXVK's function has this signature and gives an IDirect3D9 or null.
        unsafe {
            let d3d = std::mem::transmute::<*const c_void, Function>(at)(version);
            device::watch(d3d, false);
            d3d
        }
    }

    /// # Safety
    /// As Direct3D 9's `Direct3DCreate9Ex`.
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn Direct3DCreate9Ex(version: u32, out: *mut *mut c_void) -> i32 {
        type Function = unsafe extern "system" fn(u32, *mut *mut c_void) -> i32;
        let Some(at) = dxvk::function("Direct3DCreate9Ex\0") else {
            return D3DERR_NOTAVAILABLE;
        };
        // SAFETY: DXVK's function has this signature and fills `out` with an IDirect3D9Ex when it succeeds.
        unsafe {
            let result = std::mem::transmute::<*const c_void, Function>(at)(version, out);
            if result >= 0 && !out.is_null() {
                device::watch(*out, true);
            }
            result
        }
    }
}
