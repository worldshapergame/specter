//! The game's device, made with Specter's extensions and features added to the game's own.

use ash::{ext, khr, nv, nvx, vk};
use specter_core::say;
use specter_present::{ANTI_LAG, AntiLagFeatures, Have};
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
    present_id: vk::PhysicalDevicePresentIdFeaturesKHR<'static>,
    present_wait: vk::PhysicalDevicePresentWaitFeaturesKHR<'static>,
    anti_lag: AntiLagFeatures,
    optical_flow: vk::PhysicalDeviceOpticalFlowFeaturesNV<'static>,
}

/// What the presenter is given of the device made: the game's family, a queue of its own, and what it can use.
pub struct Presenting {
    pub game_family: u32,
    pub queue: Option<(u32, u32)>,
    pub have: Have,
}

/// Where the presenter's queue comes from, in the device's queues the game asked for: one more in the family the game
/// draws with, or else in another that computes. Gives the family and the queue's place in it.
fn presenter_queue(
    families: &[vk::QueueFamilyProperties],
    queues: &mut Vec<vk::DeviceQueueCreateInfo<'_>>,
    priorities: &mut Vec<f32>,
    game_family: u32,
) -> Option<(u32, u32)> {
    let computes = |family: usize| families[family].queue_flags.contains(vk::QueueFlags::COMPUTE);
    let order = std::iter::once(game_family as usize).chain(
        (0..families.len()).filter(|&family| family != game_family as usize && computes(family)),
    );
    for family in order {
        let Some(offer) = families.get(family) else { continue };
        let asked = queues.iter().position(|queue| queue.queue_family_index as usize == family);
        let had = asked.map_or(0, |at| queues[at].queue_count);
        if offer.queue_count <= had {
            continue;
        }
        static ONE: [f32; 1] = [1.0];
        match asked {
            Some(at) => {
                // SAFETY: the game's priorities, as many as its queues.
                *priorities = unsafe {
                    std::slice::from_raw_parts(queues[at].p_queue_priorities, had as usize).to_vec()
                };
                priorities.push(1.0);
                queues[at].queue_count = had + 1;
                queues[at].p_queue_priorities = priorities.as_ptr();
            }
            None => queues.push(
                vk::DeviceQueueCreateInfo::default()
                    .queue_family_index(family as u32)
                    .queue_priorities(&ONE),
            ),
        }
        return Some((family as u32, had));
    }
    None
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
) -> (vk::Result, Abilities, Option<Presenting>) {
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
            return (real(physical, info, allocator, out), Abilities::default(), None);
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
            if has(khr::present_id::NAME) {
                link(&mut ask, &mut extra.present_id);
            }
            if has(khr::present_wait::NAME) {
                link(&mut ask, &mut extra.present_wait);
            }
            if has(ANTI_LAG) {
                link(&mut ask, &mut extra.anti_lag);
            }
            if has(nv::optical_flow::NAME) {
                link(&mut ask, &mut extra.optical_flow);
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
            return (real(physical, info, allocator, out), Abilities::default(), None);
        }
        // (`SPECTER_TEST_PLAIN_CARD=1`: Specter uses none of the card maker's own parts, NVIDIA's NGX and Reflex or AMD's
        // Anti-Lag 2, as on a card that has none; for trying here the ways other cards and Linux take)
        let plain = std::env::var("SPECTER_TEST_PLAIN_CARD").is_ok_and(|value| value == "1");
        let abilities = Abilities {
            ray_query,
            ray_pipeline: extra.pipeline.ray_tracing_pipeline == vk::TRUE,
            position_fetch: extra.position.ray_tracing_position_fetch == vk::TRUE,
            micromap: extra.micromap.micromap == vk::TRUE,
            reorder: extra.pipeline.ray_tracing_pipeline == vk::TRUE
                && extra.reorder.ray_tracing_invocation_reorder == vk::TRUE,
            ngx: !plain
                && has(nvx::binary_import::NAME)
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

        // For the presenter: present ids to wait for, and the makers' ways to keep latency low; the game never sees
        // them (`specter_present::HIDDEN`)
        let presents = specter_present::wanted();
        let mut have = Have::default();
        if presents {
            have.present_id = has(khr::present_id::NAME) && extra.present_id.present_id == vk::TRUE;
            have.present_wait = have.present_id
                && has(khr::present_wait::NAME)
                && extra.present_wait.present_wait == vk::TRUE;
            have.low_latency = !plain && have.present_id && has(nv::low_latency2::NAME);
            have.anti_lag = !plain && has(ANTI_LAG) && extra.anti_lag.anti_lag == vk::TRUE;
        }
        if have.present_id {
            add(khr::present_id::NAME);
            on.present_id.present_id = vk::TRUE;
            link(&mut head, &mut on.present_id);
        }
        if have.present_wait {
            add(khr::present_wait::NAME);
            on.present_wait.present_wait = vk::TRUE;
            link(&mut head, &mut on.present_wait);
        }
        if have.low_latency {
            add(nv::low_latency2::NAME);
        }
        if have.anti_lag {
            add(ANTI_LAG);
            on.anti_lag.anti_lag = vk::TRUE;
            link(&mut head, &mut on.anti_lag);
        }
        // For NVIDIA's Frame Generation, what NGX says it wants of the device, where the card has it
        if presents && abilities.ngx {
            let mut added = Vec::new();
            for name in specter_vendor::generation::device_extensions(instance.handle(), physical) {
                if !has(&name) {
                    continue;
                }
                if name.as_c_str() == nv::optical_flow::NAME {
                    if extra.optical_flow.optical_flow != vk::TRUE {
                        continue;
                    }
                    on.optical_flow.optical_flow = vk::TRUE;
                    link(&mut head, &mut on.optical_flow);
                }
                added.push(name.to_string_lossy().into_owned());
                // (kept for the device's life: devices are made a few times a game at most)
                add(Box::leak(name.into_boxed_c_str()));
            }
            if !added.is_empty() {
                say!("for DLSS Frame Generation the device also has {}", added.join(", "));
            }
        }
        let families = instance.get_physical_device_queue_family_properties(physical);
        let mut queues: Vec<vk::DeviceQueueCreateInfo> = match asked.queue_create_info_count {
            0 => Vec::new(),
            count => {
                std::slice::from_raw_parts(asked.p_queue_create_infos, count as usize).to_vec()
            }
        };
        let game_family = queues
            .iter()
            .map(|queue| queue.queue_family_index)
            .find(|&family| {
                families
                    .get(family as usize)
                    .is_some_and(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            })
            .unwrap_or(0);
        let mut priorities = Vec::new();
        let presenter_queue = if presents {
            presenter_queue(&families, &mut queues, &mut priorities, game_family)
        } else {
            None
        };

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
            timeline_semaphore,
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
        ours.queue_create_info_count = queues.len() as u32;
        ours.p_queue_create_infos = queues.as_ptr();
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
            let presenting =
                presents.then_some(Presenting { game_family, queue: presenter_queue, have });
            return (result, abilities, presenting);
        }
        say!("the device with ray tracing was refused ({result:?}); making the game's own");
        (real(physical, info, allocator, out), Abilities::default(), None)
    }
}
