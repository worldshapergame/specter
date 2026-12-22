//! The late warp on the presenter's queue: the kernel (shaders/warp.slang), what it reads, and the images Specter's
//! renderer leaves for it in each frame.
//!
//! The renderer runs on DXVK's command thread, which may be a frame ahead of the thread that presents, so which of its
//! pictures belongs to which present is told on the card: the renderer's last command writes the number of the images
//! it filled, and the presenter's work beside each present copies that number to the present's own place and clears
//! it. A frame Specter drew no picture for finds nought there, and is shown as the game made it.

use crate::follow::{Anchor, Fit};
use ash::vk;
use specter_core::scene::Camera;

static KERNEL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/warp.spv"));

/// How many of the renderer's pictures are kept at once: one being made, one shown, frames made from another.
pub(crate) const RING: usize = 4;
/// How many presents' numbers are kept on the card before their places are used again.
pub(crate) const MARKS: usize = 8;

/// An image of the presenter's, with its memory and a view.
pub(crate) struct Img {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

impl Img {
    /// # Safety
    /// The device is live, and the image no longer in use.
    pub unsafe fn free(self, device: &ash::Device) {
        // SAFETY: by the caller's word.
        unsafe {
            device.destroy_image_view(self.view, None);
            device.destroy_image(self.image, None);
            device.free_memory(self.memory, None);
        }
    }
}

/// What a device's memory is, to find a kind for a resource.
pub(crate) fn memory_type(
    memory: &vk::PhysicalDeviceMemoryProperties,
    bits: u32,
    wanted: vk::MemoryPropertyFlags,
) -> Option<u32> {
    (0..memory.memory_type_count).find(|&at| {
        bits & (1 << at) != 0 && memory.memory_types[at as usize].property_flags.contains(wanted)
    })
}

/// Makes a 2D image of the presenter's, shared by `sharing`'s families where there are more than one.
///
/// # Safety
/// The device is live.
pub(crate) unsafe fn image(
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    sharing: &[u32],
    (extent, format): (vk::Extent2D, vk::Format),
    usage: vk::ImageUsageFlags,
) -> Result<Img, vk::Result> {
    // SAFETY: by the caller's word; all made is freed again on the way out where something fails.
    unsafe {
        let mut info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width: extent.width, height: extent.height, depth: 1 })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        info = if sharing.len() > 1 {
            info.sharing_mode(vk::SharingMode::CONCURRENT).queue_family_indices(sharing)
        } else {
            info.sharing_mode(vk::SharingMode::EXCLUSIVE)
        };
        let image = device.create_image(&info, None)?;
        let needs = device.get_image_memory_requirements(image);
        let Some(kind) =
            memory_type(memory, needs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)
        else {
            device.destroy_image(image, None);
            return Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
        };
        let mut alone = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let allocate = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(kind)
            .push_next(&mut alone);
        let memory = match device.allocate_memory(&allocate, None) {
            Ok(memory) => memory,
            Err(error) => {
                device.destroy_image(image, None);
                return Err(error);
            }
        };
        let view = device.bind_image_memory(image, memory, 0).and_then(|()| {
            device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(format)
                    .subresource_range(COLOR),
                None,
            )
        });
        match view {
            Ok(view) => Ok(Img { image, memory, view }),
            Err(error) => {
                device.destroy_image(image, None);
                device.free_memory(memory, None);
                Err(error)
            }
        }
    }
}

pub(crate) const COLOR: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

/// A buffer the CPU reads and writes, always in step with the card.
pub(crate) struct Mapped {
    pub buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    pub bytes: *mut u8,
    pub size: u64,
}

// (the bytes are the card's and the CPU's; who writes when is said by the semaphores and fences around their use)
unsafe impl Send for Mapped {}
unsafe impl Sync for Mapped {}

