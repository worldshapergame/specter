//! The passes that draw a frame, and the frames on their way to the screen.

use crate::geometry::{Placed, Top};
use crate::gpu::{self, Buffer, Gpu, Held, Image, Work};
use crate::kernel::Kernel;
use crate::moving::{Around, Drawn, Makers, Moving};
use crate::store::{Shown, Still, Store};
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::scene::Camera;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the picture shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The surfaces' own colour, without light.
    Color,
    Normal,
    /// A colour for each material.
    Material,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    position: [f32; 3],
    units_per_meter: f32,
    forward: [f32; 3],
    width: u32,
    right: [f32; 3],
    height: u32,
    up: [f32; 3],
    view: u32,
    instances: u64,
    materials: u64,
    sky: i32,
    spare: u32,
}

/// Where a finished picture goes: an image in the general layout.
#[derive(Clone, Copy)]
pub struct Target {
    pub image: vk::Image,
    pub width: u32,
    pub height: u32,
}

/// One picture to draw.
#[derive(Clone, Copy)]
pub struct Shot {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
    pub view: View,
}

/// What the game drew for one picture.
#[derive(Clone, Copy, Default)]
pub struct Game<'a> {
    pub drawn: &'a [Drawn],
    /// What else it drew, and is to be seen from now on, until the next time there is such a list.
    pub lasting: Option<&'a [Drawn]>,
    /// What it draws behind everything, all round: six pictures in one, as `skyAt` in shaders/scene.slang wants them.
    pub sky: Option<Shown>,
}

/// How many frames may be on their way at once; DXVK lets three wait.
pub const SLOTS: usize = 4;
/// One frame may be the last to show what stayed before, and each one after it bring something else that stays.
pub const TURNS: u32 = SLOTS as u32 + 1;

/// What one frame on its way to the screen needs for itself.
struct Slot {
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
    set: vk::DescriptorSet,
    numbers: Buffer,
    clock: vk::QueryPool,
    top: Top,
    moving: Moving,
    held: Held,
    /// Which frame it was used for last; 0: none.
    frame: u32,
}

pub struct Renderer {
    store: Arc<Store>,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    primary: Kernel,
    makers: Makers,
    slots: Vec<Slot>,
    /// The number of the last frame the card finished, which the card writes itself.
    finished: Buffer,
    frame: u32,
    still: Option<Still>,
    /// What the game drew once, and stays.
    lasting: Moving,
    lasting_placed: Vec<Placed>,
    /// Which part of the store's lists is the next one for that.
    turn: u32,
    picture: Option<Image>,
    /// What left the scene since the last frame, held by the next one until it is done.
    leaving: Held,
}

