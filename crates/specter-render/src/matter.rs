//! Makes the pictures that say, for each place on a surface, which way it leans and what it is like, out of what the game
//! has of it.

use crate::gpu::{self, Buffer, Gpu, Held, Image, Work, full_barrier, to_half};
use crate::kernel::Kernel;
use crate::learned::{Fine, Look, MARGIN, Net, Thought};
use crate::moving::{BASES, Drawn};
use crate::renderer::SLOTS;
use crate::shelf;
use crate::shelf::{Coming, Name, Shelf};
use crate::store::{Answer, Maps, Shown, Still, Store};
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::clues::{Clue, Clues};
use specter_core::say;
use specter_core::scene::{Blend, Gloss, Leans, Says};
use std::collections::{HashMap, VecDeque};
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
    /// What else there is to tell by what it is made of.
    pub clues: Clues,
    /// How large the picture is that the network looks at.
    pub looked_at: [u32; 2],
    /// How its colours are to be drawn finer than they are.
    pub fine: Option<Fine>,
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
            clues: Clues::default(),
            looked_at: [0; 2],
            fine: None,
        }
    }

    /// The same for something whose colours, a texture of this size, tell more.
    pub fn colored(self, color: Texture, size: [u32; 2], linear: bool, mut clues: Clues) -> Self {
        let looked_at = Net::fitting(size, LOOKED_AT);
        clues.size(size);
        let size = std::array::from_fn(|i| self.size[i].max(looked_at[i]));
        Sources { size, color: Some((color, linear)), clues, looked_at, ..self }
    }

    /// The same with its colours, a texture of this size, drawn finer. `free`: their alpha says nothing.
    pub fn finer(self, size: [u32; 2], free: bool) -> Self {
        // (what the game itself has of how it leans may say more than the colours can)
        let most = |size: [u32; 2]| size[0].max(size[1]);
        let told = self.leans.is_some() && most(self.size) > most(size).max(most(self.looked_at));
        Sources { fine: Fine::of(size, free && !told), ..self }
    }

    /// Nothing is different from place to place.
    pub fn even(&self) -> bool {
        let Sources { leans, mask, powers, heights, .. } = self;
        leans.is_none() && mask.is_none() && powers.is_none() && heights.is_none()
    }

    /// Something may be different from place to place: the game says so, or its colours may show it. Then something is
    /// made of it at once, before the network has looked at it.
    pub fn varies(&self) -> bool {
        !self.even() || self.color.is_some()
    }

    /// Its colours, where they are all there is to tell how it leans: then that is guessed from them until the network
    /// has looked.
    fn guessed(&self) -> Option<(Texture, bool)>
    where
        Texture: Copy,
    {
        self.color.filter(|_| self.leans.is_none() && self.heights.is_none())
    }

    /// The same with no texture, if there is none that it is made of.
    fn alone(&self) -> Option<Sources> {
        let Sources { size, numbers, clues, looked_at, .. } = *self;
        // (it was drawn finer already, if it was to be)
        let fine = self.fine;
        self.even().then(|| Sources { size, numbers, clues, looked_at, fine, ..Sources::nothing() })
    }

    /// What else there is to it than what its pictures show, as bytes.
    pub fn but_pictures(&self) -> Vec<u8> {
        let Sources { size, leans, mask, powers, heights, numbers, color, clues, looked_at, fine } =
            self;
        let none = [u32::MAX; 2];
        let numbers = [
            *size,
            *looked_at,
            [numbers[0], numbers[1]],
            [numbers[2], color.as_ref().map_or(u32::MAX, |(_, linear)| u32::from(*linear))],
            leans.as_ref().map_or(none, |(_, kind)| [*kind as u32, 0]),
            mask.as_ref().map_or(none, |(_, says)| [*says as u32, 0]),
            powers.as_ref().map_or(none, |(_, range)| *range),
            heights.as_ref().map_or(none, |(_, deep)| [*deep, 0]),
            fine.map_or(none, |fine| fine.size),
            fine.map_or(none, |fine| [u32::from(fine.half), u32::from(fine.heights)]),
        ];
        let numbers = numbers.as_flattened().iter().copied().chain(clues.numbers());
        numbers.flat_map(u32::to_le_bytes).collect()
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
    /// What each part of it is made of, and which way what is drawn there runs; where that is known.
    pub grain: Option<Image>,
    /// Its colours drawn finer.
    pub fine: Option<(Image, Fine)>,
    /// All of it for `restore`, once the commands have run, if that was wished.
    pub kept: Option<Kept>,
}

/// What was made, where the CPU can read it.
pub struct Kept {
    acoustic: Option<(Arc<[std::sync::atomic::AtomicU8]>, Vec<(u32, usize)>)>,
    /// What its file begins with.
    head: &'static [u8; 8],
    /// How large the pictures are, and how large that of the grain is; then how large the texture was that was drawn finer,
    /// and how: the bits of `fine`. Of one drawn finer still, only how large that texture was and how.
    sizes: [[u32; 2]; 4],
    blocks: Buffer,
}

/// What a file begins with that has such pictures: this, then how large they are.
const HEAD: &[u8; 8] = b"specter3";
const HEADED: usize = HEAD.len() + 32;
/// And one that has a texture that DAT drew finer still (crate::dat).
const FINEST: &[u8; 8] = b"finest01";

mod fine {
    pub const THERE: u32 = 1;
    pub const HALF: u32 = 2;
    pub const HEIGHTS: u32 = 4;
    pub const LINEAR: u32 = 8;
}

/// What its picture is like: one whose colours come as light, if the game's do.
fn finer(linear: bool) -> (&'static str, vk::Format) {
    ("finer", if linear { vk::Format::BC3_SRGB_BLOCK } else { vk::Format::BC3_UNORM_BLOCK })
}

/// The bits that say how a texture was drawn finer.
fn how(fine: &Fine, linear: bool) -> u32 {
    let half = if fine.half { fine::HALF } else { 0 };
    let heights = if fine.heights { fine::HEIGHTS } else { 0 };
    let linear = if linear { fine::LINEAR } else { 0 };
    fine::THERE | half | heights | linear
}

/// Records the making of the picture of a texture drawn finer still, out of what `thought` made; and all of it, once the
/// commands have run, if `keep`.
pub fn finest(
    work: &mut Work,
    thought: &Thought,
    keep: bool,
) -> Result<((Image, Fine), Option<Kept>)> {
    let (fine, at) = thought.fine.ok_or_else(|| Error("nothing drawn finer still".into()))?;
    let (levels, what) = (levels(fine.drawn()).0, finer(thought.linear));
    let made = image(work, what, thought.raw, &levels, (at / BLOCK, BLOCK))?;
    let size = fine.bytes();
    let told = vk::BufferUsageFlags::TRANSFER_DST;
    let to =
        keep.then(|| work.gpu.buffer("kept finer still", size, told, MemoryLocation::GpuToCpu));
    let kept = match to.transpose() {
        Ok(kept) => kept,
        Err(error) => {
            work.held.images.push(made);
            return Err(error);
        }
    };
    let kept = kept.map(|to| {
        let copy = [vk::BufferCopy { src_offset: at, dst_offset: 0, size }];
        // SAFETY: both are as large as that, and held until the commands have run.
        unsafe { work.gpu.device.cmd_copy_buffer(work.commands, thought.raw, to.raw, &copy) };
        let sizes = [fine.size, [how(&fine, thought.linear), 0], [0; 2], [0; 2]];
        Kept { acoustic: None, head: FINEST, sizes, blocks: to }
    });
    Ok(((made, fine), kept))
}

