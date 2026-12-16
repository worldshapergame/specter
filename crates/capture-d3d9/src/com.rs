//! Direct3D 9's objects, and the functions of the device that Specter calls itself.

use specter_core::vtable;
use std::ffi::c_void;

// Places in the function tables of Direct3D 9's objects, as Microsoft's d3d9.h orders them
pub const QUERY_INTERFACE: usize = 0;
pub const ADD_REF: usize = 1;
const RELEASE: usize = 2;
const SURFACE_GET_CONTAINER: usize = 11;
pub const SURFACE_GET_DESC: usize = 12;
const TEXTURE_GET_SURFACE_LEVEL: usize = 18;

#[repr(C)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);
const TEXTURE: Guid =
    Guid(0x85c31227, 0x3de5, 0x4f00, [0x9b, 0x3a, 0xf1, 0x1a, 0xc3, 0x8c, 0x18, 0xb5]);

pub type Unary<T> = unsafe extern "system" fn(*mut c_void) -> T;
type Ask = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;

/// A COM object, held only as long as whoever made this says.
#[derive(Clone, Copy)]
pub struct Com(pub *mut c_void);
// SAFETY: DXVK's objects may be used from any thread; what is called on them here guards itself.
unsafe impl Send for Com {}
// SAFETY: as above.
unsafe impl Sync for Com {}

impl Com {
    /// # Safety
    /// The object is live, and `F` is the signature of the function in that slot.
    pub unsafe fn function<F: Copy>(self, slot: usize) -> F {
        // SAFETY: by the caller's word; `F` is a function pointer, as large as any other.
        unsafe { std::mem::transmute_copy(&vtable::slot(self.0, slot)) }
    }

    /// # Safety
    /// The object is live, and this reference to it is the caller's to give back.
    pub unsafe fn release(self) -> u32 {
        // SAFETY: by the caller's word.
        unsafe { self.function::<Unary<u32>>(RELEASE)(self.0) }
    }

    /// Another face of the object, with a reference of its own.
    ///
    /// # Safety
    /// The object is live, and the function in that slot asks for an interface.
    pub unsafe fn ask(self, slot: usize, face: &Guid) -> Option<Com> {
        let mut found = std::ptr::null_mut();
        // SAFETY: by the caller's word.
        let result = unsafe { self.function::<Ask>(slot)(self.0, face, &mut found) };
        (result >= 0 && !found.is_null()).then_some(Com(found))
    }
}

/// What a surface is part of: its texture, or itself. The address alone, without a reference.
///
/// # Safety
/// `surface` is the address of a live surface.
pub unsafe fn whole_of(surface: usize) -> usize {
    // SAFETY: by the caller's word.
    unsafe {
        match Com(surface as *mut c_void).ask(SURFACE_GET_CONTAINER, &TEXTURE) {
            Some(texture) => {
                texture.release();
                texture.0 as usize
            }
            None => surface,
        }
    }
}

/// `D3DVIEWPORT9`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Viewport {
    /// Left, top, width and height.
    pub area: [u32; 4],
    pub depth: [f32; 2],
}

fn check(result: i32, what: &str) -> Result<(), String> {
    if result < 0 { Err(format!("{what}: {result:#010x}")) } else { Ok(()) }
}

/// The device's own functions. Called through these they are not the game's calls, and are let through unseen.
///
/// # Safety
/// For all of them: the device is live, the objects given are live and its own, and this is the thread and the moment
/// of one of the game's calls to it.
impl Com {
    /// A texture that can be drawn into, 16-bit floats in each of its four parts, and its surface. The texture's is the
    /// only reference.
    pub unsafe fn painting(self, width: u32, height: u32) -> Result<(Com, Com), String> {
        const CREATE_TEXTURE: usize = 23;
        const A16B16G16R16F: u32 = 113;
        const RENDER_TARGET: u32 = 1;
        type Create = unsafe extern "system" fn(
            *mut c_void,
            u32,
            u32,
            u32,
            u32,
            u32,
            u32,
            *mut *mut c_void,
            *mut *mut c_void,
        ) -> i32;
        type Level = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
        let (mut texture, mut surface) = (std::ptr::null_mut(), std::ptr::null_mut());
        let none = std::ptr::null_mut();
        // SAFETY: by the caller's word.
        unsafe {
            let create = self.function::<Create>(CREATE_TEXTURE);
            let (kind, pool) = (A16B16G16R16F, 0);
            let result =
                create(self.0, width, height, 1, RENDER_TARGET, kind, pool, &mut texture, none);
            check(result, "no texture")?;
            let texture = Com(texture);
            let level = texture.function::<Level>(TEXTURE_GET_SURFACE_LEVEL);
            check(level(texture.0, 0, &mut surface), "no surface")?;
            // (it lives as long as its texture does)
            Com(surface).release();
            Ok((texture, Com(surface)))
        }
    }

