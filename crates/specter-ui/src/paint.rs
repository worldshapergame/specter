//! The menu on the card. It is recorded on DXVK's command thread, at the game's present, into a command buffer of its
//! own that DXVK hands in after everything the game drew: the part of the game's picture the menu lies on is copied
//! out, a quarter of it blurred, the glass and its ink put over it, and the panel copied back.
//!
//! Its command buffers go round four slots, each used again only once the card has written that slot's frame number,
//! as the renderer's own do. Nothing here waits for the card unless it is four frames behind.

use ash::vk;
use gpu_allocator::MemoryLocation;
use gpu_allocator::vulkan::{
    Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc,
};
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

static SPIRV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/menu.spv"));
const SLOTS: usize = 4;
/// The refusal's red, encoded (WorldShaper's 0xD03A2B).
const RED: [f32; 3] = [208.0 / 255.0, 58.0 / 255.0, 43.0 / 255.0];

/// What the shader is told; laid out as slangc lays it out with scalar layout.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Push {
    size: [i32; 2],
    quarter: [i32; 2],
    corner: [i32; 2],
    panel: [i32; 2],
    cursor: [f32; 2],
    mode: u32,
    packing: u32,
    stated: [f32; 3],
    frost: f32,
    scale: f32,
    slot: u32,
    light: f32,
    cut: f32,
    kind: u32,
    frame: f32,
    time: f32,
    eye: [f32; 3],
    tilt: [f32; 2],
    stir: f32,
    splash: [f32; 3],
}

// (all a card has to give push constants)
const _: () = assert!(size_of::<Push>() <= 128);

impl Push {
    fn bytes(&self) -> &[u8] {
        // SAFETY: plain numbers with no gaps between them.
        unsafe { std::slice::from_raw_parts((self as *const Push).cast::<u8>(), size_of::<Push>()) }
    }
}

/// What one frame of the open menu asks of the card.
pub struct Job {
    pub(crate) painter: Arc<std::sync::Mutex<Painter>>,
    /// The picture's size: what was taken of the game's.
    pub(crate) size: (u32, u32),
    /// Where the panel lies in it, and how big it is.
    pub(crate) corner: (u32, u32),
    pub(crate) panel: (u32, u32),
    /// Rows of the menu's drawing that changed, from the first: its marks, and the faces it cuts (as many bytes).
    pub(crate) rows: Option<(u32, Vec<u8>, Vec<u8>)>,
    /// The cursor's tip in the picture, and its size.
    pub(crate) cursor: (f32, f32),
    pub(crate) scale: f32,
    /// How the picture keeps its pixels: 0 B8G8R8A8, 1 R8G8B8A8, 2 A2R10G10B10, 3 A2B10G10R10.
    pub(crate) packing: u32,
    /// The glass's way, 0 smoky to 1 milky.
    pub(crate) light: f32,
    /// How far the panel's corners are cut off, in pixels.
    pub(crate) cut: f32,
    /// The menu's look: 0 plain, 1 liquid, 2 caustics.
    pub(crate) look: u32,
    /// Which parts of the glass are drawn: 1 the frame, 2 the body, 4 the small parts.
    pub(crate) parts: u32,
    /// How wide the panel's frame is, in pixels.
    pub(crate) frame: f32,
    /// Seconds since the menu opened (back to 0 each hour).
    pub(crate) time: f32,
    /// Where the eye is, in the picture's pixels: before the middle of the screen, `z` towards it.
    pub(crate) eye: [f32; 3],
    /// How the glass is tilted towards the pointer, each way -1 to 1.
    pub(crate) tilt: [f32; 2],
    /// How much the pointer stirs the glass, 0 to 1: how fast it goes, eased.
    pub(crate) stir: f32,
    /// Where the pointer was last pressed, in the picture's pixels, and how many seconds ago (1000: not lately).
    pub(crate) splash: [f32; 3],
}

struct Picture {
    raw: vk::Image,
    view: vk::ImageView,
    memory: Allocation,
}

/// The images the menu works in, for one size.
struct Images {
    size: (u32, u32),
    panel: (u32, u32),
    quarter: (u32, u32),
    shot: Picture,
    small: Picture,
    along: Picture,
    intent: Picture,
    relief: Picture,
    /// The game's picture under the panel as it came, for the polished faces to look through while the shot is
    /// drawn over.
    still: Picture,
    set: vk::DescriptorSet,
    /// Not yet in the general layout, nor wiped.
    fresh: bool,
}