/// The same out of what was kept of it.
pub fn restore_finest(work: &mut Work, kept: &[u8]) -> Result<(Image, Fine)> {
    let bad = || Error("what was kept is broken".into());
    let (head, data) = kept.split_at_checked(HEADED).ok_or_else(bad)?;
    let (name, sizes) = head.split_at(FINEST.len());
    let side = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| sizes[at * 4 + i]));
    let how = side(2);
    let fine = Fine::of([side(0), side(1)], how & fine::HEIGHTS != 0).ok_or_else(bad)?;
    if name != FINEST || how & fine::THERE == 0 || fine.half != (how & fine::HALF != 0) {
        return Err(bad());
    }
    if data.len() as u64 != fine.bytes() {
        return Err(bad());
    }
    let from = work.gpu.staging("kept", data)?;
    let (raw, _) = (from.raw, work.held.buffers.push(from));
    let levels = levels(fine.drawn()).0;
    let made = image(work, finer(how & fine::LINEAR != 0), raw, &levels, (0, BLOCK))?;
    Ok((made, fine))
}

/// The first byte of each four-byte grain cell holds the network's class / 15.
/// Sample the existing readback, including cache hits. Never wait for a GPU query.
pub(crate) fn classify(bytes: &[u8], kinds: &[std::sync::atomic::AtomicU8], places: &[(u32,usize)]) {
    if !bytes.starts_with(HEAD) || bytes.len() < HEADED { return }
    let side = |i| u32::from_le_bytes(bytes[i..i+4].try_into().unwrap());
    let size = [side(8),side(12)];
    let cells = [side(16),side(20)];
    if size.into_iter().chain(cells).any(|x| x == 0 || x > MOST) { return }
    let (levels,_,blocks) = levels(size);
    let at = HEADED + (2 * blocks * BLOCK + whole(high_levels(&levels)) + WHOLE) as usize;
    let n = (cells[0] * cells[1]) as usize;
    let Some(data) = bytes.get(at..at+n*4) else {return};
    let mut votes = [0u32;16];
    for cell in data.chunks_exact(4).step_by((n/512).max(1)) {
        votes[(cell[0] / 17) as usize] += 1;
    }
    let best = votes.iter().enumerate().max_by_key(|(_,v)| *v).unwrap().0;
    for &(mat, layer) in places {
        if layer==0 && let Some(v)=kinds.get(mat as usize) {
            v.store(best as u8, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

impl Kept {
    /// As `restore` takes it.
    pub fn bytes(&mut self) -> Option<Vec<u8>> {
        let sizes = self.sizes.map(|size| size.map(u32::to_le_bytes));
        let blocks = self.blocks.bytes()?;
        let bytes = [self.head, sizes.as_flattened().as_flattened(), blocks].concat();
        if let Some((table, places)) = self.acoustic.take() {
            classify(&bytes, &table, &places);
        }
        Some(bytes)
    }

    pub fn buffer(self) -> Buffer {
        self.blocks
    }
}

/// `Place` in shaders/matter.slang.
const PLACE: u64 = 32;
/// `Job::wide` without the network's answer, where nothing is to be guessed from the colours (shaders/matter.slang).
const NO_COLORS: u32 = u32::MAX;
/// A block of 4 by 4 places, and one that has only heights.
pub const BLOCK: u64 = 16;
const HIGH_BLOCK: u64 = 8;
/// The largest picture of heights is this wide and high.
const HIGH_MOST: u32 = 1024;

/// Of so many places across and down there is one in the picture of the grain, with so many bytes.
const CELL: u32 = 4;
const CELL_BYTES: u64 = 4;

/// Those of a picture's levels that its heights have too.
fn high_levels(levels: &[Level]) -> &[Level] {
    let large = |level: &&Level| level.size.into_iter().max() > Some(HIGH_MOST);
    &levels[levels.iter().take_while(large).count()..]
}

/// Behind the blocks of heights is what is found out about all of it, `Whole` in the shader, with how deep it is as its
/// last number.
const WHOLE: u64 = 16;

/// Where that begins, behind the blocks of these levels.
fn whole(high: &[Level]) -> u64 {
    let blocks = high.first().zip(high.last()).map_or(0, |(a, b)| b.blocks + 1 - a.blocks);
    (blocks * HIGH_BLOCK).next_multiple_of(WHOLE)
}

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
    used: u32,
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

/// What the two kernels do besides: `Job::step`, then that of `Deepening`.
mod made {
    pub const HALVE: u32 = 1;
    pub const PACK: u32 = 2;
    pub const GRAIN: u32 = 3;
}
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
pub struct Level {
    pub size: [u32; 2],
    places: u64,
    pub blocks: u64,
}

/// What makes the pictures.
pub const CODE: [&[u8]; 2] = [
    include_bytes!(concat!(env!("OUT_DIR"), "/matter.spv")),
    include_bytes!(concat!(env!("OUT_DIR"), "/deepen.spv")),
];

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
        // SAFETY: made from the live device, and kept until `free`.
        unsafe {
            let layout = gpu.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[textures])
                    .push_constant_ranges(&[constants]),
                None,
            )?;
            let [kernel, deepen] = CODE.map(|code| Kernel::new(&gpu.device, layout, code));
            Ok(Matter { layout, kernel: kernel?, deepen: deepen? })
        }
    }

    /// Records the making of all pictures, but of how high it is only if nothing better comes later: if this is the
    /// `last` time. The textures must be ready to be read. With `keep`, what was made can be read afterwards.
    pub fn make(
        &self,
        work: &mut Work,
        textures: vk::DescriptorSet,
        from: &Sources,
        learned: Option<&Thought>,
        keep: bool,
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
        let used = |clue| from.clues.get(clue).unwrap_or(0.0);
        // (until the network has looked, how it leans is guessed from its colours)
        let guessed = from.guessed().filter(|_| learned.is_none());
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
            wide: match (learned, guessed) {
                (Some(thought), _) => thought.size,
                (None, Some((color, linear))) => [color, u32::from(linear)],
                (None, None) => [NO_COLORS, 0],
            },
            used: u32::from(to_half(used(Clue::Cut)))
                | u32::from(to_half(used(Clue::FacesDown))) << 16,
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
                    step: if before.is_some() { made::HALVE } else { 0 },
                    stuff: learned.map_or(0, |thought| thought.kinds),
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
                step: made::PACK,
                ..all
            };
            run(job, level.size.map(|side| side.div_ceil(4)));
        }
        let grain = match (learned, from.color) {
            (Some(thought), Some((color, _))) => {
                let size = thought.size.map(|side| side - 2 * MARGIN);
                let cells = size.map(|side| side / CELL);
                let bytes = u64::from(cells[0]) * u64::from(cells[1]) * CELL_BYTES;
                let to = gpu.buffer("grain cells", bytes, usage, MemoryLocation::GpuOnly)?;
                let (bumps, stuff, raw) = (to.address, thought.kinds, to.raw);
                work.held.buffers.push(to);
                let job = Job { bumps, stuff, size, mask: color as i32, step: made::GRAIN, ..all };
                run(job, cells);
                Some((raw, cells, bytes))
            }
            _ => None,
        };
        full_barrier(device, commands);
        let leans = from.leans.is_some()
            || from.heights.is_some()
            || learned.is_some()
            || guessed.is_some();
        // (everything that leans has heights at once, so that what stands out of it does: also before the network has
        // looked, and then those it finds take their place)
        let heights = leans
            .then(|| self.deepen(work, &levels, room, from.heights.is_some(), &all))
            .transpose()?;
        let image = |work: &Work, name, format, first: u64| {
            image(work, (name, format), raw, &levels, (first, BLOCK))
        };
        let bumps =
            leans.then(|| image(work, "bumps", vk::Format::BC5_SNORM_BLOCK, 0)).transpose()?;
        let stuff = image(work, "stuff", vk::Format::BC3_UNORM_BLOCK, blocks)?;
        let linear = learned.is_some_and(|thought| thought.linear);
        let fine = learned.filter(|_| from.fine.is_some()).and_then(|thought| {
            let (fine, at) = thought.fine?;
            let (levels, what) = (self::levels(fine.drawn()).0, finer(linear));
            let made = self::image(work, what, thought.raw, &levels, (at / BLOCK, BLOCK));
            let made = made.map_err(|error| say!("a texture stays as it is: {error}")).ok()?;
            Some((made, fine, (thought.raw, at)))
        });
        // (what has none of the two is made faster than it is read)
        let kept = match (&heights, grain) {
            (Some((_, (high, _))), Some((cells, small, last))) if keep && bumps.is_some() => {
                let (first, rest) = (2 * blocks * BLOCK, self::whole(high_levels(&levels)) + WHOLE);
                let told = vk::BufferUsageFlags::TRANSFER_DST;
                let behind = (first + rest + last).next_multiple_of(BLOCK);
                let drawn = fine.as_ref().map_or(0, |(_, fine, _)| fine.bytes());
                let to = gpu.buffer("kept", behind + drawn, told, MemoryLocation::GpuToCpu)?;
                let part =
                    |to: u64, size: u64| [vk::BufferCopy::default().dst_offset(to).size(size)];
                // SAFETY: all of them are as large as that, and held until the commands have run.
                unsafe {
                    device.cmd_copy_buffer(commands, raw, to.raw, &part(0, first));
                    device.cmd_copy_buffer(commands, *high, to.raw, &part(first, rest));
                    device.cmd_copy_buffer(commands, cells, to.raw, &part(first + rest, last));
                    if let Some((_, _, (raw, at))) = fine {
                        let part = part(behind, drawn).map(|part| part.src_offset(at));
                        device.cmd_copy_buffer(commands, raw, to.raw, &part);
                    }
                }
                let (size, how) = fine
                    .as_ref()
                    .map_or(([0; 2], 0), |(_, fine, _)| (fine.size, how(fine, linear)));
                Some(Kept { acoustic: None, head: HEAD, sizes: [from.size, small, size, [how, 0]], blocks: to })
            }
            _ => None,
        };
        let grain = grain.map(|(raw, cells, _)| marks(work, raw, cells, 0)).transpose()?;
        let fine = fine.map(|(image, fine, _)| (image, fine));
        Ok(Made { bumps, stuff, heights, grain, fine, kept })
    }

    /// Records the making of the same pictures out of what was kept of them. `most`: the one that was drawn finer may take
    /// so many bytes.
    pub fn restore(&self, work: &mut Work, kept: &[u8], most: u64) -> Result<Made> {
        let bad = || Error("what was kept is broken".into());
        let (head, data) = kept.split_at_checked(HEADED).ok_or_else(bad)?;
        let (name, sizes) = head.split_at(HEAD.len());
        let side = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| sizes[at * 4 + i]));
        let (size, cells) = ([side(0), side(1)], [side(2), side(3)]);
        if name != HEAD || size.into_iter().chain(cells).any(|side| side == 0 || side > MOST) {
            return Err(bad());
        }
        let (levels, _, blocks) = levels(size);
        let (high, first) = (high_levels(&levels), 2 * blocks * BLOCK);
        let whole = whole(high);
        let last = first + whole + WHOLE;
        let small = u64::from(cells[0]) * u64::from(cells[1]) * CELL_BYTES;
        let (drawn, how) = ([side(4), side(5)], side(6));
        let fine = match how & fine::THERE {
            0 => None,
            _ => Some(Fine::of(drawn, how & fine::HEIGHTS != 0).ok_or_else(bad)?),
        };
        let behind = (last + small).next_multiple_of(BLOCK);
        let drawn = fine.map_or(0, |fine| fine.bytes());
        let half = fine.is_some_and(|fine| fine.half);
        if high.len() < 2 || data.len() as u64 != behind + drawn || half != (how & fine::HALF != 0)
        {
            return Err(bad());
        }
        let from = work.gpu.staging("kept", data)?;
        let (raw, _) = (from.raw, work.held.buffers.push(from));
        let bumps = ("bumps", vk::Format::BC5_SNORM_BLOCK);
        let bumps = image(work, bumps, raw, &levels, (0, BLOCK))?;
        let stuff = ("stuff", vk::Format::BC3_UNORM_BLOCK);
        let stuff = image(work, stuff, raw, &levels, (blocks, BLOCK));
        let heights = ("heights", vk::Format::BC4_UNORM_BLOCK);
        let heights = || image(work, heights, raw, high, (first / HIGH_BLOCK, HIGH_BLOCK));
        let (stuff, heights) = match stuff.map(|stuff| (stuff, heights())) {
            Ok((stuff, Ok(heights))) => (stuff, heights),
            Ok((stuff, Err(error))) => {
                work.held.images.extend([bumps, stuff]);
                return Err(error);
            }
            Err(error) => {
                work.held.images.push(bumps);
                return Err(error);
            }
        };
        let heights = Some((heights, (raw, last - 4)));
        // (the rest does without)
        let grain = marks(work, raw, cells, last);
        let grain = grain.map_err(|error| say!("a surface has no grain: {error}")).ok();
        let fine = fine.filter(|_| drawn <= most).and_then(|fine| {
            let (levels, what) = (self::levels(fine.drawn()).0, finer(how & fine::LINEAR != 0));
            let made = image(work, what, raw, &levels, (behind / BLOCK, BLOCK));
            let made = made.map_err(|error| say!("a texture stays as it is: {error}")).ok()?;
            Some((made, fine))
        });
        Ok(Made { bumps: Some(bumps), stuff, heights, grain, fine, kept: None })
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
        let levels = high_levels(levels);
        let [first, .., last] = levels else {
            return Err(Error("a surface too small to have a depth".into()));
        };
        let all = last.places + count(last) - first.places;
        let blocks = last.blocks + 1 - first.blocks;
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC;
        let heights = gpu.buffer("heights", all * 4, usage, MemoryLocation::GpuOnly)?;
        let high = heights.address;
        work.held.buffers.push(heights);
        let size = blocks * HIGH_BLOCK + 2 * WHOLE;
        let packed = gpu.buffer("height blocks", size, usage, MemoryLocation::GpuOnly)?;
        let (out, raw) = (packed.address, packed.raw);
        work.held.buffers.push(packed);
        let whole = whole(levels);
        let deep = whole + WHOLE - 4;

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
        // (what clear matter's colours say is what gets through it, not what it is made of)
        let looked_at =
            told.lasts && solid && finish.lit() && !finish.shape && fine(0) && !draw.clear();
        let from = match there(0).filter(|_| looked_at) {
            // (its first two textures are read as light: what catches them asks for that)
            Some(color) => {
                let from = from.colored(color, size(0), true, told.clues);
                let says = finish.tint_by_alpha != [0.0; 3] || finish.glow_by_alpha != [0.0; 3];
                from.finer(size(0), draw.blend == Blend::None && !says)
            }
            None => from,
        };
        let at = |at: usize| (captured.textures[at], captured.layouts[at]);
        let shown = [at(BASES), at(BASES + 1), at(BASES + 2), at(0)];
        from.varies().then_some(Wish { from, shown })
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
            clues: from.clues,
            looked_at: from.looked_at,
            fine: from.fine,
        })
    }
}

