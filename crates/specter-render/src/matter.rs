//! Makes the pictures that say, for each place on a surface, which way it leans and what it is like, out of what the game
//! has of it.

use crate::gpu::{self, Buffer, Gpu, Held, Image, Work, full_barrier};
use crate::kernel::Kernel;
use crate::learned::{KINDS, Look, Net, Thought};
use crate::moving::{BASES, Drawn};
use crate::renderer::SLOTS;
use crate::store::{Answer, Maps, Shown, Still, Store};
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::say;
use specter_core::scene::{Blend, Gloss, Leans, Says};
use std::collections::HashMap;
use std::sync::Arc;

/// The largest such picture is this wide and high. What is larger is taken from a smaller level.
const MOST: u32 = 2048;
/// And so large is the largest that the network looks at.
pub const LOOKED_AT: u32 = 512;

/// What they are made of; textures are numbers in the store's list, or whatever else tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sources<Texture = u32> {
    pub size: [u32; 2],
    pub leans: Option<(Texture, Leans)>,
    pub mask: Option<(Texture, Says)>,
    /// And the bits of the powers it stands for where its red is nothing and where that is full.
    pub powers: Option<(Texture, [u32; 2])>,
    /// How high it is, and the bits of how deep that is at most.
    pub heights: Option<(Texture, u32)>,
    /// How rough it is where the mask is dark, how rough where it is bright, and how much of it is metal: the bits.
    pub numbers: [u32; 3],
    /// Its colours, and whether they come as light: what is in none of the others is told by those.
    pub color: Option<(Texture, bool)>,
    /// What else speaks for each kind of thing that it may be, as logarithms, sixteen steps to 1.
    pub hints: [i8; KINDS as usize],
    /// How large the picture is that the network looks at.
    pub looked_at: [u32; 2],
}

impl<Texture> Sources<Texture> {
    /// `sizes`: those of the textures that are named by the rest.
    pub fn new(sizes: impl IntoIterator<Item = [u32; 2]>, gloss: &Gloss, polished: f32) -> Self {
        let most = |a: [u32; 2], b: [u32; 2]| [a[0].max(b[0]), a[1].max(b[1])];
        Sources {
            size: sizes.into_iter().fold([1; 2], most).map(|side| side.min(MOST)),
            leans: None,
            mask: None,
            powers: None,
            heights: None,
            numbers: [gloss.rough, polished, gloss.metal].map(f32::to_bits),
            color: None,
            hints: [0; KINDS as usize],
            looked_at: [0; 2],
        }
    }

    /// The same for something whose colours, a texture of this size, tell more.
    pub fn colored(self, color: Texture, size: [u32; 2], linear: bool) -> Self {
        let looked_at = Net::fitting(size, LOOKED_AT);
        let size = std::array::from_fn(|i| self.size[i].max(looked_at[i]));
        Sources { size, color: Some((color, linear)), looked_at, ..self }
    }

    /// Nothing is different from place to place.
    pub fn even(&self) -> bool {
        let Sources { leans, mask, powers, heights, .. } = self;
        leans.is_none() && mask.is_none() && powers.is_none() && heights.is_none()
    }

    /// The same with no texture, if there is none that it is made of.
    fn alone(&self) -> Option<Sources> {
        let Sources { size, numbers, hints, looked_at, .. } = *self;
        let rest = Sources { size, numbers, hints, looked_at, ..Sources::NOTHING };
        self.even().then_some(rest)
    }

    /// About so much memory is needed to make them.
    pub fn bytes(&self) -> u64 {
        self.places() * (PLACE + 32 / 16) * 4 / 3
    }

    fn places(&self) -> u64 {
        u64::from(self.size[0]) * u64::from(self.size[1])
    }
}

pub struct Made {
    /// None: it is flat.
    pub bumps: Option<Image>,
    pub stuff: Image,
    /// How high it is in each place, and where the buffer is and the number in it that says how deep that is.
    pub heights: Option<(Image, (vk::Buffer, u64))>,
}

/// `Place` in shaders/matter.slang.
const PLACE: u64 = 32;
/// A block of 4 by 4 places, and one that has only heights.
const BLOCK: u64 = 16;
const HIGH_BLOCK: u64 = 8;
/// The largest picture of heights is this wide and high.
const HIGH_MOST: u32 = 1024;

