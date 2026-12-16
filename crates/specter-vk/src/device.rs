//! The game's device, made with Specter's extensions and features added to the game's own.

use ash::{ext, khr, nv, nvx, vk};
use specter_core::say;
use std::ffi::{CStr, c_char, c_void};

/// What the device was made able to do beyond what the game asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Abilities {
    /// Acceleration structures and ray queries: without them Specter cannot draw at all.
    pub ray_query: bool,
    pub ray_pipeline: bool,
    /// A hit's triangle corners read from the acceleration structure.
    pub position_fetch: bool,
    /// Cut-out textures (leaves, fences) resolved in hardware.
    pub micromap: bool,
    /// Hits sorted by material before shading.
    pub reorder: bool,
    /// What NVIDIA's NGX needs for DLSS and Ray Reconstruction.
    pub ngx: bool,
    pub cooperative_matrix: bool,
}

/// What the card offers of the features Specter adds in structs of its own.
#[derive(Default)]
struct Extra {
    acceleration: vk::PhysicalDeviceAccelerationStructureFeaturesKHR<'static>,
    query: vk::PhysicalDeviceRayQueryFeaturesKHR<'static>,
    pipeline: vk::PhysicalDeviceRayTracingPipelineFeaturesKHR<'static>,
    position: vk::PhysicalDeviceRayTracingPositionFetchFeaturesKHR<'static>,
    micromap: vk::PhysicalDeviceOpacityMicromapFeaturesEXT<'static>,
    reorder: vk::PhysicalDeviceRayTracingInvocationReorderFeaturesNV<'static>,
    matrix: vk::PhysicalDeviceCooperativeMatrixFeaturesKHR<'static>,
}

/// A feature struct's head, as every one of them starts.
#[repr(C)]
struct Head {
    s_type: vk::StructureType,
    next: *mut Head,
}

/// Finds the struct of one type in a chain.
unsafe fn find(mut at: *mut Head, s_type: vk::StructureType) -> Option<*mut Head> {
    while !at.is_null() {
        // SAFETY: the caller gives a valid chain.
        unsafe {
            if (*at).s_type == s_type {
                return Some(at);
            }
            at = (*at).next;
        }
    }
    None
}

/// Puts a struct at the front of a chain.
fn link<T>(chain: &mut *mut Head, item: &mut T) {
    let head: *mut Head = std::ptr::from_mut(item).cast();
    // SAFETY: every Vulkan feature struct starts with its type and its next pointer, as `Head` does.
    unsafe { (*head).next = *chain };
    *chain = head;
}

/// Turns on each feature bit named, in a struct the game already passes, where the card has it.
macro_rules! turn_on {
    ($asked:expr, $has:expr, $($bit:ident),+ $(,)?) => { $( if $has.$bit == vk::TRUE { $asked.$bit = vk::TRUE; } )+ };
}

