//! AMD's FSR Frame Generation: a frame made between two of the game's, from both and how things moved, as NVIDIA's
//! (src/generation.rs) makes them, on any card with Vulkan. AMD's library is loaded when Specter runs, from beside it or
//! where `SPECTER_FSR` says: `amd_fidelityfx_loader_vk.dll`, with `amd_fidelityfx_framegeneration_vk.dll` beside it.
//! It runs FSR 4's Frame Generation on the cards that have it, FSR 3.1's on all others.

use crate::generation::Between;
use crate::reconstruction::Card;
use ash::vk;
use std::path::PathBuf;

/// AMD's library Specter loads.
pub const LIBRARY: &str = "amd_fidelityfx_loader_vk.dll";

/// Where AMD's library may be: where `SPECTER_FSR` says, or next to Specter's own.
fn folders() -> Vec<PathBuf> {
    let own = specter_core::home::dir().to_path_buf();
    std::env::var_os("SPECTER_FSR").map(PathBuf::from).into_iter().chain([own]).collect()
}

#[cfg(not(fsr))]
mod inner {
    use super::*;

    pub enum Session {}
    pub enum Feature {}

    impl Session {
        pub fn start(_: &Card) -> Result<Self, String> {
            let _ = folders();
            Err("this build of Specter has no AMD FSR (built without SPECTER_FSR_SDK)".into())
        }

        pub fn most(&self) -> u32 {
            match *self {}
        }

        pub fn make(
            &self,
            _: [u32; 2],
            _: [u32; 2],
            _: vk::Format,
            _: vk::Format,
        ) -> Result<Feature, String> {
            match *self {}
        }
    }

    impl Feature {
        /// # Safety
        /// None is ever there to call this on.
        pub unsafe fn run(
            &mut self,
            _: vk::CommandBuffer,
            _: &Between,
            _: f32,
        ) -> Result<(), String> {
            match *self {}
        }
    }
}

#[cfg(fsr)]
mod inner {
    use super::*;
    use std::ffi::{CString, c_char, c_void};
    use std::sync::Arc;

    // src/fsr.cpp
    unsafe extern "C" {
        fn specter_fsr_start(
            path: *const c_char,
            device: vk::Device,
            physical: vk::PhysicalDevice,
            get_device: vk::PFN_vkGetDeviceProcAddr,
            out: *mut *mut c_void,
        ) -> u32;
        fn specter_fsr_stop(fsr: *mut c_void);
        fn specter_fsr_make(
            fsr: *mut c_void,
            width: u32,
            height: u32,
            traced_width: u32,
            traced_height: u32,
            format: vk::Format,
            scene_format: vk::Format,
            out: *mut *mut c_void,
        ) -> u32;
        fn specter_fsr_free(feature: *mut c_void);
        fn specter_fsr_between(
            commands: vk::CommandBuffer,
            feature: *mut c_void,
            between: *const Between,
            milliseconds: f32,
        ) -> u32;
    }

    fn check(result: u32) -> Result<(), String> {
        match result {
            0 => Ok(()),
            code => Err(format!("AMD's library answered {code:#x}")),
        }
    }

    /// AMD's library, loaded for one device.
    struct Loaded(*mut c_void);

    // SAFETY: AMD's library asks for one caller at a time per context, which the present thread, its only caller, is.
    unsafe impl Send for Loaded {}
    unsafe impl Sync for Loaded {}

    impl Drop for Loaded {
        fn drop(&mut self) {
            // SAFETY: what was made with it is gone (each holds this).
            unsafe { specter_fsr_stop(self.0) };
        }
    }

    pub struct Session {
        loaded: Arc<Loaded>,
    }

    impl Session {
        /// The device outlives this.
        pub fn start(card: &Card) -> Result<Self, String> {
            let folders = folders();
            let Some(path) =
                folders.iter().map(|folder| folder.join(LIBRARY)).find(|path| path.is_file())
            else {
                let looked: Vec<_> =
                    folders.iter().map(|folder| folder.display().to_string()).collect();
                return Err(format!("{LIBRARY} is not in {}", looked.join(" or ")));
            };
            let text = path.to_str().ok_or("its folder's name is not text")?;
            let text = CString::new(text).map_err(|error| error.to_string())?;
            let mut loaded = std::ptr::null_mut();
            // SAFETY: the device is live, and its functions are found through `get_device`.
            let result = unsafe {
                specter_fsr_start(
                    text.as_ptr(),
                    card.device,
                    card.physical,
                    card.get_device,
                    &mut loaded,
                )
            };
            match result {
                0 => Ok(Session { loaded: Arc::new(Loaded(loaded)) }),
                _ => Err(format!("{} would not load", path.display())),
            }
        }

        /// How many frames it makes between two of the game's at most.
        pub fn most(&self) -> u32 {
            1
        }

        /// Makes it ready for frames of one size and format, traced at most `traced` large; `scene` the format of
        /// Specter's picture without the game's panels, `UNDEFINED` where none is given.
        pub fn make(
            &self,
            [width, height]: [u32; 2],
            [traced_width, traced_height]: [u32; 2],
            format: vk::Format,
            scene: vk::Format,
        ) -> Result<Feature, String> {
            let mut made = std::ptr::null_mut();
            // SAFETY: the library is loaded and its device live.
            check(unsafe {
                specter_fsr_make(
                    self.loaded.0,
                    width,
                    height,
                    traced_width,
                    traced_height,
                    format,
                    scene,
                    &mut made,
                )
            })?;
            Ok(Feature { made, _loaded: self.loaded.clone() })
        }
    }

    /// It, ready for frames of one size. The card must be done with everything recorded with it before it goes.
    pub struct Feature {
        made: *mut c_void,
        _loaded: Arc<Loaded>,
    }

    // SAFETY: one caller at a time, as `&mut self` sees to.
    unsafe impl Send for Feature {}

    impl Feature {
        /// Records the making of one frame, `milliseconds` after the game's frame before.
        ///
        /// # Safety
        /// `commands` is being recorded, and the images live until the card has run them.
        pub unsafe fn run(
            &mut self,
            commands: vk::CommandBuffer,
            between: &Between,
            milliseconds: f32,
        ) -> Result<(), String> {
            // SAFETY: the feature is live, and the rest is as the caller says.
            check(unsafe { specter_fsr_between(commands, self.made, between, milliseconds) })
        }
    }

    impl Drop for Feature {
        fn drop(&mut self) {
            // SAFETY: the card is done with it, by this type's word.
            unsafe { specter_fsr_free(self.made) };
        }
    }
}

pub use inner::{Feature, Session};