struct Staging {
    raw: vk::Buffer,
    size: u64,
    memory: Allocation,
}

struct Slot {
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
    frame: u32,
    staging: Option<Staging>,
}

pub struct Painter {
    device: ash::Device,
    /// Let go only once the card is done with all it made.
    allocator: ManuallyDrop<Allocator>,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    sets: vk::DescriptorPool,
    slots: Vec<Slot>,
    images: Option<Images>,
    /// Images of another size, with the last frame that used them.
    leaving: Vec<(u32, Images)>,
    finished: (vk::Buffer, Allocation),
    /// The brightness behind the panel as each slot's frame adds it up, and how many pixels: on the card, and copied
    /// out where the CPU reads it (the adding itself goes across the bus far too slowly to do there).
    adding: (vk::Buffer, Allocation),
    measured: (vk::Buffer, Allocation),
    queries: Option<vk::QueryPool>,
    /// Nanoseconds to a tick of the card's clock.
    tick: f32,
    frame: u32,
    /// Milliseconds the last measured frame of the menu took on the card, as bits.
    pub(crate) took: Arc<AtomicU32>,
    /// The mean brightness behind the panel in the last frame the card finished, 0 to 1, as bits; NaN before one.
    pub(crate) seen: Arc<AtomicU32>,
}

fn error(what: &str) -> impl Fn(vk::Result) -> String + '_ {
    move |result| format!("{what}: {result}")
}

/// Waits for everything before to be written before anything after begins.
fn barrier(device: &ash::Device, commands: vk::CommandBuffer) {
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

const COLOR: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};
const LAYERS: vk::ImageSubresourceLayers = vk::ImageSubresourceLayers {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    mip_level: 0,
    base_array_layer: 0,
    layer_count: 1,
};