pub unsafe fn create(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    info: *const vk::DeviceCreateInfo,
    allocator: *const vk::AllocationCallbacks,
    out: *mut vk::Device,
) -> (vk::Result, Abilities) {
    // SAFETY: `info` is valid by the caller's word, for this whole call.
    unsafe {
        let real = instance.fp_v1_0().create_device;
        let asked = &*info;
        let chain: *mut Head = asked.p_next.cast_mut().cast();

        // Two features structs of one kind may not be in one chain, so Vulkan's own have to be there to be added to.
        let core12 = find(chain, vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_2_FEATURES)
            .map(|at| at.cast::<vk::PhysicalDeviceVulkan12Features>());
        let Some(core12) = core12 else {
            say!("the game's device is not made the way Specter knows; it is left as it is");
            return (real(physical, info, allocator, out), Abilities::default());
        };

        let offered = instance.enumerate_device_extension_properties(physical).unwrap_or_default();
        let has = |name: &CStr| {
            offered.iter().any(|e| e.extension_name_as_c_str().is_ok_and(|offer| offer == name))
        };

        // What the card can do
        let mut has12 = vk::PhysicalDeviceVulkan12Features::default();
        let mut extra = Extra::default();
        let mut query = vk::PhysicalDeviceFeatures2::default();
        {
            let mut ask: *mut Head = std::ptr::null_mut();
            link(&mut ask, &mut has12);
            if has(khr::acceleration_structure::NAME) {
                link(&mut ask, &mut extra.acceleration);
            }
            if has(khr::ray_query::NAME) {
                link(&mut ask, &mut extra.query);
            }
            if has(khr::ray_tracing_pipeline::NAME) {
                link(&mut ask, &mut extra.pipeline);
            }
            if has(khr::ray_tracing_position_fetch::NAME) {
                link(&mut ask, &mut extra.position);
            }
            if has(ext::opacity_micromap::NAME) {
                link(&mut ask, &mut extra.micromap);
            }
            if has(nv::ray_tracing_invocation_reorder::NAME) {
                link(&mut ask, &mut extra.reorder);
            }
            if has(khr::cooperative_matrix::NAME) {
                link(&mut ask, &mut extra.matrix);
            }
            query.p_next = ask.cast::<c_void>();
            instance.get_physical_device_features2(physical, &mut query);
        }

        let ray_query = extra.acceleration.acceleration_structure == vk::TRUE
            && extra.query.ray_query == vk::TRUE
            && has(khr::deferred_host_operations::NAME)
            && (*core12).buffer_device_address == vk::TRUE;
        if !ray_query {
            say!("this card or driver has no ray tracing; the game runs without Specter's light");
            return (real(physical, info, allocator, out), Abilities::default());
        }
        let abilities = Abilities {
            ray_query,
            ray_pipeline: extra.pipeline.ray_tracing_pipeline == vk::TRUE,
            position_fetch: extra.position.ray_tracing_position_fetch == vk::TRUE,
            micromap: extra.micromap.micromap == vk::TRUE,
            reorder: extra.pipeline.ray_tracing_pipeline == vk::TRUE
                && extra.reorder.ray_tracing_invocation_reorder == vk::TRUE,
            ngx: has(nvx::binary_import::NAME)
                && has(nvx::image_view_handle::NAME)
                && has(khr::push_descriptor::NAME),
            cooperative_matrix: extra.matrix.cooperative_matrix == vk::TRUE,
        };

        // The extensions: the game's, then ours that it did not ask for
        let mut names: Vec<*const c_char> = match asked.enabled_extension_count {
            0 => Vec::new(),
            count => std::slice::from_raw_parts(asked.pp_enabled_extension_names, count as usize)
                .to_vec(),
        };
        let mut add = |name: &'static CStr| {
            if !names.iter().any(|&had| CStr::from_ptr(had) == name) {
                names.push(name.as_ptr());
            }
        };

        // The features: structs of our own for what Vulkan's core does not hold, with only the bits we use
        let mut on = Extra::default();
        let mut head = chain;
        add(khr::acceleration_structure::NAME);
        add(khr::deferred_host_operations::NAME);
        add(khr::ray_query::NAME);
        on.acceleration.acceleration_structure = vk::TRUE;
        on.acceleration.descriptor_binding_acceleration_structure_update_after_bind =
            extra.acceleration.descriptor_binding_acceleration_structure_update_after_bind;
        link(&mut head, &mut on.acceleration);
        on.query.ray_query = vk::TRUE;
        link(&mut head, &mut on.query);
        if abilities.ray_pipeline {
            add(khr::ray_tracing_pipeline::NAME);
            on.pipeline.ray_tracing_pipeline = vk::TRUE;
            on.pipeline.ray_tracing_pipeline_trace_rays_indirect =
                extra.pipeline.ray_tracing_pipeline_trace_rays_indirect;
            on.pipeline.ray_traversal_primitive_culling =
                extra.pipeline.ray_traversal_primitive_culling;
            link(&mut head, &mut on.pipeline);
        }
        if abilities.position_fetch {
            add(khr::ray_tracing_position_fetch::NAME);
            on.position.ray_tracing_position_fetch = vk::TRUE;
            link(&mut head, &mut on.position);
        }
        if abilities.micromap {
            add(ext::opacity_micromap::NAME);
            on.micromap.micromap = vk::TRUE;
            link(&mut head, &mut on.micromap);
        }
        if abilities.reorder {
            add(nv::ray_tracing_invocation_reorder::NAME);
            on.reorder.ray_tracing_invocation_reorder = vk::TRUE;
            link(&mut head, &mut on.reorder);
        }
        if abilities.cooperative_matrix {
            add(khr::cooperative_matrix::NAME);
            on.matrix.cooperative_matrix = vk::TRUE;
            link(&mut head, &mut on.matrix);
        }
        if abilities.ngx {
            add(nvx::binary_import::NAME);
            add(nvx::image_view_handle::NAME);
            add(khr::push_descriptor::NAME);
        }

        // Vulkan 1.2's bits go into the game's own struct for the length of the call, and are put back after it
        let before = std::ptr::read(core12);
        turn_on!(
            *core12,
            has12,
            shader_float16,
            shader_sampled_image_array_non_uniform_indexing,
            shader_storage_buffer_array_non_uniform_indexing,
            shader_storage_image_array_non_uniform_indexing,
            descriptor_binding_storage_image_update_after_bind,
            descriptor_binding_storage_buffer_update_after_bind,
            descriptor_binding_variable_descriptor_count,
            shader_subgroup_extended_types,
            vulkan_memory_model_device_scope,
        );
        // Vulkan 1.0's bits are in a struct the game points at (it uses one or the other way to say them)
        let mut core10 = None;
        if !asked.p_enabled_features.is_null() {
            let mut bits = *asked.p_enabled_features;
            turn_on!(
                bits,
                query.features,
                shader_int64,
                shader_int16,
                shader_storage_image_read_without_format,
                shader_storage_image_write_without_format,
                shader_storage_buffer_array_dynamic_indexing,
                shader_storage_image_array_dynamic_indexing,
                sampler_anisotropy,
            );
            core10 = Some(bits);
        }

        let mut ours = *asked;
        ours.p_next = head.cast_const().cast();
        ours.enabled_extension_count = names.len() as u32;
        ours.pp_enabled_extension_names = names.as_ptr();
        if let Some(bits) = &core10 {
            ours.p_enabled_features = bits;
        }
        let result = real(physical, &ours, allocator, out);
        std::ptr::write(core12, before);

        if result == vk::Result::SUCCESS {
            let card = instance.get_physical_device_properties(physical);
            say!(
                "device made on {}: {abilities:?}",
                card.device_name_as_c_str().unwrap_or(c"?").to_string_lossy()
            );
            return (result, abilities);
        }
        say!("the device with ray tracing was refused ({result:?}); making the game's own");
        (real(physical, info, allocator, out), Abilities::default())
    }
}