/// `Job` there.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Job {
    from: u64,
    to: u64,
    last: u64,
    bumps: u64,
    stuff: u64,
    before: [u32; 2],
    size: [u32; 2],
    leans: i32,
    mask: i32,
    powers: i32,
    kind: u32,
    says: u32,
    rough: f32,
    polished: f32,
    metal: f32,
    step: u32,
    least: f32,
    most: f32,
    heights: i32,
    learned: u64,
    wide: [u32; 2],
    deep: f32,
    unused: u32,
}

/// `Job` in shaders/deepen.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Deepening {
    places: u64,
    high: u64,
    before: u64,
    blocks: u64,
    whole: u64,
    deep: u64,
    size: [u32; 2],
    size_before: [u32; 2],
    step: u32,
    odd: u32,
    wide: f32,
    across: f32,
    knows: u32,
    given: f32,
}

/// What it does.
mod step {
    pub const MATCH: u32 = 0;
    pub const START: u32 = 1;
    pub const FIT: u32 = 2;
    pub const HALVE: u32 = 3;
    pub const RANGE: u32 = 4;
    pub const PACK: u32 = 5;
    pub const TAKE: u32 = 6;
}

/// One level of what is made: how large it is, and where its places and its blocks begin.
struct Level {
    size: [u32; 2],
    places: u64,
    blocks: u64,
}

pub struct Matter {
    layout: vk::PipelineLayout,
    kernel: Kernel,
    deepen: Kernel,
}

