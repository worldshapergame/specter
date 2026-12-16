//! A Vulkan device without a game, made through Specter's own seam so that tests run on the same device a game gets.

use ash::vk;
use specter_render::{Device, QueueLock};

type Any<T> = Result<T, Box<dyn std::error::Error>>;

pub fn device() -> Any<Device> {
    // SAFETY: plain creation with structs that live through each call; the seam hands on what it does not add to.
    unsafe {
        let entry = ash::Entry::from_static_fn(ash::StaticFn {
            get_instance_proc_addr: specter_vk::get_instance_proc_addr,
        });
        let app = vk::ApplicationInfo::default()
            .application_name(c"Specter testbed")
            .api_version(vk::API_VERSION_1_3);
        let info = vk::InstanceCreateInfo::default().application_info(&app);
        let instance = entry.create_instance(&info, None)?;
        let cards = instance.enumerate_physical_devices()?;
        let kind = |card: &vk::PhysicalDevice| {
            instance.get_physical_device_properties(*card).device_type
                == vk::PhysicalDeviceType::DISCRETE_GPU
        };
        let physical = cards.iter().copied().find(kind).or(cards.first().copied());
        let physical = physical.ok_or("no graphics card")?;
        let family = instance
            .get_physical_device_queue_family_properties(physical)
            .iter()
            .position(|f| {
                f.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
            })
            .ok_or("no queue for drawing")? as u32;
        // What DXVK asks for, as far as the renderer leans on it
        let mut core12 = vk::PhysicalDeviceVulkan12Features::default()
            .buffer_device_address(true)
            .descriptor_indexing(true)
            .descriptor_binding_partially_bound(true)
            .descriptor_binding_sampled_image_update_after_bind(true)
            .descriptor_binding_update_unused_while_pending(true)
            .runtime_descriptor_array(true)
            .scalar_block_layout(true)
            .timeline_semaphore(true)
            .host_query_reset(true)
            .vulkan_memory_model(true)
            .storage_buffer8_bit_access(true)
            .shader_int8(true);
        let mut core13 =
            vk::PhysicalDeviceVulkan13Features::default().synchronization2(true).maintenance4(true);
        // Halves in buffers DXVK always asks for, and in push constants where the card has them: the kernels with
        // halves say they may use both
        let mut has11 = vk::PhysicalDeviceVulkan11Features::default();
        let mut has = vk::PhysicalDeviceFeatures2::default().push_next(&mut has11);
        instance.get_physical_device_features2(physical, &mut has);
        let mut core11 = vk::PhysicalDeviceVulkan11Features::default()
            .storage_buffer16_bit_access(true)
            .storage_push_constant16(has11.storage_push_constant16 == vk::TRUE);
        let features = vk::PhysicalDeviceFeatures::default()
            .shader_int64(true)
            .sampler_anisotropy(true)
            .texture_compression_bc(true);
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&[1.0])];
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_features(&features)
            .push_next(&mut core13)
            .push_next(&mut core12)
            .push_next(&mut core11);
        let device = instance.create_device(physical, &info, None)?;
        let made = specter_vk::game_device().filter(|made| made.abilities.ray_query);
        let made = made.ok_or("this card does not trace rays")?;
        let queue = device.get_device_queue(family, 0);
        Ok(Device {
            instance,
            physical,
            device,
            queue,
            family,
            lock: QueueLock::default(),
            loader: made.loader,
            ngx: made.abilities.ngx,
            matrix: made.abilities.cooperative_matrix,
        })
    }
}

pub fn save_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> Any<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut png = png::Encoder::new(file, width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(rgba)?;
    Ok(())
}
