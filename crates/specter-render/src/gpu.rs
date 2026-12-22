//! The graphics card: memory, buffers, images and one-off work.

use crate::{Error, Result};
use ash::{khr, vk};
use gpu_allocator::MemoryLocation;
use gpu_allocator::vulkan::{
    Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc,
};
use specter_vendor::reconstruction::Card;
use std::sync::Mutex;

/// What the renderer needs to know of the device it works on.
pub struct Device {
    pub instance: ash::Instance,
    pub physical: vk::PhysicalDevice,
    pub device: ash::Device,
    pub queue: vk::Queue,
    pub family: u32,
    pub lock: QueueLock,
    /// The loader's `vkGetInstanceProcAddr`, for NVIDIA's library.
    pub loader: vk::PFN_vkGetInstanceProcAddr,
    /// The device has the extensions that library wants.
    pub ngx: bool,
    /// Cooperative matrices are turned on.
    pub matrix: bool,
}

/// Keeps everyone else off the queue while work is handed in. A test's own device needs nothing here.
pub struct QueueLock {
    pub take: Box<dyn Fn() + Send + Sync>,
    pub give: Box<dyn Fn() + Send + Sync>,
}

impl Default for QueueLock {
    fn default() -> Self {
        QueueLock { take: Box::new(|| {}), give: Box::new(|| {}) }
    }
}

pub struct Gpu {
    #[cfg(windows)]
    pub(crate) instance: ash::Instance,
    pub device: ash::Device,
    pub acceleration: khr::acceleration_structure::Device,
    pub family: u32,
    /// Where the memory behind an acceleration structure's building must begin.
    pub scratch_alignment: u64,
    /// Nanoseconds to a tick of the card's clock.
    pub tick: f32,
    /// How many times as long as wide what is read of a picture at once may be.
    pub slants: f32,
    /// What NVIDIA's library is started with, where it can be.
    pub vendor: Option<Card>,
    /// Compute kernels can multiply 16 by 16 halves by 16 by 16 into floats on the card's matrix units.
    pub matrix: bool,
    /// How many threads a subgroup has.
    pub lanes: u32,
    queue: vk::Queue,
    lock: QueueLock,
    allocator: Mutex<Allocator>,
    pool: Mutex<vk::CommandPool>,
}

/// An empty one holds nothing and is freed for nothing.
#[derive(Default)]
pub struct Buffer {
    pub raw: vk::Buffer,
    pub size: u64,
    pub address: u64,
    allocation: Option<Allocation>,
}

impl Buffer {
    /// The buffer's bytes, if the CPU can reach them.
    pub fn bytes(&mut self) -> Option<&mut [u8]> {
        self.allocation.as_mut()?.mapped_slice_mut()
    }
}

#[derive(Default)]
pub struct Image {
    pub raw: vk::Image,
    pub view: vk::ImageView,
    pub extent: vk::Extent2D,
    pub format: vk::Format,
    allocation: Option<Allocation>,
}

/// Whether the card multiplies 16 by 16 halves by as many into floats in a subgroup.
///
/// # Safety
/// The handles are live, and the device was made with cooperative matrices.
unsafe fn halves_into_floats(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    loader: vk::PFN_vkGetInstanceProcAddr,
) -> bool {
    let (half, float) = (vk::ComponentTypeKHR::FLOAT16, vk::ComponentTypeKHR::FLOAT32);
    // SAFETY: by the caller's word.
    unsafe {
        let entry = ash::Entry::from_static_fn(ash::StaticFn { get_instance_proc_addr: loader });
        let matrices = khr::cooperative_matrix::Instance::new(&entry, instance);
        let kinds = matrices.get_physical_device_cooperative_matrix_properties(physical);
        kinds.unwrap_or_default().iter().any(|kind| {
            [kind.m_size, kind.n_size, kind.k_size] == [16; 3]
                && [kind.a_type, kind.b_type] == [half; 2]
                && [kind.c_type, kind.result_type] == [float; 2]
                && kind.scope == vk::ScopeKHR::SUBGROUP
        })
    }
}

