//! The passes that draw a frame, and the frames on their way to the screen.

use crate::clean::{Cleaner, resource};
use crate::clock::{Clock, Times};
use crate::geometry::{Placed, Top};
use crate::gpu::{self, Buffer, Gpu, Held, Image, Work};
use crate::kernel::Kernel;
use crate::moving::{Around, Drawn, Makers, Moving, Trail};
use crate::store::{Shown, Still, Store};
use crate::{Error, Options, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::scene::Camera;
use specter_vendor::reconstruction::Inputs;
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

/// A camera as the kernels read it: to the right and upwards as long as the tangents of half the picture.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Eye {
    position: [f32; 3],
    forward: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
}

impl Eye {
    fn of(camera: &Camera) -> Self {
        Eye {
            position: camera.position,
            forward: camera.forward,
            right: camera.right.map(|value| value * camera.tangent[0]),
            up: camera.up.map(|value| value * camera.tangent[1]),
        }
    }
}

/// What the kernels know of a frame: `Frame` in shaders/scene.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    eye: Eye,
    /// Where it was a frame ago.
    before: Eye,
    /// Of the traced picture, and of the one shown.
    size: [u32; 2],
    shown: [u32; 2],
    /// How far from the middle of its pixel each ray goes through the picture, in pixels.
    jitter: [f32; 2],
    units_per_meter: f32,
    /// Half the angle one shown pixel is wide, doubled: how much wider a ray gets with each unit of its way.
    spread: f32,
    instances: u64,
    materials: u64,
    sky: i32,
    view: u32,
    /// Not 0: the picture is taken from what was cleaned.
    cleaned: u32,
    number: u32,
}

/// A number below 1 that no earlier one is close to, for each number from 1: Halton's.
fn spread_out(mut number: u32, base: u32) -> f32 {
    let (mut value, mut part) = (0.0, 1.0);
    while number > 0 {
        part /= base as f32;
        value += part * (number % base) as f32;
        number /= base;
    }
    value
}

/// Where in their pixels the rays of a frame go: from -0.5 to 0.5.
fn jitter(number: u32, scale: f32) -> [f32; 2] {
    // (NVIDIA asks for at least 32 places, and for more the fewer pixels are traced)
    let places = ((8.0 / (scale * scale)).ceil() as u32).max(32);
    [2, 3].map(|base| spread_out(number % places + 1, base) - 0.5)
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
    clock: Clock,
    top: Top,
    moving: Moving,
    held: Held,
    /// Which frame it was used for last; 0: none.
    frame: u32,
}

/// The images a picture is made in, all as large as the traced one: its light, and what is known of the surface seen.
struct Traced {
    /// The light, what comes back evenly, what as from a mirror, the normal and roughness, the depth, the motion.
    images: [Image; 6],
    fresh: bool,
}

const TRACED: [(&str, vk::Format); 6] = [
    ("light", vk::Format::R16G16B16A16_SFLOAT),
    ("diffuse", vk::Format::B10G11R11_UFLOAT_PACK32),
    ("specular", vk::Format::B10G11R11_UFLOAT_PACK32),
    ("normals", vk::Format::R16G16B16A16_SFLOAT),
    ("depth", vk::Format::R32_SFLOAT),
    ("motion", vk::Format::R16G16_SFLOAT),
];
const CLEAN: vk::Format = vk::Format::R16G16B16A16_SFLOAT;

/// The last frame's, for the next one.
struct Before {
    camera: Camera,
    when: Instant,
}

pub struct Renderer {
    store: Arc<Store>,
    options: Options,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    primary: Kernel,
    finish: Kernel,
    makers: Makers,
    cleaner: Cleaner,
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
    trail: Trail,
    before: Option<Before>,
    traced: Option<Traced>,
    /// The cleaned one, as large as what is shown, and whether it was never used.
    clean: Option<(Image, bool)>,
    times: Times,
    /// The last frame whose times are in there.
    timed: u32,
    picture: Option<Image>,
    /// What left the scene since the last frame, held by the next one until it is done.
    leaving: Held,
}