impl Mapped {
    /// # Safety
    /// The device is live.
    pub unsafe fn new(
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        size: u64,
        usage: vk::BufferUsageFlags,
    ) -> Result<Self, vk::Result> {
        // SAFETY: by the caller's word.
        unsafe {
            // (one queue family uses it, and the CPU)
            let buffer = device.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(size)
                    .usage(usage)
                    .sharing_mode(vk::SharingMode::EXCLUSIVE),
                None,
            )?;
            let needs = device.get_buffer_memory_requirements(buffer);
            let wanted =
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
            let Some(kind) = memory_type(memory, needs.memory_type_bits, wanted) else {
                device.destroy_buffer(buffer, None);
                return Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY);
            };
            let allocate = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(kind);
            let memory = match device.allocate_memory(&allocate, None) {
                Ok(memory) => memory,
                Err(error) => {
                    device.destroy_buffer(buffer, None);
                    return Err(error);
                }
            };
            let mapped = device.bind_buffer_memory(buffer, memory, 0).and_then(|()| {
                device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())
            });
            match mapped {
                Ok(bytes) => {
                    std::ptr::write_bytes(bytes.cast::<u8>(), 0, size as usize);
                    Ok(Mapped { buffer, memory, bytes: bytes.cast(), size })
                }
                Err(error) => {
                    device.destroy_buffer(buffer, None);
                    device.free_memory(memory, None);
                    Err(error)
                }
            }
        }
    }

    /// # Safety
    /// The device is live and the card done with the buffer.
    pub unsafe fn free(&self, device: &ash::Device) {
        // SAFETY: by the caller's word.
        unsafe {
            device.destroy_buffer(self.buffer, None);
            device.free_memory(self.memory, None);
        }
    }

    pub fn read_u32(&self, at: u64) -> u32 {
        assert!(at + 4 <= self.size);
        // SAFETY: inside the mapping, and coherent: what the card wrote before a wait is there.
        unsafe { self.bytes.add(at as usize).cast::<u32>().read_volatile() }
    }
}

/// One of the renderer's pictures and what is known of its frame.
pub(crate) struct Kept {
    pub picture: Img,
    pub motion: Img,
    pub depth: Img,
    pub shown: [u32; 2],
    pub traced: [u32; 2],
    /// The number the renderer writes once it has filled them; nought until it is handed out.
    pub number: u32,
    pub camera: Camera,
    pub zoom: [f32; 2],
    /// The camera of the picture before, which its motion is counted from.
    pub before: Option<Camera>,
    pub anchor: Option<Anchor>,
    pub fit: Option<Fit>,
    pub up: Option<[f32; 3]>,
    /// The value of the presenter's read semaphore once the card is done with what was handed in that reads them.
    pub read_until: u64,
}

/// A camera as the kernel has it (shaders/warp.slang's Look).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Look {
    forward: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
}

impl Look {
    pub fn of(camera: &Camera) -> Self {
        let wide = |v: [f32; 3], by: f32| [v[0] * by, v[1] * by, v[2] * by, 0.0];
        Look {
            forward: wide(camera.forward, 1.0),
            right: wide(camera.right, camera.tangent[0]),
            up: wide(camera.up, camera.tangent[1]),
        }
    }
}

/// What the kernel reads (shaders/warp.slang's Warp).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Params {
    pub made: Look,
    pub before: Look,
    pub shown: Look,
    pub sizes: [f32; 4],
    pub sizes2: [f32; 4],
    pub along: f32,
    pub flags: u32,
    pub pad: [u32; 2],
}

pub(crate) const SWAP: u32 = 1;
pub(crate) const ENCODE: u32 = 2;
pub(crate) const MOTION: u32 = 4;
pub(crate) const SCENE: u32 = 8;
pub(crate) const MOUSE: u32 = 16;
pub(crate) const MADE: u32 = 32;

/// Where each slot's parameters lie in the buffer: as far apart as any card asks of a buffer's offset.
const STRIDE: u64 = 256;

/// How the bytes of a screen's format are, for the kernel's output: red first or blue first, and in sRGB or not;
/// `None` for one it does not write.
pub(crate) fn screen_bytes(format: vk::Format) -> Option<(bool, bool)> {
    Some(match format {
        vk::Format::R8G8B8A8_UNORM => (false, false),
        vk::Format::R8G8B8A8_SRGB => (false, true),
        vk::Format::B8G8R8A8_UNORM => (true, false),
        vk::Format::B8G8R8A8_SRGB => (true, true),
        _ => return None,
    })
}

/// The kernel and what it is bound with, one set for each of the present thread's slots.
pub(crate) struct Warper {
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    sampler: vk::Sampler,
    sets: Vec<vk::DescriptorSet>,
    params: Mapped,
    /// What each slot writes into, as large as the screen.
    outputs: Vec<Option<(Img, vk::Extent2D)>>,
}