impl Matter {
    /// `textures`: the layout of the store's list.
    pub fn new(gpu: &Gpu, textures: vk::DescriptorSetLayout) -> Result<Self> {
        let constants = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .size(size_of::<Job>() as u32);
        let code = include_bytes!(concat!(env!("OUT_DIR"), "/matter.spv"));
        // SAFETY: made from the live device, and kept until `free`.
        unsafe {
            let layout = gpu.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[textures])
                    .push_constant_ranges(&[constants]),
                None,
            )?;
            let deepen = include_bytes!(concat!(env!("OUT_DIR"), "/deepen.spv"));
            let deepen = Kernel::new(&gpu.device, layout, deepen)?;
            Ok(Matter { layout, kernel: Kernel::new(&gpu.device, layout, code)?, deepen })
        }
    }

    /// Records the making of all pictures, but of how high it is only if nothing better comes later: if this is the
    /// `last` time. The textures must be ready to be read.
    pub fn make(
        &self,
        work: &mut Work,
        textures: vk::DescriptorSet,
        from: &Sources,
        learned: Option<&Thought>,
        last: bool,
    ) -> Result<Made> {
        let gpu = work.gpu;
        let (levels, places, blocks) = levels(from.size);
        let Some(whole) = levels.last() else { return Err(Error("a picture of no size".into())) };
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let size = places * PLACE;
        let room = gpu.buffer("matter places", size, usage, MemoryLocation::GpuOnly)?;
        let (room, _) = (room.address, work.held.buffers.push(room));
        let usage = usage | vk::BufferUsageFlags::TRANSFER_SRC;
        let size = 2 * blocks * BLOCK;
        let packed = gpu.buffer("matter blocks", size, usage, MemoryLocation::GpuOnly)?;
        let (out, raw) = (packed.address, packed.raw);
        work.held.buffers.push(packed);

        let number = |texture: Option<u32>| texture.map_or(-1, |number| number as i32);
        let [rough, polished, metal] = from.numbers.map(f32::from_bits);
        let [least, most] = from.powers.map_or([0; 2], |(_, range)| range).map(f32::from_bits);
        let all = Job {
            last: room + whole.places * PLACE,
            leans: number(from.leans.map(|(texture, _)| texture)),
            mask: number(from.mask.map(|(texture, _)| texture)),
            powers: number(from.powers.map(|(texture, _)| texture)),
            least,
            most,
            kind: from.leans.map_or(0, |(_, kind)| kind as u32),
            says: from.mask.map_or(0, |(_, says)| says as u32),
            rough,
            polished,
            metal,
            heights: number(from.heights.map(|(texture, _)| texture)),
            deep: from.heights.map_or(0.0, |(_, deep)| f32::from_bits(deep)),
            learned: learned.map_or(0, |thought| thought.room),
            wide: learned.map_or([0; 2], |thought| thought.size),
            ..Job::zeroed()
        };
        let (device, commands) = (&gpu.device, work.commands);
        // SAFETY: the kernel and the list belong together, and all it writes to is held until the commands have run.
        unsafe {
            let point = vk::PipelineBindPoint::COMPUTE;
            device.cmd_bind_pipeline(commands, point, self.kernel.pipeline);
            device.cmd_bind_descriptor_sets(commands, point, self.layout, 0, &[textures], &[]);
        }
        let run = |job: Job, size: [u32; 2]| {
            let [across, down] = size.map(|side| side.div_ceil(8));
            // SAFETY: as above.
            unsafe {
                let (stage, bytes) = (vk::ShaderStageFlags::COMPUTE, bytemuck::bytes_of(&job));
                device.cmd_push_constants(commands, self.layout, stage, 0, bytes);
                device.cmd_dispatch(commands, across, down, 1);
            }
        };
        let mut before: Option<&Level> = None;
        for level in &levels {
            run(
                Job {
                    from: before.map_or(0, |before| room + before.places * PLACE),
                    to: room + level.places * PLACE,
                    before: before.map_or([0; 2], |before| before.size),
                    size: level.size,
                    step: u32::from(before.is_some()),
                    ..all
                },
                level.size,
            );
            full_barrier(device, commands);
            before = Some(level);
        }
        for level in &levels {
            let job = Job {
                from: room + level.places * PLACE,
                before: level.size,
                bumps: out + level.blocks * BLOCK,
                stuff: out + (blocks + level.blocks) * BLOCK,
                step: 2,
                ..all
            };
            run(job, level.size.map(|side| side.div_ceil(4)));
        }
        full_barrier(device, commands);
        let leans = from.leans.is_some() || from.heights.is_some() || learned.is_some();
        let heights = (last && leans)
            .then(|| self.deepen(work, &levels, room, from.heights.is_some(), &all))
            .transpose()?;
        let image = |work: &Work, name, format, first: u64| {
            image(work, (name, format), raw, &levels, (first, BLOCK))
        };
        let bumps =
            leans.then(|| image(work, "bumps", vk::Format::BC5_SNORM_BLOCK, 0)).transpose()?;
        let stuff = image(work, "stuff", vk::Format::BC3_UNORM_BLOCK, blocks)?;
        Ok(Made { bumps, stuff, heights })
    }

    /// Records the making of the picture of heights from what `make` found out about each place, which begins at `room`.
    /// `known`: that has the heights.
    fn deepen(
        &self,
        work: &mut Work,
        levels: &[Level],
        room: u64,
        known: bool,
        made: &Job,
    ) -> Result<(Image, (vk::Buffer, u64))> {
        let gpu = work.gpu;
        let count = |level: &Level| u64::from(level.size[0]) * u64::from(level.size[1]);
        let across = levels.first().map_or(1.0, |level| count(level) as f32).sqrt();
        let large = |level: &&Level| level.size.into_iter().max() > Some(HIGH_MOST);
        let levels = &levels[levels.iter().take_while(large).count()..];
        let [first, .., last] = levels else {
            return Err(Error("a surface too small to have a depth".into()));
        };
        let all = last.places + count(last) - first.places;
        let blocks = last.blocks + 1 - first.blocks;
        // Behind the blocks is what is found out about all of it, `Whole` in the shader, and how deep it is
        const WHOLE: u64 = 16;
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC;
        let heights = gpu.buffer("heights", all * 4, usage, MemoryLocation::GpuOnly)?;
        let high = heights.address;
        work.held.buffers.push(heights);
        let size = blocks * HIGH_BLOCK + 2 * WHOLE;
        let packed = gpu.buffer("height blocks", size, usage, MemoryLocation::GpuOnly)?;
        let (out, raw) = (packed.address, packed.raw);
        work.held.buffers.push(packed);
        let whole = (blocks * HIGH_BLOCK).next_multiple_of(WHOLE);
        let deep = whole + 16 - 4;

        let (device, commands) = (&gpu.device, work.commands);
        let of = |level: &Level, step: u32| Deepening {
            places: room + level.places * PLACE,
            high: high + (level.places - first.places) * 4,
            blocks: out + (level.blocks - first.blocks) * HIGH_BLOCK,
            whole: out + whole,
            deep: out + deep,
            size: level.size,
            step,
            wide: across / (count(level) as f32).sqrt(),
            across,
            knows: u32::from(known) | u32::from(made.learned != 0) << 1,
            given: made.deep,
            ..Deepening::zeroed()
        };
        let run = |job: Deepening, size: [u32; 2]| {
            let [across, down] = size.map(|side| side.div_ceil(8));
            // SAFETY: as in `make`, whose layout this kernel has too.
            unsafe {
                let (stage, bytes) = (vk::ShaderStageFlags::COMPUTE, bytemuck::bytes_of(&job));
                device.cmd_push_constants(commands, self.layout, stage, 0, bytes);
                device.cmd_dispatch(commands, across, down, 1);
            }
            full_barrier(device, commands);
        };
        // SAFETY: the kernel is kept until `free`.
        unsafe {
            let point = vk::PipelineBindPoint::COMPUTE;
            device.cmd_bind_pipeline(commands, point, self.deepen.pipeline);
        }
        // (small enough for one place to go over all of it)
        const SMALL: u32 = 128;
        let small = levels.iter().find(|level| level.size.into_iter().max() <= Some(SMALL));
        let small = small.unwrap_or(last);
        if known {
            run(of(first, step::TAKE), first.size);
        } else {
            run(of(small, step::MATCH), [1; 2]);
            let mut before: Option<&Level> = None;
            for level in levels.iter().rev() {
                let start = Deepening {
                    before: before.map_or(0, |before| high + (before.places - first.places) * 4),
                    size_before: before.map_or([0; 2], |before| before.size),
                    ..of(level, step::START)
                };
                run(start, level.size);
                const ROUNDS: u32 = 8;
                for odd in (0..ROUNDS).flat_map(|_| [0, 1]) {
                    run(Deepening { odd, ..of(level, step::FIT) }, level.size);
                }
                before = Some(level);
            }
        }
        for both in levels.windows(2) {
            let halve = Deepening {
                before: high + (both[0].places - first.places) * 4,
                size_before: both[0].size,
                ..of(&both[1], step::HALVE)
            };
            run(halve, both[1].size);
        }
        let range = Deepening { places: room + last.places * PLACE, ..of(small, step::RANGE) };
        run(range, [1; 2]);
        for level in levels {
            run(of(level, step::PACK), level.size.map(|side| side.div_ceil(4)));
        }
        let what = ("heights", vk::Format::BC4_UNORM_BLOCK);
        Ok((image(work, what, raw, levels, (0, HIGH_BLOCK))?, (raw, deep)))
    }

    pub fn free(&self, gpu: &Gpu) {
        // SAFETY: the caller knows the card is done with all that was made with it.
        unsafe {
            gpu.device.destroy_pipeline(self.kernel.pipeline, None);
            gpu.device.destroy_pipeline(self.deepen.pipeline, None);
            gpu.device.destroy_pipeline_layout(self.layout, None);
        }
    }
}

