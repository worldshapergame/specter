//! Import the helper's D3D12 committed textures once. Both APIs finish their work
//! before handing ownership over. A new helper or size gets a fresh set of images.
use crate::{Error, Gpu, Result, gpu};
use ash::{khr, vk};
use specter_vendor::anorix::Session;
use std::os::windows::io::{AsRawHandle, OwnedHandle};

pub(crate) struct Pictures {
    pub id: (u32, u32),
    pub events: [OwnedHandle; 2],
    device: ash::Device,
    images: [vk::Image; 3],
    pub views: [vk::ImageView; 3],
    memory: [vk::DeviceMemory; 3],
    first: bool,
}

impl Drop for Pictures {
    fn drop(&mut self) {
        // SAFETY: retired through Held or never submitted. Null handles are allowed.
        unsafe {
            for i in 0..3 {
                self.device.destroy_image_view(self.views[i], None);
                self.device.destroy_image(self.images[i], None);
                self.device.free_memory(self.memory[i], None);
            }
        }
    }
}

impl Pictures {
    pub fn open(gpu: &Gpu, session: &Session, size: [u32; 2], id: (u32, u32)) -> Result<Self> {
        let device = &gpu.device;
        let instance = &gpu.instance;
        // SAFETY: DXVK normally enables this extension. Standalone devices need not.
        if unsafe {
            instance.get_device_proc_addr(
                device.handle(),
                c"vkGetMemoryWin32HandlePropertiesKHR".as_ptr(),
            )
        }
        .is_none()
        {
            return Err(Error("no Win32 external memory".into()));
        }
        let ext = khr::external_memory_win32::Device::new(instance, device);
        let [a, b, c, request, done] =
            session.shared_handles().ok_or_else(|| Error("no Anorix handles".into()))?;
        let mut this = Self {
            id,
            events: [request, done],
            device: device.clone(),
            first: true,
            images: Default::default(),
            views: Default::default(),
            memory: Default::default(),
        };
        let kind = vk::ExternalMemoryHandleTypeFlags::D3D12_RESOURCE;
        for (i, handle) in [a, b, c].into_iter().enumerate() {
            let format =
                if i == 1 { vk::Format::R16G16_SFLOAT } else { vk::Format::R16G16B16A16_SFLOAT };
            let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(kind);
            let image = vk::ImageCreateInfo::default()
                .push_next(&mut external)
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(vk::Extent3D { width: size[0], height: size[1], depth: 1 })
                .array_layers(1)
                .mip_levels(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .usage(
                    vk::ImageUsageFlags::TRANSFER_SRC
                        | vk::ImageUsageFlags::TRANSFER_DST
                        | vk::ImageUsageFlags::STORAGE,
                );
            // SAFETY: the matching D3D12 textures are single sample, one level,
            // same format and extent. The NT handle stays open throughout import.
            unsafe {
                let raw = handle.as_raw_handle() as isize;
                let mut props = vk::MemoryWin32HandlePropertiesKHR::default();
                ext.get_memory_win32_handle_properties(kind, raw, &mut props)?;
                let img = device.create_image(&image, None)?;
                this.images[i] = img;
                let req = device.get_image_memory_requirements(img);
                let types = req.memory_type_bits & props.memory_type_bits;
                if types == 0 {
                    return Err(Error("no matching D3D12 memory type".into()));
                }
                let mut import =
                    vk::ImportMemoryWin32HandleInfoKHR::default().handle_type(kind).handle(raw);
                let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(img);
                let alloc = vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(types.trailing_zeros())
                    .push_next(&mut import)
                    .push_next(&mut dedicated);
                this.memory[i] = device.allocate_memory(&alloc, None)?;
                device.bind_image_memory(img, this.memory[i], 0)?;
                let view = vk::ImageViewCreateInfo::default()
                    .image(img)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(format)
                    .subresource_range(gpu::whole(1));
                this.views[i] = device.create_image_view(&view, None)?;
            }
        }
        Ok(this)
    }

    // The helper owns each texture between release and the next acquire.
    // The game waits on the existing completion event, which follows the
    // helper queue fence. General layout corresponds to D3D12 COMMON.
    fn transfer(
        &self,
        cmd: vk::CommandBuffer,
        family: u32,
        images: &[vk::Image],
        acquire: bool,
        access: vk::AccessFlags2,
    ) {
        let mut barriers = [vk::ImageMemoryBarrier2::default(); 2];
        for (b, &image) in barriers.iter_mut().zip(images) {
            *b = vk::ImageMemoryBarrier2::default()
                .image(image)
                .subresource_range(gpu::whole(1))
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::GENERAL);
            if acquire {
                *b = b.dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(access);
                if self.first {
                    *b = b.old_layout(vk::ImageLayout::UNDEFINED);
                } else {
                    *b = b.src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                        .dst_queue_family_index(family);
                }
            } else {
                *b = b.src_queue_family_index(family)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                    .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .src_access_mask(access);
            }
        }
        // SAFETY: lifetime is the same as the two fenced submissions.
        unsafe {
            self.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barriers[..images.len()]),
            );
        }
    }

    pub fn inputs(&mut self, cmd: vk::CommandBuffer, family: u32, acquire: bool) {
        let write = vk::AccessFlags2::SHADER_WRITE;
        if self.first && acquire {
            // Give D3D12 the initially empty output before its first write.
            self.transfer(cmd, family, &self.images[2..], true, write);
            self.transfer(cmd, family, &self.images[2..], false, write);
        }
        self.transfer(cmd, family, &self.images[..2], acquire, write);
        if !acquire {
            self.first = false;
        }
    }

    pub fn output(&self, cmd: vk::CommandBuffer, family: u32, acquire: bool) {
        self.transfer(cmd, family, &self.images[2..], acquire, vk::AccessFlags2::SHADER_READ);
    }
}
