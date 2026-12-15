//! Replaces single functions of objects that other DLLs made, in the function tables those keep.

use std::ffi::c_void;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

/// The function table of a class in a loaded DLL: the one for its face that lies `offset` bytes into an object. Found by
/// the class's name, which the compiler leaves beside its tables for C++ to tell one type from another.
pub fn of_class(module: &str, class: &str, offset: u32) -> Option<*const *const c_void> {
    const HEADER_AT: usize = 0x3c;
    const SIZE_OF_IMAGE: usize = 24 + 56;
    const NAME_IN_TYPE: usize = 16;
    let wide: Vec<u16> = module.encode_utf16().chain([0]).collect();
    // SAFETY: a loaded DLL's memory, as long as its own header says, can be read from its start to its end.
    let image = unsafe {
        let base = GetModuleHandleW(wide.as_ptr()).cast::<u8>().cast_const();
        if base.is_null() {
            return None;
        }
        let header = base.add(base.add(HEADER_AT).cast::<u32>().read_unaligned() as usize);
        let size = header.add(SIZE_OF_IMAGE).cast::<u32>().read_unaligned() as usize;
        std::slice::from_raw_parts(base, size)
    };
    let number = |at: usize| {
        image.get(at..at + 4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
    };
    let name = format!(".?AV{class}@@\0");
    let name = find(image, name.as_bytes())?;
    let kind = (name - NAME_IN_TYPE) as u32;
    // What says whose a table is: 1, the offset, another one, the type, its bases, and its own place
    let record = (0..image.len() - 24).step_by(4).find(|at| {
        number(at + 12) == Some(kind)
            && number(*at) == Some(1)
            && number(at + 4) == Some(offset)
            && number(at + 20) == Some(*at as u32)
    })?;
    // Its address stands right before the table
    let address = (image.as_ptr() as usize + record).to_le_bytes();
    let before = (0..image.len() - 8).step_by(8).find(|at| image[*at..at + 8] == address)?;
    Some(image[before + 8..].as_ptr().cast())
}

fn find(all: &[u8], part: &[u8]) -> Option<usize> {
    all.windows(part.len()).position(|window| window == part)
}

/// The function in one slot of an object's table.
///
/// # Safety
/// `object` is a live object whose table has that slot.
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