/// What is told of something the game draws, by textures of its own, for which there may be maps or not yet.
#[derive(Debug, Clone, Copy)]
pub struct Wish {
    from: Sources<u64>,
    /// What leans, the mask and the powers are read from, and its colours.
    shown: [Shown; INPUTS + 1],
}

/// What maps are made of, besides what the network says of the colours.
const INPUTS: usize = 3;

impl Wish {
    /// `None`: it is the same everywhere.
    pub fn of(draw: &Drawn) -> Option<Self> {
        // (what has fewer places than this has nothing to say but that there is nothing to say)
        const FLAT: u32 = 4;
        let (captured, finish) = (&draw.captured, &draw.finish);
        let there = |at: usize| {
            (captured.textures[at] != vk::ImageView::null()).then(|| captured.images[at])
        };
        let size = |at: usize| {
            let vk::Extent2D { width, height } = captured.sizes[at];
            [width, height]
        };
        let told = &finish.told;
        let fine = |at: usize| size(at).into_iter().max() > Some(FLAT);
        let leans = there(BASES).filter(|_| fine(BASES)).zip(told.leans);
        let powers = there(BASES + 2).zip(told.powers);
        let same = powers.is_none() && !tells_apart(finish.gloss.rough, told.polished);
        let mask = there(BASES + 1).zip(told.mask).filter(|_| !same);
        let used = [leans.is_some(), mask.is_some(), powers.is_some()];
        let sizes = (0..INPUTS).filter(|input| used[*input]).map(|input| size(BASES + input));
        // So close that nobody sees it, and not a map for each moment of something that changes all the time
        let near = |rough: f32| ((rough.max(0.02).ln() * 12.0).round() / 12.0).exp().min(1.0);
        let gloss = Gloss { rough: near(finish.gloss.rough), ..finish.gloss };
        let from = Sources {
            leans,
            mask,
            powers: powers.map(|(image, range)| (image, range.map(f32::to_bits))),
            ..Sources::new(sizes, &gloss, near(told.polished))
        };
        let solid = matches!(draw.blend, Blend::None | Blend::Cutout(_));
        let looked_at = told.lasts && solid && finish.lit() && !finish.shape && fine(0);
        let from = match there(0).filter(|_| looked_at) {
            Some(color) => from.colored(color, size(0), false),
            None => from,
        };
        let at = |at: usize| (captured.textures[at], captured.layouts[at]);
        let shown = [at(BASES), at(BASES + 1), at(BASES + 2), at(0)];
        (!from.even() || from.color.is_some()).then_some(Wish { from, shown })
    }

