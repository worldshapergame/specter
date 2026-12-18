//! What the card makers' drivers offer to keep the time from input to screen short, as plain Vulkan extensions:
//! NVIDIA's Reflex (`VK_NV_low_latency2`) and AMD's Anti-Lag 2 (`VK_AMD_anti_lag`). Neither needs an SDK, and both are
//! there on Linux too (NVIDIA's driver; RADV for AMD).

use ash::vk;
use std::ffi::{CStr, c_void};

pub const ANTI_LAG: &CStr = c"VK_AMD_anti_lag";

// VK_AMD_anti_lag, extension 477; newer than the headers Specter is built with
pub const ANTI_LAG_FEATURES: vk::StructureType = vk::StructureType::from_raw(1_000_476_000);
const ANTI_LAG_DATA: vk::StructureType = vk::StructureType::from_raw(1_000_476_001);
const ANTI_LAG_PRESENTATION: vk::StructureType = vk::StructureType::from_raw(1_000_476_002);

/// `VkPhysicalDeviceAntiLagFeaturesAMD`.
#[repr(C)]
pub struct AntiLagFeatures {
    pub s_type: vk::StructureType,
    pub next: *mut c_void,
    pub anti_lag: vk::Bool32,
}

impl Default for AntiLagFeatures {
    fn default() -> Self {
        AntiLagFeatures { s_type: ANTI_LAG_FEATURES, next: std::ptr::null_mut(), anti_lag: 0 }
    }
}

#[repr(C)]
struct AntiLagPresentation {
    s_type: vk::StructureType,
    next: *const c_void,
    /// 0: input, 1: present.
    stage: u32,
    frame: u64,
}

#[repr(C)]
struct AntiLagData {
    s_type: vk::StructureType,
    next: *const c_void,
    /// 0: as the driver's panel says, 1: on, 2: off.
    mode: u32,
    max_fps: u32,
    presentation: *const AntiLagPresentation,
}

type AntiLagUpdate = unsafe extern "system" fn(vk::Device, *const AntiLagData);

/// Where a frame is when Anti-Lag is told of it.
#[derive(Clone, Copy)]
pub enum Stage {
    Input = 0,
    Present = 1,
}

#[derive(Clone, Copy)]
pub struct AntiLag {
    update: AntiLagUpdate,
    device: vk::Device,
}

impl AntiLag {
    /// # Safety
    /// `device` was made with `VK_AMD_anti_lag` and its feature on.
    pub unsafe fn load(instance: &ash::Instance, device: vk::Device) -> Option<Self> {
        // SAFETY: by the caller's word; the function has this signature.
        unsafe {
            let at = instance.get_device_proc_addr(device, c"vkAntiLagUpdateAMD".as_ptr())?;
            Some(AntiLag {
                update: std::mem::transmute::<unsafe extern "system" fn(), AntiLagUpdate>(at),
                device,
            })
        }
    }

    /// Tells the driver a frame is at `stage`; at the input stage the driver may wait there, so the frame starts later
    /// and is shown sooner after.
    pub fn mark(&self, on: bool, stage: Stage, frame: u64) {
        let presentation = AntiLagPresentation {
            s_type: ANTI_LAG_PRESENTATION,
            next: std::ptr::null(),
            stage: stage as u32,
            frame,
        };
        let data = AntiLagData {
            s_type: ANTI_LAG_DATA,
            next: std::ptr::null(),
            mode: if on { 1 } else { 2 },
            // (the cap is Specter's own: Anti-Lag takes only whole numbers, and 59.94 is not one)
            max_fps: 0,
            presentation: &presentation,
        };
        // SAFETY: the device is live while the presenter is; the structs are whole.
        unsafe { (self.update)(self.device, &data) };
    }
}
