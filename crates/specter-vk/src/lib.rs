//! The seam: a game's Vulkan calls (for a Direct3D 9 game, DXVK's) come through [`get_instance_proc_addr`]. Everything
//! is handed on to the Vulkan loader unchanged, except the device's creation, where Specter adds what it needs to trace
//! rays and run the vendors' upscalers. Calls made on the device itself go straight to the driver and cost nothing.

mod device;

use ash::vk;
use specter_core::say;
use std::ffi::{CStr, c_char};
use std::sync::{Mutex, OnceLock};

pub use device::Abilities;

/// The game's Vulkan device, once it exists.
#[derive(Clone)]
pub struct GameDevice {
    /// The Vulkan loader's own `vkGetInstanceProcAddr`.
    pub loader: vk::PFN_vkGetInstanceProcAddr,
    pub instance: ash::Instance,
    pub physical: vk::PhysicalDevice,
    pub device: ash::Device,
    pub abilities: Abilities,
}

static INSTANCE: Mutex<Option<ash::Instance>> = Mutex::new(None);
static DEVICE: Mutex<Option<GameDevice>> = Mutex::new(None);

/// The device the game draws with now, or `None` before it is made.
pub fn game_device() -> Option<GameDevice> {
    DEVICE.lock().ok()?.clone()
}

fn entry() -> Option<&'static ash::Entry> {
    static ENTRY: OnceLock<Option<ash::Entry>> = OnceLock::new();
    ENTRY
        .get_or_init(|| {
            // SAFETY: loads the system's Vulkan loader, which stays loaded for the life of the process.
            match unsafe { ash::Entry::load() } {
                Ok(entry) => Some(entry),
                Err(error) => {
                    say!("no Vulkan loader: {error}");
                    None
                }
            }
        })
        .as_ref()
}

/// Stands in for `vkGetInstanceProcAddr`.
///
/// # Safety
/// As Vulkan asks of `vkGetInstanceProcAddr`.
pub unsafe extern "system" fn get_instance_proc_addr(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    if name.is_null() {
        return None;
    }
    // SAFETY: the caller gives a C string; the transmuted functions have the signatures Vulkan gives these names.
    unsafe {
        match CStr::from_ptr(name).to_bytes() {
            b"vkGetInstanceProcAddr" => Some(std::mem::transmute::<
                vk::PFN_vkGetInstanceProcAddr,
                unsafe extern "system" fn(),
            >(get_instance_proc_addr)),
            b"vkCreateInstance" => Some(std::mem::transmute::<
                vk::PFN_vkCreateInstance,
                unsafe extern "system" fn(),
            >(create_instance)),
            b"vkCreateDevice" => Some(std::mem::transmute::<
                vk::PFN_vkCreateDevice,
                unsafe extern "system" fn(),
            >(create_device)),
            _ => (entry()?.static_fn().get_instance_proc_addr)(instance, name),
        }
    }
}

unsafe extern "system" fn create_instance(
    info: *const vk::InstanceCreateInfo,
    allocator: *const vk::AllocationCallbacks,
    out: *mut vk::Instance,
) -> vk::Result {
    let Some(entry) = entry() else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: the arguments are the caller's, passed on as they came; `out` holds the instance on success.
    unsafe {
        let result = (entry.fp_v1_0().create_instance)(info, allocator, out);
        if result == vk::Result::SUCCESS
            && let Ok(mut known) = INSTANCE.lock()
        {
            *known = Some(ash::Instance::load(entry.static_fn(), *out));
        }
        result
    }
}

unsafe extern "system" fn create_device(
    physical: vk::PhysicalDevice,
    info: *const vk::DeviceCreateInfo,
    allocator: *const vk::AllocationCallbacks,
    out: *mut vk::Device,
) -> vk::Result {
    let instance = INSTANCE.lock().ok().and_then(|known| known.clone());
    let (Some(instance), Some(entry)) = (instance, entry()) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: the caller keeps Vulkan's rules for `info` and `out`; `device::create` keeps them for what it adds.
    unsafe {
        let (result, abilities) = device::create(&instance, physical, info, allocator, out);
        if result == vk::Result::SUCCESS
            && let Ok(mut known) = DEVICE.lock()
        {
            let device = ash::Device::load(instance.fp_v1_0(), *out);
            let loader = entry.static_fn().get_instance_proc_addr;
            *known = Some(GameDevice { loader, instance, physical, device, abilities });
        }
        result
    }
}
