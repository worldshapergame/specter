//! One fullscreen read of the sound field at the depths of the displayed image.
//! Swapchain resources live for the screen's lifetime. Each upload buffer
//! belongs to one presenter slot and is reused only after its fence.
#[path = "sound_field.rs"]
mod field;
#[path = "sound_timing.rs"]
mod timing;
use super::warp::Mapped;
use ash::vk;
use field::{Drawing, MAX};
use specter_core::{say, scene::Camera};

pub(crate) struct Overlay {
    allowed: bool,
    gpu: Option<Pass>,
    drawing: Option<Drawing>,
    pub timing: timing::Feedback,
    stamps: Option<timing::GpuTimer>,
}

impl Overlay {
    pub fn new(allowed: bool, stamp: (f32, u32)) -> Self {
        Self {
            allowed,
            gpu: None,
            drawing: None,
            timing: Default::default(),
            stamps: timing::GpuTimer::new(stamp),
        }
    }
    /// SAFETY: the screen and command buffer belong to the presenter, the
    /// acquired image is in PRESENT_SRC_KHR and slot is no longer in use.
    pub unsafe fn record(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        cmd: vk::CommandBuffer,
        slot: usize,
        slots: usize,
        images: &[vk::Image],
        index: usize,
        format: vk::Format,
        extent: vk::Extent2D,
        camera: Camera,
        recorded: Camera,
        zoom: [f32; 2],
        traced: [u32; 2],
        depth: vk::ImageView,
    ) {
        if !self.allowed {
            return;
        }
        let drawing = self.drawing.get_or_insert_with(Drawing::new);
        let data = drawing.paint(camera, recorded, extent, traced, zoom, &mut self.timing);
        if self.gpu.is_none() {
            let mut pass = Pass::default();
            // SAFETY: new resources are private until creation has succeeded.
            if let Err(e) = unsafe { pass.create(device, memory, slots, images, format, extent) } {
                unsafe { pass.free(device) };
                self.allowed = false;
                say!("See sound unavailable on this display ({e})");
                return;
            }
            say!("See sound: final pass ready, {}x{} {format:?}", extent.width, extent.height);
            self.gpu = Some(pass);
        }
        let Some(pass) = &self.gpu else { return };
        if data.is_empty() {
            return;
        }
        let buffer = &pass.buffers[slot];
        let area = vk::Rect2D::default().extent(extent);
        debug_assert!(data.len() <= MAX);
        // SAFETY: the buffer is persistently mapped and host coherent, the
        // image is acquired, and both are retained until the queue settles.
        unsafe {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                buffer.bytes.cast::<[f32; 4]>(),
                data.len(),
            );
            let set = pass.sets[slot];
            let buf =
                [vk::DescriptorBufferInfo::default().buffer(buffer.buffer).range(buffer.size)];
            let img = [vk::DescriptorImageInfo::default()
                .image_view(depth)
                .image_layout(vk::ImageLayout::GENERAL)];
            device.update_descriptor_sets(
                &[
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&buf),
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&img),
                ],
                &[],
            );
            if let Some(t) = &mut self.stamps {
                t.begin(device, cmd, slot, slots);
            }
            device.cmd_begin_render_pass(
                cmd,
                &vk::RenderPassBeginInfo::default()
                    .framebuffer(pass.frames[index])
                    .render_pass(pass.render)
                    .render_area(area),
                vk::SubpassContents::INLINE,
            );
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pass.pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                pass.layout,
                0,
                &[set],
                &[],
            );
            // Reconstruct the visible point once for both the spectrum and directions.
            device.cmd_draw(cmd, 3, 1, 0, 0);
            device.cmd_end_render_pass(cmd);
            if let Some(t) = &mut self.stamps {
                t.end(device, cmd, slot);
            }
        }
    }
    pub unsafe fn free(&mut self, device: &ash::Device) {
        self.timing.stop();
        if let Some(timer) = self.stamps.take() {
            unsafe {
                timer.free(device);
            }
        }
        if let Some(p) = self.gpu.take() {
            // SAFETY: the present queue is idle before swapchain destruction.
            unsafe {
                p.free(device);
            }
        }
    }
}