    pub unsafe fn set_target(self, surface: usize) {
        type Set = unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> i32;
        // SAFETY: by the caller's word.
        unsafe { self.function::<Set>(37)(self.0, 0, surface as *mut c_void) };
    }

    /// Fills all of what is drawn into, as far as the viewport goes, with `color`.
    pub unsafe fn clear(self, color: u32) {
        // D3DCLEAR_TARGET
        const TARGET: u32 = 1;
        type Clear =
            unsafe extern "system" fn(*mut c_void, u32, *const c_void, u32, u32, f32, u32) -> i32;
        // SAFETY: by the caller's word.
        unsafe { self.function::<Clear>(43)(self.0, 0, std::ptr::null(), TARGET, color, 1.0, 0) };
    }

    pub unsafe fn set_depth(self, surface: *mut c_void) {
        type Set = unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32;
        // SAFETY: by the caller's word.
        unsafe { self.function::<Set>(39)(self.0, surface) };
    }

    /// With a reference of its own.
    pub unsafe fn depth(self) -> Option<Com> {
        type Get = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
        let mut surface = std::ptr::null_mut();
        // SAFETY: by the caller's word.
        let result = unsafe { self.function::<Get>(40)(self.0, &mut surface) };
        (result >= 0 && !surface.is_null()).then_some(Com(surface))
    }

    pub unsafe fn set_viewport(self, to: &Viewport) {
        type Set = unsafe extern "system" fn(*mut c_void, *const Viewport) -> i32;
        // SAFETY: by the caller's word.
        unsafe { self.function::<Set>(47)(self.0, to) };
    }

    pub unsafe fn viewport(self) -> Viewport {
        type Get = unsafe extern "system" fn(*mut c_void, *mut Viewport) -> i32;
        let mut viewport = Viewport::default();
        // SAFETY: by the caller's word.
        unsafe { self.function::<Get>(48)(self.0, &mut viewport) };
        viewport
    }

    pub unsafe fn set_state(self, state: u32, value: u32) {
        type Set = unsafe extern "system" fn(*mut c_void, u32, u32) -> i32;
        // SAFETY: by the caller's word.
        unsafe { self.function::<Set>(57)(self.0, state, value) };
    }

    pub unsafe fn state(self, state: u32) -> u32 {
        type Get = unsafe extern "system" fn(*mut c_void, u32, *mut u32) -> i32;
        let mut value = 0;
        // SAFETY: by the caller's word.
        unsafe { self.function::<Get>(58)(self.0, state, &mut value) };
        value
    }

    pub unsafe fn set_vertex_constants(self, first: usize, rows: &[[f32; 4]]) {
        // SAFETY: by the caller's word.
        unsafe { self.set_constants(94, first, rows) };
    }

    pub unsafe fn set_pixel_constants(self, first: usize, rows: &[[f32; 4]]) {
        // SAFETY: by the caller's word.
        unsafe { self.set_constants(109, first, rows) };
    }

    unsafe fn set_constants(self, slot: usize, first: usize, rows: &[[f32; 4]]) {
        type Set = unsafe extern "system" fn(*mut c_void, u32, *const [f32; 4], u32) -> i32;
        let set = |set: Set| {
            // SAFETY: by the caller's word, and there are that many rows.
            unsafe { set(self.0, first as u32, rows.as_ptr(), rows.len() as u32) };
        };
        // SAFETY: both functions have this signature.
        set(unsafe { self.function::<Set>(slot) });
    }