impl Painter {
    pub fn new(card: &specter_render::Device) -> Result<Self, String> {
        let device = card.device.clone();
        // SAFETY: the handles are live by the maker's word; everything made here is destroyed with the painter.
        unsafe {
            let properties = card.instance.get_physical_device_properties(card.physical);
            let families = card.instance.get_physical_device_queue_family_properties(card.physical);
            let timed = families
                .get(card.family as usize)
                .is_some_and(|family| family.timestamp_valid_bits > 0);
            let allocator = Allocator::new(&AllocatorCreateDesc {
                instance: card.instance.clone(),
                device: device.clone(),
                physical_device: card.physical,
                debug_settings: Default::default(),
                buffer_device_address: false,
                allocation_sizes: Default::default(),
            })
            .map_err(|error| format!("the menu's memory: {error}"))?;
            let bindings: Vec<_> = (0..7)
                .map(|binding| {
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(binding)
                        .descriptor_type(if binding == 4 {
                            vk::DescriptorType::STORAGE_BUFFER
                        } else {
                            vk::DescriptorType::STORAGE_IMAGE
                        })
                        .descriptor_count(1)
                        .stage_flags(vk::ShaderStageFlags::COMPUTE)
                })
                .collect();
            let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
            let set_layout =
                device.create_descriptor_set_layout(&info, None).map_err(error("bindings"))?;
            let range = vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
                .size(size_of::<Push>() as u32);
            let info = vk::PipelineLayoutCreateInfo::default()
                .set_layouts(std::slice::from_ref(&set_layout))
                .push_constant_ranges(std::slice::from_ref(&range));
            let layout = device.create_pipeline_layout(&info, None).map_err(error("layout"))?;
            let code: Vec<u32> =
                SPIRV.as_chunks().0.iter().map(|word| u32::from_le_bytes(*word)).collect();
            let module = device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)
                .map_err(error("shader"))?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(module)
                .name(c"main");
            let info = vk::ComputePipelineCreateInfo::default().stage(stage).layout(layout);
            let made = device.create_compute_pipelines(vk::PipelineCache::null(), &[info], None);
            device.destroy_shader_module(module, None);
            let pipeline = made.map_err(|(_, result)| format!("pipeline: {result}"))?[0];
            let sizes = [
                vk::DescriptorPoolSize {
                    ty: vk::DescriptorType::STORAGE_IMAGE,
                    descriptor_count: 48,
                },
                vk::DescriptorPoolSize {
                    ty: vk::DescriptorType::STORAGE_BUFFER,
                    descriptor_count: 8,
                },
            ];
            let info = vk::DescriptorPoolCreateInfo::default()
                .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                .max_sets(8)
                .pool_sizes(&sizes);
            let sets = device.create_descriptor_pool(&info, None).map_err(error("binding pool"))?;
            let mut slots = Vec::new();
            for _ in 0..SLOTS {
                let info = vk::CommandPoolCreateInfo::default().queue_family_index(card.family);
                let pool =
                    device.create_command_pool(&info, None).map_err(error("command pool"))?;
                let info = vk::CommandBufferAllocateInfo::default()
                    .command_pool(pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1);
                let commands =
                    device.allocate_command_buffers(&info).map_err(error("commands"))?[0];
                slots.push(Slot { pool, commands, frame: 0, staging: None });
            }
            let mut painter = Painter {
                device,
                allocator: ManuallyDrop::new(allocator),
                set_layout,
                layout,
                pipeline,
                sets,
                slots,
                images: None,
                leaving: Vec::new(),
                finished: (vk::Buffer::null(), Allocation::default()),
                adding: (vk::Buffer::null(), Allocation::default()),
                measured: (vk::Buffer::null(), Allocation::default()),
                queries: None,
                tick: properties.limits.timestamp_period,
                frame: 0,
                took: Arc::new(AtomicU32::new(0)),
                seen: Arc::new(AtomicU32::new(f32::NAN.to_bits())),
            };
            let usage = vk::BufferUsageFlags::TRANSFER_DST;
            let (raw, mut memory) =
                painter.buffer("menu finished", 4, usage, MemoryLocation::GpuToCpu)?;
            if let Some(bytes) = memory.mapped_slice_mut() {
                bytes[..4].fill(0);
            }
            painter.finished = (raw, memory);
            let size = SLOTS as u64 * 8;
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::TRANSFER_DST;
            painter.adding = painter.buffer("menu adding", size, usage, MemoryLocation::GpuOnly)?;
            let usage = vk::BufferUsageFlags::TRANSFER_DST;
            painter.measured =
                painter.buffer("menu measured", size, usage, MemoryLocation::GpuToCpu)?;
            if timed {
                let info = vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(2 * SLOTS as u32);
                painter.queries = painter.device.create_query_pool(&info, None).ok();
            }
            Ok(painter)
        }
    }

    fn buffer(
        &mut self,
        name: &str,
        size: u64,
        usage: vk::BufferUsageFlags,
        location: MemoryLocation,
    ) -> Result<(vk::Buffer, Allocation), String> {
        // SAFETY: a plain buffer; its memory is bound right after it is made.
        unsafe {
            let info = vk::BufferCreateInfo::default().size(size.max(16)).usage(usage);
            let raw = self.device.create_buffer(&info, None).map_err(error(name))?;
            let memory = self.allocator.allocate(&AllocationCreateDesc {
                name,
                requirements: self.device.get_buffer_memory_requirements(raw),
                location,
                linear: true,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            });
            let memory = match memory {
                Ok(memory) => memory,
                Err(failed) => {
                    self.device.destroy_buffer(raw, None);
                    return Err(format!("{name}: {failed}"));
                }
            };
            self.device
                .bind_buffer_memory(raw, memory.memory(), memory.offset())
                .map_err(error(name))?;
            Ok((raw, memory))
        }
    }

    fn picture(
        &mut self,
        name: &str,
        (width, height): (u32, u32),
        format: vk::Format,
        usage: vk::ImageUsageFlags,
    ) -> Result<Picture, String> {
        // SAFETY: a plain image; its memory is bound before the view is made.
        unsafe {
            let info = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(vk::Extent3D { width: width.max(1), height: height.max(1), depth: 1 })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .usage(usage | vk::ImageUsageFlags::STORAGE);
            let raw = self.device.create_image(&info, None).map_err(error(name))?;
            let memory = self.allocator.allocate(&AllocationCreateDesc {
                name,
                requirements: self.device.get_image_memory_requirements(raw),
                location: MemoryLocation::GpuOnly,
                linear: false,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            });
            let memory = match memory {
                Ok(memory) => memory,
                Err(failed) => {
                    self.device.destroy_image(raw, None);
                    return Err(format!("{name}: {failed}"));
                }
            };
            self.device
                .bind_image_memory(raw, memory.memory(), memory.offset())
                .map_err(error(name))?;
            let info = vk::ImageViewCreateInfo::default()
                .image(raw)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(COLOR);
            let view = self.device.create_image_view(&info, None).map_err(error(name))?;
            Ok(Picture { raw, view, memory })
        }
    }

    fn free_picture(&mut self, picture: Picture) {
        // SAFETY: the card is done with it.
        unsafe {
            self.device.destroy_image_view(picture.view, None);
            self.device.destroy_image(picture.raw, None);
        }
        let _ = self.allocator.free(picture.memory);
    }

    fn free_images(&mut self, images: Images) {
        // SAFETY: the card is done with the set.
        unsafe {
            let _ = self.device.free_descriptor_sets(self.sets, &[images.set]);
        }
        for picture in
            [images.shot, images.small, images.along, images.intent, images.relief, images.still]
        {
            self.free_picture(picture);
        }
    }

    fn make_images(&mut self, size: (u32, u32), panel: (u32, u32)) -> Result<Images, String> {
        let quarter = (size.0.div_ceil(4), size.1.div_ceil(4));
        let copied = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
        let shot = self.picture("menu shot", size, vk::Format::R32_UINT, copied)?;
        let soft = vk::Format::R16G16B16A16_SFLOAT;
        let small = self.picture("menu small", quarter, soft, vk::ImageUsageFlags::empty())?;
        let along = self.picture("menu along", quarter, soft, vk::ImageUsageFlags::empty())?;
        let intent = self.picture("menu intent", panel, vk::Format::R8G8B8A8_UNORM, copied)?;
        let relief = self.picture("menu relief", panel, vk::Format::R8G8B8A8_UNORM, copied)?;
        let still = self.picture("menu still", panel, vk::Format::R32_UINT, copied)?;
        // SAFETY: the set is written before any use, and its images live as long as it.
        let set = unsafe {
            let info = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(self.sets)
                .set_layouts(std::slice::from_ref(&self.set_layout));
            let set =
                self.device.allocate_descriptor_sets(&info).map_err(error("menu bindings"))?[0];
            let views = [shot.view, small.view, along.view, intent.view, relief.view, still.view];
            let infos: Vec<_> = views
                .iter()
                .map(|view| {
                    [vk::DescriptorImageInfo::default()
                        .image_view(*view)
                        .image_layout(vk::ImageLayout::GENERAL)]
                })
                .collect();
            let measured = [vk::DescriptorBufferInfo::default()
                .buffer(self.adding.0)
                .offset(0)
                .range(vk::WHOLE_SIZE)];
            let mut writes: Vec<_> = infos
                .iter()
                .enumerate()
                .map(|(at, info)| {
                    // (the images from the fifth on come after the buffer)
                    let binding = if at < 4 { at as u32 } else { at as u32 + 1 };
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(binding)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(info)
                })
                .collect();
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(&measured),
            );
            self.device.update_descriptor_sets(&writes, &[]);
            set
        };
        Ok(Images {
            size,
            panel,
            quarter,
            shot,
            small,
            along,
            intent,
            relief,
            still,
            set,
            fresh: true,
        })
    }

    fn done(&self, frame: u32) -> bool {
        let finished = self
            .finished
            .1
            .mapped_ptr()
            // SAFETY: the card writes the whole number at once; it is read anew each time.
            .map_or(0, |at| unsafe { at.as_ptr().cast::<u32>().read_volatile() });
        frame == 0 || finished.wrapping_sub(frame) as i32 >= 0
    }

    fn wait(&self, frame: u32, longest: Duration) -> bool {
        let start = Instant::now();
        while !self.done(frame) {
            if start.elapsed() > longest {
                return false;
            }
            std::thread::sleep(Duration::from_micros(100));
        }
        true
    }

    /// Records the menu over `image`, which is in the general layout, and gives the commands to hand in after what
    /// came before; a null one where there is nothing to hand in.
    pub fn record(&mut self, image: vk::Image, job: &mut Job) -> Result<vk::CommandBuffer, String> {
        let number = self.frame.wrapping_add(1).max(1);
        let at = number as usize % SLOTS;
        // (the card is four frames behind: the menu misses one rather than hold the game)
        if !self.wait(self.slots[at].frame, Duration::from_millis(50)) {
            return Ok(vk::CommandBuffer::null());
        }
        if self.slots[at].frame != 0
            && let Some(added) = self.measured.1.mapped_slice()
        {
            let word = |at: usize| {
                u32::from_le_bytes([added[at], added[at + 1], added[at + 2], added[at + 3]])
            };
            let (sum, count) = (word(at * 8), word(at * 8 + 4));
            if count > 0 {
                let mean = sum as f32 / count as f32 / 1024.0;
                self.seen.store(mean.to_bits(), Relaxed);
            }
        }
        if self.slots[at].frame != 0
            && let Some(queries) = self.queries
        {
            let mut ticks = [0u64; 2];
            // SAFETY: both were written by the slot's last frame, which is finished.
            let read = unsafe {
                self.device.get_query_pool_results(
                    queries,
                    at as u32 * 2,
                    &mut ticks,
                    vk::QueryResultFlags::TYPE_64,
                )
            };
            if read.is_ok() {
                let took = ticks[1].wrapping_sub(ticks[0]) as f32 * self.tick / 1e6;
                self.took.store(took.to_bits(), Relaxed);
            }
        }
        let leaving = std::mem::take(&mut self.leaving);
        for (frame, images) in leaving {
            if self.done(frame) {
                self.free_images(images);
            } else {
                self.leaving.push((frame, images));
            }
        }
        if self
            .images
            .as_ref()
            .is_none_or(|images| (images.size, images.panel) != (job.size, job.panel))
        {
            let made = self.make_images(job.size, job.panel)?;
            if let Some(old) = self.images.replace(made) {
                self.leaving.push((self.frame, old));
            }
        }
        if let Some((_, rows, cuts)) = &job.rows {
            let wanted = (rows.len() + cuts.len()) as u64;
            let slot = &mut self.slots[at];
            if slot.staging.as_ref().is_none_or(|staging| staging.size < wanted) {
                if let Some(old) = slot.staging.take() {
                    // SAFETY: the slot's last frame is finished.
                    unsafe { self.device.destroy_buffer(old.raw, None) };
                    let _ = self.allocator.free(old.memory);
                }
                let size = wanted.max(u64::from(job.panel.0) * u64::from(job.panel.1) * 8);
                let usage = vk::BufferUsageFlags::TRANSFER_SRC;
                let (raw, memory) =
                    self.buffer("menu staging", size, usage, MemoryLocation::CpuToGpu)?;
                self.slots[at].staging = Some(Staging { raw, size, memory });
            }
            let staging = self.slots[at].staging.as_mut().ok_or("no staging")?;
            let bytes = staging.memory.mapped_slice_mut().ok_or("staging the CPU cannot reach")?;
            bytes[..rows.len()].copy_from_slice(rows);
            bytes[rows.len()..rows.len() + cuts.len()].copy_from_slice(cuts);
        }
        let device = &self.device;
        let slot = &self.slots[at];
        let commands = slot.commands;
        let Some(images) = &mut self.images else { return Ok(vk::CommandBuffer::null()) };
        // SAFETY: the slot's last frame is finished, so its pool and staging are free; everything recorded here lives
        // until this frame is finished too, as `leaving` sees to.
        unsafe {
            device
                .reset_command_pool(slot.pool, vk::CommandPoolResetFlags::empty())
                .map_err(error("reset"))?;
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            device.begin_command_buffer(commands, &begin).map_err(error("begin"))?;
            if let Some(queries) = self.queries {
                device.cmd_reset_query_pool(commands, queries, at as u32 * 2, 2);
                device.cmd_write_timestamp2(
                    commands,
                    vk::PipelineStageFlags2::NONE,
                    queries,
                    at as u32 * 2,
                );
            }
            if images.fresh {
                images.fresh = false;
                let all = [
                    images.shot.raw,
                    images.small.raw,
                    images.along.raw,
                    images.intent.raw,
                    images.relief.raw,
                    images.still.raw,
                ];
                let barriers: Vec<_> = all
                    .iter()
                    .map(|image| {
                        vk::ImageMemoryBarrier2::default()
                            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                            .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                            .dst_access_mask(
                                vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE,
                            )
                            .old_layout(vk::ImageLayout::UNDEFINED)
                            .new_layout(vk::ImageLayout::GENERAL)
                            .image(*image)
                            .subresource_range(COLOR)
                    })
                    .collect();
                device.cmd_pipeline_barrier2(
                    commands,
                    &vk::DependencyInfo::default().image_memory_barriers(&barriers),
                );
                let clear = vk::ClearColorValue { float32: [0.0; 4] };
                for image in [images.intent.raw, images.relief.raw] {
                    device.cmd_clear_color_image(
                        commands,
                        image,
                        vk::ImageLayout::GENERAL,
                        &clear,
                        &[COLOR],
                    );
                }
                barrier(device, commands);
            }
            if let (Some((first, rows, _)), Some(staging)) = (&job.rows, &slot.staging) {
                let count = rows.len() as u32 / (job.panel.0 * 4).max(1);
                let region = vk::BufferImageCopy::default()
                    .image_subresource(LAYERS)
                    .image_offset(vk::Offset3D { x: 0, y: *first as i32, z: 0 })
                    .image_extent(vk::Extent3D { width: job.panel.0, height: count, depth: 1 });
                if count > 0 {
                    for (image, from) in [(images.intent.raw, 0), (images.relief.raw, rows.len())] {
                        device.cmd_copy_buffer_to_image(
                            commands,
                            staging.raw,
                            image,
                            vk::ImageLayout::GENERAL,
                            &[region.buffer_offset(from as u64)],
                        );
                    }
                }
            }
            device.cmd_fill_buffer(commands, self.adding.0, at as u64 * 8, 8, 0);
            let general = vk::ImageLayout::GENERAL;
            let whole = vk::ImageCopy::default()
                .src_subresource(LAYERS)
                .dst_subresource(LAYERS)
                .extent(vk::Extent3D { width: job.size.0, height: job.size.1, depth: 1 });
            device.cmd_copy_image(commands, image, general, images.shot.raw, general, &[whole]);
            let corner = vk::Offset3D { x: job.corner.0 as i32, y: job.corner.1 as i32, z: 0 };
            let panel = vk::Extent3D { width: job.panel.0, height: job.panel.1, depth: 1 };
            if job.look != 0 {
                let under = vk::ImageCopy::default()
                    .src_subresource(LAYERS)
                    .src_offset(corner)
                    .dst_subresource(LAYERS)
                    .extent(panel);
                device.cmd_copy_image(
                    commands,
                    image,
                    general,
                    images.still.raw,
                    general,
                    &[under],
                );
            }
            barrier(device, commands);
            device.cmd_bind_pipeline(commands, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            let sets = [images.set];
            device.cmd_bind_descriptor_sets(
                commands,
                vk::PipelineBindPoint::COMPUTE,
                self.layout,
                0,
                &sets,
                &[],
            );
            let mut push = Push {
                size: [job.size.0 as i32, job.size.1 as i32],
                quarter: [images.quarter.0 as i32, images.quarter.1 as i32],
                corner: [job.corner.0 as i32, job.corner.1 as i32],
                panel: [job.panel.0 as i32, job.panel.1 as i32],
                cursor: [job.cursor.0, job.cursor.1],
                mode: 0,
                packing: job.packing,
                stated: RED,
                frost: 1.0,
                scale: job.scale,
                slot: at as u32,
                light: job.light,
                cut: job.cut,
                kind: job.look | job.parts << 8,
                frame: job.frame,
                time: job.time,
                eye: job.eye,
                tilt: job.tilt,
                stir: job.stir,
                splash: job.splash,
            };
            for mode in 0..4 {
                push.mode = mode;
                let stage = vk::ShaderStageFlags::COMPUTE;
                device.cmd_push_constants(commands, self.layout, stage, 0, push.bytes());
                let (width, height) = if mode < 3 { images.quarter } else { job.panel };
                device.cmd_dispatch(commands, width.div_ceil(8), height.div_ceil(8), 1);
                barrier(device, commands);
            }
            let back = vk::ImageCopy::default()
                .src_subresource(LAYERS)
                .src_offset(corner)
                .dst_subresource(LAYERS)
                .dst_offset(corner)
                .extent(panel);
            device.cmd_copy_image(commands, images.shot.raw, general, image, general, &[back]);
            let added =
                vk::BufferCopy { src_offset: at as u64 * 8, dst_offset: at as u64 * 8, size: 8 };
            device.cmd_copy_buffer(commands, self.adding.0, self.measured.0, &[added]);
            barrier(device, commands);
            if let Some(queries) = self.queries {
                let stage = vk::PipelineStageFlags2::ALL_COMMANDS;
                device.cmd_write_timestamp2(commands, stage, queries, at as u32 * 2 + 1);
            }
            device.cmd_fill_buffer(commands, self.finished.0, 0, 4, number);
            let seen = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ)];
            device.cmd_pipeline_barrier2(
                commands,
                &vk::DependencyInfo::default().memory_barriers(&seen),
            );
            device.end_command_buffer(commands).map_err(error("end"))?;
        }
        self.slots[at].frame = number;
        self.frame = number;
        Ok(commands)
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        // (a card that never finishes keeps what it may still use: a leak, not a crash)
        if !self.wait(self.frame, Duration::from_secs(2)) {
            specter_core::say!("the menu's last frame never finished; its memory is left");
            return;
        }
        let device = self.device.clone();
        // SAFETY: the card is done with all of it.
        unsafe {
            for slot in std::mem::take(&mut self.slots) {
                device.destroy_command_pool(slot.pool, None);
                if let Some(staging) = slot.staging {
                    device.destroy_buffer(staging.raw, None);
                    let _ = self.allocator.free(staging.memory);
                }
            }
            for (_, images) in std::mem::take(&mut self.leaving) {
                self.free_images(images);
            }
            if let Some(images) = self.images.take() {
                self.free_images(images);
            }
            for kept in [&mut self.finished, &mut self.adding, &mut self.measured] {
                let (raw, memory) =
                    std::mem::replace(kept, (vk::Buffer::null(), Allocation::default()));
                device.destroy_buffer(raw, None);
                let _ = self.allocator.free(memory);
            }
            if let Some(queries) = self.queries {
                device.destroy_query_pool(queries, None);
            }
            device.destroy_descriptor_pool(self.sets, None);
            device.destroy_pipeline(self.pipeline, None);
            device.destroy_pipeline_layout(self.layout, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
            ManuallyDrop::drop(&mut self.allocator);
        }
    }
}

