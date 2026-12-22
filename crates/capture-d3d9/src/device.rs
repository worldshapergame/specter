//! What Specter sees of the game's Direct3D 9 device.

use crate::catch::Call;
use crate::com::Viewport;
use crate::live::{Live, Stretch};
use crate::spent::{self, On};
use crate::{E_FAIL, trace};
use specter_core::say;
use specter_core::vtable;
use std::cell::Cell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

// Places in the function tables of IDirect3D9(Ex) and IDirect3DDevice9(Ex), as Microsoft's d3d9.h orders them
const D3D_CREATE_DEVICE: usize = 16;
const D3D_CREATE_DEVICE_EX: usize = 20;
const DEVICE_RELEASE: usize = 2;
const DEVICE_RESET: usize = 16;
const DEVICE_PRESENT: usize = 17;
const DEVICE_PRESENT_EX: usize = 121;
const DEVICE_CREATE_STATE_BLOCK: usize = 59;
const DEVICE_END_STATE_BLOCK: usize = 61;
// And of IDirect3DStateBlock9
const STATE_BLOCK_APPLY: usize = 5;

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
type Release = unsafe extern "system" fn(*mut c_void) -> u32;
type CreateStateBlock = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
type EndStateBlock = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
type Apply = unsafe extern "system" fn(*mut c_void) -> i32;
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
static RELEASE: OnceLock<Release> = OnceLock::new();
static RESET: OnceLock<Reset> = OnceLock::new();
static PRESENT: OnceLock<Present> = OnceLock::new();
static PRESENT_EX: OnceLock<PresentEx> = OnceLock::new();
static CREATE_STATE_BLOCK: OnceLock<CreateStateBlock> = OnceLock::new();
static END_STATE_BLOCK: OnceLock<EndStateBlock> = OnceLock::new();
static APPLY: OnceLock<Apply> = OnceLock::new();

static FRAMES: AtomicU64 = AtomicU64::new(0);

/// The device the game draws with now, as Specter follows it.
static LIVE: Mutex<Option<Live>> = Mutex::new(None);