    /// The same with what it is made of by its numbers in the list of textures: some of those that are a frame's own,
    /// from `first` on.
    fn named(&self, store: &Store, slot: u32, first: usize) -> Result<Sources> {
        let from = &self.from;
        let name = |input: usize| store.name_own(slot, first + input, self.shown[input]);
        Ok(Sources {
            size: from.size,
            leans: from.leans.map(|(_, kind)| Ok::<_, Error>((name(0)?, kind))).transpose()?,
            mask: from.mask.map(|(_, says)| Ok::<_, Error>((name(1)?, says))).transpose()?,
            powers: from.powers.map(|(_, range)| Ok::<_, Error>((name(2)?, range))).transpose()?,
            heights: None,
            numbers: from.numbers,
            color: from.color.map(|(_, linear)| Ok::<_, Error>((name(3)?, linear))).transpose()?,
            hints: from.hints,
            looked_at: from.looked_at,
        })
    }
}

impl Sources {
    const NOTHING: Sources = Sources {
        size: [1; 2],
        leans: None,
        mask: None,
        powers: None,
        heights: None,
        numbers: [0; 3],
        color: None,
        hints: [0; KINDS as usize],
        looked_at: [0; 2],
    };

    /// What the network is asked, if it is.
    pub(crate) fn look(&self) -> Option<Look> {
        let (color, linear) = self.color?;
        let hints = self.hints.map(|hint| f32::from(hint) / 16.0);
        let [x, y] = self.looked_at;
        Some(Look { size: [x, y], color, linear, leans: self.leans, hints })
    }
}

/// What is known of each place on something, now and until `since`: a time as the renderer counts it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Worn {
    pub maps: Maps,
    pub before: Maps,
    pub since: f32,
}

impl Worn {
    pub const BARE: Worn = Worn { maps: Maps::NONE, before: Maps::NONE, since: -1.0 };
}

/// The maps of what the game draws: made when it is first drawn, and kept for as long as it is, and some time more. At
/// first by what the game says of it, then also by what the network sees in it.
#[derive(Default)]
pub struct Cache {
    frame: u32,
    time: f32,
    known: HashMap<Sources<u64>, Known>,
    wishes: Vec<Wish>,
    /// What there is something better for: once nobody wears it any more, and nobody sees it fade away, it goes.
    leaving: Vec<(f32, Option<Arc<Worn>>, Named)>,
    mind: Option<Mind>,
}

/// Images and their numbers in the list of textures.
pub type Named = Vec<(u32, Image)>;