impl Renderer {
    pub fn new(gpu: Gpu, options: Options) -> Result<Self> {
        let store = Arc::new(Store::new(gpu)?);
        let gpu = &store.gpu;
        let device = &gpu.device;
        let cleaner = Cleaner::new(gpu, options.model);
        // Two kinds, then the picture, the traced images and the cleaned one
        let mut kinds =
            vec![vk::DescriptorType::ACCELERATION_STRUCTURE_KHR, vk::DescriptorType::SAMPLER];
        kinds.resize(2 + 1 + TRACED.len() + 1, vk::DescriptorType::STORAGE_IMAGE);
        let bindings: Vec<_> = (0..)
            .zip(&kinds)
            .map(|(number, kind)| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(number)
                    .descriptor_type(*kind)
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
            let size = |ty: &_| vk::DescriptorPoolSize { ty: *ty, descriptor_count: SLOTS as u32 };
            let sizes: Vec<_> = kinds.iter().map(size).collect();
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
            let finish = include_bytes!(concat!(env!("OUT_DIR"), "/finish.spv"));
            let finish = Kernel::new(device, layout, finish)?;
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
                    .dst_binding(1)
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
                finish,
                makers,
                cleaner,
                options,
                slots,
                finished,
                frame: 0,
                still: None,
                lasting: Moving::default(),
                lasting_placed: Vec::new(),
                turn: 0,
                trail: Trail::default(),
                before: None,
                traced: None,
                clean: None,
                times: Times::default(),
                timed: 0,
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
        self.before = None;
        // What stays does so in its own place only
        self.lasting.retire(&mut self.leaving);
        self.lasting_placed.clear();
    }

    pub fn has_scene(&self) -> bool {
        self.still.is_some()
    }

    /// Waits until Ray Reconstruction is ready, or found not to be there: for tests.
    pub fn settle(&mut self) -> bool {
        self.cleaner.settle()
    }

    /// Adds up the times of the frames that are finished.
    fn read_times(&mut self) {
        while self.timed != self.frame {
            let next = self.timed.wrapping_add(1).max(1);
            if !self.done(next) {
                return;
            }
            self.timed = next;
            let slot = &self.slots[next as usize % SLOTS];
            if slot.frame == next
                && let Some(times) = slot.clock.read(&self.store.gpu)
            {
                self.times.add(&times);
            }
        }
    }

    /// The card's mean time for each part of a frame, in milliseconds, since this was asked last, and for how many frames.
    pub fn card_times(&mut self) -> (u32, Vec<(&'static str, f32)>) {
        self.read_times();
        self.times.take()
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

    /// Makes the images for a picture of these sizes, where those there are for others.
    fn make_images(&mut self, traced: [u32; 2], shown: [u32; 2], cleaned: bool) -> Result<()> {
        let gpu = &self.store.gpu;
        let of = |[width, height]: [u32; 2]| vk::Extent2D { width, height };
        let both = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED;
        if self.picture.as_ref().is_none_or(|picture| picture.extent != of(shown)) {
            self.leaving.images.extend(self.picture.take());
            let usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC;
            let format = vk::Format::R8G8B8A8_UNORM;
            self.picture = Some(gpu.image("picture", of(shown), format, 1, usage)?);
        }
        if self.traced.as_ref().is_none_or(|old| old.images[0].extent != of(traced)) {
            self.leaving.images.extend(self.traced.take().into_iter().flat_map(|old| old.images));
            let mut images = Vec::new();
            for (name, format) in TRACED {
                match gpu.image(name, of(traced), format, 1, both) {
                    Ok(image) => images.push(image),
                    Err(error) => {
                        images.drain(..).for_each(|image| gpu.free_image(image));
                        return Err(error);
                    }
                }
            }
            if let Ok(images) = images.try_into() {
                self.traced = Some(Traced { images, fresh: true });
            }
        }
        // (without a cleaner there is still something to name in its place, as small as can be)
        let size = of(if cleaned { shown } else { [1, 1] });
        if self.clean.as_ref().is_none_or(|(clean, _)| clean.extent != size) {
            self.leaving.images.extend(self.clean.take().map(|(clean, _)| clean));
            let usage =
                both | vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
            self.clean = Some((gpu.image("clean", size, CLEAN, 1, usage)?, true));
        }
        Ok(())
    }

    /// Whether nothing of the frame before is to be seen in one from this camera.
    fn cut(&self, camera: &Camera) -> bool {
        const FURTHEST: f32 = 300.0;
        self.before.as_ref().is_none_or(|Before { camera: before, .. }| {
            let sum =
                |a: [f32; 3], b: [f32; 3]| -> f32 { a.iter().zip(b).map(|(a, b)| a * b).sum() };
            let apart = std::array::from_fn(|i| camera.position[i] - before.position[i]);
            sum(apart, apart) > FURTHEST * FURTHEST || sum(camera.forward, before.forward) < 0.3
        })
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
        self.read_times();
        self.cleaner.tidy(number);
        // Without a scene of its own, everything there is was drawn by the game
        let (units_per_meter, far_scale, still_number) = self
            .still
            .as_ref()
            .map_or((1.0, 1.0, 0), |still| (still.units_per_meter, still.far_scale, still.number));
        let shown = [shot.width.max(1), shot.height.max(1)];
        let cleaned = shot.view == View::Color && self.cleaner.ready();
        let traced = if cleaned { self.options.traced(shown) } else { shown };
        self.make_images(traced, shown, cleaned)?;
        let cut = self.cut(&shot.camera);
        let store = self.store.clone();
        let gpu = &store.gpu;
        let device = &gpu.device;
        let slot = &mut self.slots[at];
        store.free(&mut slot.held);
        std::mem::swap(&mut slot.held, &mut self.leaving);
        let commands = slot.commands;
        let placed = self.still.as_ref().map_or(&[][..], |still| &still.placed);
        let (Some(picture), Some(images), Some((clean, clean_fresh))) =
            (&self.picture, &mut self.traced, &mut self.clean)
        else {
            return Err(Error("no picture".into()));
        };
        let now = Instant::now();
        // SAFETY: the slot's last frame is finished, so nothing of it is in use but its vertices, by the frame after it,
        // which only goes before this one on the card; everything else recorded here lives until this frame is
        // finished too.
        unsafe {
            device.reset_command_pool(slot.pool, vk::CommandPoolResetFlags::empty())?;
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            device.begin_command_buffer(commands, &begin)?;
            slot.clock.start(gpu, commands);
            let mut work = Work { gpu, commands, held: &mut slot.held };
            let around = Around { camera: shot.camera, far_scale };
            let part = (&*store, at as u32);
            let trail = &mut self.trail;
            let mut moving =
                slot.moving.make(&mut work, &self.makers, part, game.drawn, &around, trail)?;
            if let Some(drawn) = game.lasting {
                self.lasting.retire(work.held);
                self.lasting_placed.clear();
                let part = (&*store, SLOTS as u32 + self.turn);
                self.turn = (self.turn + 1) % TURNS;
                let trail = &mut Trail::default();
                self.lasting_placed =
                    self.lasting.make(&mut work, &self.makers, part, drawn, &around, trail)?;
            }
            moving.extend_from_slice(&self.lasting_placed);
            let sky = game.sky.map(|sky| store.name_sky(at as u32, sky)).transpose()?;
            let (top, instances) = slot.top.build(&mut work, (placed, still_number), &moving)?;
            slot.clock.part(gpu, commands, "scene");

            let camera = &shot.camera;
            let before = self.before.as_ref().filter(|_| !cut).map_or(camera, |last| &last.camera);
            let jitter = if cleaned { jitter(number, self.options.scale) } else { [0.0; 2] };
            let mut frame = Frame {
                eye: Eye::of(camera),
                before: Eye::of(before),
                size: traced,
                shown,
                jitter,
                units_per_meter,
                spread: 2.0 * camera.tangent[1] / shown[1] as f32,
                instances,
                materials: store.materials_address,
                sky: sky.map_or(-1, |number| number as i32),
                view: shot.view as u32,
                cleaned: 0,
                number,
            };
            let general = vk::ImageLayout::GENERAL;
            let views = std::iter::once(picture).chain(&images.images).chain([&*clean]);
            let infos: Vec<_> = views
                .map(|image| {
                    vk::DescriptorImageInfo::default().image_view(image.view).image_layout(general)
                })
                .collect();
            let tops = [top];
            let mut tops = vk::WriteDescriptorSetAccelerationStructureKHR::default()
                .acceleration_structures(&tops);
            let mut writes = vec![
                vk::WriteDescriptorSet::default()
                    .dst_set(slot.set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
                    .descriptor_count(1)
                    .push_next(&mut tops),
            ];
            for (binding, info) in (2..).zip(infos.chunks(1)) {
                writes.push(
                    vk::WriteDescriptorSet::default()
                        .dst_set(slot.set)
                        .dst_binding(binding)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(info),
                );
            }
            device.update_descriptor_sets(&writes, &[]);

            let new = vk::ImageLayout::UNDEFINED;
            // (what was in it is drawn over, all of it)
            gpu::transition(device, commands, picture.raw, 1, new, general);
            let list = images.images.each_ref().map(|image| (image.raw, 1));
            if std::mem::take(&mut images.fresh) {
                gpu::transitions(device, commands, &list, new, general);
            }
            if std::mem::take(clean_fresh) {
                gpu::transition(device, commands, clean.raw, 1, new, general);
            }
            let sets = [slot.set, store.texture_set];
            let address = slot.numbers.address.to_le_bytes();
            let run = |kernel: &Kernel, [width, height]: [u32; 2]| {
                let compute = vk::PipelineBindPoint::COMPUTE;
                device.cmd_bind_descriptor_sets(commands, compute, self.layout, 0, &sets, &[]);
                let stages = vk::ShaderStageFlags::COMPUTE;
                device.cmd_push_constants(commands, self.layout, stages, 0, &address);
                device.cmd_bind_pipeline(commands, compute, kernel.pipeline);
                device.cmd_dispatch(commands, width.div_ceil(8), height.div_ceil(8), 1);
                gpu::full_barrier(device, commands);
            };
            run(&self.primary, traced);
            slot.clock.part(gpu, commands, "first");
            if cleaned {
                let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
                gpu::transitions(device, commands, &list, general, read);
                let [color, diffuse, specular, normals, depth, motion] =
                    images.images.each_ref().map(resource);
                let before = self.before.as_ref().map_or(now, |before| before.when);
                let inputs = Inputs {
                    color,
                    diffuse,
                    specular,
                    normals,
                    depth,
                    motion,
                    out: resource(clean),
                    // (it asks how far the picture was moved, which is the other way round)
                    jitter: jitter.map(|part| -part),
                    reset: cut.into(),
                    milliseconds: (now - before).as_secs_f32() * 1e3,
                };
                frame.cleaned = self.cleaner.run(commands, number, inputs).into();
                gpu::transitions(device, commands, &list, read, general);
                gpu::full_barrier(device, commands);
                slot.clock.part(gpu, commands, "cleaning");
            }
            let bytes = slot.numbers.bytes();
            let bytes = bytes.ok_or_else(|| Error("memory the CPU cannot reach".into()))?;
            bytes[..size_of::<Frame>()].copy_from_slice(bytemuck::bytes_of(&frame));
            run(&self.finish, shown);
            if let Some(target) = target {
                copy_over(device, commands, (picture.raw, shown[0], shown[1]), target);
                gpu::full_barrier(device, commands);
            }
            slot.clock.part(gpu, commands, "finish");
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
        self.before = Some(Before { camera: shot.camera, when: now });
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
            let clock = Clock::new(gpu)?;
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
        self.leaving.images.extend(self.traced.take().into_iter().flat_map(|traced| traced.images));
        self.leaving.images.extend(self.clean.take().map(|(clean, _)| clean));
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
            }
            slot.clock.free(gpu);
        }
        gpu.free(std::mem::take(&mut self.finished));
        // SAFETY: as above; nothing made here is used after this.
        unsafe {
            let device = &gpu.device;
            let kernels = [&self.primary, &self.finish].map(|kernel| kernel.pipeline);
            for pipeline in kernels.into_iter().chain([self.makers.vertices, self.makers.triangles])
            {
                device.destroy_pipeline(pipeline, None);
            }
            device.destroy_pipeline_layout(self.layout, None);
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
        }
    }
}