thread_local! {
    /// Specter and DXVK call the same functions the game does; only the game's own calls count.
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

/// Lets `look` see a call of the game's. What goes wrong there is Specter's alone: the game goes on without it.
fn look<T>(device: *mut c_void, look: impl FnOnce(&mut Live) -> T) -> Option<T> {
    if INSIDE.replace(true) {
        return None;
    }
    let seen = catch_unwind(AssertUnwindSafe(|| {
        LIVE.lock().ok()?.as_mut().filter(|live| live.is_of(device)).map(look)
    }));
    INSIDE.set(false);
    seen.ok().flatten()
}

/// What becomes of a call of the game's that was looked at.
trait Verdict {
    /// It goes no further.
    fn ends_here(self) -> bool;
}
impl Verdict for () {
    fn ends_here(self) -> bool {
        false
    }
}
impl Verdict for bool {
    fn ends_here(self) -> bool {
        self
    }
}

/// Stand-ins that let Specter look at a call before DXVK gets it, or take it out where the look comes to `true`.
macro_rules! seen {
    ($($slot:literal $name:ident($($arg:ident: $type:ty),*) |$live:ident| $look:expr;)+) => {
        $(mod $name {
            use super::*;
            pub type Function = unsafe extern "system" fn(*mut c_void, $($type),*) -> i32;
            pub static REAL: OnceLock<Function> = OnceLock::new();
            /// (draws: Direct3D 9's DrawPrimitive, DrawIndexedPrimitive and their UP forms)
            const ON: On = if $slot >= 81 && $slot <= 84 { On::Draws } else { On::Others };
            pub unsafe extern "system" fn call(device: *mut c_void, $($arg: $type),*) -> i32 {
                if spent::timed(ON, || look(device, |$live| $look)).is_some_and(Verdict::ends_here) {
                    return 0;
                }
                match REAL.get() {
                    // SAFETY: the game's own arguments, handed on.
                    Some(real) => unsafe { real(device, $($arg),*) },
                    None => E_FAIL,
                }
            }
        })+

        /// # Safety
        /// `device` is a live IDirect3DDevice9 of DXVK's.
        unsafe fn watch_calls(device: *mut c_void) {
            $({
                use $name::{Function, REAL, call};
                // SAFETY: the slot is this function's in Direct3D 9's order, with this signature.
                unsafe { stand_in!(device, $slot, REAL, Function, call) };
            })+
        }
    };
}

seen! {
    30 update_surface(from: *mut c_void, area: *const [i32; 4], to: *mut c_void, at: *const [i32; 2])
        // SAFETY: both are null or the game's.
        |live| live.handed(from, to, unsafe { Some((area.as_ref().copied(), at.as_ref().copied())) });
    31 update_texture(from: *mut c_void, to: *mut c_void)
        |live| live.handed(from, to, None);
    32 get_render_target_data(from: *mut c_void, to: *mut c_void)
        |live| live.read(from);
    34 stretch_rect(from: *mut c_void, a: *const [i32; 4], to: *mut c_void, b: *const [i32; 4], filter: u32)
        // SAFETY: both areas are null or the game's.
        |live| live.copy(from, to, unsafe { Stretch { from: a.as_ref().copied(), to: b.as_ref().copied(), filter } });
    37 set_render_target(index: u32, surface: *mut c_void)
        |live| live.render_target(index, surface);
    43 clear(count: u32, areas: *const [i32; 4], what: u32, color: u32, depth: f32, stencil: u32)
        // D3DCLEAR_TARGET 1
        |live| if what & 1 != 0 && (count == 0 || areas.is_null()) {
            live.wipe();
            live.cleared(color);
        };
    47 set_viewport(to: *const Viewport)
        // SAFETY: null, or the game's viewport.
        |live| if let Some(to) = unsafe { to.as_ref() } { live.viewport(to.area, to.depth) };
    55 set_clip_plane(index: u32, plane: *const [f32; 4])
        // SAFETY: null, or the game's four numbers.
        |live| if let Some(plane) = unsafe { plane.as_ref() } { live.clip_plane(index, *plane) };
    57 set_render_state(state: u32, value: u32)
        |live| live.render_state(state, value);
    65 set_texture(stage: u32, texture: *mut c_void)
        |live| live.texture(stage, texture);
    69 set_sampler_state(sampler: u32, state: u32, value: u32)
        |live| live.sampler_state(sampler, state, value);
    81 draw_primitive(kind: u32, first: u32, count: u32)
        |live| live.draw(Some(Call { kind, count, base: 0, lowest: first, vertices: 0, first_index: 0 }));
    82 draw_indexed_primitive(kind: u32, base: i32, lowest: u32, vertices: u32, first: u32, count: u32)
        |live| live.draw(Some(Call { kind, count, base, lowest, vertices, first_index: first }));
    83 draw_primitive_up(kind: u32, count: u32, vertices: *const c_void, stride: u32)
        |live| live.draw(None);
    84 draw_indexed_primitive_up(
        kind: u32, lowest: u32, vertices: u32, count: u32, indices: *const c_void, format: u32, from: *const c_void,
        stride: u32
    )
        |live| live.draw(None);
    94 set_vertex_shader_constant_f(first: u32, values: *const [f32; 4], count: u32)
        // SAFETY: that many rows, by the game's word.
        |live| if !values.is_null() { unsafe { live.constants(first, values, count) } };
    92 set_vertex_shader(shader: *mut c_void)
        |live| live.vertex_shader(shader);
    107 set_pixel_shader(shader: *mut c_void)
        |live| live.pixel_shader(shader);
    109 set_pixel_shader_constant_f(first: u32, values: *const [f32; 4], count: u32)
        // SAFETY: that many rows, by the game's word.
        |live| if !values.is_null() { unsafe { live.pixel_constants(first, values, count) } };
    100 set_stream_source(number: u32, buffer: *mut c_void, offset: u32, stride: u32)
        |live| live.stream(number, buffer, offset, stride);
    104 set_indices(buffer: *mut c_void)
        |live| live.indices(buffer);
}

type CreateShader = unsafe extern "system" fn(*mut c_void, *const u32, *mut *mut c_void) -> i32;
static CREATE_VERTEX_SHADER: OnceLock<CreateShader> = OnceLock::new();
static CREATE_PIXEL_SHADER: OnceLock<CreateShader> = OnceLock::new();

unsafe extern "system" fn create_vertex_shader(
    device: *mut c_void,
    code: *const u32,
    out: *mut *mut c_void,
) -> i32 {
    // SAFETY: the game's own arguments, handed on.
    unsafe { create_shader(&CREATE_VERTEX_SHADER, device, code, out) }
}

unsafe extern "system" fn create_pixel_shader(
    device: *mut c_void,
    code: *const u32,
    out: *mut *mut c_void,
) -> i32 {
    // SAFETY: the game's own arguments, handed on.
    unsafe { create_shader(&CREATE_PIXEL_SHADER, device, code, out) }
}

/// # Safety
/// The arguments are the game's own, for `real`.
unsafe fn create_shader(
    real: &OnceLock<CreateShader>,
    device: *mut c_void,
    code: *const u32,
    out: *mut *mut c_void,
) -> i32 {
    let Some(real) = real.get() else { return E_FAIL };
    // SAFETY: by the caller's word; after a call that succeeded, `code` is a whole shader and `out` holds it.
    unsafe {
        let result = real(device, code, out);
        if result >= 0 && !out.is_null() && !code.is_null() {
            look(device, |live| live.made_shader(*out, code));
        }
        result
    }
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
        stand_in!(device, DEVICE_RELEASE, RELEASE, Release, release);
        stand_in!(device, DEVICE_RESET, RESET, Reset, reset);
        stand_in!(device, DEVICE_PRESENT, PRESENT, Present, present);
        // DXVK's one device class has the Ex functions whichever way it was made
        stand_in!(device, DEVICE_PRESENT_EX, PRESENT_EX, PresentEx, present_ex);
        watch_calls(device);
        stand_in!(device, 91, CREATE_VERTEX_SHADER, CreateShader, create_vertex_shader);
        stand_in!(device, 106, CREATE_PIXEL_SHADER, CreateShader, create_pixel_shader);
        stand_in!(
            device,
            DEVICE_CREATE_STATE_BLOCK,
            CREATE_STATE_BLOCK,
            CreateStateBlock,
            create_state_block
        );
        stand_in!(device, DEVICE_END_STATE_BLOCK, END_STATE_BLOCK, EndStateBlock, end_state_block);
        trace::watch(device);
        if let Some(p) = parameters.as_ref() {
            say!(
                "Direct3D 9{} device, {}x{}, {} samples",
                if ex { "Ex" } else { "" },
                p.width,
                p.height,
                p.samples.max(1)
            );
        }
        // One made before this is left to itself: its game has moved on
        let inside = INSIDE.replace(true);
        if let Ok(mut live) = LIVE.lock() {
            *live = Live::new(device);
        }
        INSIDE.set(inside);
    }
}

