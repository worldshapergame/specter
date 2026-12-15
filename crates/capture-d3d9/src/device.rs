//! What Specter sees of the game's Direct3D 9 device.

use crate::{E_FAIL, vtable};
use specter_core::say;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

// Places in the function tables of IDirect3D9(Ex) and IDirect3DDevice9(Ex), as Microsoft's d3d9.h orders them
const D3D_CREATE_DEVICE: usize = 16;
const D3D_CREATE_DEVICE_EX: usize = 20;
const DEVICE_RESET: usize = 16;
const DEVICE_PRESENT: usize = 17;
const DEVICE_PRESENT_EX: usize = 121;

type CreateDevice = unsafe extern "system" fn(
    *mut c_void,
    u32,
    u32,
    *mut c_void,
    u32,
    *mut PresentParameters,
    *mut *mut c_void,
) -> i32;
type CreateDeviceEx = unsafe extern "system" fn(
    *mut c_void,
    u32,
    u32,
    *mut c_void,
    u32,
    *mut PresentParameters,
    *mut c_void,
    *mut *mut c_void,
) -> i32;
type Reset = unsafe extern "system" fn(*mut c_void, *mut PresentParameters) -> i32;
type Present = unsafe extern "system" fn(
    *mut c_void,
    *const c_void,
    *const c_void,
    *mut c_void,
    *const c_void,
) -> i32;
type PresentEx = unsafe extern "system" fn(
    *mut c_void,
    *const c_void,
    *const c_void,
    *mut c_void,
    *const c_void,
    u32,
) -> i32;

/// `D3DPRESENT_PARAMETERS`, as far as Specter reads it.
#[repr(C)]
struct PresentParameters {
    width: u32,
    height: u32,
    format: u32,
    count: u32,
    samples: u32,
}

/// DXVK's own functions, which the replaced ones end in.
static CREATE_DEVICE: OnceLock<CreateDevice> = OnceLock::new();
static CREATE_DEVICE_EX: OnceLock<CreateDeviceEx> = OnceLock::new();
static RESET: OnceLock<Reset> = OnceLock::new();
static PRESENT: OnceLock<Present> = OnceLock::new();
static PRESENT_EX: OnceLock<PresentEx> = OnceLock::new();

static FRAMES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// DXVK's functions call one another through the same table; only the game's own call counts.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// Puts `$new` in a slot, keeping what was there in `$kept` first seen.
macro_rules! stand_in {
    ($object:expr, $index:expr, $kept:ident, $type:ty, $new:ident) => {{
        let old = vtable::slot($object, $index);
        if old != $new as $type as *const c_void {
            // Kept before the slot changes, so a call from another thread always finds it
            let _ = $kept.set(std::mem::transmute::<*const c_void, $type>(old));
            vtable::replace($object, $index, $new as $type as *const c_void);
        }
    }};
}

/// Watches an IDirect3D9 for the devices made with it.
///
/// # Safety
/// `d3d` is null or a live IDirect3D9 (IDirect3D9Ex when `ex`) of DXVK's.
pub unsafe fn watch(d3d: *mut c_void, ex: bool) {
    if d3d.is_null() {
        say!("DXVK gave no Direct3D 9 object");
        return;
    }
    // SAFETY: the tables are DXVK's, with Direct3D 9's order, and the stand-ins have the same signatures.
    unsafe {
        stand_in!(d3d, D3D_CREATE_DEVICE, CREATE_DEVICE, CreateDevice, create_device);
        if ex {
            stand_in!(
                d3d,
                D3D_CREATE_DEVICE_EX,
                CREATE_DEVICE_EX,
                CreateDeviceEx,
                create_device_ex
            );
        }
    }
}

unsafe extern "system" fn create_device(
    d3d: *mut c_void,
    adapter: u32,
    kind: u32,
    window: *mut c_void,
    flags: u32,
    parameters: *mut PresentParameters,
    out: *mut *mut c_void,
) -> i32 {
    let Some(real) = CREATE_DEVICE.get() else {
        return E_FAIL;
    };
    // SAFETY: the game's own arguments, handed on.
    unsafe {
        let result = real(d3d, adapter, kind, window, flags, parameters, out);
        made(result, parameters, out, false);
        result
    }
}

unsafe extern "system" fn create_device_ex(
    d3d: *mut c_void,
    adapter: u32,
    kind: u32,
    window: *mut c_void,
    flags: u32,
    parameters: *mut PresentParameters,
    mode: *mut c_void,
    out: *mut *mut c_void,
) -> i32 {
    let Some(real) = CREATE_DEVICE_EX.get() else {
        return E_FAIL;
    };
    // SAFETY: the game's own arguments, handed on.
    unsafe {
        let result = real(d3d, adapter, kind, window, flags, parameters, mode, out);
        made(result, parameters, out, true);
        result
    }
}

/// A device was made (or not): watch its frames.
unsafe fn made(result: i32, parameters: *const PresentParameters, out: *mut *mut c_void, ex: bool) {
    // SAFETY: after a call that succeeded `out` holds a live device and `parameters` what it was made with.
    unsafe {
        if result < 0 || out.is_null() || (*out).is_null() {
            say!("the game's device was not made ({result:#010x})");
            return;
        }
        let device = *out;
        stand_in!(device, DEVICE_RESET, RESET, Reset, reset);
        stand_in!(device, DEVICE_PRESENT, PRESENT, Present, present);
        // DXVK's one device class has the Ex functions whichever way it was made
        stand_in!(device, DEVICE_PRESENT_EX, PRESENT_EX, PresentEx, present_ex);
        if let Some(p) = parameters.as_ref() {
            say!(
                "Direct3D 9{} device, {}x{}, {} samples",
                if ex { "Ex" } else { "" },
                p.width,
                p.height,
                p.samples.max(1)
            );
        }
    }
}

unsafe extern "system" fn reset(device: *mut c_void, parameters: *mut PresentParameters) -> i32 {
    let Some(real) = RESET.get() else {
        return E_FAIL;
    };
    // SAFETY: the game's own arguments, handed on.
    unsafe {
        let result = real(device, parameters);
        if let Some(p) = parameters.as_ref() {
            say!("device reset to {}x{} ({result:#010x})", p.width, p.height);
        }
        result
    }
}

unsafe extern "system" fn present(
    device: *mut c_void,
    from: *const c_void,
    to: *const c_void,
    window: *mut c_void,
    dirty: *const c_void,
) -> i32 {
    let Some(real) = PRESENT.get() else {
        return E_FAIL;
    };
    // SAFETY: the game's own arguments, handed on.
    frame(|| unsafe { real(device, from, to, window, dirty) })
}

unsafe extern "system" fn present_ex(
    device: *mut c_void,
    from: *const c_void,
    to: *const c_void,
    window: *mut c_void,
    dirty: *const c_void,
    flags: u32,
) -> i32 {
    let Some(real) = PRESENT_EX.get() else {
        return E_FAIL;
    };
    // SAFETY: the game's own arguments, handed on.
    frame(|| unsafe { real(device, from, to, window, dirty, flags) })
}

/// The game shows a frame.
fn frame(show: impl FnOnce() -> i32) -> i32 {
    if INSIDE.replace(true) {
        return show();
    }
    if FRAMES.fetch_add(1, Relaxed) == 0 {
        match specter_vk::game_device() {
            Some(device) if device.abilities.ray_query => say!("first frame, ray tracing on"),
            _ => say!("first frame, ray tracing off"),
        }
    }
    let result = show();
    INSIDE.set(false);
    result
}