impl Renderer {
    pub fn new(gpu: Gpu) -> Result<Self> {
        let store = Arc::new(Store::new(gpu)?);
        let gpu = &store.gpu;
        let device = &gpu.device;
        let kinds = [
            vk::DescriptorType::ACCELERATION_STRUCTURE_KHR,
            vk::DescriptorType::STORAGE_IMAGE,
            vk::DescriptorType::SAMPLER,
        ];
        let bindings: Vec<_> = (0..)
            .zip(kinds)
            .map(|(number, kind)| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(number)
                    .descriptor_type(kind)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
            })
            .collect();
        // SAFETY: everything made here is made from the live device and kept until the renderer is dropped.
        unsafe {
            let set_layout = device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?;
            let constants = vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
                .size(size_of::<u64>() as u32);
            let layout = device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[set_layout, store.texture_layout])
                    .push_constant_ranges(&[constants]),
                None,
            )?;
            let sizes =
                kinds.map(|ty| vk::DescriptorPoolSize { ty, descriptor_count: SLOTS as u32 });
            let pool = device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default().max_sets(SLOTS as u32).pool_sizes(&sizes),
                None,
            )?;
            let sets = device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&[set_layout; SLOTS]),
            )?;
            let primary = include_bytes!(concat!(env!("OUT_DIR"), "/primary.spv"));
            let primary = Kernel::new(device, layout, primary)?;
            let vertices = include_bytes!(concat!(env!("OUT_DIR"), "/moving_vertices.spv"));
            let triangles = include_bytes!(concat!(env!("OUT_DIR"), "/moving_triangles.spv"));
            let makers = Makers {
                layout,
                vertices: Kernel::new(device, layout, vertices)?.pipeline,
                triangles: Kernel::new(device, layout, triangles)?.pipeline,
            };
            let mut slots = Vec::new();
            for set in sets {
                let samplers = [vk::DescriptorImageInfo::default().sampler(store.sampler)];
                let write = vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&samplers);
                device.update_descriptor_sets(&[write], &[]);
                slots.push(Slot::new(gpu, set)?);
            }
            let usage = vk::BufferUsageFlags::TRANSFER_DST;
            let mut finished = gpu.buffer("finished", 4, usage, MemoryLocation::GpuToCpu)?;
            finished.bytes().ok_or_else(|| Error("memory the CPU cannot reach".into()))?.fill(0);
            Ok(Renderer {
                set_layout,
                layout,
                pool,
                primary,
                makers,
                slots,
                finished,
                frame: 0,
                still: None,
                lasting: Moving::default(),
                lasting_placed: Vec::new(),
                turn: 0,
                picture: None,
                leaving: Held::default(),
                store,
            })
        }
    }

    /// What loads scenes, for a thread of its own.
    pub fn store(&self) -> Arc<Store> {
        self.store.clone()
    }

    /// Shows a scene in place of the one before, from the next frame on.
    pub fn show(&mut self, still: Option<Still>) {
        if let Some(old) = std::mem::replace(&mut self.still, still) {
            old.retire(&mut self.leaving);
        }
        // What stays does so in its own place only
        self.lasting.retire(&mut self.leaving);
        self.lasting_placed.clear();
    }

    pub fn has_scene(&self) -> bool {
        self.still.is_some()
    }

    /// The card's time for a frame, in milliseconds, once it is finished.
    fn time_of(&self, slot: usize) -> Option<f32> {
        let slot = &self.slots[slot];
        let mut ticks = [0u64; 2];
        let flags = vk::QueryResultFlags::TYPE_64;
        let gpu = &self.store.gpu;
        if slot.frame == 0 {
            return None;
        }
        // SAFETY: the pool is live and holds two times; before they are written this fails, which is no harm.
        unsafe { gpu.device.get_query_pool_results(slot.clock, 0, &mut ticks, flags).ok()? };
        Some(ticks[1].saturating_sub(ticks[0]) as f32 * gpu.tick * 1e-6)
    }

    /// The card's time for the newest finished frame, in milliseconds.
    pub fn card_time(&self) -> f32 {
        let newest = (0..SLOTS).map(|back| (self.frame as usize + SLOTS - back) % SLOTS);
        newest.into_iter().find_map(|slot| self.time_of(slot)).unwrap_or(0.0)
    }

    fn done(&mut self, frame: u32) -> bool {
        // SAFETY: the card writes the whole number at once; it is read anew each time.
        let finished = self
            .finished
            .bytes()
            .map_or(0, |bytes| unsafe { bytes.as_ptr().cast::<u32>().read_volatile() });
        finished.wrapping_sub(frame) as i32 >= 0
    }

    /// Waits until the card is done with everything recorded so far.
    pub fn finish(&mut self) -> Result<()> {
        if self.frame == 0 { Ok(()) } else { self.wait(self.frame) }
    }

    /// Waits until the card is done with a frame.
    fn wait(&mut self, frame: u32) -> Result<()> {
        let start = Instant::now();
        while !self.done(frame) {
            if start.elapsed() > Duration::from_secs(5) {
                return Err(Error("the card does not finish".into()));
            }
            std::thread::sleep(Duration::from_micros(50));
        }
        Ok(())
    }

    fn picture(&mut self, width: u32, height: u32) -> Result<(vk::Image, vk::ImageView, bool)> {
        let extent = vk::Extent2D { width, height };
        if let Some(picture) = &self.picture
            && picture.extent == extent
        {
            return Ok((picture.raw, picture.view, false));
        }
        self.leaving.images.extend(self.picture.take());
        let usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC;
        let format = vk::Format::R8G8B8A8_UNORM;
        let picture = self.store.gpu.image("picture", extent, format, 1, usage)?;
        let found = (picture.raw, picture.view, true);
        self.picture = Some(picture);
        Ok(found)
    }

    /// Records one picture of the scene and everything the game drew, and its copy to `target` if there is one. What comes
    /// back has to be handed to the card, and in the order it was recorded.
    pub fn record(
        &mut self,
        shot: &Shot,
        game: Game,
        target: Option<Target>,
    ) -> Result<vk::CommandBuffer> {
        let number = self.frame.wrapping_add(1).max(1);
        let at = number as usize % SLOTS;
        if self.slots[at].frame != 0 {
            self.wait(self.slots[at].frame)?;
        }
        // Without a scene of its own, everything there is was drawn by the game
        let (units_per_meter, far_scale, still_number) = self
            .still
            .as_ref()
            .map_or((1.0, 1.0, 0), |still| (still.units_per_meter, still.far_scale, still.number));
        let (width, height) = (shot.width.max(1), shot.height.max(1));
        let (picture, view, fresh) = self.picture(width, height)?;
        let store = self.store.clone();
        let gpu = &store.gpu;
        let device = &gpu.device;
        let slot = &mut self.slots[at];
        store.free(&mut slot.held);
        std::mem::swap(&mut slot.held, &mut self.leaving);
        let commands = slot.commands;
        let placed = self.still.as_ref().map_or(&[][..], |still| &still.placed);
        // SAFETY: the slot's last frame is finished, so nothing of it is in use; everything else recorded here lives
        // until this frame is finished too.
        unsafe {
            device.reset_command_pool(slot.pool, vk::CommandPoolResetFlags::empty())?;
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            device.begin_command_buffer(commands, &begin)?;
            device.cmd_reset_query_pool(commands, slot.clock, 0, 2);
            let stage = vk::PipelineStageFlags2::ALL_COMMANDS;
            device.cmd_write_timestamp2(commands, stage, slot.clock, 0);
            let mut work = Work { gpu, commands, held: &mut slot.held };
            let around = Around { camera: shot.camera, far_scale };
            let part = (&*store, at as u32);
            let mut moving =
                slot.moving.make(&mut work, &self.makers, part, game.drawn, &around)?;
            if let Some(drawn) = game.lasting {
                self.lasting.retire(work.held);
                self.lasting_placed.clear();
                let part = (&*store, SLOTS as u32 + self.turn);
                self.turn = (self.turn + 1) % TURNS;
                self.lasting_placed =
                    self.lasting.make(&mut work, &self.makers, part, drawn, &around)?;
            }
            moving.extend_from_slice(&self.lasting_placed);
            let sky = game.sky.map(|sky| store.name_sky(at as u32, sky)).transpose()?;
            let (top, instances) = slot.top.build(&mut work, (placed, still_number), &moving)?;

            let scaled = |axis: [f32; 3], by: f32| axis.map(|value| value * by);
            let camera = &shot.camera;
            let frame = Frame {
                position: camera.position,
                units_per_meter,
                forward: camera.forward,
                width,
                right: scaled(camera.right, camera.tangent[0]),
                height,
                up: scaled(camera.up, camera.tangent[1]),
                view: shot.view as u32,
                instances,
                materials: store.materials_address,
                sky: sky.map_or(-1, |number| number as i32),
                spare: 0,
            };
            let bytes = slot.numbers.bytes();
            let bytes = bytes.ok_or_else(|| Error("memory the CPU cannot reach".into()))?;
            bytes[..size_of::<Frame>()].copy_from_slice(bytemuck::bytes_of(&frame));
            let tops = [top];
            let mut tops = vk::WriteDescriptorSetAccelerationStructureKHR::default()
                .acceleration_structures(&tops);
            let general = vk::ImageLayout::GENERAL;
            let infos = [vk::DescriptorImageInfo::default().image_view(view).image_layout(general)];
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(slot.set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
                    .descriptor_count(1)
                    .push_next(&mut tops),
                vk::WriteDescriptorSet::default()
                    .dst_set(slot.set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&infos),
            ];
            device.update_descriptor_sets(&writes, &[]);

            if fresh {
                let new = vk::ImageLayout::UNDEFINED;
                gpu::transition(device, commands, picture, 1, new, general);
            }
            let compute = vk::PipelineBindPoint::COMPUTE;
            let sets = [slot.set, store.texture_set];
            device.cmd_bind_descriptor_sets(commands, compute, self.layout, 0, &sets, &[]);
            let address = slot.numbers.address.to_le_bytes();
            let stages = vk::ShaderStageFlags::COMPUTE;
            device.cmd_push_constants(commands, self.layout, stages, 0, &address);
            device.cmd_bind_pipeline(commands, compute, self.primary.pipeline);
            device.cmd_dispatch(commands, width.div_ceil(8), height.div_ceil(8), 1);
            gpu::full_barrier(device, commands);
            if let Some(target) = target {
                copy_over(device, commands, (picture, width, height), target);
                gpu::full_barrier(device, commands);
            }
            device.cmd_write_timestamp2(commands, stage, slot.clock, 1);
            device.cmd_fill_buffer(commands, self.finished.raw, 0, 4, number);
            let seen = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ)];
            let seen = vk::DependencyInfo::default().memory_barriers(&seen);
            device.cmd_pipeline_barrier2(commands, &seen);
            device.end_command_buffer(commands)?;
        }
        // Only now: a frame that failed on the way is never waited for
        slot.frame = number;
        self.frame = number;
        Ok(commands)
    }

    /// Draws one picture and brings it back: rows from the top, four bytes to a pixel. For tests; a game's frame never
    /// waits for the card like this.
    pub fn still(&mut self, shot: &Shot) -> Result<Vec<u8>> {
        let commands = [self.record(shot, Game::default(), None)?];
        let work = vk::SubmitInfo::default().command_buffers(&commands);
        self.store.gpu.submit(&work, vk::Fence::null())?;
        self.wait(self.frame)?;
        let gpu = &self.store.gpu;
        let Some(picture) = &self.picture else { return Err(Error("no picture".into())) };
        let size = u64::from(picture.extent.width) * u64::from(picture.extent.height) * 4;
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let mut back = gpu.buffer("picture back", size, usage, MemoryLocation::GpuToCpu)?;
        gpu.once(|work| {
            let copy = vk::BufferImageCopy::default()
                .image_subresource(LAYERS)
                .image_extent(picture.extent.into());
            let general = vk::ImageLayout::GENERAL;
            gpu::full_barrier(&gpu.device, work.commands);
            // SAFETY: the buffer holds the whole picture, and both live until `once` returns.
            unsafe {
                gpu.device.cmd_copy_image_to_buffer(
                    work.commands,
                    picture.raw,
                    general,
                    back.raw,
                    &[copy],
                );
            }
            gpu::full_barrier(&gpu.device, work.commands);
            Ok(())
        })?;
        let bytes = back.bytes().map(|bytes| bytes[..size as usize].to_vec());
        gpu.free(back);
        bytes.ok_or_else(|| Error("memory the CPU cannot reach".into()))
    }
}