    /// The render state's value, where it is one.
    pub unsafe fn state_if(self, state: u32) -> Option<u32> {
        type Get = unsafe extern "system" fn(*mut c_void, u32, *mut u32) -> i32;
        let mut value = 0;
        // SAFETY: by the caller's word.
        let result = unsafe { self.function::<Get>(58)(self.0, state, &mut value) };
        (result >= 0).then_some(value)
    }

    pub unsafe fn sampler_state(self, sampler: u32, state: u32) -> u32 {
        type Get = unsafe extern "system" fn(*mut c_void, u32, u32, *mut u32) -> i32;
        let mut value = 0;
        // SAFETY: by the caller's word.
        unsafe { self.function::<Get>(68)(self.0, sampler, state, &mut value) };
        value
    }

    /// What is bound there, by address only: the reference the device hands out with it is given back at once.
    unsafe fn bound(get: impl FnOnce(&mut *mut c_void) -> i32) -> *mut c_void {
        let mut found = std::ptr::null_mut();
        if get(&mut found) < 0 || found.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: the reference was handed out just now.
        unsafe { Com(found).release() };
        found
    }

    pub unsafe fn texture(self, stage: u32) -> *mut c_void {
        type Get = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
        // SAFETY: by the caller's word.
        unsafe { Self::bound(|found| self.function::<Get>(64)(self.0, stage, found)) }
    }

    pub unsafe fn vertex_shader(self) -> *mut c_void {
        // SAFETY: by the caller's word.
        unsafe { self.bound_at(93) }
    }

    pub unsafe fn pixel_shader(self) -> *mut c_void {
        // SAFETY: by the caller's word.
        unsafe { self.bound_at(108) }
    }

    pub unsafe fn indices(self) -> *mut c_void {
        // SAFETY: by the caller's word.
        unsafe { self.bound_at(105) }
    }

    unsafe fn bound_at(self, slot: usize) -> *mut c_void {
        type Get = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
        // SAFETY: by the caller's word, and the function in that slot has this signature.
        unsafe { Self::bound(|found| self.function::<Get>(slot)(self.0, found)) }
    }

    /// The buffer, where in it and how far apart.
    pub unsafe fn stream(self, number: u32) -> (*mut c_void, u32, u32) {
        type Get = unsafe extern "system" fn(
            *mut c_void,
            u32,
            *mut *mut c_void,
            *mut u32,
            *mut u32,
        ) -> i32;
        let (mut offset, mut stride) = (0, 0);
        // SAFETY: by the caller's word.
        let buffer = unsafe {
            Self::bound(|found| {
                self.function::<Get>(101)(self.0, number, found, &mut offset, &mut stride)
            })
        };
        (buffer, offset, stride)
    }

    pub unsafe fn vertex_constants(self, rows: &mut [[f32; 4]]) {
        // SAFETY: by the caller's word.
        unsafe { self.constants(95, rows) };
    }

    pub unsafe fn pixel_constants(self, rows: &mut [[f32; 4]]) {
        // SAFETY: by the caller's word.
        unsafe { self.constants(110, rows) };
    }

    unsafe fn constants(self, slot: usize, rows: &mut [[f32; 4]]) {
        type Get = unsafe extern "system" fn(*mut c_void, u32, *mut [f32; 4], u32) -> i32;
        // SAFETY: by the caller's word; there are that many rows.
        unsafe { self.function::<Get>(slot)(self.0, 0, rows.as_mut_ptr(), rows.len() as u32) };
    }

    pub unsafe fn pixel_constant(self, number: usize) -> [f32; 4] {
        type Get = unsafe extern "system" fn(*mut c_void, u32, *mut [f32; 4], u32) -> i32;
        let mut row = [0.0; 4];
        // SAFETY: by the caller's word.
        unsafe { self.function::<Get>(110)(self.0, number as u32, &mut row, 1) };
        row
    }
}