impl Gpu {
    pub fn new(with: Device) -> Result<Self> {
        let Device { instance, physical, device, queue, family, lock, loader, ngx, matrix } = with;
        // SAFETY: the handles are live by the maker's word, and made with the features Specter asks for.
        unsafe {
            let mut structure = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
            let mut stages = vk::PhysicalDeviceCooperativeMatrixPropertiesKHR::default();
            let mut subgroups = vk::PhysicalDeviceSubgroupProperties::default();
            let mut properties = vk::PhysicalDeviceProperties2::default()
                .push_next(&mut structure)
                .push_next(&mut subgroups);
            if matrix {
                properties = properties.push_next(&mut stages);
            }
            instance.get_physical_device_properties2(physical, &mut properties);
            let tick = properties.properties.limits.timestamp_period;
            let slants = properties.properties.limits.max_sampler_anisotropy.min(16.0);
            let scratch_alignment =
                u64::from(structure.min_acceleration_structure_scratch_offset_alignment);
            let lanes = subgroups.subgroup_size;
            let matrix = matrix
                && stages
                    .cooperative_matrix_supported_stages
                    .contains(vk::ShaderStageFlags::COMPUTE)
                && halves_into_floats(&instance, physical, loader);
            let allocator = Allocator::new(&AllocatorCreateDesc {
                instance: instance.clone(),
                device: device.clone(),
                physical_device: physical,
                debug_settings: Default::default(),
                buffer_device_address: true,
                allocation_sizes: Default::default(),
            })?;
            let pool = device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                None,
            )?;
            let vendor = ngx.then(|| Card {
                instance: instance.handle(),
                physical,
                device: device.handle(),
                get_instance: loader,
                get_device: instance.fp_v1_0().get_device_proc_addr,
            });
            Ok(Gpu {
                #[cfg(windows)]
                instance: instance.clone(),
                acceleration: khr::acceleration_structure::Device::new(&instance, &device),
                device,
                family,
                scratch_alignment: scratch_alignment.max(1),
                tick,
                slants,
                vendor,
                matrix,
                lanes,
                queue,
                lock,
                allocator: Mutex::new(allocator),
                pool: Mutex::new(pool),
            })
        }
    }

    fn allocator(&self) -> Result<std::sync::MutexGuard<'_, Allocator>> {
        self.allocator.lock().map_err(|_| Error("the memory manager broke earlier".into()))
    }

    pub fn buffer(
        &self,
        name: &str,
        size: u64,
        usage: vk::BufferUsageFlags,
        location: MemoryLocation,
    ) -> Result<Buffer> {
        let size = size.max(16);
        let usage = usage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        // SAFETY: a plain buffer; its memory is bound right after it is made.
        unsafe {
            let raw = self
                .device
                .create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage), None)?;
            let bound = self.allocator()?.allocate(&AllocationCreateDesc {
                name,
                requirements: self.device.get_buffer_memory_requirements(raw),
                location,
                linear: true,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            });
            let allocation = match bound {
                Ok(allocation) => allocation,
                Err(error) => {
                    self.device.destroy_buffer(raw, None);
                    return Err(error.into());
                }
            };
            self.device.bind_buffer_memory(raw, allocation.memory(), allocation.offset())?;
            let address = self
                .device
                .get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(raw));
            Ok(Buffer { raw, size, address, allocation: Some(allocation) })
        }
    }

    /// A buffer the CPU writes, holding `data`.
    pub fn staging(&self, name: &str, data: &[u8]) -> Result<Buffer> {
        let mut buffer = self.buffer(
            name,
            data.len() as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
        )?;
        match buffer.bytes().and_then(|to| to.get_mut(..data.len())) {
            Some(to) => to.copy_from_slice(data),
            None => return Err(Error("memory the CPU cannot reach".into())),
        }
        Ok(buffer)
    }

    pub fn free(&self, mut buffer: Buffer) {
        // SAFETY: the caller is done with it on the card.
        unsafe { self.device.destroy_buffer(buffer.raw, None) };
        if let (Some(allocation), Ok(mut allocator)) = (buffer.allocation.take(), self.allocator())
        {
            let _ = allocator.free(allocation);
        }
    }

    pub fn image(
        &self,
        name: &str,
        extent: vk::Extent2D,
        format: vk::Format,
        mips: u32,
        usage: vk::ImageUsageFlags,
    ) -> Result<Image> {
        let kind = (vk::ImageType::TYPE_2D, vk::ImageViewType::TYPE_2D);
        self.any_image(name, kind, extent.into(), format, mips, usage)
    }

    /// An image with a depth.
    pub fn volume(
        &self,
        name: &str,
        extent: vk::Extent3D,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
    ) -> Result<Image> {
        let kind = (vk::ImageType::TYPE_3D, vk::ImageViewType::TYPE_3D);
        self.any_image(name, kind, extent, format, 1, usage)
    }

    fn any_image(
        &self,
        name: &str,
        (kind, view_kind): (vk::ImageType, vk::ImageViewType),
        extent: vk::Extent3D,
        format: vk::Format,
        mips: u32,
        usage: vk::ImageUsageFlags,
    ) -> Result<Image> {
        // SAFETY: a plain image; its memory is bound before the view is made.
        unsafe {
            let raw = self.device.create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(kind)
                    .format(format)
                    .extent(extent)
                    .mip_levels(mips)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .usage(usage),
                None,
            )?;
            let bound = self.allocator()?.allocate(&AllocationCreateDesc {
                name,
                requirements: self.device.get_image_memory_requirements(raw),
                location: MemoryLocation::GpuOnly,
                linear: false,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            });
            let allocation = match bound {
                Ok(allocation) => allocation,
                Err(error) => {
                    self.device.destroy_image(raw, None);
                    return Err(error.into());
                }
            };
            self.device.bind_image_memory(raw, allocation.memory(), allocation.offset())?;
            let view = self.device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(raw)
                    .view_type(view_kind)
                    .format(format)
                    .subresource_range(whole(mips)),
                None,
            )?;
            let extent = vk::Extent2D { width: extent.width, height: extent.height };
            Ok(Image { raw, view, extent, format, allocation: Some(allocation) })
        }
    }

    pub fn free_image(&self, mut image: Image) {
        // SAFETY: the caller is done with it on the card.
        unsafe {
            self.device.destroy_image_view(image.view, None);
            self.device.destroy_image(image.raw, None);
        }
        if let (Some(allocation), Ok(mut allocator)) = (image.allocation.take(), self.allocator()) {
            let _ = allocator.free(allocation);
        }
    }

    /// Records work, hands it in and waits for it. For loading and for tests, on a thread that may wait.
    pub fn once<T>(&self, record: impl FnOnce(&mut Work) -> Result<T>) -> Result<T> {
        let pool = self.pool.lock().map_err(|_| Error("recording broke earlier".into()))?;
        // SAFETY: the pool is this thread's while the lock is held, and nothing is freed before the fence says done.
        unsafe {
            let info = vk::CommandBufferAllocateInfo::default()
                .command_pool(*pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1);
            let commands = self.device.allocate_command_buffers(&info)?;
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            self.device.begin_command_buffer(commands[0], &begin)?;
            let mut held = Held::default();
            let recorded = record(&mut Work { gpu: self, commands: commands[0], held: &mut held });
            self.device.end_command_buffer(commands[0])?;
            let fence = self.device.create_fence(&vk::FenceCreateInfo::default(), None)?;
            let waited = recorded.and_then(|value| {
                self.submit(&vk::SubmitInfo::default().command_buffers(&commands), fence)?;
                self.device.wait_for_fences(&[fence], true, u64::MAX)?;
                Ok(value)
            });
            self.device.destroy_fence(fence, None);
            self.device.free_command_buffers(*pool, &commands);
            held.free(self);
            waited
        }
    }

    pub fn submit(&self, work: &vk::SubmitInfo, fence: vk::Fence) -> Result<()> {
        (self.lock.take)();
        // SAFETY: the queue is ours alone between the two calls around this one.
        let result =
            unsafe { self.device.queue_submit(self.queue, std::slice::from_ref(work), fence) };
        (self.lock.give)();
        Ok(result?)
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if let Ok(pool) = self.pool.lock() {
            // SAFETY: nothing recorded from it is still running; `once` waits for its work.
            unsafe { self.device.destroy_command_pool(*pool, None) };
        }
    }
}

