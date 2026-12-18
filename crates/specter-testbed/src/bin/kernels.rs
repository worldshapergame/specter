//! Says what the driver made of compiled kernels: `kernels a.spv b.spv`. The more registers a kernel takes, the fewer of
//! its threads the card runs at once.
//!
//! `kernels --time a.spv b.spv ...` says instead how long the driver takes to compile them one after another, and all
//! at once as the renderer has them compiled; each time as code new to it (the header's word for what made the code is
//! changed, which changes nothing else).

use ash::vk;
use std::ffi::CStr;

/// As the renderer binds things: the numbers of the frame's set, and the list of textures after it.
const KINDS: [vk::DescriptorType; 15] = {
    let mut kinds = [vk::DescriptorType::STORAGE_IMAGE; 15];
    kinds[0] = vk::DescriptorType::ACCELERATION_STRUCTURE_KHR;
    kinds[1] = vk::DescriptorType::SAMPLER;
    kinds[11] = vk::DescriptorType::SAMPLED_IMAGE;
    kinds[12] = vk::DescriptorType::SAMPLED_IMAGE;
    kinds[13] = vk::DescriptorType::SAMPLER;
    kinds[14] = vk::DescriptorType::SAMPLED_IMAGE;
    kinds
};
const TEXTURES: u32 = 65536;

