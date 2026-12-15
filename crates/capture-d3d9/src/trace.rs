//! Writes down what the game asks of Direct3D, for finding out how a game draws. Off unless `SPECTER_TRACE` is set to a
//! number: every so many frames, one whole frame goes to `trace-<frame>.txt` next to Specter's DLL.

use crate::vtable;
use specter_core::{home, say};
use std::cell::Cell;
use std::ffi::c_void;
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// All of these take the device and whole numbers or addresses, so one shape fits them: what a function does not have is
/// read from the caller's stack and handed on unused.
type Any = unsafe extern "system" fn(
    *mut c_void,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
) -> i32;

static REAL: [AtomicPtr<c_void>; 120] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 120];
static ON: AtomicBool = AtomicBool::new(false);
static TEXT: Mutex<String> = Mutex::new(String::new());
static FRAME: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// DXVK's functions call one another through the same table.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

fn every() -> Option<u64> {
    static EVERY: OnceLock<Option<u64>> = OnceLock::new();
    *EVERY.get_or_init(|| {
        std::env::var("SPECTER_TRACE").ok()?.parse().ok().filter(|every| *every > 0)
    })
}

unsafe extern "system" fn call<const SLOT: usize>(
    device: *mut c_void,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    e: usize,
    f: usize,
    g: usize,
    h: usize,
) -> i32 {
    let outer = !INSIDE.replace(true);
    if outer
        && ON.load(Relaxed)
        && let Ok(mut text) = TEXT.lock()
    {
        // SAFETY: the arguments are the game's own, for this function.
        unsafe { describe(&mut text, SLOT, [a, b, c, d, e, f]) };
    }
    // SAFETY: the slot was filled with DXVK's function before this one took its place.
    let result = unsafe {
        let real = std::mem::transmute::<*mut c_void, Any>(REAL[SLOT].load(Relaxed));
        real(device, a, b, c, d, e, f, g, h)
    };
    if outer {
        INSIDE.set(false);
    }
    result
}

/// # Safety
/// `at` is null or the address of that many numbers.
unsafe fn floats<'a>(at: usize, count: usize) -> &'a [f32] {
    // SAFETY: by the caller's word.
    if at == 0 { &[] } else { unsafe { std::slice::from_raw_parts(at as *const f32, count) } }
}

/// # Safety
/// `a` are the arguments of a call of this function.
unsafe fn describe(text: &mut String, slot: usize, a: [usize; 6]) {
    let name = NAMES.iter().find(|(number, _)| *number == slot).map_or("?", |(_, name)| name);
    let _ = write!(text, "{name}");
    // SAFETY: each address is read as Direct3D 9 says the function reads it.
    unsafe {
        let _ = match slot {
            94 | 109 => {
                let _ = write!(text, " c{} x{}", a[0] as u32, a[2] as u32);
                let shown = (a[2] as u32).min(16) as usize;
                floats(a[1], shown * 4).chunks(4).try_for_each(|row| {
                    write!(text, " [{} {} {} {}]", row[0], row[1], row[2], row[3])
                })
            }
            47 => {
                let at = a[0] as *const u32;
                let part = std::slice::from_raw_parts(at, 4);
                write!(text, " {part:?} depth {:?}", floats(at.add(4) as usize, 2))
            }
            37 => write!(text, " {} {}", a[0] as u32, surface(a[1])),
            39 => write!(text, " {}", surface(a[0])),
            34 => write!(text, " {} to {}", surface(a[0]), surface(a[2])),
            65 => write!(text, " {} {}", a[0] as u32, texture(a[1])),
            81 => write!(text, " kind {} from {} count {}", a[0] as u32, a[1] as u32, a[2] as u32),
            82 => write!(
                text,
                " kind {} base {} lowest {} vertices {} from {} count {}",
                a[0] as u32, a[1] as i32, a[2] as u32, a[3] as u32, a[4] as u32, a[5] as u32
            ),
            57 => write!(text, " {} {}", a[0] as u32, a[1] as u32),
            43 => write!(text, " flags {} color {:#x}", a[2] as u32, a[3] as u32),
            _ => write!(text, " {:x} {:x} {:x} {:x}", a[0], a[1], a[2], a[3]),
        };
    }
    text.push('\n');
}

/// # Safety
/// `at` is null or a live IDirect3DSurface9.
unsafe fn surface(at: usize) -> String {
    const GET_DESC: usize = 12;
    // SAFETY: by the caller's word.
    unsafe { about(at, GET_DESC, None) }
}