/// What the card may still be using; freed when it is done.
#[derive(Default)]
pub struct Held {
    #[cfg(windows)]
    pub(crate) shared: Vec<crate::shared::Pictures>,
    pub buffers: Vec<Buffer>,
    pub images: Vec<Image>,
    pub structures: Vec<vk::AccelerationStructureKHR>,
    /// Numbers of textures and materials, for the store to give out again.
    pub textures: Vec<u32>,
    pub materials: Vec<u32>,
    /// Kernels that were made anew while the game runs.
    pub pipelines: Vec<vk::Pipeline>,
}

impl Held {
    pub fn free(&mut self, gpu: &Gpu) {
        #[cfg(windows)]
        self.shared.clear();
        for structure in self.structures.drain(..) {
            // SAFETY: the caller knows the card is done with everything held here.
            unsafe { gpu.acceleration.destroy_acceleration_structure(structure, None) };
        }
        self.buffers.drain(..).for_each(|buffer| gpu.free(buffer));
        self.images.drain(..).for_each(|image| gpu.free_image(image));
        for pipeline in self.pipelines.drain(..) {
            // SAFETY: as above.
            unsafe { gpu.device.destroy_pipeline(pipeline, None) };
        }
    }
}

/// Commands being recorded, and what must live until the card has run them.
pub struct Work<'a> {
    pub gpu: &'a Gpu,
    pub commands: vk::CommandBuffer,
    pub held: &'a mut Held,
}