unsafe extern "system" fn create_state_block(
    device: *mut c_void,
    kind: u32,
    out: *mut *mut c_void,
) -> i32 {
    let Some(real) = CREATE_STATE_BLOCK.get() else { return E_FAIL };
    // SAFETY: the game's own arguments, handed on; after a call that succeeded `out` holds a live state block.
    unsafe {
        let result = real(device, kind, out);
        watch_block(result, out);
        result
    }
}

unsafe extern "system" fn end_state_block(device: *mut c_void, out: *mut *mut c_void) -> i32 {
    let Some(real) = END_STATE_BLOCK.get() else { return E_FAIL };
    // SAFETY: as above.
    unsafe {
        let result = real(device, out);
        watch_block(result, out);
        // What was set while the block was made went into it, not to the device
        look(device, Live::applied);
        result
    }
}

/// # Safety
/// After a call that succeeded, `out` holds a live state block of DXVK's.
unsafe fn watch_block(result: i32, out: *mut *mut c_void) {
    // SAFETY: by the caller's word; all of DXVK's state blocks have one table.
    unsafe {
        if result >= 0 && !out.is_null() && !(*out).is_null() {
            stand_in!(*out, STATE_BLOCK_APPLY, APPLY, Apply, apply);
        }
    }
}

unsafe extern "system" fn apply(block: *mut c_void) -> i32 {
    let Some(real) = APPLY.get() else { return E_FAIL };
    // SAFETY: the game's own state block.
    let result = unsafe { real(block) };
    // (a block is of the device the game draws with: there is only the one Specter follows)
    let device = LIVE.lock().ok().and_then(|live| live.as_ref().map(Live::device));
    if result >= 0
        && let Some(device) = device
    {
        look(device, Live::applied);
    }
    result
}

unsafe extern "system" fn release(device: *mut c_void) -> u32 {
    let Some(real) = RELEASE.get() else { return 0 };
    // SAFETY: the game gives back a reference of its own.
    let left = unsafe { real(device) };
    if INSIDE.replace(true) {
        return left;
    }
    // Only Specter's own references are left: the game is done with the device
    if let Ok(mut live) = LIVE.lock()
        && live.as_ref().is_some_and(|live| live.is_of(device) && live.references() == left)
    {
        say!("the game is done with its device");
        *live = None;
    }
    INSIDE.set(false);
    left
}

unsafe extern "system" fn reset(device: *mut c_void, parameters: *mut PresentParameters) -> i32 {
    let Some(real) = RESET.get() else {
        return E_FAIL;
    };
    look(device, Live::before_reset);
    // SAFETY: the game's own arguments, handed on.
    unsafe {
        let result = real(device, parameters);
        look(device, Live::after_reset);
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
    frame(device, || unsafe { real(device, from, to, window, dirty) })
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
    frame(device, || unsafe { real(device, from, to, window, dirty, flags) })
}

/// The game shows a frame.
fn frame(device: *mut c_void, show: impl FnOnce() -> i32) -> i32 {
    let begin = spent::hitch_clock();
    spent::timed(On::Ends, || look(device, Live::present));
    if INSIDE.replace(true) {
        return show();
    }
    if FRAMES.fetch_add(1, Relaxed) == 0 {
        match specter_vk::game_device() {
            Some(device) if device.abilities.ray_query => say!("first frame, ray tracing on"),
            _ => say!("first frame, ray tracing off"),
        }
    }
    trace::frame();
    specter_present::frame_submitting();
    let before = spent::hitch_clock();
    let result = show();
    let after = spent::hitch_clock();
    // The next frame starts here: as late as the cap and low latency want it
    specter_present::frame_done();
    spent::presented(begin, before, after);
    INSIDE.set(false);
    result
}