impl Sources {
    fn nothing() -> Sources {
        Sources {
            size: [1; 2],
            leans: None,
            mask: None,
            powers: None,
            heights: None,
            numbers: [0; 3],
            color: None,
            clues: Clues::default(),
            looked_at: [0; 2],
            fine: None,
        }
    }

    /// The numbers of all pictures that it is made of.
    pub(crate) fn pictures(&self) -> [Option<u32>; 5] {
        [
            self.color.map(|(texture, _)| texture),
            self.leans.map(|(texture, _)| texture),
            self.mask.map(|(texture, _)| texture),
            self.powers.map(|(texture, _)| texture),
            self.heights.map(|(texture, _)| texture),
        ]
    }

    /// What the network is asked, if it is.
    pub(crate) fn look(&self) -> Option<Look> {
        let (color, linear) = self.color?;
        let Sources { looked_at: size, leans, clues, fine, .. } = *self;
        Some(Look { size, color, linear, leans, clues, fine })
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
    /// Where pictures are told apart: so many places for each of the frames on their way.
    peeks: Option<[Buffer; 2]>,
    /// What is told apart, by which frame and at which place.
    asked: Vec<(u32, usize, Sources<u64>)>,
    /// What is brought from the shelf, and what is to be put there once the frame is done that makes it.
    coming: Vec<(Sources<u64>, Name, Coming)>,
    keeping: Vec<(u32, Name, Kept)>,
    /// How many textures were thought about, how many of those drawn finer, how many brought from the shelf, and that
    /// many together when it was last said.
    counts: [u32; 4],
    /// What draws them finer still; and how many it drew so, and brought from the shelf.
    better: Option<Better>,
    finest: [u32; 2],
    /// How many multiplications were done in this frame.
    spent: u64,
    /// What the textures of the frames that count what is seen from near stand for by their numbers, for those that
    /// count; and those of what stays, for as long as it does.
    named: VecDeque<(u32, HashMap<u32, Sources<u64>>)>,
    lasting: HashMap<u32, Sources<u64>>,
    /// How much each texture was seen from near lately: those the game draws, and those of the still scene by their
    /// numbers.
    near: HashMap<Sources<u64>, f32>,
    near_still: HashMap<u32, f32>,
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
    called: Called,
    /// It is drawn finer still, or on its way to that, or nothing is to be.
    finest: bool,
}

/// What is known of the name that something has on the shelf.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Called {
    Unasked,
    Asked,
    /// It was looked for there, and is not there. None: there is no telling.
    Known(Option<Name>),
}

