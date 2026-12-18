//! NVIDIA's NGX, which Ray Reconstruction and Frame Generation both go through: started once on the device, and kept
//! while either part uses it.

use crate::reconstruction::Card;
use std::path::PathBuf;

/// Where NVIDIA's libraries may be: next to Specter's own, or where `SPECTER_DLSS` says.
pub(crate) fn folders() -> Vec<PathBuf> {
    let own = specter_core::home::dir().to_path_buf();
    std::env::var_os("SPECTER_DLSS").map(PathBuf::from).into_iter().chain([own]).collect()
}

#[cfg(not(ngx))]
pub(crate) fn there(_: &Card) -> Result<(), String> {
    let _ = folders();
    Err("this build of Specter has no NVIDIA DLSS (built without SPECTER_DLSS_SDK)".into())
}

#[cfg(not(ngx))]
pub(crate) fn generation_extensions(
    _: ash::vk::Instance,
    _: ash::vk::PhysicalDevice,
) -> Vec<std::ffi::CString> {
    Vec::new()
}

#[cfg(ngx)]
pub(crate) use inner::*;

#[cfg(ngx)]
mod inner {
    use super::*;
    use crate::generation::Between;
    use crate::reconstruction::{Inputs, Sizes};
    use ash::vk;
    use specter_core::say;
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::sync::{Arc, Mutex, Weak};

    type Log = unsafe extern "C" fn(*const c_char, c_int, c_int);

    // src/ngx.cpp
    unsafe extern "C" {
        fn specter_ngx_start(
            instance: vk::Instance,
            physical: vk::PhysicalDevice,
            device: vk::Device,
            get_instance: vk::PFN_vkGetInstanceProcAddr,
            get_device: vk::PFN_vkGetDeviceProcAddr,
            folders: *const *const c_char,
            count: u32,
            data: *const c_char,
            log: Option<Log>,
            there: *mut [u32; 3],
        ) -> u32;
        fn specter_ngx_stop(device: vk::Device);
        fn specter_ngx_generation_extensions(
            instance: vk::Instance,
            physical: vk::PhysicalDevice,
            folders: *const *const c_char,
            count: u32,
            data: *const c_char,
            names: *mut c_char,
            size: u32,
        ) -> u32;
        pub(crate) fn specter_ngx_make(
            device: vk::Device,
            commands: vk::CommandBuffer,
            sizes: *const Sizes,
            out: *mut *mut c_void,
        ) -> u32;
        pub(crate) fn specter_ngx_run(
            commands: vk::CommandBuffer,
            feature: *mut c_void,
            inputs: *const Inputs,
        ) -> u32;
        pub(crate) fn specter_ngx_free(feature: *mut c_void);
        pub(crate) fn specter_ngx_make_between(
            commands: vk::CommandBuffer,
            width: u32,
            height: u32,
            format: vk::Format,
            out: *mut *mut c_void,
        ) -> u32;
        pub(crate) fn specter_ngx_between(
            commands: vk::CommandBuffer,
            feature: *mut c_void,
            between: *const Between,
        ) -> u32;
    }

    unsafe extern "C" fn log(text: *const c_char, _: c_int, _: c_int) {
        if !text.is_null() {
            // SAFETY: NGX gives a C string.
            say!("NGX: {}", unsafe { CStr::from_ptr(text) }.to_string_lossy().trim_end());
        }
    }

    pub(crate) fn check(result: u32) -> Result<(), String> {
        if result & 0xfff0_0000 == 0xbad0_0000 { Err(format!("{result:#010x}")) } else { Ok(()) }
    }

    /// NGX, started on one device. It stops when the last part using it lets go.
    pub(crate) struct Started {
        pub device: vk::Device,
        /// The card and driver have Ray Reconstruction.
        pub reconstruction: bool,
        /// How many frames Frame Generation makes between two of the game's at most: 0 where it has none.
        pub generation: u32,
    }

    impl Drop for Started {
        fn drop(&mut self) {
            // SAFETY: the device outlives this, and every feature made with it is gone: each keeps it.
            unsafe { specter_ngx_stop(self.device) };
        }
    }

    // (held while it starts, so a second part asking meanwhile gets the same)
    static ONE: Mutex<Weak<Started>> = Mutex::new(Weak::new());

    fn text(path: PathBuf) -> Result<CString, String> {
        CString::new(path.to_string_lossy().into_owned()).map_err(|error| error.to_string())
    }

    /// Where NGX may write.
    fn data() -> Result<CString, String> {
        let data = std::env::temp_dir().join("specter");
        let _ = std::fs::create_dir_all(&data);
        text(data)
    }

    /// The device extensions Frame Generation wants on this card, to be asked for when the device is made.
    pub(crate) fn generation_extensions(
        instance: vk::Instance,
        physical: vk::PhysicalDevice,
    ) -> Vec<CString> {
        let (Ok(folders), Ok(data)) =
            (folders().into_iter().map(text).collect::<Result<Vec<_>, _>>(), data())
        else {
            return Vec::new();
        };
        let pointers: Vec<_> = folders.iter().map(|folder| folder.as_ptr()).collect();
        let mut names = vec![0 as c_char; 4096];
        // SAFETY: the handles are live by the caller's word, the strings live through the call, and NGX writes no more
        // than it is given room for.
        let count = unsafe {
            specter_ngx_generation_extensions(
                instance,
                physical,
                pointers.as_ptr(),
                pointers.len() as u32,
                data.as_ptr(),
                names.as_mut_ptr(),
                names.len() as u32,
            )
        };
        let bytes: Vec<u8> = names.iter().map(|&byte| byte as u8).collect();
        bytes
            .split(|&byte| byte == 0)
            .take(count as usize)
            .filter(|name| !name.is_empty())
            .filter_map(|name| CString::new(name).ok())
            .collect()
    }

    /// Takes seconds the first time: for a thread of its own.
    ///
    /// The device was made with the extensions NGX wants, and outlives this.
    pub(crate) fn start(card: &Card) -> Result<Arc<Started>, String> {
        let mut one = ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(started) = one.upgrade().filter(|started| started.device == card.device) {
            return Ok(started);
        }
        let folders = folders().into_iter().map(text).collect::<Result<Vec<_>, _>>()?;
        let folders: Vec<_> = folders.iter().map(|folder| folder.as_ptr()).collect();
        let data = data()?;
        let told = std::env::var_os("SPECTER_NGX_LOG").map(|_| log as Log);
        let mut there = [0; 3];
        // SAFETY: the handles are live by the caller's word, and the strings live through the call.
        let result = unsafe {
            specter_ngx_start(
                card.instance,
                card.physical,
                card.device,
                card.get_instance,
                card.get_device,
                folders.as_ptr(),
                folders.len() as u32,
                data.as_ptr(),
                told,
                &mut there,
            )
        };
        check(result).map_err(|error| format!("NGX does not start: {error}"))?;
        let started = Arc::new(Started {
            device: card.device,
            reconstruction: there[0] != 0,
            generation: if there[1] != 0 { there[2].max(1) } else { 0 },
        });
        *one = Arc::downgrade(&started);
        Ok(started)
    }
}