/// What one warp reads and where it goes.
pub(crate) struct Inputs {
    /// The frame as the game made it, or as it was made between the game's (then `real` is the game's own),
    pub frame: (vk::Image, vk::ImageView),
    pub real: (vk::Image, vk::ImageView),
    /// Specter's own picture in it, its motion and how near things are (R32_SFLOAT, 1 / distance, the sky nought),
    pub scene: vk::ImageView,
    pub motion: vk::ImageView,
    pub depth: vk::ImageView,
    pub target: (vk::Image, vk::Extent2D),
    pub params: Params,
}

impl Warper {
    /// # Safety
    /// The device is live.
    pub unsafe fn new(
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        slots: usize,
    ) -> Result<Self, vk::Result> {
        // SAFETY: by the caller's word; what is made is freed in `free`.
        unsafe {
            let binding = |at: u32, kind: vk::DescriptorType| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(at)
                    .descriptor_type(kind)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
            };
            let bindings = [
                binding(0, vk::DescriptorType::SAMPLED_IMAGE),
                binding(1, vk::DescriptorType::SAMPLED_IMAGE),
                binding(2, vk::DescriptorType::SAMPLED_IMAGE),
                binding(3, vk::DescriptorType::STORAGE_IMAGE),
                binding(4, vk::DescriptorType::SAMPLER),
                binding(5, vk::DescriptorType::STORAGE_BUFFER),
                binding(6, vk::DescriptorType::SAMPLED_IMAGE),
                binding(7, vk::DescriptorType::SAMPLED_IMAGE),
            ];
            let set_layout = device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?;
            let layouts = [set_layout];
            let layout = device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts),
                None,
            )?;
            let words: Vec<u32> = KERNEL
                .chunks_exact(4)
                .map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
                .collect();
            let module = device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(module)
                .name(c"main");
            let made = device.create_compute_pipelines(
                vk::PipelineCache::null(),
                &[vk::ComputePipelineCreateInfo::default().stage(stage).layout(layout)],
                None,
            );
            device.destroy_shader_module(module, None);
            let pipeline = made.map_err(|(_, error)| error)?[0];
            let size = |kind, count| {
                vk::DescriptorPoolSize::default().ty(kind).descriptor_count(count * slots as u32)
            };
            let sizes = [
                size(vk::DescriptorType::SAMPLED_IMAGE, 5),
                size(vk::DescriptorType::STORAGE_IMAGE, 1),
                size(vk::DescriptorType::SAMPLER, 1),
                size(vk::DescriptorType::STORAGE_BUFFER, 1),
            ];
            let pool = device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default().max_sets(slots as u32).pool_sizes(&sizes),
                None,
            )?;
            let layouts = vec![set_layout; slots];
            let sets = device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&layouts),
            )?;
            let sampler = device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )?;
            let params = Mapped::new(
                device,
                memory,
                STRIDE * slots as u64,
                vk::BufferUsageFlags::STORAGE_BUFFER,
            )?;
            Ok(Warper {
                set_layout,
                layout,
                pipeline,
                pool,
                sampler,
                sets,
                params,
                outputs: (0..slots).map(|_| None).collect(),
            })
        }
    }

    /// Records the warp of a frame into `slot`'s output, and its copy over the screen's image (just acquired).
    ///
    /// # Safety
    /// The buffer is recording; the card is done with the slot's last work; the frame's image is as DXVK presented it.
    pub unsafe fn record(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        commands: vk::CommandBuffer,
        slot: usize,
        inputs: Inputs,
    ) -> Result<(), vk::Result> {
        let (frame, frame_view) = inputs.frame;
        let (real, real_view) = inputs.real;
        let (target, extent) = inputs.target;
        // SAFETY: by the caller's word; the slot's output and set are used by this slot's work only.
        unsafe {
            if self.outputs[slot].as_ref().is_none_or(|(_, made)| *made != extent) {
                if let Some((old, _)) = self.outputs[slot].take() {
                    old.free(device);
                }
                let usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC;
                let made = image(device, memory, &[], (extent, vk::Format::R8G8B8A8_UNORM), usage)?;
                self.outputs[slot] = Some((made, extent));
            }
            let Some((output, _)) = &self.outputs[slot] else { unreachable!() };
            let at = STRIDE * slot as u64;
            self.params.bytes.add(at as usize).cast::<Params>().write_unaligned(inputs.params);
            let image_info = |view| {
                [vk::DescriptorImageInfo::default()
                    .image_view(view)
                    .image_layout(vk::ImageLayout::GENERAL)]
            };
            let frame_info = image_info(frame_view);
            let real_info = image_info(real_view);
            let scene_info = image_info(inputs.scene);
            let motion_info = image_info(inputs.motion);
            let depth_info = image_info(inputs.depth);
            let output_info = image_info(output.view);
            let sampler_info = [vk::DescriptorImageInfo::default().sampler(self.sampler)];
            let buffer_info = [vk::DescriptorBufferInfo::default()
                .buffer(self.params.buffer)
                .offset(at)
                .range(size_of::<Params>() as u64)];
            let set = self.sets[slot];
            let write = |at: u32, kind| {
                vk::WriteDescriptorSet::default().dst_set(set).dst_binding(at).descriptor_type(kind)
            };
            let writes = [
                write(0, vk::DescriptorType::SAMPLED_IMAGE).image_info(&frame_info),
                write(1, vk::DescriptorType::SAMPLED_IMAGE).image_info(&scene_info),
                write(2, vk::DescriptorType::SAMPLED_IMAGE).image_info(&motion_info),
                write(3, vk::DescriptorType::STORAGE_IMAGE).image_info(&output_info),
                write(4, vk::DescriptorType::SAMPLER).image_info(&sampler_info),
                write(5, vk::DescriptorType::STORAGE_BUFFER).buffer_info(&buffer_info),
                write(6, vk::DescriptorType::SAMPLED_IMAGE).image_info(&real_info),
                write(7, vk::DescriptorType::SAMPLED_IMAGE).image_info(&depth_info),
            ];
            device.update_descriptor_sets(&writes, &[]);

            let barrier = |image, old, new, src, dst| {
                vk::ImageMemoryBarrier::default()
                    .old_layout(old)
                    .new_layout(new)
                    .src_access_mask(src)
                    .dst_access_mask(dst)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(COLOR)
            };
            let general = vk::ImageLayout::GENERAL;
            let present = vk::ImageLayout::PRESENT_SRC_KHR;
            let none = vk::AccessFlags::empty();
            let (read, write_access) =
                (vk::AccessFlags::SHADER_READ, vk::AccessFlags::SHADER_WRITE);
            let compute = vk::PipelineStageFlags::COMPUTE_SHADER;
            let transfer = vk::PipelineStageFlags::TRANSFER;
            let mut before = vec![
                barrier(frame, present, general, none, read),
                barrier(output.image, vk::ImageLayout::UNDEFINED, general, none, write_access),
            ];
            if real != frame {
                before.push(barrier(real, present, general, none, read));
            }
            device.cmd_pipeline_barrier(
                commands,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                compute,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &before,
            );
            device.cmd_bind_pipeline(commands, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            device.cmd_bind_descriptor_sets(
                commands,
                vk::PipelineBindPoint::COMPUTE,
                self.layout,
                0,
                &[set],
                &[],
            );
            device.cmd_dispatch(commands, extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
            let mut after = vec![
                barrier(frame, general, present, read, none),
                barrier(
                    output.image,
                    general,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    write_access,
                    vk::AccessFlags::TRANSFER_READ,
                ),
                barrier(
                    target,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    none,
                    vk::AccessFlags::TRANSFER_WRITE,
                ),
            ];
            if real != frame {
                after.push(barrier(real, general, present, read, none));
            }
            device.cmd_pipeline_barrier(
                commands,
                compute,
                transfer,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &after,
            );
            let region = vk::ImageCopy::default()
                .src_subresource(LAYERS)
                .dst_subresource(LAYERS)
                .extent(vk::Extent3D { width: extent.width, height: extent.height, depth: 1 });
            device.cmd_copy_image(
                commands,
                output.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                target,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            let shown = [barrier(
                target,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                present,
                vk::AccessFlags::TRANSFER_WRITE,
                none,
            )];
            device.cmd_pipeline_barrier(
                commands,
                transfer,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &shown,
            );
        }
        Ok(())
    }

    /// # Safety
    /// The device is live and the card done with everything of the warper's.
    pub unsafe fn free(&mut self, device: &ash::Device) {
        // SAFETY: by the caller's word.
        unsafe {
            for (output, _) in self.outputs.drain(..).flatten() {
                output.free(device);
            }
            self.params.free(device);
            device.destroy_sampler(self.sampler, None);
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_pipeline(self.pipeline, None);
            device.destroy_pipeline_layout(self.layout, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
        }
    }
}

pub(crate) const LAYERS: vk::ImageSubresourceLayers = vk::ImageSubresourceLayers {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    mip_level: 0,
    base_array_layer: 0,
    layer_count: 1,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_as_the_kernel_reads_them() {
        // Three cameras of three float4, two float4 of sizes, then along and the flags and two words of padding
        assert_eq!(size_of::<Params>(), (3 * 3 * 4 + 2 * 4 + 4) * 4);
        assert!(size_of::<Params>() as u64 <= STRIDE);
    }

    type Any<T> = Result<T, Box<dyn std::error::Error>>;

    const WIDE: u32 = 160;
    const HIGH: u32 = 120;
    /// Where the frame has a panel over the scene: columns, then rows.
    const PANEL: ([u32; 2], [u32; 2]) = ([8, 32], [8, 24]);

    /// A camera at the origin turned `yaw` about up, then `pitch` about its right, as wide as 77 degrees.
    fn turned(yaw: f32, pitch: f32) -> Camera {
        let ((sy, cy), (sp, cp)) = (yaw.sin_cos(), pitch.sin_cos());
        Camera {
            position: [0.0; 3],
            forward: [sy * cp, sp, cy * cp],
            right: [cy, 0.0, -sy],
            up: [-sy * sp, cp, -cy * sp],
            tangent: [0.8, 0.6],
        }
    }

    /// The way through a point of a pinhole camera's picture (0 to 1 across, from the upper left).
    fn ray(camera: &Camera, at: [f32; 2]) -> [f32; 3] {
        let x = (2.0 * at[0] - 1.0) * camera.tangent[0];
        let y = (1.0 - 2.0 * at[1]) * camera.tangent[1];
        std::array::from_fn(|i| camera.forward[i] + x * camera.right[i] + y * camera.up[i])
    }

    /// Where a pinhole camera sees along a way.
    fn project(camera: &Camera, way: [f32; 3]) -> [f32; 2] {
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let ahead = dot(way, camera.forward);
        [
            0.5 + 0.5 * dot(way, camera.right) / (ahead * camera.tangent[0]),
            0.5 - 0.5 * dot(way, camera.up) / (ahead * camera.tangent[1]),
        ]
    }

    /// The warp kernel on the card, against pinhole cameras worked out here: a camera turned since the frame was made
    /// sees, at each pixel, what the frame's camera saw along the same way; the game's panels stay where they are, and
    /// where the way leads under one, the game's frame is shown as it is.
    /// Needs a Vulkan card: `cargo test -p specter-present --release -- --ignored`.
    #[test]
    #[ignore = "needs a Vulkan card"]
    fn the_kernel_turns_the_frame_as_a_pinhole_camera_does() {
        let (made, shown) = (turned(0.0, 0.0), turned(3f32.to_radians(), -2f32.to_radians()));
        let case = Case { made, shown, along: 0.0, block: None };
        // SAFETY: all made there is freed there, after the card is idle.
        let output = unsafe { warp_on_the_card(&case) }.expect("the card");
        let (mut checked, mut worst) = (0, 0.0f32);
        let in_panel = |x: u32, y: u32| {
            (PANEL.0[0]..PANEL.0[1]).contains(&x) && (PANEL.1[0]..PANEL.1[1]).contains(&y)
        };
        for y in 0..HIGH {
            for x in 0..WIDE {
                let at = [(x as f32 + 0.5) / WIDE as f32, (y as f32 + 0.5) / HIGH as f32];
                let pixel = &output[4 * (y * WIDE + x) as usize..][..4];
                let got = |c: usize| f32::from(pixel[c]) / 255.0;
                // The panel unturned, the scene turned: the ramp read where the frame's camera saw this way
                let from = project(&made, ray(&shown, at));
                // (how far into the panel the way leads, in texels: sampled smoothly, it takes in some of the panel
                // from half a texel outside it on; within a texel of its edge, how much is too little to tell)
                let into = |v: f32, [low, high]: [u32; 2], n: u32| {
                    let v = v * n as f32;
                    (v - (low as f32 - 0.5)).min(high as f32 + 0.5 - v)
                };
                let deep = into(from[0], PANEL.0, WIDE).min(into(from[1], PANEL.1, HIGH));
                let (want, blue) = if in_panel(x, y) {
                    (at, 1.0)
                } else if deep > -0.5 && deep < 1.0 {
                    continue;
                } else if deep >= 1.0 {
                    // (taken from under the panel: the frame as it is)
                    (at, 0.25)
                } else {
                    let inside =
                        |v: f32, n: u32| (1.0 / n as f32..=1.0 - 1.0 / n as f32).contains(&v);
                    if !inside(from[0], WIDE) || !inside(from[1], HIGH) {
                        continue;
                    }
                    (from, 0.25)
                };
                let apart = (got(0) - want[0]).abs().max((got(1) - want[1]).abs());
                assert!(
                    apart <= 1.5 / 255.0 && (got(2) - blue).abs() <= 1.0 / 255.0,
                    "pixel {x},{y}: got {pixel:?}, want {want:?} and blue {blue}"
                );
                (checked, worst) = (checked + 1, worst.max(apart));
            }
        }
        assert!(checked > WIDE * HIGH * 3 / 4, "only {checked} pixels checked");
        // (the turn moves the picture by some 6 pixels: far more than the error allowed)
        let moved = project(&made, ray(&shown, [0.5, 0.5]));
        assert!(
            (moved[0] - 0.5).abs() * WIDE as f32 > 5.0,
            "the test's turn is too small: {moved:?}"
        );
        eprintln!(
            "{checked} pixels as a pinhole camera has them, at most {:.2} of 255 apart",
            worst * 255.0
        );
    }

    /// Where the near block is in the game's frame, across and down, and how far it goes right in a frame.
    const BLOCK: ([u32; 2], [u32; 2]) = ([60, 92], [40, 80]);
    const BLOCK_MOVES: f32 = 8.0;
    /// Texels the renderer marks as not seen in its frame before (a motion from outside the picture): on the far ramp,
    /// inside the block and at its edge.
    const FRESH: [(u32, u32); 3] = [(20, 20), (75, 60), (91, 45)];

    /// A frame made between the game's, half a frame on: a near block moving right over a far ramp is carried on
    /// along its motion, in front of the ramp where it moves onto it, and what it moved off (which the game's frame
    /// never saw) is shown as the game's frame had it: never the far ramp behind, which would show through the
    /// block's edge. Texels marked as newly seen go as those around them: no far ramp shows through them. Needs a
    /// Vulkan card: `cargo test -p specter-present --release -- --ignored`.
    #[test]
    #[ignore = "needs a Vulkan card"]
    fn what_moved_off_is_shown_as_the_frame_had_it() {
        let still = turned(0.0, 0.0);
        let case = Case { made: still, shown: still, along: 0.5, block: Some(BLOCK_MOVES) };
        // SAFETY: all made there is freed there, after the card is idle.
        let output = unsafe { warp_on_the_card(&case) }.expect("the card");
        let on = (BLOCK_MOVES * case.along) as u32;
        let (mut uncovered, mut carried) = (0, 0);
        for y in BLOCK.1[0]..BLOCK.1[1] {
            for x in BLOCK.0[0]..BLOCK.0[1] + on {
                let pixel = &output[4 * (y * WIDE + x) as usize..][..4];
                let got = |c: usize| f32::from(pixel[c]) / 255.0;
                if x < BLOCK.0[0] + on {
                    // What the block moved off: the block as the game's frame had it there, not the ramp behind
                    let want = x as f32 + 0.5;
                    assert!(
                        (got(0) - want / WIDE as f32).abs() <= 1.5 / 255.0
                            && (got(2) - 1.0).abs() <= 1.0 / 255.0,
                        "pixel {x},{y} uncovered: {pixel:?}, want red {}",
                        want / WIDE as f32
                    );
                    uncovered += 1;
                } else {
                    // The block, carried on: what was `on` to the left of it in the game's frame
                    let want = (x - on) as f32 + 0.5;
                    assert!(
                        (got(0) - want / WIDE as f32).abs() <= 1.5 / 255.0
                            && (got(2) - 1.0).abs() <= 1.0 / 255.0,
                        "pixel {x},{y} on the block: {pixel:?}, want red {}",
                        want / WIDE as f32
                    );
                    carried += 1;
                }
            }
        }
        // The marked texel on the ramp stays as it was
        let (x, y) = FRESH[0];
        let pixel = &output[4 * (y * WIDE + x) as usize..][..4];
        let red = (x as f32 + 0.5) / WIDE as f32;
        assert!(
            (f32::from(pixel[0]) / 255.0 - red).abs() <= 1.5 / 255.0
                && (f32::from(pixel[2]) / 255.0 - 0.25).abs() <= 1.0 / 255.0,
            "marked pixel {x},{y}: {pixel:?}, want red {red}"
        );
        eprintln!(
            "{uncovered} pixels uncovered shown as the frame had them, {carried} carried on with the block"
        );
    }

    /// What the card is asked to warp: a ramp (red across, green down) seen by `made` and shown by `shown`, `along`
    /// frames on; with a panel in blue, or else a near block in blue moving right by so many pixels a frame.
    struct Case {
        made: Camera,
        shown: Camera,
        along: f32,
        block: Option<f32>,
    }

    /// Runs the warp of a case on the first card, and answers the RGBA8 bytes written.
    ///
    /// # Safety
    /// Plain Vulkan; all made is freed again.
    unsafe fn warp_on_the_card(case: &Case) -> Any<Vec<u8>> {
        // SAFETY: by the caller's word.
        unsafe {
            let entry = ash::Entry::load()?;
            let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_2);
            let instance = entry
                .create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None)?;
            let result = (|| {
                let cards = instance.enumerate_physical_devices()?;
                let physical = *cards.first().ok_or("no card")?;
                let family = instance
                    .get_physical_device_queue_family_properties(physical)
                    .iter()
                    .position(|f| f.queue_flags.contains(vk::QueueFlags::COMPUTE))
                    .ok_or("no queue for compute")? as u32;
                let has = instance.get_physical_device_features(physical);
                let features = vk::PhysicalDeviceFeatures::default()
                    .shader_storage_image_write_without_format(
                        has.shader_storage_image_write_without_format == vk::TRUE,
                    );
                let queues = [vk::DeviceQueueCreateInfo::default()
                    .queue_family_index(family)
                    .queue_priorities(&[1.0])];
                let extensions = [ash::khr::swapchain::NAME.as_ptr()];
                let info = vk::DeviceCreateInfo::default()
                    .queue_create_infos(&queues)
                    .enabled_extension_names(&extensions)
                    .enabled_features(&features);
                let device = instance.create_device(physical, &info, None)?;
                let memory = instance.get_physical_device_memory_properties(physical);
                let result = run(&device, &memory, family, case);
                device.destroy_device(None);
                result
            })();
            instance.destroy_instance(None);
            result
        }
    }

    /// # Safety
    /// The device is live.
    unsafe fn run(
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        family: u32,
        case: &Case,
    ) -> Any<Vec<u8>> {
        // SAFETY: by the caller's word; the card is idle before anything is freed.
        unsafe {
            let extent = vk::Extent2D { width: WIDE, height: HIGH };
            let texels = (WIDE * HIGH) as usize;
            let float4 = vk::Format::R32G32B32A32_SFLOAT;
            let sampled = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
            let frame = image(device, memory, &[], (extent, float4), sampled)?;
            let scene = image(device, memory, &[], (extent, float4), sampled)?;
            let motion = image(device, memory, &[], (extent, vk::Format::R32G32_SFLOAT), sampled)?;
            let depth = image(device, memory, &[], (extent, vk::Format::R32_SFLOAT), sampled)?;
            let both = vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC;
            let target = image(device, memory, &[], (extent, vk::Format::R8G8B8A8_UNORM), both)?;
            let size = 16 * texels as u64;
            let upload = Mapped::new(device, memory, 4 * size, vk::BufferUsageFlags::TRANSFER_SRC)?;
            let download =
                Mapped::new(device, memory, 4 * texels as u64, vk::BufferUsageFlags::TRANSFER_DST)?;
            let floats = std::slice::from_raw_parts_mut(upload.bytes.cast::<f32>(), 4 * 4 * texels);
            for y in 0..HIGH {
                for x in 0..WIDE {
                    let number = (y * WIDE + x) as usize;
                    let at = 4 * number;
                    let ramp = [(x as f32 + 0.5) / WIDE as f32, (y as f32 + 0.5) / HIGH as f32];
                    let inside = |(across, down): ([u32; 2], [u32; 2])| {
                        (across[0]..across[1]).contains(&x) && (down[0]..down[1]).contains(&y)
                    };
                    let blue = |inside| if inside { 1.0 } else { 0.25 };
                    let (frame_blue, scene_blue) = match case.block {
                        None => (blue(inside(PANEL)), 0.25),
                        Some(_) => (blue(inside(BLOCK)), blue(inside(BLOCK))),
                    };
                    floats[at..at + 4].copy_from_slice(&[ramp[0], ramp[1], frame_blue, 1.0]);
                    floats[4 * texels + at..][..4]
                        .copy_from_slice(&[ramp[0], ramp[1], scene_blue, 1.0]);
                    // The block moved right: it was to the left in the frame before; it is near, the ramp far
                    if let Some(moves) = case.block.filter(|_| inside(BLOCK)) {
                        floats[2 * 4 * texels + 2 * number] = -moves;
                        floats[3 * 4 * texels + number] = 0.5;
                    } else if case.block.is_some() {
                        floats[3 * 4 * texels + number] = 0.01;
                    }
                    if case.block.is_some() && FRESH.contains(&(x, y)) {
                        floats[2 * 4 * texels + 2 * number..][..2]
                            .copy_from_slice(&[2.0 * WIDE as f32, 2.0 * HIGH as f32]);
                    }
                }
            }
            // (where nothing is said, the motion and nearness stay nought: the buffer is made cleared)
            let pool = device.create_command_pool(
                &vk::CommandPoolCreateInfo::default().queue_family_index(family),
                None,
            )?;
            let commands = device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )?[0];
            let mut warper = Warper::new(device, memory, 1)?;
            device.begin_command_buffer(commands, &vk::CommandBufferBeginInfo::default())?;
            let barrier = |image, old, new| {
                vk::ImageMemoryBarrier::default()
                    .old_layout(old)
                    .new_layout(new)
                    .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
                    .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(COLOR)
            };
            let all = vk::PipelineStageFlags::ALL_COMMANDS;
            let wait = |barriers: &[vk::ImageMemoryBarrier]| {
                device.cmd_pipeline_barrier(
                    commands,
                    all,
                    all,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    barriers,
                )
            };
            let (undefined, filled) =
                (vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
            let general = vk::ImageLayout::GENERAL;
            wait(&[
                barrier(frame.image, undefined, filled),
                barrier(scene.image, undefined, filled),
                barrier(motion.image, undefined, filled),
                barrier(depth.image, undefined, filled),
            ]);
            let copy = |at: u64| {
                [vk::BufferImageCopy::default()
                    .buffer_offset(at)
                    .image_subresource(LAYERS)
                    .image_extent(vk::Extent3D { width: WIDE, height: HIGH, depth: 1 })]
            };
            device.cmd_copy_buffer_to_image(commands, upload.buffer, frame.image, filled, &copy(0));
            device.cmd_copy_buffer_to_image(
                commands,
                upload.buffer,
                scene.image,
                filled,
                &copy(size),
            );
            device.cmd_copy_buffer_to_image(
                commands,
                upload.buffer,
                motion.image,
                filled,
                &copy(2 * size),
            );
            device.cmd_copy_buffer_to_image(
                commands,
                upload.buffer,
                depth.image,
                filled,
                &copy(3 * size),
            );
            wait(&[
                // (the frame as DXVK presents it)
                barrier(frame.image, filled, vk::ImageLayout::PRESENT_SRC_KHR),
                barrier(scene.image, filled, general),
                barrier(motion.image, filled, general),
                barrier(depth.image, filled, general),
            ]);
            let params = Params {
                made: Look::of(&case.made),
                before: Look::of(&case.made),
                shown: Look::of(&case.shown),
                sizes: [WIDE as f32, HIGH as f32, WIDE as f32, HIGH as f32],
                sizes2: [WIDE as f32, HIGH as f32, WIDE as f32, HIGH as f32],
                along: case.along,
                flags: if case.block.is_some() { SCENE | MOTION } else { SCENE },
                pad: [0; 2],
            };
            let inputs = Inputs {
                frame: (frame.image, frame.view),
                real: (frame.image, frame.view),
                scene: scene.view,
                motion: motion.view,
                depth: depth.view,
                target: (target.image, extent),
                params,
            };
            warper.record(device, memory, commands, 0, inputs)?;
            let read = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
            wait(&[barrier(target.image, vk::ImageLayout::PRESENT_SRC_KHR, read)]);
            device.cmd_copy_image_to_buffer(
                commands,
                target.image,
                read,
                download.buffer,
                &copy(0),
            );
            device.end_command_buffer(commands)?;
            let queue = device.get_device_queue(family, 0);
            let buffers = [commands];
            device.queue_submit(
                queue,
                &[vk::SubmitInfo::default().command_buffers(&buffers)],
                vk::Fence::null(),
            )?;
            device.queue_wait_idle(queue)?;
            let bytes = std::slice::from_raw_parts(download.bytes, 4 * texels).to_vec();
            warper.free(device);
            device.destroy_command_pool(pool, None);
            upload.free(device);
            download.free(device);
            for made in [frame, scene, motion, depth, target] {
                made.free(device);
            }
            Ok(bytes)
        }
    }
}