/// What thinks about textures while the game goes on, a little in each frame.
struct Mind {
    /// Where it does.
    room: Buffer,
    now: Option<(Subject, Thought)>,
    /// So many frames it has waited to see again what else its maps are made of.
    waits: u32,
}

/// What draws textures finer still, in the time that frames leave (crate::dat).
#[derive(Default)]
struct Better {
    /// Where it does: made once there is something to draw.
    room: Option<Buffer>,
    now: Option<Refining>,
    /// What it drew before, coming from the shelf beside that.
    bringing: Vec<Refining>,
}

/// So many of those come from the shelf at once.
const BRINGS: usize = 4;

struct Refining {
    subject: Finer,
    /// What it is called on the shelf.
    name: Option<Name>,
    doing: Doing,
    /// So many frames in a row it waited to see again what it draws.
    waits: u32,
}

/// What it draws finer still: something the game draws, or something in the still scene.
enum Finer {
    Drawn(Sources<u64>),
    Still(Want),
}

enum Doing {
    Bringing(Coming),
    Thinking(Thought),
}

/// Whether DAT may draw it finer still: SPAN drew it, and nothing is on its way to it.
fn ready_finest(known: &Known) -> bool {
    known.full && !known.finest && known.coming.is_none() && known.worn.maps.drawn_finer()
}

/// So many frames what draws something waits to see it again, and what draws it finer still.
const PATIENCE: u32 = 60;
const PATIENCE_FINEST: u32 = 900;

/// What it thinks about: something the game draws, or the next thing in the still scene.
enum Subject {
    Drawn(Sources<u64>, Option<Name>),
    Still(Want),
}