struct Known {
    /// Who shows something with them has this too.
    worn: Arc<Worn>,
    images: Named,
    /// What comes next, and the frame that makes it.
    coming: Option<(u32, Maps, Named)>,
    /// The last frame that asked for them.
    last: u32,
    /// Nothing more will be known of it.
    full: bool,
}

/// What thinks about textures while the game goes on, a little in each frame.
struct Mind {
    /// Where it does.
    room: Buffer,
    now: Option<(Subject, Thought)>,
    /// So many frames it has waited to see again what else its maps are made of.
    waits: u32,
}

/// What it thinks about: something the game draws, or the next thing in the still scene.
enum Subject {
    Drawn(Sources<u64>),
    Still(Want),
}

/// Something in a still scene that the network is still to look at: what its maps are made of, then the materials that
/// wear them, and which of their two textures it is.
#[derive(Debug, Clone)]
pub struct Want {
    pub from: Sources,
    pub places: Vec<(u32, usize)>,
}

fn retire(images: Named, held: &mut Held) {
    for (number, image) in images {
        held.textures.push(number);
        held.images.push(image);
    }
}

/// So many are made in one frame at most, and no more than have so many places together, but for one that is larger.
const JOBS: usize = 8;
const PLACES: u64 = 1 << 20;

/// So many numbers of a frame's own part of the list of textures are kept for what its maps are made of, the last of them
/// for what is thought about.
pub const KEPT_FREE: u32 = ((JOBS + 1) * (INPUTS + 1)) as u32;

impl Cache {
    /// A frame begins. `time` is in seconds.
    pub fn begin(&mut self, frame: u32, time: f32) {
        (self.frame, self.time) = (frame, time);
        self.wishes.clear();
    }

    /// What there is for this, and whether that is all there will be. Otherwise more will be made.
    pub fn ask(&mut self, wish: &Wish) -> (Option<Arc<Worn>>, bool) {
        let Some(known) = self.known.get_mut(&wish.from) else {
            self.wishes.push(*wish);
            return (None, false);
        };
        known.last = self.frame;
        // (no frame on its way from before may come to see what is not there yet for it)
        let frame = self.frame;
        let there = |made: &u32| frame.wrapping_sub(*made) >= SLOTS as u32;
        if let Some((_, maps, images)) = known.coming.take_if(|(made, ..)| there(made)) {
            let next = Worn { maps, before: known.worn.maps, since: self.time };
            let old = std::mem::replace(&mut known.worn, Arc::new(next));
            let images = std::mem::replace(&mut known.images, images);
            if !images.is_empty() {
                self.leaving.push((self.time, Some(old), images));
            }
        }
        if !known.full && known.coming.is_none() {
            self.wishes.push(*wish);
        }
        (Some(known.worn.clone()), known.full && known.coming.is_none())
    }

    /// Records the making of what was asked for in this frame, and lets go of what nobody has asked for in a long time.
    /// `slot` is the number of the frame's part of the store's lists. The network does about `most` multiplications.
    pub fn make(
        &mut self,
        work: &mut Work,
        store: &Store,
        slot: u32,
        still: Option<&mut Still>,
        most: u64,
    ) -> Result<()> {
        let (mut jobs, mut places) = (0, 0);
        let wishes = std::mem::take(&mut self.wishes);
        for wish in &wishes {
            let from = &wish.from;
            if self.known.contains_key(from) {
                continue;
            }
            let full = from.color.is_none() || store.net.is_none();
            let mut coming = None;
            if !from.even() {
                if jobs == JOBS || (jobs > 0 && places + from.places() > PLACES) {
                    continue;
                }
                if jobs == 0 {
                    full_barrier(&work.gpu.device, work.commands);
                }
                let sources = wish.named(store, slot, jobs * (INPUTS + 1))?;
                (jobs, places) = (jobs + 1, places + from.places());
                let made = store.make_one(work, &sources, None);
                let made = made.unwrap_or_else(|error| {
                    say!("something drawn stays even: {error}");
                    (Maps::NONE, Vec::new())
                });
                coming = Some((self.frame, made.0, made.1));
            }
            let (worn, last) = (Arc::new(Worn::BARE), self.frame);
            self.known.insert(*from, Known { worn, images: Vec::new(), coming, last, full });
        }
        if let Some(net) = &store.net {
            self.think(work, store, net, slot, (&wishes, still), most)?;
        }
        // (what the network said of something is worth some memory)
        const FORGOTTEN: u32 = 1800;
        const FADED: f32 = 2.0;
        if self.frame.is_multiple_of(64) {
            let old = |from: &Sources<u64>, known: &mut Known| {
                let seen = known.full && from.color.is_some();
                let least = if seen { 12 * FORGOTTEN } else { FORGOTTEN };
                self.frame.wrapping_sub(known.last) > least && Arc::strong_count(&known.worn) == 1
            };
            for (_, known) in self.known.extract_if(old) {
                retire(known.images, work.held);
                known.coming.into_iter().for_each(|(_, _, images)| retire(images, work.held));
            }
            let gone = |(since, worn, _): &mut (f32, Option<Arc<Worn>>, Named)| {
                let worn = worn.as_ref().is_some_and(|worn| Arc::strong_count(worn) > 1);
                self.time - *since > FADED && !worn
            };
            self.leaving.extract_if(.., gone).for_each(|(_, _, images)| retire(images, work.held));
        }
        Ok(())
    }