/// # Safety
/// `at` is null or a live texture of Direct3D 9.
unsafe fn texture(at: usize) -> String {
    const GET_TYPE: usize = 10;
    const GET_LEVEL_DESC: usize = 17;
    type GetType = unsafe extern "system" fn(*mut c_void) -> u32;
    let object = at as *mut c_void;
    if at == 0 {
        return "none".into();
    }
    // SAFETY: by the caller's word; a volume's description has another shape, so it is left out.
    unsafe {
        let kind = std::mem::transmute::<*const c_void, GetType>(vtable::slot(object, GET_TYPE));
        if kind(object) == 4 {
            return format!("{at:x} volume");
        }
        about(at, GET_LEVEL_DESC, Some(0))
    }
}

/// # Safety
/// `at` is null or a live object with a function in that slot that fills a D3DSURFACE_DESC.
unsafe fn about(at: usize, slot: usize, level: Option<u32>) -> String {
    type Surface = unsafe extern "system" fn(*mut c_void, *mut [u32; 8]) -> i32;
    type Level = unsafe extern "system" fn(*mut c_void, u32, *mut [u32; 8]) -> i32;
    if at == 0 {
        return "none".into();
    }
    let object = at as *mut c_void;
    let mut found = [0u32; 8];
    // SAFETY: by the caller's word.
    unsafe {
        let function = vtable::slot(object, slot);
        match level {
            None => std::mem::transmute::<*const c_void, Surface>(function)(object, &mut found),
            Some(level) => {
                std::mem::transmute::<*const c_void, Level>(function)(object, level, &mut found)
            }
        };
    }
    let [format, _, usage, _, samples, _, width, height] = found;
    format!("{at:x} {width}x{height} format {format} usage {usage} samples {samples}")
}

macro_rules! traced {
    ($($slot:literal $name:ident)+) => {
        const NAMES: &[(usize, &str)] = &[$(($slot, stringify!($name))),+];
        const CALLS: &[(usize, Any)] = &[$(($slot, call::<$slot>)),+];
    };
}

traced! {
    30 UpdateSurface 31 UpdateTexture 32 GetRenderTargetData 34 StretchRect 35 ColorFill 37 SetRenderTarget
    39 SetDepthStencilSurface 41 BeginScene 42 EndScene 43 Clear 44 SetTransform 47 SetViewport 55 SetClipPlane
    57 SetRenderState 61 EndStateBlock 65 SetTexture 69 SetSamplerState 75 SetScissorRect 81 DrawPrimitive
    82 DrawIndexedPrimitive 83 DrawPrimitiveUP 84 DrawIndexedPrimitiveUP 87 SetVertexDeclaration 89 SetFVF
    92 SetVertexShader 94 SetVertexShaderConstantF 96 SetVertexShaderConstantI 98 SetVertexShaderConstantB
    100 SetStreamSource 102 SetStreamSourceFreq 104 SetIndices 107 SetPixelShader 109 SetPixelShaderConstantF
}

/// Puts the trace in front of whatever the device's functions are now.
///
/// # Safety
/// `device` is a live IDirect3DDevice9 of DXVK's.
pub unsafe fn watch(device: *mut c_void) {
    if every().is_none() {
        return;
    }
    for (slot, call) in CALLS {
        // SAFETY: the slots are in every device's table, and `call` hands on every argument these functions have.
        unsafe {
            let old = vtable::slot(device, *slot);
            if old != *call as *const c_void {
                REAL[*slot].store(old.cast_mut(), Relaxed);
                vtable::replace(device, *slot, *call as *const c_void);
            }
        }
    }
}

/// A line among the calls.
pub fn note(line: impl FnOnce() -> String) {
    if ON.load(Relaxed)
        && let Ok(mut text) = TEXT.lock()
    {
        let _ = writeln!(text, "-- {}", line());
    }
}

/// A frame ends here.
pub fn frame() {
    let Some(every) = every() else { return };
    let number = FRAME.fetch_add(1, Relaxed) + 1;
    if ON.swap(number.is_multiple_of(every), Relaxed)
        && let Ok(mut text) = TEXT.lock()
    {
        let path = home::dir().join(format!("trace-{:05}.txt", number - 1));
        if let Err(error) = std::fs::write(&path, &*text) {
            say!("{}: {error}", path.display());
        }
        text.clear();
    }
}