#[derive(Default)]
struct Pass {
    render: vk::RenderPass,
    frames: Vec<vk::Framebuffer>,
    views: Vec<vk::ImageView>,
    buffers: Vec<Mapped>,
    sets: Vec<vk::DescriptorSet>,
    bindings: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    modules: Vec<vk::ShaderModule>,
}
impl Pass {
    unsafe fn create(
        &mut self,
        d: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        slots: usize,
        images: &[vk::Image],
        format: vk::Format,
        size: vk::Extent2D,
    ) -> Result<(), vk::Result> {
        let present = vk::ImageLayout::PRESENT_SRC_KHR;
        let attachments = [vk::AttachmentDescription::default()
            .format(format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::LOAD)
            .store_op(vk::AttachmentStoreOp::STORE)
            .initial_layout(present)
            .final_layout(present)];
        let reference = [vk::AttachmentReference::default()
            .attachment(0)
            .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
        let subpasses = [vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&reference)];
        let color = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
        let transfer = vk::PipelineStageFlags::TRANSFER;
        let write = vk::AccessFlags::COLOR_ATTACHMENT_WRITE;
        let deps = [
            vk::SubpassDependency::default()
                .src_subpass(vk::SUBPASS_EXTERNAL)
                .dst_subpass(0)
                .src_stage_mask(transfer)
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_stage_mask(color)
                .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_READ | write),
            vk::SubpassDependency::default()
                .src_subpass(0)
                .dst_subpass(vk::SUBPASS_EXTERNAL)
                .src_stage_mask(color)
                .src_access_mask(write)
                .dst_stage_mask(transfer | vk::PipelineStageFlags::BOTTOM_OF_PIPE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ),
        ];
        // SAFETY: use the screen's negotiated format and dimensions; on a
        // partial creation all successful handles are recorded for free().
        unsafe {
            self.render = d.create_render_pass(
                &vk::RenderPassCreateInfo::default()
                    .attachments(&attachments)
                    .subpasses(&subpasses)
                    .dependencies(&deps),
                None,
            )?;
            for &image in images {
                let range = vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1);
                let view = d.create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .format(format)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .subresource_range(range),
                    None,
                )?;
                self.views.push(view);
                self.frames.push(
                    d.create_framebuffer(
                        &vk::FramebufferCreateInfo::default()
                            .render_pass(self.render)
                            .attachments(&[view])
                            .width(size.width)
                            .height(size.height)
                            .layers(1),
                        None,
                    )?,
                );
            }
            for _ in 0..slots {
                self.buffers.push(Mapped::new(
                    d,
                    memory,
                    (MAX * size_of::<[f32; 4]>()) as u64,
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )?);
            }
            let types = [vk::DescriptorType::STORAGE_BUFFER, vk::DescriptorType::SAMPLED_IMAGE];
            let bindings = [0, 1].map(|i| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(i)
                    .descriptor_type(types[i as usize])
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            });
            self.bindings = d.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?;
            let sizes = types
                .map(|ty| vk::DescriptorPoolSize::default().ty(ty).descriptor_count(slots as u32));
            self.pool = d.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default().pool_sizes(&sizes).max_sets(slots as u32),
                None,
            )?;
            self.sets = d.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.pool)
                    .set_layouts(&vec![self.bindings; slots]),
            )?;
            self.layout = d.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default().set_layouts(&[self.bindings]),
                None,
            )?;
            let vs = include_bytes!(concat!(env!("OUT_DIR"), "/sound-v.spv"));
            let fs = include_bytes!(concat!(env!("OUT_DIR"), "/sound-f.spv"));
            for bytes in [&vs[..], &fs[..]] {
                let words: Vec<_> = bytes
                    .chunks_exact(4)
                    .map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]]))
                    .collect();
                self.modules.push(d.create_shader_module(
                    &vk::ShaderModuleCreateInfo::default().code(&words),
                    None,
                )?);
            }
            let stages = [
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::VERTEX)
                    .module(self.modules[0])
                    .name(c"surface"),
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::FRAGMENT)
                    .module(self.modules[1])
                    .name(c"light"),
            ];
            let vertex = vk::PipelineVertexInputStateCreateInfo::default();
            let input = vk::PipelineInputAssemblyStateCreateInfo::default()
                .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
            let viewport = [vk::Viewport::default()
                .width(size.width as f32)
                .height(size.height as f32)
                .max_depth(1.)];
            let rect = [vk::Rect2D::default().extent(size)];
            let vp =
                vk::PipelineViewportStateCreateInfo::default().viewports(&viewport).scissors(&rect);
            let raster = vk::PipelineRasterizationStateCreateInfo::default()
                .line_width(1.)
                .polygon_mode(vk::PolygonMode::FILL)
                .cull_mode(vk::CullModeFlags::NONE);
            let ms = vk::PipelineMultisampleStateCreateInfo::default()
                .rasterization_samples(vk::SampleCountFlags::TYPE_1);
            let colors = [vk::PipelineColorBlendAttachmentState::default()
                .blend_enable(true)
                .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .src_alpha_blend_factor(vk::BlendFactor::ZERO)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE)
                .color_write_mask(vk::ColorComponentFlags::RGBA)];
            let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&colors);
            let desc = vk::GraphicsPipelineCreateInfo::default()
                .stages(&stages)
                .vertex_input_state(&vertex)
                .input_assembly_state(&input)
                .viewport_state(&vp)
                .rasterization_state(&raster)
                .multisample_state(&ms)
                .color_blend_state(&blend)
                .render_pass(self.render)
                .layout(self.layout);
            match d.create_graphics_pipelines(vk::PipelineCache::null(), &[desc], None) {
                Ok(p) => self.pipeline = p[0],
                Err((partial, e)) => {
                    for p in partial {
                        d.destroy_pipeline(p, None);
                    }
                    return Err(e);
                }
            }
            for module in self.modules.drain(..) {
                d.destroy_shader_module(module, None);
            }
        }
        Ok(())
    }
    unsafe fn free(self, d: &ash::Device) {
        // SAFETY: called on an unpublished pass or after presentation drains.
        unsafe {
            for b in self.buffers {
                b.free(d);
            }
            for f in self.frames {
                d.destroy_framebuffer(f, None);
            }
            for v in self.views {
                d.destroy_image_view(v, None);
            }
            for m in self.modules {
                d.destroy_shader_module(m, None);
            }
            d.destroy_pipeline(self.pipeline, None);
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_pool(self.pool, None);
            d.destroy_descriptor_set_layout(self.bindings, None);
            d.destroy_render_pass(self.render, None);
        }
    }
}