/// Something in a still scene that the network is still to look at: what its maps are made of, then the materials that
/// wear them, and which of their two textures it is.
#[derive(Debug, Clone)]
pub struct Want {
    pub from: Sources,
    pub places: Vec<(u32, usize)>,
    /// What it is called on the shelf, where it is not yet.
    pub name: Option<Name>,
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

/// So many are told apart in one frame, and so many are brought from the shelf.
const PEEKS: usize = 16;
const BROUGHT: usize = 4;

/// So many numbers of a frame's own part of the list of textures are kept for what its maps are made of, then for what is
/// thought about, what is drawn finer still, and what is told apart.
pub const KEPT_FREE: u32 = ((JOBS + 2 + PEEKS) * (INPUTS + 1)) as u32;
const FINEST_AT: usize = (JOBS + 1) * (INPUTS + 1);

impl Cache {
    /// A frame begins. `time` is in seconds; `looking`: it counts how much of each texture is seen from near.
    pub fn begin(&mut self, frame: u32, time: f32, looking: bool) {
        (self.frame, self.time, self.spent) = (frame, time, 0);
        self.wishes.clear();
        if looking {
            // (a frame's count comes before SLOTS more frames are on their way)
            while self.named.len() > SLOTS {
                self.named.pop_front();
            }
            self.named.push_back((frame, HashMap::new()));
        }
    }

    /// What the game draws shows its colours as this number in the list of textures, in this frame, or for as long as it
    /// stays (`lasting`).
    pub fn shown_as(&mut self, number: u32, wish: &Wish, lasting: bool) {
        if lasting {
            self.lasting.insert(number, wish.from);
        } else if let Some((frame, named)) = self.named.back_mut()
            && *frame == self.frame
        {
            named.insert(number, wish.from);
        }
    }

    /// How often each texture was seen larger than it is in a frame that counted that, by their numbers.
    pub fn looked(&mut self, frame: u32, counts: &[u32]) {
        while self
            .named
            .front()
            .is_some_and(|(made, _)| *made != frame && (frame.wrapping_sub(*made) as i32) > 0)
        {
            self.named.pop_front();
        }
        let named = self.named.front().filter(|(made, _)| *made == frame).map(|(_, named)| named);
        // (what was seen a few seconds ago counts half as much)
        const LATELY: f32 = 0.98;
        self.near.values_mut().chain(self.near_still.values_mut()).for_each(|near| *near *= LATELY);
        for (number, &count) in (0u32..).zip(counts).filter(|(_, count)| **count > 0) {
            let drawn = named.and_then(|named| named.get(&number)).or(self.lasting.get(&number));
            match drawn {
                Some(from) => *self.near.entry(*from).or_default() += count as f32,
                None => *self.near_still.entry(number).or_default() += count as f32,
            }
        }
        if frame.is_multiple_of(1024) {
            self.near.retain(|_, near| *near > 0.01);
            self.near_still.retain(|_, near| *near > 0.01);
        }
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
            // (what the new maps still have stays: one drawn finer still has only another picture of its colours)
            let mut kept = std::mem::take(&mut known.images);
            let gone: Named = kept.extract_if(.., |(number, _)| !maps.has(*number)).collect();
            kept.extend(images);
            known.images = kept;
            if !gone.is_empty() {
                self.leaving.push((self.time, Some(old), gone));
            }
        }
        if !known.full && known.coming.is_none() {
            self.wishes.push(*wish);
        }
        (Some(known.worn.clone()), known.full && known.coming.is_none())
    }