impl Work<'_> {
    /// A buffer in the card's memory holding `data` once the commands have run; what reads it needs a barrier before.
    pub fn filled(
        &mut self,
        name: &str,
        data: &[u8],
        usage: vk::BufferUsageFlags,
    ) -> Result<Buffer> {
        let staging = self.gpu.staging(name, data)?;
        let from = staging.raw;
        self.held.buffers.push(staging);
        let usage = usage | vk::BufferUsageFlags::TRANSFER_DST;
        let buffer = self.gpu.buffer(name, data.len() as u64, usage, MemoryLocation::GpuOnly)?;
        if !data.is_empty() {
            let copy = vk::BufferCopy::default().size(data.len() as u64);
            // SAFETY: both buffers are at least as large as the copy, and held until the commands have run.
            unsafe {
                self.gpu.device.cmd_copy_buffer(self.commands, from, buffer.raw, &[copy]);
            }
        }
        Ok(buffer)
    }
}

/// All levels of a colour image.
/// A number that is kept in half the room.
pub fn from_half(half: [u8; 2]) -> f32 {
    let half = u16::from_le_bytes(half);
    let (power, rest) = (i32::from(half >> 10 & 31), f32::from(half & 1023));
    let size = match power {
        0 => rest * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + rest / 1024.0) * 2f32.powi(power - 15),
    };
    if half >> 15 == 1 { -size } else { size }
}

/// The nearest one that fits there; what is too large for it becomes the largest, and what is too small nothing.
pub fn to_half(number: f32) -> u16 {
    let bits = number.to_bits();
    let sign = (bits >> 16) as u16 & 0x8000;
    let size = number.abs().min(65504.0);
    if size < 2f32.powi(-14) {
        return sign | (size * 2f32.powi(24)).round() as u16;
    }
    // (rounded where it is cut off, which may well make the power one more)
    sign | (((size.to_bits() + 0x1000) >> 13) - (112 << 10)).min(0x7bff) as u16
}

pub fn whole(mips: u32) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(mips)
        .layer_count(1)
}

/// Waits for everything before to be written before anything after begins: one barrier that is always right.
pub fn full_barrier(device: &ash::Device, commands: vk::CommandBuffer) {
    let barrier = vk::MemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE);
    // SAFETY: the caller records `commands` now.
    unsafe {
        device.cmd_pipeline_barrier2(
            commands,
            &vk::DependencyInfo::default().memory_barriers(std::slice::from_ref(&barrier)),
        );
    }
}

/// Waits for everything before to be written where the CPU reads it, once it has waited for the card.
pub fn to_the_cpu(device: &ash::Device, commands: vk::CommandBuffer) {
    let barrier = vk::MemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::HOST)
        .dst_access_mask(vk::AccessFlags2::HOST_READ);
    // SAFETY: the caller records `commands` now.
    unsafe {
        device.cmd_pipeline_barrier2(
            commands,
            &vk::DependencyInfo::default().memory_barriers(std::slice::from_ref(&barrier)),
        );
    }
}

/// Moves an image from one use to another.
pub fn transition(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    image: vk::Image,
    mips: u32,
    from: vk::ImageLayout,
    to: vk::ImageLayout,
) {
    transitions(device, commands, &[(image, mips)], from, to);
}

/// Moves images, each with its number of levels, from one use to another.
pub fn transitions<const N: usize>(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    images: &[(vk::Image, u32); N],
    from: vk::ImageLayout,
    to: vk::ImageLayout,
) {
    let barriers = images.map(|(image, mips)| {
        vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)
            .old_layout(from)
            .new_layout(to)
            .image(image)
            .subresource_range(whole(mips))
    });
    // SAFETY: the caller records `commands` now and owns the images.
    unsafe {
        device.cmd_pipeline_barrier2(
            commands,
            &vk::DependencyInfo::default().image_memory_barriers(&barriers),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_come_back() {
        for number in [0.0, 1.0, -1.0, 0.5, 1.0 / 3.0, -65504.0, 6.1e-5, 3e-6, 1234.5, 2047.9] {
            let back = from_half(to_half(number).to_le_bytes());
            assert!((back - number).abs() <= number.abs() * 5e-4 + 3e-8, "{number} {back}");
        }
        assert_eq!(from_half(to_half(1e9).to_le_bytes()), 65504.0);
        assert_eq!(
            (0..0x7c00u16).find(|half| to_half(from_half(half.to_le_bytes())) != *half),
            None
        );
    }
}
