//! Replaces single functions of DXVK's objects, in DXVK's own function tables.

use std::ffi::c_void;
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

/// The function in one slot of a COM object's table.
///
/// # Safety
/// `object` is a live COM object whose table has that slot.
pub unsafe fn slot(object: *mut c_void, index: usize) -> *const c_void {
    // SAFETY: by the caller's word.
    unsafe { *(*object.cast::<*const *const c_void>()).add(index) }
}

/// Puts `new` in one slot and gives what was there; `None` if it already was `new` or the memory would not open.
///
/// # Safety
/// As [`slot`]; `new` has the signature of the function it stands in for.
pub unsafe fn replace(
    object: *mut c_void,
    index: usize,
    new: *const c_void,
) -> Option<*const c_void> {
    // SAFETY: the slot is valid by the caller's word, and its page is made writable only for the one store.
    unsafe {
        let at = (*object.cast::<*mut *const c_void>()).add(index);
        let old = *at;
        if old == new {
            return None;
        }
        let mut before = 0;
        if VirtualProtect(at.cast(), size_of::<*const c_void>(), PAGE_READWRITE, &mut before) == 0 {
            return None;
        }
        at.write_volatile(new);
        VirtualProtect(at.cast(), size_of::<*const c_void>(), before, &mut before);
        Some(old)
    }
}