#[cfg(test)]
mod tests {
    use specter_core::spectral::{color, surface};

    /// The four numbers menu.slang gives `name`.
    fn shader_four(name: &str) -> [f64; 4] {
        let shader = include_str!("../shaders/menu.slang");
        let start = format!("static const float4 {name} = float4(");
        let from =
            shader.find(&start).unwrap_or_else(|| panic!("no {name} in menu.slang")) + start.len();
        let numbers: Vec<f64> = shader[from..]
            .split(')')
            .next()
            .unwrap_or_default()
            .split(',')
            .map(|number| number.trim().parse().unwrap())
            .collect();
        numbers.try_into().unwrap()
    }

    /// menu.slang's SPECTRUM_*: the spectra of red, green and blue on their own as spectral.rs's `surface` gives them,
    /// mixed so that through TO_COLOR they make red, green and blue again.
    #[test]
    fn spectra_are_specters() {
        let primaries = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(surface);
        // (what each makes, column by column, and the mix that undoes that)
        let made: [[f64; 3]; 3] = std::array::from_fn(|channel| {
            std::array::from_fn(|p| f64::from(color(&primaries[p])[channel]))
        });
        let m = made;
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        let undo: [[f64; 3]; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let (a, b, c, e) = ((j + 1) % 3, (j + 2) % 3, (i + 1) % 3, (i + 2) % 3);
                (m[a][c] * m[b][e] - m[a][e] * m[b][c]) / det
            })
        });
        for (channel, name) in ["RED", "GREEN", "BLUE"].iter().enumerate() {
            let low = shader_four(&format!("SPECTRUM_{name}_LOW"));
            let high = shader_four(&format!("SPECTRUM_{name}_HIGH"));
            for band in 0..8 {
                let wanted: f64 =
                    (0..3).map(|p| f64::from(primaries[p][band]) * undo[p][channel]).sum();
                let given = if band < 4 { low[band] } else { high[band - 4] };
                assert!((given - wanted).abs() < 1e-5, "{name} {band}: {given} for {wanted}");
            }
        }
        // Through TO_COLOR they make each of the three again
        for (channel, name) in ["RED", "GREEN", "BLUE"].iter().enumerate() {
            let low = shader_four(&format!("SPECTRUM_{name}_LOW"));
            let high = shader_four(&format!("SPECTRUM_{name}_HIGH"));
            let bands: [f32; 8] = std::array::from_fn(|band| {
                (if band < 4 { low[band] } else { high[band - 4] }) as f32
            });
            let made = color(&bands);
            for (other, value) in made.iter().enumerate() {
                let wanted = if other == channel { 1.0 } else { 0.0 };
                assert!((value - wanted).abs() < 1e-4, "{name}: {made:?}");
            }
        }
    }
}