type Any<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> Any<()> {
    // SAFETY: plain use of Vulkan on a device of its own; everything lives until the process ends.
    unsafe {
        let entry = ash::Entry::load()?;
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
        let info = vk::InstanceCreateInfo::default().application_info(&app);
        let instance = entry.create_instance(&info, None)?;
        let cards = instance.enumerate_physical_devices()?;
        let own = |card: &vk::PhysicalDevice| {
            let kind = instance.get_physical_device_properties(*card).device_type;
            kind == vk::PhysicalDeviceType::DISCRETE_GPU
        };
        let card = cards.iter().copied().find(own).or(cards.first().copied()).ok_or("no card")?;
        let mut all = vk::PhysicalDeviceFeatures2::default();
        let mut core11 = vk::PhysicalDeviceVulkan11Features::default();
        let mut core12 = vk::PhysicalDeviceVulkan12Features::default();
        let mut core13 = vk::PhysicalDeviceVulkan13Features::default();
        let mut rays = vk::PhysicalDeviceRayQueryFeaturesKHR::default().ray_query(true);
        let mut structures = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default()
            .acceleration_structure(true);
        let mut says = vk::PhysicalDevicePipelineExecutablePropertiesFeaturesKHR::default()
            .pipeline_executable_info(true);
        all = all
            .push_next(&mut core11)
            .push_next(&mut core12)
            .push_next(&mut core13)
            .push_next(&mut rays)
            .push_next(&mut structures)
            .push_next(&mut says);
        instance.get_physical_device_features2(card, &mut all);
        let names = [
            ash::khr::ray_query::NAME.as_ptr(),
            ash::khr::acceleration_structure::NAME.as_ptr(),
            ash::khr::deferred_host_operations::NAME.as_ptr(),
            ash::khr::pipeline_executable_properties::NAME.as_ptr(),
        ];
        let queues =
            [vk::DeviceQueueCreateInfo::default().queue_family_index(0).queue_priorities(&[1.0])];
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&names)
            .push_next(&mut all);
        let device = instance.create_device(card, &info, None)?;
        let pipelines = ash::khr::pipeline_executable_properties::Device::new(&instance, &device);

        let one = |(number, kind): (u32, &vk::DescriptorType)| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(number)
                .descriptor_type(*kind)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        };
        let frame: Vec<_> = (0..).zip(&KINDS).map(one).collect();
        let textures = [one((0, &vk::DescriptorType::SAMPLED_IMAGE)).descriptor_count(TEXTURES)];
        let some = [vk::DescriptorBindingFlags::PARTIALLY_BOUND
            | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND];
        let mut some =
            vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&some);
        let sets = [
            vk::DescriptorSetLayoutCreateInfo::default().bindings(&frame),
            vk::DescriptorSetLayoutCreateInfo::default()
                .flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
                .bindings(&textures)
                .push_next(&mut some),
        ];
        let sets = [
            device.create_descriptor_set_layout(&sets[0], None)?,
            device.create_descriptor_set_layout(&sets[1], None)?,
        ];
        let constants =
            [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::COMPUTE).size(8)];
        let info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&sets)
            .push_constant_ranges(&constants);
        let layout = device.create_pipeline_layout(&info, None)?;

        if std::env::args().nth(1).is_some_and(|first| first == "--time") {
            let codes =
                std::env::args().skip(2).map(std::fs::read).collect::<Result<Vec<_>, _>>()?;
            let fresh = |codes: &[Vec<u8>], made_by: u32| {
                let mut codes = codes.to_vec();
                codes
                    .iter_mut()
                    .for_each(|code| code[8..12].copy_from_slice(&made_by.to_le_bytes()));
                codes
            };
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs() as u32;
            let apart = fresh(&codes, stamp);
            let start = std::time::Instant::now();
            for code in &apart {
                let kernel = specter_render::kernel::Kernel::new(&device, layout, code)?;
                device.destroy_pipeline(kernel.pipeline, None);
            }
            let one_by_one = start.elapsed().as_secs_f32();
            let together = fresh(&codes, stamp ^ 0x8000_0000);
            let start = std::time::Instant::now();
            let codes: Vec<&[u8]> = together.iter().map(Vec::as_slice).collect();
            specter_render::kernel::Kernel::compile_together(&device, layout, &codes);
            let at_once = start.elapsed().as_secs_f32();
            let start = std::time::Instant::now();
            for code in &codes {
                let kernel = specter_render::kernel::Kernel::new(&device, layout, code)?;
                device.destroy_pipeline(kernel.pipeline, None);
            }
            let after = start.elapsed().as_secs_f32();
            println!(
                "{} kernels: {one_by_one:.2} s one by one, {at_once:.2} s together, then {after:.2} s one by one again",
                codes.len()
            );
            return Ok(());
        }
        for path in std::env::args().skip(1) {
            let code = ash::util::read_spv(&mut std::fs::File::open(&path)?)?;
            let info = vk::ShaderModuleCreateInfo::default().code(&code);
            let module = device.create_shader_module(&info, None)?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(module)
                .name(c"main");
            let info = vk::ComputePipelineCreateInfo::default()
                .flags(vk::PipelineCreateFlags::CAPTURE_STATISTICS_KHR)
                .stage(stage)
                .layout(layout);
            let made = device.create_compute_pipelines(vk::PipelineCache::null(), &[info], None);
            let pipeline = made.map_err(|(_, error)| error)?[0];
            let info = vk::PipelineInfoKHR::default().pipeline(pipeline);
            let mut line = format!("{path}:");
            for number in 0..pipelines.get_pipeline_executable_properties(&info)?.len() as u32 {
                let info = vk::PipelineExecutableInfoKHR::default()
                    .pipeline(pipeline)
                    .executable_index(number);
                for number in pipelines.get_pipeline_executable_statistics(&info)? {
                    let name = CStr::from_ptr(number.name.as_ptr()).to_string_lossy();
                    // SAFETY: the format says which of them it is.
                    let value = match number.format {
                        vk::PipelineExecutableStatisticFormatKHR::UINT64 => {
                            number.value.u64.to_string()
                        }
                        vk::PipelineExecutableStatisticFormatKHR::INT64 => {
                            number.value.i64.to_string()
                        }
                        vk::PipelineExecutableStatisticFormatKHR::FLOAT64 => {
                            number.value.f64.to_string()
                        }
                        _ => (number.value.b32 != 0).to_string(),
                    };
                    line += &format!("  {name} {value}");
                }
            }
            println!("{line}");
        }
    }
    Ok(())
}
