//! NVIDIA's DLSS Ray Reconstruction: makes a full picture without noise from a traced one that is smaller and noisy.

use ash::vk;
use std::path::PathBuf;

/// Which of NVIDIA's networks does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Model {
    /// The one NVIDIA thinks best, which may change with the driver.
    Usual = 0,
    D = 4,
    E = 5,
    F = 6,
}

/// What it works on.
#[derive(Clone, Copy)]
pub struct Card {
    pub instance: vk::Instance,
    pub physical: vk::PhysicalDevice,
    pub device: vk::Device,
    pub get_instance: vk::PFN_vkGetInstanceProcAddr,
    pub get_device: vk::PFN_vkGetDeviceProcAddr,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    /// Of the traced picture.
    pub from: [u32; 2],
    /// Of the one shown.
    pub to: [u32; 2],
    pub model: Model,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Image {
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub format: vk::Format,
    pub size: [u32; 2],
}

/// One frame to clean. All but `out` are as large as the traced picture, and in the layout for reading only; `out` is as
/// large as the one shown, and in the general layout.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Inputs {
    /// Light, not on the screen's curve.
    pub color: Image,
    /// How much light comes back from a surface evenly, and how much as from a mirror, each by colour.
    pub diffuse: Image,
    pub specular: Image,
    /// In the world; and how rough the surface is, from 0 to 1.
    pub normals: Image,
    /// 1 at the nearest, 0 at no end.
    pub depth: Image,
    /// From where a thing is seen now to where it was seen a frame ago, in traced pixels, without the jitter.
    pub motion: Image,
    /// The same of what is seen mirrored in it.
    pub mirrored: Image,
    pub out: Image,
    /// How far the picture was moved this frame, in traced pixels.
    pub jitter: [f32; 2],
    /// Not 0: nothing of the frame before is to be seen in this one.
    pub reset: u32,
    /// Since the frame before.
    pub milliseconds: f32,
}

/// Where NVIDIA's library may be: next to Specter's own, or where `SPECTER_DLSS` says.
fn folders() -> Vec<PathBuf> {
    let own = specter_core::home::dir().to_path_buf();
    std::env::var_os("SPECTER_DLSS").map(PathBuf::from).into_iter().chain([own]).collect()
}

#[cfg(not(ngx))]
mod inner {
    use super::*;

    pub enum Session {}
    pub enum Feature {}

    impl Session {
        pub fn start(_: &Card) -> Result<Self, String> {
            let _ = folders();
            Err("this build of Specter has no Ray Reconstruction".into())
        }

        /// # Safety
        /// None is ever there to call this on.
        pub unsafe fn make(&self, _: vk::CommandBuffer, _: &Sizes) -> Result<Feature, String> {
            match *self {}
        }
    }

    impl Feature {
        /// # Safety
        /// None is ever there to call this on.
        pub unsafe fn run(&mut self, _: vk::CommandBuffer, _: &Inputs) -> Result<(), String> {
            match *self {}
        }
    }
}

#[cfg(ngx)]
mod inner {
    use super::*;
    use specter_core::say;
    use std::ffi::{CStr, CString, c_char, c_int, c_void};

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
            there: *mut u32,
        ) -> u32;
        fn specter_ngx_stop(device: vk::Device);
        fn specter_ngx_make(
            device: vk::Device,
            commands: vk::CommandBuffer,
            sizes: *const Sizes,
            out: *mut *mut c_void,
        ) -> u32;
        fn specter_ngx_run(
            commands: vk::CommandBuffer,
            feature: *mut c_void,
            inputs: *const Inputs,
        ) -> u32;
        fn specter_ngx_free(feature: *mut c_void);
    }

    unsafe extern "C" fn log(text: *const c_char, _: c_int, _: c_int) {
        if !text.is_null() {
            // SAFETY: NGX gives a C string.
            say!("NGX: {}", unsafe { CStr::from_ptr(text) }.to_string_lossy().trim_end());
        }
    }

    fn check(result: u32) -> Result<(), String> {
        if result & 0xfff0_0000 == 0xbad0_0000 { Err(format!("{result:#010x}")) } else { Ok(()) }
    }

    /// NGX, started on one device.
    pub struct Session {
        device: vk::Device,
    }

    impl Session {
        /// Takes seconds: for a thread of its own.
        ///
        /// The device was made with the extensions NGX wants, and outlives this.
        pub fn start(card: &Card) -> Result<Self, String> {
            let text = |path: PathBuf| {
                CString::new(path.to_string_lossy().into_owned()).map_err(|error| error.to_string())
            };
            let folders = folders().into_iter().map(text).collect::<Result<Vec<_>, _>>()?;
            let folders: Vec<_> = folders.iter().map(|folder| folder.as_ptr()).collect();
            let data = std::env::temp_dir().join("specter");
            let _ = std::fs::create_dir_all(&data);
            let data = text(data)?;
            let told = std::env::var_os("SPECTER_NGX_LOG").map(|_| log as Log);
            let mut there = 0;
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
            let session = Session { device: card.device };
            match there {
                0 => Err("the card, its driver or nvngx_dlssd is not there for it".into()),
                _ => Ok(session),
            }
        }

        /// Makes it ready for a pair of sizes.
        ///
        /// # Safety
        /// `commands` is being recorded and is run before anything recorded with what comes back.
        pub unsafe fn make(
            &self,
            commands: vk::CommandBuffer,
            sizes: &Sizes,
        ) -> Result<Feature, String> {
            let mut made = std::ptr::null_mut();
            // SAFETY: the session is live, and the rest is as the caller says.
            check(unsafe { specter_ngx_make(self.device, commands, sizes, &mut made) })?;
            Ok(Feature { made })
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: the device outlives this, and whoever keeps features lets go of them first.
            unsafe { specter_ngx_stop(self.device) };
        }
    }

    /// It, ready for one pair of sizes. The card must be done with everything recorded with it before it goes.
    pub struct Feature {
        made: *mut c_void,
    }

    // SAFETY: NGX asks for one caller at a time, which `&mut` sees to, and not for one thread.
    unsafe impl Send for Feature {}

    impl Feature {
        /// Records the cleaning of one frame, after which nothing is bound that was before.
        ///
        /// # Safety
        /// `commands` is being recorded, and the images live until the card has run them.
        pub unsafe fn run(
            &mut self,
            commands: vk::CommandBuffer,
            inputs: &Inputs,
        ) -> Result<(), String> {
            // SAFETY: the feature is live, and the rest is as the caller says.
            check(unsafe { specter_ngx_run(commands, self.made, inputs) })
        }
    }

    impl Drop for Feature {
        fn drop(&mut self) {
            // SAFETY: the card is done with it, by this type's word.
            unsafe { specter_ngx_free(self.made) };
        }
    }
}

pub use inner::{Feature, Session};

#[cfg(test)]
mod tests {
    use super::*;

    /// As src/ngx.cpp has them.
    #[test]
    fn layouts() {
        assert_eq!(size_of::<Sizes>(), 20);
        assert_eq!(size_of::<Image>(), 32);
        assert_eq!(size_of::<Inputs>(), 8 * 32 + 16);
    }
}