    /// Goes on with what is thought about, or begins with something else: what the game draws comes before what stands
    /// still, as it was not there to be looked at while everything else was loaded.
    fn think(
        &mut self,
        work: &mut Work,
        store: &Store,
        net: &Net,
        slot: u32,
        (wishes, mut still): (&[Wish], Option<&mut Still>),
        most: u64,
    ) -> Result<()> {
        let gpu = work.gpu;
        if let Some(still) = still.as_deref_mut() {
            let old = still.put_on(store, self.frame, self.time)?;
            if !old.is_empty() {
                self.leaving.push((self.time, None, old));
            }
        }
        let mine = JOBS * (INPUTS + 1);
        let known = &self.known;
        let open = |wish: &&Wish| {
            let known = known.get(&wish.from);
            known.is_some_and(|known| !known.full && known.coming.is_none())
        };
        let idle = self.mind.as_ref().is_none_or(|mind| mind.now.is_none());
        let mut next = || {
            let drawn = wishes.iter().find(open).map(|wish| {
                let named = wish.named(store, slot, mine)?;
                Ok::<_, Error>((Subject::Drawn(wish.from), named))
            });
            drawn.or_else(|| {
                let want = still.as_deref_mut().and_then(|still| still.wants.pop_front())?;
                let from = want.from;
                Some(Ok((Subject::Still(want), from)))
            })
        };
        if idle {
            let Some((subject, from)) = next().transpose()? else { return Ok(()) };
            let Some(look) = from.look() else { return Ok(()) };
            let mind = match &mut self.mind {
                Some(mind) => mind,
                none => {
                    let room = net.room(gpu, [LOOKED_AT; 2])?;
                    none.insert(Mind { room, now: None, waits: 0 })
                }
            };
            (mind.now, mind.waits) = (Some((subject, net.look(&look, mind.room.address))), 0);
        }
        let Some(mind) = &mut self.mind else { return Ok(()) };
        let Some((subject, thought)) = &mut mind.now else { return Ok(()) };
        if !thought.done() {
            full_barrier(&gpu.device, work.commands);
            net.go_on(gpu, work.commands, store.texture_set, thought, most);
        }
        if !thought.done() {
            return Ok(());
        }
        match subject {
            Subject::Drawn(from) => {
                // (the textures of what the game draws are only known while it does)
                let asked = wishes.iter().find(|wish| wish.from == *from);
                let sources = match asked {
                    Some(wish) => Some(wish.named(store, slot, mine)?),
                    None => from.alone(),
                };
                const PATIENCE: u32 = 60;
                let Some(sources) = sources else {
                    mind.waits += 1;
                    if mind.waits > PATIENCE {
                        mind.now = None;
                    }
                    return Ok(());
                };
                let made = store.make_one(work, &sources, Some(thought));
                if let Some(known) = self.known.get_mut(from) {
                    match made {
                        Ok((maps, images)) => known.coming = Some((self.frame, maps, images)),
                        Err(error) => say!("something drawn is not recognised: {error}"),
                    }
                    known.full = true;
                } else if let Ok((_, images)) = made {
                    retire(images, work.held);
                }
            }
            Subject::Still(want) => match store.make_one(work, &want.from, Some(thought)) {
                Ok((maps, images)) => {
                    if let Some(still) = still {
                        let places = std::mem::take(&mut want.places);
                        still.coming.push_back(Answer { frame: self.frame, places, maps, images });
                    } else {
                        retire(images, work.held);
                    }
                }
                Err(error) => say!("a surface is not recognised: {error}"),
            },
        }
        mind.now = None;
        Ok(())
    }