/// The one layer of a plain colour image.
const LAYERS: vk::ImageSubresourceLayers = vk::ImageSubresourceLayers {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    mip_level: 0,
    base_array_layer: 0,
    layer_count: 1,
};

/// Copies a picture over the target, stretched if the two differ in size.
///
/// # Safety
/// The commands are being recorded, and both images live until the card has run them.
unsafe fn copy_over(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    (picture, width, height): (vk::Image, u32, u32),
    target: Target,
) {
    let corners = |width: u32, height: u32| {
        [vk::Offset3D::default(), vk::Offset3D { x: width as i32, y: height as i32, z: 1 }]
    };
    let blit = vk::ImageBlit::default()
        .src_subresource(LAYERS)
        .src_offsets(corners(width, height))
        .dst_subresource(LAYERS)
        .dst_offsets(corners(target.width, target.height));
    let same = (width, height) == (target.width, target.height);
    let filter = if same { vk::Filter::NEAREST } else { vk::Filter::LINEAR };
    let general = vk::ImageLayout::GENERAL;
    // SAFETY: by the caller's word.
    unsafe {
        device.cmd_blit_image(commands, picture, general, target.image, general, &[blit], filter);
    }
}

impl Slot {
    fn new(gpu: &Gpu, set: vk::DescriptorSet) -> Result<Self> {
        let device = &gpu.device;
        // SAFETY: made from the live device, freed with the renderer.
        unsafe {
            let family = vk::CommandPoolCreateInfo::default().queue_family_index(gpu.family);
            let pool = device.create_command_pool(&family, None)?;
            let commands =
                vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1);
            let commands = device.allocate_command_buffers(&commands)?[0];
            let clock = vk::QueryPoolCreateInfo::default()
                .query_type(vk::QueryType::TIMESTAMP)
                .query_count(2);
            let clock = device.create_query_pool(&clock, None)?;
            let size = size_of::<Frame>() as u64;
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let numbers = gpu.buffer("frame", size, usage, MemoryLocation::CpuToGpu)?;
            Ok(Slot {
                pool,
                commands,
                set,
                numbers,
                clock,
                top: Top::default(),
                moving: Moving::default(),
                held: Held::default(),
                frame: 0,
            })
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        if self.frame != 0 && self.wait(self.frame).is_err() {
            // What the card may still use is never freed; a card that hangs is beyond tidying
            std::mem::forget(self.store.clone());
            return;
        }
        self.show(None);
        self.leaving.images.extend(self.picture.take());
        let store = self.store.clone();
        let gpu = &store.gpu;
        store.free(&mut self.leaving);
        for mut slot in self.slots.drain(..) {
            slot.top.retire(&mut slot.held);
            slot.moving.retire(&mut slot.held);
            slot.held.buffers.push(slot.numbers);
            store.free(&mut slot.held);
            // SAFETY: the card is done with every frame.
            unsafe {
                gpu.device.destroy_command_pool(slot.pool, None);
                gpu.device.destroy_query_pool(slot.clock, None);
            }
        }
        gpu.free(std::mem::take(&mut self.finished));
        // SAFETY: as above; nothing made here is used after this.
        unsafe {
            let device = &gpu.device;
            for pipeline in [self.primary.pipeline, self.makers.vertices, self.makers.triangles] {
                device.destroy_pipeline(pipeline, None);
            }
            device.destroy_pipeline_layout(self.layout, None);
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
        }
    }
}