    /// Records the making of what was asked for in this frame, and lets go of what nobody has asked for in a long time.
    /// `slot` is the number of the frame's part of the store's lists. The network does about `most` multiplications: as
    /// many as it did come back. `finest`: what is left of those, up to `spare`, may draw textures finer still.
    pub fn make(
        &mut self,
        work: &mut Work,
        store: &Store,
        slot: u32,
        mut still: Option<&mut Still>,
        (most, spare, finest): (u64, u64, bool),
        paced: bool,
    ) -> Result<u64> {
        let (mut jobs, mut places) = (0, 0);
        let open = still.as_ref().map_or(0, |still| still.open());
        let wishes = std::mem::take(&mut self.wishes);
        for wish in &wishes {
            let from = &wish.from;
            if self.known.contains_key(from) {
                continue;
            }
            let full = from.color.is_none() || store.net.is_none();
            let mut coming = None;
            if from.varies() {
                if jobs == JOBS || (jobs > 0 && places + from.places() > PLACES) {
                    continue;
                }
                if jobs == 0 {
                    full_barrier(&work.gpu.device, work.commands);
                }
                let sources = wish.named(store, slot, jobs * (INPUTS + 1))?;
                (jobs, places) = (jobs + 1, places + from.places());
                let made = store.make_one(work, &sources, None).map(|(made, _)| made);
                let made = made.unwrap_or_else(|error| {
                    say!("something drawn stays even: {error}");
                    (Maps::NONE, Vec::new())
                });
                coming = Some((self.frame, made.0, made.1));
            }
            let (worn, last) = (Arc::new(Worn::BARE), self.frame);
            let (called, finest) = (Called::Unasked, false);
            let known = Known { worn, images: Vec::new(), coming, last, full, called, finest };
            self.known.insert(*from, known);
        }
        if let Some(shelf) = &store.shelf {
            // Do not upload a burst of four large cached textures after turning
            // a corner. The others stay queued with their existing full data.
            self.recall(work, store, shelf, slot, &wishes, if paced { 1 } else { BROUGHT })?;
        }
        if let Some(net) = &store.net {
            // (while DAT draws one finer still, what is new gets three quarters: there is always something new to think
            // about where things move, and DAT would wait for ever)
            let thinking = |now: &Refining| matches!(now.doing, Doing::Thinking(_));
            let refining = finest
                && self
                    .better
                    .as_ref()
                    .and_then(|better| better.now.as_ref())
                    .is_some_and(thinking);
            let first = if refining { most - spare / 4 } else { most };
            self.think(work, store, net, slot, (&wishes, still.as_deref_mut()), first)?;
            if finest {
                self.refine(work, store, net, slot, (&wishes, still), (most, spare))?;
            }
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
        let [thought, finer, brought, said] = &mut self.counts;
        let [drawn, kept] = self.finest;
        if self.frame.is_multiple_of(256) && *thought + *brought + drawn + kept != *said {
            *said = *thought + *brought + drawn + kept;
            say!(
                "textures: {thought} thought about ({finer} drawn finer), {brought} from the shelf, {open} to go; \
                 {drawn} drawn finer still, {kept} of those from the shelf"
            );
        }
        // begin() clears this list. Keep the allocation across draws.
        self.wishes = wishes;
        Ok(self.spent)
    }

    /// So many bytes may still be drawn finer of what the game draws.
    fn left(&self) -> u64 {
        const MOST: u64 = 768 << 20;
        let finer = |known: &Known| {
            let coming = known.coming.as_ref().is_some_and(|(_, maps, _)| maps.drawn_finer());
            coming || known.worn.maps.drawn_finer()
        };
        let all = self.known.iter().filter(|(_, known)| finer(known));
        let all = all.filter_map(|(from, _)| from.fine).map(|fine| fine.bytes());
        MOST.saturating_sub(all.sum())
    }

    /// Finds out which of what is drawn was thought about before, in this game or in an earlier one, and puts on what
    /// was made of it then.
    fn recall(
        &mut self,
        work: &mut Work,
        store: &Store,
        shelf: &Shelf,
        slot: u32,
        wishes: &[Wish],
        bring_limit: usize,
    ) -> Result<()> {
        let frame = self.frame;
        let done = |made: u32| frame.wrapping_sub(made) >= SLOTS as u32;
        for (_, name, mut kept) in self.keeping.extract_if(.., |(made, ..)| done(*made)) {
            if let Some(bytes) = kept.bytes() {
                shelf.keep(name, bytes);
            }
            work.held.buffers.push(kept.buffer());
        }
        // (before this frame writes to the same places)
        for (_, at, from) in self.asked.extract_if(.., |(made, ..)| done(*made)) {
            let name = self.peeks.as_mut().and_then(|room| shelf.name(&from, room, at));
            match name.filter(|name| shelf.has(*name)) {
                Some(name) => self.coming.push((from, name, shelf.bring(name))),
                None => {
                    let known = self.known.get_mut(&from);
                    known.into_iter().for_each(|known| known.called = Called::Known(name));
                }
            }
        }
        let (mut brought, mut left) = (0, self.left());
        while let Some(at) = self.coming.iter().position(|(.., coming)| coming.came())
            && brought < bring_limit
        {
            brought += 1;
            let (from, name, coming) = self.coming.swap_remove(at);
            let Some(known) = self.known.get_mut(&from) else { continue };
            known.called = Called::Known(Some(name));
            let Some(bytes) = coming.take() else { continue };
            match store.restore(work, &bytes, left) {
                Ok((maps, images)) => {
                    if maps.drawn_finer() {
                        left = left.saturating_sub(from.fine.map_or(0, |fine| fine.bytes()));
                    }
                    self.counts[2] += 1;
                    // (what nobody came to see in the meantime nobody will)
                    let unseen = known.coming.replace((frame, maps, images));
                    unseen.into_iter().for_each(|(_, _, images)| retire(images, work.held));
                    known.full = true;
                }
                // (then it is thought about once more)
                Err(error) => say!("something drawn is not brought back: {error}"),
            }
        }
        let first = slot as usize * PEEKS;
        let mut all = Vec::new();
        for wish in wishes {
            let Some(known) = self.known.get_mut(&wish.from) else { continue };
            if all.len() < PEEKS && !known.full && known.called == Called::Unasked {
                all.push(wish.named(store, slot, (JOBS + 2 + all.len()) * (INPUTS + 1))?);
                self.asked.push((frame, first + all.len() - 1, wish.from));
                known.called = Called::Asked;
            }
        }
        if !all.is_empty() {
            let room = match &mut self.peeks {
                Some(room) => room,
                none => none.insert(shelf.room(work.gpu, SLOTS * PEEKS)?),
            };
            full_barrier(&work.gpu.device, work.commands);
            shelf.peek(work, store.texture_set, &all, room, first);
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
        let left = self.left();
        let known = &self.known;
        // (what may be on the shelf waits until that is known)
        let open = |wish: &Wish| {
            let known = known.get(&wish.from);
            let known = known.filter(|known| !known.full && known.coming.is_none())?;
            match known.called {
                Called::Known(name) => Some((*wish, name)),
                _ => store.shelf.is_none().then_some((*wish, None)),
            }
        };
        let idle = self.mind.as_ref().is_none_or(|mind| mind.now.is_none());
        let (near, near_still) = (&self.near, &self.near_still);
        let mut next = || {
            // What was seen from nearest lately comes first; of what was seen as much, what the game draws, and of the
            // still scene the largest
            let mut drawn: Option<(Wish, _, f32)> = None;
            for (wish, name) in wishes.iter().filter_map(open) {
                let seen = near.get(&wish.from).copied().unwrap_or(0.0);
                if drawn.as_ref().is_none_or(|(.., most)| seen > *most) {
                    drawn = Some((wish, name, seen));
                }
            }
            let mut standing: Option<(usize, f32)> = None;
            for (at, want) in
                still.as_deref().into_iter().flat_map(|still| still.wants.iter().enumerate())
            {
                let color = want.from.color.map(|(number, _)| number);
                let seen = color.and_then(|number| near_still.get(&number)).copied().unwrap_or(0.0);
                if standing.is_none_or(|(_, most)| seen > most) {
                    standing = Some((at, seen));
                }
            }
            let nearer =
                |(_, seen): (usize, f32)| drawn.as_ref().is_none_or(|(.., most)| seen > *most);
            if !standing.is_some_and(nearer)
                && let Some((wish, name, seen)) = drawn
            {
                let named = wish.named(store, slot, mine);
                return Some(named.map(|named| (Subject::Drawn(wish.from, name), named, seen)));
            }
            let (at, seen) = standing?;
            let want = still.as_deref_mut()?.wants.remove(at)?;
            let from = want.from;
            Some(Ok((Subject::Still(want), from, seen)))
        };
        if idle {
            let Some((mut subject, mut from, seen)) = next().transpose()? else { return Ok(()) };
            if seen > 0.0 {
                let what = if matches!(subject, Subject::Drawn(..)) { "drawn" } else { "still" };
                let [width, height] = from.size;
                say!("next: a {what} texture of {width}x{height}, seen from near {seen:.0}");
            }
            // (what there is no room for is not kept either: there may be some another time)
            if let Subject::Drawn(_, name) = &mut subject
                && from.fine.is_some_and(|fine| fine.bytes() > left)
            {
                (*name, from.fine) = (None, None);
            }
            let Some(look) = from.look() else { return Ok(()) };
            let mind = match &mut self.mind {
                Some(mind) => mind,
                none => {
                    let room = net.room(gpu, [LOOKED_AT; 2])?;
                    none.insert(Mind { room, now: None, waits: 0 })
                }
            };
            (mind.now, mind.waits) = (Some((subject, net.look(&look, &mind.room))), 0);
        }
        let Some(mind) = &mut self.mind else { return Ok(()) };
        let Some((subject, thought)) = &mut mind.now else { return Ok(()) };
        // (what the game draws has its numbers only in a frame that names it)
        if let Subject::Drawn(from, _) = subject
            && !thought.done()
        {
            let wish = wishes.iter().find(|wish| wish.from == *from);
            let named = wish.map(|wish| wish.named(store, slot, mine)).transpose()?;
            thought.shown(named.as_ref().and_then(Sources::look).as_ref().map(numbers));
            mind.waits = if thought.waiting() { mind.waits + 1 } else { 0 };
            if mind.waits > PATIENCE {
                mind.now = None;
                return Ok(());
            }
        }
        if !thought.done() {
            full_barrier(&gpu.device, work.commands);
            self.spent += net.go_on(gpu, work.commands, store.texture_set, thought, most);
        }
        if !thought.done() {
            return Ok(());
        }
        match subject {
            Subject::Drawn(from, name) => {
                // (the textures of what the game draws are only known while it does)
                let asked = wishes.iter().find(|wish| wish.from == *from);
                let sources = match asked {
                    Some(wish) => Some(wish.named(store, slot, mine)?),
                    None => from.alone(),
                };
                let Some(sources) = sources else {
                    mind.waits += 1;
                    if mind.waits > PATIENCE {
                        mind.now = None;
                    }
                    return Ok(());
                };
                let made = store.make_one(work, &sources, Some(thought));
                let known = self.known.get_mut(from);
                match (made, known) {
                    (Ok(((maps, images), kept)), known) => {
                        self.counts[0] += 1;
                        self.counts[1] += u32::from(maps.drawn_finer());
                        keep(&mut self.keeping, self.frame, *name, kept, work.held);
                        match known {
                            Some(known) => {
                                known.coming = Some((self.frame, maps, images));
                                known.full = true;
                            }
                            None => retire(images, work.held),
                        }
                    }
                    (Err(error), known) => {
                        say!("something drawn is not recognised: {error}");
                        known.into_iter().for_each(|known| known.full = true);
                    }
                }
            }
            Subject::Still(want) => match store.make_one(work, &want.from, Some(thought)) {
                Ok(((maps, images), kept)) => {
                    self.counts[0] += 1;
                    self.counts[1] += u32::from(maps.drawn_finer());
                    let mut kept = kept;
                    if let (Some(k),Some(s)) = (&mut kept, still.as_ref()) {
                        k.acoustic = Some((s.acoustic_kinds.clone(), want.places.clone()));
                    }
                    keep(&mut self.keeping, self.frame, want.name, kept, work.held);
                    if let Some(still) = still {
                        still.later(want, maps);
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

    /// Draws what SPAN drew finer still with DAT, in what is left of `most` but no more than `spare`, what was seen from
    /// nearest lately first; or brings that from the shelf.
    fn refine(
        &mut self,
        work: &mut Work,
        store: &Store,
        net: &Net,
        slot: u32,
        (wishes, mut still): (&[Wish], Option<&mut Still>),
        (most, spare): (u64, u64),
    ) -> Result<()> {
        let Some(dat) = net.finest() else { return Ok(()) };
        self.finest_bring(work, store, dat, wishes, still.as_deref_mut());
        if self.better.as_ref().is_none_or(|better| better.now.is_none()) {
            let Some(subject) = self.finest_next(wishes, still.as_deref_mut()) else {
                return Ok(());
            };
            let now = self.finest_begin(work, store, dat, slot, wishes, subject)?;
            self.better.get_or_insert_with(Better::default).now = now;
        }
        let Some(mut now) = self.better.as_mut().and_then(|better| better.now.take()) else {
            return Ok(());
        };
        let done = match &mut now.doing {
            Doing::Bringing(coming) => coming.came(),
            Doing::Thinking(thought) => {
                if let Finer::Drawn(from) = &now.subject {
                    let wish = wishes.iter().find(|wish| wish.from == *from);
                    let named = wish.map(|wish| wish.named(store, slot, FINEST_AT)).transpose()?;
                    thought.shown(named.as_ref().and_then(Sources::look).as_ref().map(numbers));
                }
                now.waits = if thought.waiting() { now.waits + 1 } else { 0 };
                // (its quarter, though what was thought about first took more than its share by doing a whole row)
                let left = most.saturating_sub(self.spent).min(spare).max(spare / 4);
                if left > 0 && !thought.done() && !thought.waiting() {
                    full_barrier(&work.gpu.device, work.commands);
                    self.spent +=
                        net.go_on(work.gpu, work.commands, store.texture_set, thought, left);
                }
                if self.frame.is_multiple_of(1024) {
                    let (done, all) = thought.progress();
                    let share = done as f64 / all.max(1) as f64 * 100.0;
                    say!("finer still: {share:.1}% of it done ({} G)", done / 1_000_000_000);
                }
                thought.done()
            }
        };
        if !done {
            if now.waits > PATIENCE_FINEST {
                // (it is tried again once it is seen again)
                if let Finer::Drawn(from) = &now.subject
                    && let Some(known) = self.known.get_mut(from)
                {
                    known.finest = false;
                }
            } else if let Some(better) = &mut self.better {
                better.now = Some(now);
            }
            return Ok(());
        }
        self.finish(work, store, now, still);
        Ok(())
    }

    /// Puts on what was drawn finer still, or brought.
    fn finish(&mut self, work: &mut Work, store: &Store, now: Refining, still: Option<&mut Still>) {
        let (made, brought) = match now.doing {
            Doing::Bringing(coming) => match coming.take() {
                Some(bytes) => (store.restore_finest(work, &bytes).map(|made| (made, None)), true),
                None => (Err(Error("it is not on the shelf".into())), true),
            },
            Doing::Thinking(thought) => {
                (store.make_finest(work, &thought, now.name.is_some()), false)
            }
        };
        match made {
            Ok((made, kept)) => {
                self.finest[usize::from(brought)] += 1;
                keep(&mut self.keeping, self.frame, now.name, kept, work.held);
                self.wear_finest(now.subject, made, still, work.held);
            }
            Err(error) => say!("a texture stays as SPAN drew it: {error}"),
        }
    }

    /// Brings what DAT drew before from the shelf, a few at a time beside what it draws now, so that those come at once.
    fn finest_bring(
        &mut self,
        work: &mut Work,
        store: &Store,
        dat: &crate::dat::Dat,
        wishes: &[Wish],
        mut still: Option<&mut Still>,
    ) {
        let Some(shelf) = &store.shelf else { return };
        let mut bringing =
            std::mem::take(&mut self.better.get_or_insert_with(Better::default).bringing);
        let mut at = 0;
        while at < bringing.len() {
            let came = match &mut bringing[at].doing {
                Doing::Bringing(coming) => coming.came(),
                Doing::Thinking(_) => true,
            };
            if came {
                let now = bringing.swap_remove(at);
                self.finish(work, store, now, still.as_deref_mut());
            } else {
                at += 1;
            }
        }
        if self.frame.is_multiple_of(16) {
            let on_shelf = |name: Name| {
                let name = shelf::finest(name, dat.judge);
                shelf.has(name).then_some(name)
            };
            let bring = |subject: Finer, name: Name| {
                let doing = Doing::Bringing(shelf.bring(name));
                Refining { subject, name: Some(name), doing, waits: 0 }
            };
            for wish in wishes {
                if bringing.len() >= BRINGS {
                    break;
                }
                let Some(known) =
                    self.known.get_mut(&wish.from).filter(|known| ready_finest(known))
                else {
                    continue;
                };
                let Called::Known(Some(name)) = known.called else { continue };
                if let Some(name) = on_shelf(name) {
                    known.finest = true;
                    bringing.push(bring(Finer::Drawn(wish.from), name));
                }
            }
            if let Some(still) = still {
                let mut at = 0;
                while at < still.finer.len() && bringing.len() < BRINGS {
                    match still.finer[at].name.and_then(on_shelf) {
                        Some(name) => {
                            bringing.push(bring(Finer::Still(still.finer.swap_remove(at)), name))
                        }
                        None => at += 1,
                    }
                }
            }
        }
        if let Some(better) = &mut self.better {
            better.bringing = bringing;
        }
    }

    /// What is to be drawn finer still next: what was seen from nearest lately, of what the game draws now and of the
    /// still scene.
    fn finest_next(&mut self, wishes: &[Wish], still: Option<&mut Still>) -> Option<Finer> {
        let mut drawn: Option<(Sources<u64>, f32)> = None;
        for wish in wishes {
            if !self.known.get(&wish.from).is_some_and(ready_finest) {
                continue;
            }
            let seen = self.near.get(&wish.from).copied().unwrap_or(0.0);
            if drawn.is_none_or(|(_, most)| seen > most) {
                drawn = Some((wish.from, seen));
            }
        }
        let near = &self.near_still;
        let seen = |want: &Want| {
            let color = want.from.color.map(|(number, _)| number);
            color.and_then(|number| near.get(&number)).copied().unwrap_or(0.0)
        };
        let standing = still.as_ref().and_then(|still| {
            let all = still.finer.iter().enumerate().map(|(at, want)| (at, seen(want)));
            all.reduce(|best, next| if next.1 > best.1 { next } else { best })
        });
        match (drawn, standing) {
            (Some((from, near)), standing) if standing.is_none_or(|(_, seen)| near >= seen) => {
                self.known.get_mut(&from)?.finest = true;
                Some(Finer::Drawn(from))
            }
            (_, Some((at, _))) => Some(Finer::Still(still?.finer.swap_remove(at))),
            _ => None,
        }
    }

    /// Begins with it: brings it from the shelf, where it is, or has DAT draw it.
    fn finest_begin(
        &mut self,
        work: &mut Work,
        store: &Store,
        dat: &crate::dat::Dat,
        slot: u32,
        wishes: &[Wish],
        subject: Finer,
    ) -> Result<Option<Refining>> {
        let name = match &subject {
            Finer::Drawn(from) => match self.known.get(from).map(|known| known.called) {
                Some(Called::Known(Some(name))) => Some(name),
                _ => None,
            },
            Finer::Still(want) => want.name,
        };
        let name = name.map(|name| shelf::finest(name, dat.judge));
        if let (Some(shelf), Some(name)) = (&store.shelf, name)
            && shelf.has(name)
        {
            let doing = Doing::Bringing(shelf.bring(name));
            return Ok(Some(Refining { subject, name: Some(name), doing, waits: 0 }));
        }
        let look = match &subject {
            Finer::Drawn(from) => {
                let wish = wishes.iter().find(|wish| wish.from == *from);
                let named = wish.map(|wish| wish.named(store, slot, FINEST_AT)).transpose()?;
                named.as_ref().and_then(Sources::look)
            }
            Finer::Still(want) => want.from.look(),
        };
        let Some(look) = look.filter(|look| look.fine.is_some()) else { return Ok(None) };
        let better = self.better.get_or_insert_with(Better::default);
        let room = match &mut better.room {
            Some(room) => room,
            none => none.insert(dat.room(work)?),
        };
        let Some(thought) = dat.look(&look, room) else { return Ok(None) };
        let [width, height] = look.fine.map_or([0; 2], |fine| fine.size);
        let what = if matches!(subject, Finer::Drawn(_)) { "drawn" } else { "still" };
        let all = thought.progress().1 as f64 / 1e9;
        say!("finer still: a {what} texture of {width}x{height}, about {all:.0} G multiplications");
        Ok(Some(Refining { subject, name, doing: Doing::Thinking(thought), waits: 0 }))
    }

    /// Puts on what DAT drew in place of what SPAN did: it fades in as the frames that wear it come.
    fn wear_finest(
        &mut self,
        subject: Finer,
        (number, image): (u32, Image),
        still: Option<&mut Still>,
        held: &mut Held,
    ) {
        let (frame, made) = (self.frame, vec![(number, image)]);
        match subject {
            Finer::Drawn(from) => {
                let known = self.known.get_mut(&from).filter(|known| known.coming.is_none());
                match known.and_then(|known| Some((known.worn.maps.finer_by(number)?, known))) {
                    Some((maps, known)) => known.coming = Some((frame, maps, made)),
                    None => retire(made, held),
                }
            }
            Finer::Still(want) => {
                let maps = still.as_deref().and_then(|still| still.worn(&want.places));
                match (still, maps.and_then(|maps| maps.finer_by(number))) {
                    (Some(still), Some(maps)) => {
                        let places = want.places;
                        still.coming.push_back(Answer { frame, places, maps, images: made });
                    }
                    _ => retire(made, held),
                }
            }
        }
    }

    /// The still scene is another one from here on.
    pub fn forget_still(&mut self) {
        if let Some(mind) = &mut self.mind {
            mind.now.take_if(|(subject, _)| matches!(subject, Subject::Still(_)));
        }
        if let Some(better) = &mut self.better {
            better.now.take_if(|now| matches!(now.subject, Finer::Still(_)));
            better.bringing.retain(|now| !matches!(now.subject, Finer::Still(_)));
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
        held.buffers.extend(self.better.take().and_then(|better| better.room));
        held.buffers.extend(self.peeks.take().into_iter().flatten());
        held.buffers.extend(self.keeping.drain(..).map(|(.., kept)| kept.buffer()));
        self.asked.clear();
        self.coming.clear();
    }
}

/// The numbers of the texture a look is at and of the one that says how it leans, as the kernels take them.
fn numbers(look: &Look) -> (u32, i32) {
    (look.color, look.leans.map_or(-1, |(number, _)| number as i32))
}

/// Remembers to put something on the shelf once this frame is done, if it has a name there.
fn keep(
    all: &mut Vec<(u32, Name, Kept)>,
    frame: u32,
    name: Option<Name>,
    kept: Option<Kept>,
    held: &mut Held,
) {
    match (name, kept) {
        (Some(name), Some(kept)) => all.push((frame, name, kept)),
        (_, kept) => held.buffers.extend(kept.map(Kept::buffer)),
    }
}

/// Whether anyone can see where a surface is so rough, and where it is so.
pub fn tells_apart(rough: f32, polished: f32) -> bool {
    (rough - polished).abs() > 0.01
}

/// Makes the picture of the grain out of its cells, which begin at `first` in the buffer.
fn marks(work: &Work, from: vk::Buffer, size: [u32; 2], first: u64) -> Result<Image> {
    let level = [Level { size, places: 0, blocks: 0 }];
    let what = ("grain", vk::Format::R8G8B8A8_UNORM);
    image(work, what, from, &level, (first / CELL_BYTES, CELL_BYTES))
}

/// All levels of a picture down to a single place, and how many places and blocks there are in them.
pub fn levels(size: [u32; 2]) -> (Vec<Level>, u64, u64) {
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
pub fn image(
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