    /// The still scene is another one from here on.
    pub fn forget_still(&mut self) {
        if let Some(mind) = &mut self.mind {
            mind.now.take_if(|(subject, _)| matches!(subject, Subject::Still(_)));
        }
    }

    pub fn retire(&mut self, held: &mut Held) {
        self.wishes.clear();
        for (_, known) in self.known.drain() {
            retire(known.images, held);
            known.coming.into_iter().for_each(|(_, _, images)| retire(images, held));
        }
        self.leaving.drain(..).for_each(|(_, _, images)| retire(images, held));
        held.buffers.extend(self.mind.take().map(|mind| mind.room));
    }
}

/// Whether anyone can see where a surface is so rough, and where it is so.
pub fn tells_apart(rough: f32, polished: f32) -> bool {
    (rough - polished).abs() > 0.01
}

/// All levels of a picture down to a single place, and how many places and blocks there are in them.
fn levels(size: [u32; 2]) -> (Vec<Level>, u64, u64) {
    let (mut places, mut blocks) = (0, 0);
    let count = size[0].max(size[1]).max(1).ilog2() + 1;
    let levels = (0..count).map(|level| {
        let size = size.map(|side| (side >> level).max(1));
        let one = Level { size, places, blocks };
        let area = |size: [u32; 2]| u64::from(size[0]) * u64::from(size[1]);
        places += area(size);
        blocks += area(size.map(|side| side.div_ceil(4)));
        one
    });
    (levels.collect(), places, blocks)
}

/// Makes an image of `blocks`: the number of the first in the buffer, and how large each is.
fn image(
    work: &Work,
    (name, format): (&str, vk::Format),
    from: vk::Buffer,
    levels: &[Level],
    blocks: (u64, u64),
) -> Result<Image> {
    let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
    let [width, height] = levels.first().map_or([1; 2], |level| level.size);
    let extent = vk::Extent2D { width, height };
    let image = work.gpu.image(name, extent, format, levels.len() as u32, usage)?;
    fill(work, &image, from, levels, blocks);
    Ok(image)
}

/// Puts blocks into an image, and makes it ready to be read.
fn fill(work: &Work, image: &Image, from: vk::Buffer, levels: &[Level], (first, size): (u64, u64)) {
    let (device, commands) = (&work.gpu.device, work.commands);
    let zero = levels.first().map_or(0, |level| level.blocks);
    let copies: Vec<_> = (0..)
        .zip(levels)
        .map(|(number, level)| {
            let [width, height] = level.size;
            vk::BufferImageCopy::default()
                .buffer_offset((first + level.blocks - zero) * size)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .mip_level(number)
                        .layer_count(1),
                )
                .image_extent(vk::Extent3D { width, height, depth: 1 })
        })
        .collect();
    let (mips, write) = (levels.len() as u32, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
    gpu::transition(device, commands, image.raw, mips, vk::ImageLayout::UNDEFINED, write);
    // SAFETY: the buffer holds all blocks of each level, as `levels` counts them.
    unsafe { device.cmd_copy_buffer_to_image(commands, from, image.raw, write, &copies) };
    let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
    gpu::transition(device, commands, image.raw, mips, write, read);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_lie_one_after_another() {
        // (more than this is not to be had from every card)
        assert_eq!((size_of::<Job>(), size_of::<Deepening>()), (128, 88));
        let (all, places, blocks) = levels([8, 2]);
        let sizes: Vec<_> = all.iter().map(|level| level.size).collect();
        assert_eq!(sizes, [[8, 2], [4, 1], [2, 1], [1, 1]]);
        assert_eq!((all[3].places, all[3].blocks), (22, 4));
        assert_eq!((places, blocks), (23, 5));
    }
}
