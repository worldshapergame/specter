//! Runs the small network that tells what a texture shows (shaders/net.slang). What it knows is in data/matter/net.bin,
//! which tools/matter/export.py made.

use crate::dat::Dat;
use crate::gpu::{Buffer, Gpu, Held, from_half, full_barrier, to_half};
use crate::kernel::Kernel;
use crate::matter::{BLOCK, levels};
use crate::store::Store;
use crate::textures;
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::clues::{CLUES, Clue, Clues};
use specter_core::say;
use specter_core::scene::{Leans, Texture};
use std::borrow::Cow;

/// What it knows by what tools/matter/train.py taught it; `SPECTER_NET` names another file, or says `off`.
pub fn known() -> Cow<'static, [u8]> {
    match specter_settings::var("SPECTER_NET").as_deref() {
        Some("off") => Cow::Borrowed(&[]),
        Some(path) => Cow::Owned(std::fs::read(path).unwrap_or_else(|error| {
            say!("{path}: {error}");
            Vec::new()
        })),
        None => Cow::Borrowed(include_bytes!(concat!(env!("OUT_DIR"), "/net.bin"))),
    }
}

/// And what the one knows that draws textures finer: PBRify's SPAN upscaler, as tools/matter/export_span.py writes it.
/// `SPECTER_FINER` names another file, or says `off`.
pub fn finer() -> Cow<'static, [u8]> {
    match specter_settings::var("SPECTER_FINER").as_deref() {
        Some("off") => Cow::Borrowed(&[]),
        Some(path) => Cow::Owned(std::fs::read(path).unwrap_or_else(|error| {
            say!("{path}: {error}");
            Vec::new()
        })),
        None => Cow::Borrowed(include_bytes!(concat!(env!("OUT_DIR"), "/span.bin"))),
    }
}

/// What runs it.
pub const CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/net.spv"));
/// CLOSE on the card's matrix units, for cards that have them.
const MATRIX_CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/net_matrix.spv"));

const LEVELS: usize = 5;
/// For each place: which way it leans (2), how rough, how much metal, how high, how much light was painted in; and two
/// that say nothing, as the kernel always works on four.
pub const EACH: u32 = 8;
pub const KINDS: u32 = 16;
/// What a place is told by: its colour, how it leans, and whether that is known; and two that say nothing.
const TOLD: u32 = 8;
/// So many places round a texture are seen again on its other side.
pub const MARGIN: u32 = 32;
const HIDDEN: u64 = 256;

/// `Job` in shaders/net_job.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Job {
    pub from: u64,
    pub other: u64,
    pub to: u64,
    pub weights: u64,
    pub before: [u32; 2],
    pub size: [u32; 2],
    pub into: u32,
    pub outof: u32,
    pub step: u32,
    pub flags: u32,
    pub inner: [u32; 2],
    pub texture: i32,
    pub leans: i32,
    pub kind: u32,
    pub linear: u32,
    pub places: u32,
    pub first: u32,
    pub hints: [u32; 8],
}

pub(crate) mod step {
    pub const READ: u32 = 0;
    pub const CLOSE: u32 = 1;
    pub const AROUND: u32 = 2;
    pub const MIX: u32 = 3;
    pub const POINT: u32 = 4;
    pub const SMALLER: u32 = 5;
    pub const LARGER: u32 = 6;
    pub const WHOLE: u32 = 7;
    pub const JUDGE: u32 = 8;
    pub const DRAW: u32 = 9;
    pub const PACK: u32 = 10;
    pub const INNER: u32 = 11;
    pub const MATRIX: u32 = 12;
    // shaders/dat_times.slang, dat_windows.slang and dat.slang (crate::dat)
    pub const DAT_TIMES: u32 = 13;
    pub const DAT_CLOSE: u32 = 14;
    pub const DAT_WINDOWS: u32 = 15;
    pub const DAT_GRAM: u32 = 16;
    pub const DAT_GIVEN: u32 = 17;
    pub const DAT_NORM: u32 = 18;
    pub const DAT_AROUND: u32 = 19;
    pub const DAT_POOL: u32 = 20;
    pub const DAT_POOLED: u32 = 21;
    pub const DAT_MIX: u32 = 22;
    pub const DAT_SOFTMAX: u32 = 23;

    /// Whether it reads the game's texture, which something the game draws has a number for only in a frame that names
    /// it.
    pub fn reads(step: u32) -> bool {
        matches!(step, READ | JUDGE | DRAW | PACK)
    }
}

/// As shaders/net_job.slang says.
pub(crate) mod flag {
    pub const ONLY_MORE: u32 = 1;
    pub const ADDS: u32 = 2;
    pub const HAS_HOLES: u32 = 4;
    pub const HEIGHTS: u32 = 16;
    pub const SILU_IN: u32 = 32;
    pub const GATE: u32 = 64;
    pub const GELU: u32 = 128;
    pub const LEAKY: u32 = 256;
    pub const FROM_FLOAT: u32 = 512;
    pub const TO_FLOAT: u32 = 1024;
    pub const SHUFFLE: u32 = 2048;
    pub const SAID_OUT: u32 = 4096;
    pub const SHIFTED: u32 = 8192;
    pub const BY_CONV: u32 = 16384;
    pub const TIMES_OTHER: u32 = 32768;
}
use flag::{ADDS, GATE, HAS_HOLES, HEIGHTS, ONLY_MORE, SILU_IN};

pub struct Net {
    layout: vk::PipelineLayout,
    kernel: Kernel,
    /// What does CLOSE on the card's matrix units, where it has them.
    matrix: Option<Kernel>,
    weights: Buffer,
    wide: [u32; LEVELS],
    deep: [u32; LEVELS],
    clues: Vec<[f32; CLUE]>,
    finer: Option<Span>,
    /// What draws them finer still, once SPAN has.
    finest: Option<Dat>,
}

/// What draws textures finer than they are: SPAN (tools/matter/export_span.py), 21 layers of 3 by 3 places, with so many
/// numbers for each place, and in so many blocks of three.
struct Span {
    weights: Buffer,
}

const WIDE: u32 = 48;
const BLOCKS: usize = 6;
/// So much finer, and so many numbers are said of each place for that: the colours of each new one, and what its height
/// is drawn from.
const BY: u32 = 4;
pub(crate) const SAID: u32 = 4 * BY * BY;
/// Textures larger than this become only half as much finer.
const PIECE: u32 = 512;
/// And all are drawn piece by piece, each so large, with what lies around it.
const CUT: u32 = 256;

/// A texture that is to be drawn finer, and where that goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fine {
    /// So large the texture is. Both sides are multiples of 4.
    pub size: [u32; 2],
    /// It becomes only half as much finer.
    pub half: bool,
    /// Its alpha says nothing, and can say how high each place is.
    pub heights: bool,
}

impl Fine {
    /// None: it is fine enough, or nothing that can be drawn finer.
    pub fn of(size: [u32; 2], heights: bool) -> Option<Self> {
        const MOST: u32 = 1024;
        let fits = |side: u32| side.is_multiple_of(4) && (16..=MOST).contains(&side);
        let large = size[0].max(size[1]) > PIECE;
        size.map(fits).iter().all(|fits| *fits).then_some(Fine { size, half: large, heights })
    }

    /// Those that need the most memory to be drawn.
    pub fn largest() -> [Fine; 2] {
        let fine = |side: u32| Fine { size: [side; 2], half: side > PIECE, heights: true };
        [fine(PIECE), fine(2 * PIECE)]
    }

    /// So large it gets.
    pub fn drawn(&self) -> [u32; 2] {
        self.size.map(|side| side * if self.half { BY / 2 } else { BY })
    }

    /// And so many bytes that has, with all its levels.
    pub fn bytes(&self) -> u64 {
        levels(self.drawn()).2 * BLOCK
    }
}

/// So much room there is before the answers for each place.
pub const VERDICT: u64 = 64;
/// What a kind is judged by: what the network says of all of a texture and, on average, of its parts; how much is metal,
/// how rough that is and how unevenly so; how evenly it lets through what is behind it, how much of it is more open than
/// not where it does, and where it has holes; and what is so for all of them.
const SEEN: u64 = 2 * KINDS as u64 + 7;
/// And by so many numbers that the third level has for each place, by the mean of each and by how much it changes.
const PARTS: u32 = 96;
/// And behind what the card needs to know: the mean of each clue, and how much that speaks for each kind.
const CLUE: usize = 1 + KINDS as usize;

/// What it looks at: textures by their numbers in the store's list.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// So large is the picture that is made of it, without its margin: as `fitting` says.
    pub size: [u32; 2],
    pub color: u32,
    /// The colours are light, and not as they are stored.
    pub linear: bool,
    pub leans: Option<(u32, Leans)>,
    /// What else there is to tell by what it is.
    pub clues: Clues,
    /// How it is to be drawn finer.
    pub fine: Option<Fine>,
}

impl Look {
    pub fn of(size: [u32; 2], color: u32, linear: bool) -> Self {
        Look { size, color, linear, leans: None, clues: Clues::default(), fine: None }
    }
}

/// Steps of the kernel, each with how many groups it takes and about how many multiplications.
struct Steps {
    /// Where what is learned begins, and how much of that the steps so far have used.
    weights: u64,
    used: u64,
    /// How large the first level is.
    size: [u32; 2],
    all: Vec<(Job, [u32; 3], u64)>,
    /// CLOSE may be done on the card's matrix units.
    matrix: bool,
}

impl Steps {
    fn of(&self, level: usize) -> [u32; 2] {
        self.size.map(|side| side >> level)
    }

    /// `weights`: how many it takes; `cost`: how many multiplications there are for each place.
    fn add(&mut self, level: usize, mut job: Job, weights: u64, cost: u64) {
        job.size = self.of(level);
        if job.before == [0; 2] {
            job.before = job.size;
        }
        job.weights = self.weights + self.used;
        self.used += weights * 2;
        // So many that all threads of a group have something to do, and it has room for what they look at
        job.places = match job.outof {
            0..=8 => 32,
            9..=48 => 16,
            49..=160 => 8,
            _ => 4,
        };
        // (the matrix units take 16 numbers of 16 places at once, from where 16 bytes begin)
        let fits = |numbers: u32| numbers.is_multiple_of(16) && numbers <= 64;
        if self.matrix
            && job.step == step::CLOSE
            && fits(job.into)
            && fits(job.outof)
            && job.weights.is_multiple_of(16)
        {
            (job.step, job.places) = (step::MATRIX, 64);
        }
        self.push(job, cost);
    }

    fn push(&mut self, job: Job, cost: u64) {
        let [x, y] = job.size;
        let groups = match job.step {
            step::READ | step::DRAW | step::PACK => [x.div_ceil(8), y.div_ceil(8), 1],
            step::WHOLE | step::JUDGE => [1; 3],
            step::INNER => [1, y, 1],
            _ => [x.div_ceil(job.places), y, 1],
        };
        self.all.push((job, groups, u64::from(x) * u64::from(y) * cost));
    }

    fn close(&mut self, level: usize, [from, to]: [u64; 2], [into, outof]: [u32; 2], flags: u32) {
        let weights = u64::from(outof) * (u64::from(into) * 9 + 1);
        let job = Job { from, to, into, outof, step: step::CLOSE, flags, ..Job::zeroed() };
        self.add(level, job, weights, weights);
    }

    fn point(&mut self, level: usize, job: Job) {
        let weights = u64::from(job.outof) * (u64::from(job.into) + 1);
        self.add(level, Job { step: step::POINT, ..job }, weights, weights);
    }

    fn smaller(&mut self, level: usize, [from, to]: [u64; 2], [into, outof]: [u32; 2]) {
        let weights = u64::from(outof) * (u64::from(into) * 4 + 1);
        let before = self.of(level - 1);
        let job = Job { from, to, into, outof, before, step: step::SMALLER, ..Job::zeroed() };
        self.add(level, job, weights, weights);
    }

    /// What the level below says is added to this one's first layer.
    fn larger(&mut self, level: usize, below: [u64; 2], to: u64, [into, outof]: [u32; 2]) {
        let [from, other] = below;
        self.point(level + 1, Job { from, to: other, into, outof, ..Job::zeroed() });
        let job = Job { from: other, other: to, to, into: outof, outof, ..Job::zeroed() };
        let job = Job { before: self.of(level + 1), step: step::LARGER, ..job };
        self.add(level, job, 0, u64::from(outof) * 4);
    }

    /// `near`: it looks only close by, but at all numbers at once.
    fn block(&mut self, level: usize, [a, b]: [u64; 2], n: u32, near: bool) {
        let back = Job { from: b, other: a, to: a, into: n, outof: n, ..Job::zeroed() };
        if near {
            self.close(level, [a, b], [n, n], ONLY_MORE);
            self.point(level, Job { flags: ADDS, ..back });
        } else {
            let job = Job { from: a, to: b, into: n, outof: n, ..Job::zeroed() };
            let weights = u64::from(n) * 50;
            self.add(level, Job { step: step::AROUND, ..job }, weights, weights);
            let weights = u64::from(n) * u64::from(6 * n + 4);
            self.add(level, Job { step: step::MIX, ..back }, weights, weights);
        }
    }
}

/// Where each level's two layers begin, and what those take: with so many numbers for each place.
fn layers(first: u64, size: [u32; 2], wide: &[u32]) -> (Vec<[u64; 2]>, u64) {
    let mut at = first;
    let mut take = |numbers: u64| {
        let here = at;
        at += (numbers * 2).next_multiple_of(16);
        here
    };
    let each = wide.iter().enumerate().map(|(level, wide)| {
        let area = u64::from(size[0] >> level) * u64::from(size[1] >> level);
        let numbers = area * u64::from((*wide).max(TOLD));
        [take(numbers), take(numbers)]
    });
    (each.collect(), at)
}

/// One picture on its way through the network.
pub struct Thought {
    steps: Vec<(Job, [u32; 3], u64)>,
    next: usize,
    /// And the row of groups to go on with there.
    row: u32,
    /// So large it is with its margin.
    pub size: [u32; 2],
    /// What follows from all answers, `Verdict` in shaders/net.slang; and the buffer that begins with it.
    pub room: u64,
    pub raw: vk::Buffer,
    /// Where those are: `EACH` halves for each place, right behind that; `KINDS` for every 4 by 4 of them; and `KINDS`
    /// for all of it.
    pub each: u64,
    pub kinds: u64,
    pub whole: u64,
    /// The texture drawn finer, and how far behind `room` its blocks begin; `linear`: its colours came as light.
    pub fine: Option<(Fine, u64)>,
    pub linear: bool,
    /// The numbers its textures had are no more, and no others are known yet.
    blind: bool,
}

impl Thought {
    /// Of what draws a texture finer: its steps, in `room`.
    pub(crate) fn of(
        steps: Vec<(Job, [u32; 3], u64)>,
        room: &Buffer,
        fine: Option<(Fine, u64)>,
        linear: bool,
    ) -> Self {
        let (room, raw) = (room.address, room.raw);
        let (each, kinds, whole) = (0, 0, 0);
        let (next, row, size, blind) = (0, 0, [0; 2], false);
        Thought { steps, next, row, size, room, raw, each, kinds, whole, fine, linear, blind }
    }

    pub fn done(&self) -> bool {
        self.next == self.steps.len()
    }

    /// About so many multiplications are done, of so many in all.
    pub fn progress(&self) -> (u64, u64) {
        let all = self.steps.iter().map(|(.., cost)| cost).sum();
        let before = self.steps[..self.next].iter().map(|(.., cost)| cost).sum::<u64>();
        let now = self.steps.get(self.next).map_or(0, |(_, [_, rows, _], cost)| {
            cost * u64::from(self.row) / u64::from(*rows).max(1)
        });
        (before + now, all)
    }

    /// It cannot go on before it knows again what number its texture has.
    pub fn waiting(&self) -> bool {
        self.blind && self.steps.get(self.next).is_some_and(|(job, ..)| step::reads(job.step))
    }

    /// In this frame the texture it looks at, and the one that says how that leans, have these numbers; none: it has
    /// none, and what reads them waits.
    pub fn shown(&mut self, numbers: Option<(u32, i32)>) {
        self.blind = numbers.is_none();
        let Some((texture, leans)) = numbers else { return };
        for (job, ..) in &mut self.steps[self.next..] {
            if step::reads(job.step) {
                job.texture = texture as i32;
                job.leans = if job.leans < 0 { job.leans } else { leans };
            }
        }
    }
}

impl Net {
    /// `finer`: what is known of how to draw textures finer, or nothing.
    pub fn new(
        gpu: &Gpu,
        textures: vk::DescriptorSetLayout,
        learned: &[u8],
        [finer, finest]: [&[u8]; 2],
    ) -> Result<Self> {
        let bad = || Error("the recogniser's file is broken".into());
        let (head, rest) = learned.split_at_checked(8 + 8 * LEVELS).ok_or_else(bad)?;
        let numbers: Vec<u32> =
            head[8..].as_chunks().0.iter().map(|four| u32::from_le_bytes(*four)).collect();
        if &head[..8] != b"matter 5" || numbers[2] != PARTS {
            return Err(bad());
        }
        let last = rest.len().checked_sub(CLUES * CLUE * 4).ok_or_else(bad)?;
        let (rest, clues) = rest.split_at(last);
        let clues: Vec<f32> =
            clues.as_chunks().0.iter().map(|four| f32::from_le_bytes(*four)).collect();
        let clues = clues.as_chunks().0.to_vec();
        let wide = std::array::from_fn(|level| numbers[level]);
        let deep = std::array::from_fn(|level| numbers[LEVELS + level]);
        let weights = known_to(gpu, rest)?;
        let constants = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .size(size_of::<Job>() as u32);
        // SAFETY: made from the live device, and kept until `free`.
        let (layout, kernel) = unsafe {
            let layout = gpu.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[textures])
                    .push_constant_ranges(&[constants]),
                None,
            )?;
            (layout, Kernel::new(&gpu.device, layout, CODE)?)
        };
        // (`SPECTER_MATRIX=off` leaves them out, to compare)
        let off = std::env::var("SPECTER_MATRIX").is_ok_and(|matrix| matrix == "off");
        let matrix = (gpu.matrix && !off).then(|| Kernel::new(&gpu.device, layout, MATRIX_CODE));
        let matrix = matrix.transpose().map_err(|error| say!("no matrix units: {error}")).ok();
        let matrix = matrix.flatten();
        let mut net =
            Net { layout, kernel, matrix, weights, wide, deep, clues, finer: None, finest: None };
        let (_, used) = net.steps(&Look::of([32; 2], 0, false), &Buffer::default());
        if used != rest.len() as u64 {
            return Err(bad());
        }
        if !finer.is_empty() {
            let read = Span::new(gpu, finer);
            net.finer = read.map_err(|error| say!("textures stay as they are: {error}")).ok();
        }
        if net.finer.is_some() && !finest.is_empty() && !off {
            let read = Dat::new(gpu, layout, finest);
            net.finest =
                read.map_err(|error| say!("textures stay as SPAN draws them: {error}")).ok();
        }
        Ok(net)
    }

    /// How large a picture a texture of this size is looked at in, without the margin: no side is longer than `most`, and
    /// both are multiples of 32, so that each level can be half as large as the one before.
    pub fn fitting(size: [u32; 2], most: u32) -> [u32; 2] {
        let long = size[0].max(size[1]).max(1);
        let by = |side: u32, to: u32| {
            let side = u64::from(side) * u64::from(to) / u64::from(long);
            ((side as u32 + 16) / 32 * 32).max(32)
        };
        size.map(|side| by(side, long.clamp(256, most)))
    }

    /// Whether it can draw textures finer than they are.
    pub fn draws(&self) -> bool {
        self.finer.is_some()
    }

    /// What draws them finer still, once SPAN has.
    pub fn finest(&self) -> Option<&Dat> {
        self.finest.as_ref()
    }

    /// Memory for any picture to go through, one after another, that is looked at no larger than this.
    pub fn room(&self, gpu: &Gpu, inner: [u32; 2]) -> Result<Buffer> {
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC;
        let sizes = [PIECE, 2 * PIECE].map(|side| Fine::of([side; 2], true));
        let finer = |finer: &Span| {
            sizes.iter().flatten().map(|fine| finer.places(fine).bytes).max().unwrap_or(0)
        };
        let size = self.bytes(inner) + self.finer.as_ref().map_or(0, finer);
        gpu.buffer("thought", size, usage, MemoryLocation::GpuOnly)
    }

    /// So many bytes are needed for one, its answers with them.
    fn bytes(&self, inner: [u32; 2]) -> u64 {
        let [x, y] = inner.map(|side| u64::from(side + 2 * MARGIN));
        // (the kinds of all of it, how much each place matters for those, and the kinds of every few places)
        let besides = (2 * u64::from(KINDS) + x * y / 256 + x * y / 16 * u64::from(KINDS)) * 2 + 64;
        self.places([x as u32, y as u32]).1 + besides + y / 4 * u64::from(PARTS) * 2 * 4
    }

    /// Where each level's two layers begin, and where they end.
    fn places(&self, size: [u32; 2]) -> (Vec<[u64; 2]>, u64) {
        layers(VERDICT, size, &self.wide)
    }

    /// All that is to be done for a picture, and so many bytes of what is learned are used for it.
    fn steps(&self, look: &Look, room: &Buffer) -> (Thought, u64) {
        let (raw, room) = (room.raw, room.address);
        let size = look.size.map(|side| side + 2 * MARGIN);
        let (layers, end) = self.places(size);
        let at = |level: usize| layers[level].map(|place| room + place);
        let wide = self.wide;
        let matrix = self.matrix.is_some();
        let mut steps =
            Steps { weights: self.weights.address, used: 0, size, all: Vec::new(), matrix };
        let (leans, kind) =
            look.leans.map_or((-1, 0), |(number, kind)| (number as i32, kind as u32));
        let (inner, linear) = (look.size, u32::from(look.linear));
        // How much of it lets through what is behind it, and how much has holes
        let [through, cut] =
            [Clue::Through, Clue::Cut].map(|clue| look.clues.get(clue).unwrap_or(0.0));
        let flags = if through + cut > 0.0 { HAS_HOLES } else { 0 };
        let [a, b] = at(0);
        let job = Job { to: a, outof: TOLD, step: step::READ, inner, ..Job::zeroed() };
        let job = Job { flags, ..job };
        let job = Job { texture: look.color as i32, linear, leans, kind, ..job };
        steps.add(0, job, 0, 16);
        steps.close(0, [a, b], [TOLD, wide[0]], ONLY_MORE);
        steps.close(0, [b, a], [wide[0]; 2], ONLY_MORE);
        for level in 1..LEVELS {
            let both = [at(level - 1)[0], at(level)[0]];
            steps.smaller(level, both, [wide[level - 1], wide[level]]);
            for _ in 0..self.deep[level] {
                steps.block(level, at(level), wide[level], level == 1);
            }
        }
        let top = LEVELS - 1;
        let into = wide[top];
        // (behind all layers there is room for how much each place matters, and behind that for what is said of all)
        let matters = room + end;
        let places = u64::from(steps.of(top)[0]) * u64::from(steps.of(top)[1]);
        let whole = matters + (places * 2).next_multiple_of(16);
        // (those twice: as it answers, and as what is behind that speaks for itself)
        let kinds = whole + 2 * u64::from(KINDS) * 2;
        let weights = u64::from(into) + 4 + HIDDEN * (2 * u64::from(into) + 1);
        let weights = weights + 2 * u64::from(KINDS) * (HIDDEN + 1);
        let job = Job { from: at(top)[0], other: matters, to: whole, into, ..Job::zeroed() };
        let job = Job { outof: 2 * KINDS, step: step::WHOLE, ..job };
        steps.add(top, job, weights, 4 * u64::from(into));
        for level in (0..top).rev() {
            steps.larger(level, at(level + 1), at(level)[0], [wide[level + 1], wide[level]]);
            if level > 0 {
                steps.block(level, at(level), wide[level], level == 1);
            } else {
                steps.close(0, at(0), [wide[0]; 2], ONLY_MORE);
            }
            if level == 2 {
                let (from, to) = (at(2)[0], kinds);
                steps.point(2, Job { from, to, into: wide[2], outof: KINDS, ..Job::zeroed() });
                let [x, y] = steps.of(2).map(u64::from);
                let to = kinds + x * y * u64::from(KINDS) * 2;
                let job = Job { from, to, into: wide[2], step: step::INNER, ..Job::zeroed() };
                steps.add(2, job, 0, u64::from(wide[2]));
            }
        }
        steps.close(0, [b, a], [wide[0], EACH], 0);
        let each = a;
        let two = |a: f32, b: f32| u32::from(to_half(a)) | u32::from(to_half(b)) << 16;
        let hints = self.hints(&look.clues);
        let hints = std::array::from_fn(|at| two(hints[2 * at], hints[2 * at + 1]));
        let job = Job { from: each, other: kinds, to: room, outof: KINDS, inner, ..Job::zeroed() };
        let job = Job { texture: look.color as i32, flags: two(through, cut), hints, ..job };
        let speaks = (SEEN + 2 * u64::from(PARTS)) * u64::from(KINDS);
        steps.add(0, Job { step: step::JUDGE, ..job }, speaks, 16);
        let Steps { used, all: mut steps, .. } = steps;
        let mut fine = None;
        if let Some((finer, wish)) = self.finer.as_ref().zip(look.fine) {
            let behind = self.bytes(look.size).next_multiple_of(16);
            steps.extend(finer.steps(&wish, look, room + behind, matrix));
            fine = Some((wish, behind + finer.places(&wish).blocks));
        }
        let linear = look.linear;
        let (next, row, blind) = (0, 0, false);
        (
            Thought { steps, next, row, size, room, raw, each, kinds, whole, fine, linear, blind },
            used,
        )
    }

    /// How much all clues together speak for each kind, as logarithms.
    fn hints(&self, clues: &Clues) -> [f32; KINDS as usize] {
        let mut hints = [0.0; KINDS as usize];
        for (clue, [mean, weights @ ..]) in clues.all().into_iter().zip(&self.clues) {
            let Some(clue) = clue else { continue };
            for (hint, weight) in hints.iter_mut().zip(weights) {
                *hint += (clue - mean) * weight;
            }
        }
        hints
    }

    /// Begins to look at a texture, in what `room` makes for a picture so large.
    pub fn look(&self, look: &Look, room: &Buffer) -> Thought {
        self.steps(look, room).0
    }

    /// Goes on with it for about so many multiplications, and at least one row of groups. The textures must be ready to be
    /// read.
    pub fn go_on(
        &self,
        gpu: &Gpu,
        commands: vk::CommandBuffer,
        textures: vk::DescriptorSet,
        thought: &mut Thought,
        mut most: u64,
    ) -> u64 {
        let (device, all) = (&gpu.device, most);
        // SAFETY: the kernel and the list belong together, and who calls holds all it works on until the commands have run.
        unsafe {
            let point = vk::PipelineBindPoint::COMPUTE;
            device.cmd_bind_descriptor_sets(commands, point, self.layout, 0, &[textures], &[]);
            let mut bound = None;
            while let Some((job, [x, y, z], cost)) = thought.steps.get(thought.next) {
                if thought.blind && step::reads(job.step) {
                    break;
                }
                let kernel = match (job.step, &self.matrix, &self.finest) {
                    (step::MATRIX, Some(matrix), _) => matrix,
                    (step::DAT_TIMES..=step::DAT_SOFTMAX, _, Some(dat)) => dat.kernel(job.step),
                    _ => &self.kernel,
                };
                if bound != Some(kernel.pipeline) {
                    device.cmd_bind_pipeline(commands, point, kernel.pipeline);
                    bound = Some(kernel.pipeline);
                }
                let row = (cost / u64::from(*y)).max(1);
                let rows = (most / row).clamp(1, u64::from(y - thought.row)) as u32;
                // (what reads a texture reads all of it while its number is known)
                let rows = if step::reads(job.step) { y - thought.row } else { rows };
                let job = Job { first: thought.row, ..*job };
                let (stage, bytes) = (vk::ShaderStageFlags::COMPUTE, bytemuck::bytes_of(&job));
                device.cmd_push_constants(commands, self.layout, stage, 0, bytes);
                device.cmd_dispatch(commands, *x, rows, *z);
                full_barrier(device, commands);
                thought.row += rows;
                if thought.row == *y {
                    (thought.next, thought.row) = (thought.next + 1, 0);
                }
                most = most.saturating_sub(row * u64::from(rows));
                if most == 0 {
                    break;
                }
            }
        }
        all - most
    }

    pub fn free(self, gpu: &Gpu) {
        // SAFETY: the caller knows the card is done with all that was made with it.
        unsafe {
            gpu.device.destroy_pipeline(self.kernel.pipeline, None);
            if let Some(matrix) = self.matrix {
                gpu.device.destroy_pipeline(matrix.pipeline, None);
            }
            gpu.device.destroy_pipeline_layout(self.layout, None);
        }
        gpu.free(self.weights);
        self.finer.into_iter().for_each(|finer| gpu.free(finer.weights));
        self.finest.into_iter().for_each(|finest| finest.free(gpu));
    }
}

/// Puts what is learned where the card can read it.
pub(crate) fn known_to(gpu: &Gpu, learned: &[u8]) -> Result<Buffer> {
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
    let size = learned.len() as u64;
    let weights = gpu.buffer("what is learned", size, usage, MemoryLocation::GpuOnly)?;
    let staging = gpu.staging("what is learned", learned)?;
    gpu.once(|work| {
        let copy = [vk::BufferCopy::default().size(size)];
        // SAFETY: both are as large as that, and live until the commands have run.
        unsafe { gpu.device.cmd_copy_buffer(work.commands, staging.raw, weights.raw, &copy) };
        work.held.buffers.push(staging);
        Ok(())
    })?;
    Ok(weights)
}

/// Where everything lies while a texture is drawn finer, in bytes from where its room begins.
struct Drawing {
    /// Six layers of `WIDE` numbers for each place of a piece. What is said of each place takes the room of the first two
    /// at the end, and what the texture tells of it is in the fourth at first.
    layers: [u64; 6],
    /// The picture half as fine, not packed yet.
    halves: u64,
    blocks: u64,
    bytes: u64,
}

impl Span {
    fn new(gpu: &Gpu, learned: &[u8]) -> Result<Self> {
        let bad = || Error("the file of what draws them finer is broken".into());
        let (head, rest) = learned.split_at_checked(16).ok_or_else(bad)?;
        let [wide, blocks] =
            [8, 12].map(|at| u32::from_le_bytes(head[at..at + 4].try_into().unwrap()));
        if &head[..8] != b"span 01 " || wide != WIDE || blocks as usize != BLOCKS {
            return Err(bad());
        }
        let span = Span { weights: known_to(gpu, rest)? };
        let around = [16 + 2 * MARGIN; 2];
        if span
            .think(
                around,
                &span.places(&Fine { size: [16; 2], half: false, heights: true }),
                0,
                false,
            )
            .used
            != rest.len() as u64
        {
            gpu.free(span.weights);
            return Err(bad());
        }
        Ok(span)
    }

    fn places(&self, fine: &Fine) -> Drawing {
        let piece = fine.size.map(|side| side.min(CUT) + 2 * MARGIN);
        let area = |size: [u32; 2]| u64::from(size[0]) * u64::from(size[1]);
        let layer = (area(piece) * u64::from(WIDE) * 2).next_multiple_of(16);
        let layers = std::array::from_fn(|at| at as u64 * layer);
        let halves = 6 * layer;
        let blocks = halves + 4 * area(fine.size) * 8;
        Drawing { layers, halves, blocks, bytes: blocks + fine.bytes() }
    }

    /// What the network does with one piece, of which READ put what is known in the fourth layer.
    fn think(&self, size: [u32; 2], places: &Drawing, room: u64, matrix: bool) -> Steps {
        let [feature, first, x, one, two, cat] = places.layers.map(|at| room + at);
        let weights = self.weights.address;
        let mut steps = Steps { weights, used: 0, size, all: Vec::new(), matrix };
        let close =
            |steps: &mut Steps, [from, to]: [u64; 2], [into, outof]: [u32; 2], other, flags| {
                let job =
                    Job { from, other, to, into, outof, step: step::CLOSE, flags, ..Job::zeroed() };
                let weights = u64::from(outof) * (u64::from(into) * 9 + 1);
                steps.add(0, job, weights, weights);
            };
        close(&mut steps, [one, feature], [TOLD, WIDE], 0, 0);
        for block in 0..BLOCKS {
            // (the first two blocks' own are kept, those of the rest are made where they were)
            let from = [feature, first, x][block.min(2)];
            let to = if block == 0 { first } else { x };
            close(&mut steps, [from, one], [WIDE; 2], 0, 0);
            close(&mut steps, [one, two], [WIDE; 2], 0, SILU_IN);
            close(&mut steps, [two, to], [WIDE; 2], from, SILU_IN | GATE);
        }
        close(&mut steps, [x, two], [WIDE; 2], 0, 0);
        // What all of those say together: what the first layer said, the last, the first block, and the last's first
        for (from, flags) in [(feature, 0), (two, ADDS), (first, ADDS), (one, ADDS | SILU_IN)] {
            let job =
                Job { from, other: cat, to: cat, into: WIDE, outof: WIDE, flags, ..Job::zeroed() };
            steps.point(0, job);
        }
        close(&mut steps, [cat, feature], [WIDE, SAID], 0, 0);
        steps
    }

    /// All that is to be done for a texture.
    fn steps(
        &self,
        fine: &Fine,
        look: &Look,
        room: u64,
        matrix: bool,
    ) -> Vec<(Job, [u32; 3], u64)> {
        let places = self.places(fine);
        let mut all = Vec::new();
        let (across, down) = (fine.size[0].div_ceil(CUT), fine.size[1].div_ceil(CUT));
        let (heights, blocks) = (if fine.heights { HEIGHTS } else { 0 }, room + places.blocks);
        let shown = Job {
            texture: look.color as i32,
            linear: u32::from(look.linear),
            inner: fine.size,
            leans: -1,
            ..Job::zeroed()
        };
        for (x, y) in (0..down).flat_map(|y| (0..across).map(move |x| (x, y))) {
            let first = [x * CUT, y * CUT];
            let size = [0, 1].map(|i| (fine.size[i] - first[i]).min(CUT));
            let around = size.map(|side| side + 2 * MARGIN);
            let hints = [first[0], first[1], 0, 0, 0, 0, 0, 0];
            let read = Job { to: room + places.layers[3], step: step::READ, hints, ..shown };
            let mut steps = Steps { weights: 0, used: 0, size: around, all: Vec::new(), matrix };
            steps.push(Job { size: around, before: around, ..read }, 16);
            steps.all.append(&mut self.think(around, &places, room, matrix).all);
            let draw = Job {
                from: room + places.layers[0],
                other: room + places.halves,
                to: if fine.half { 0 } else { blocks },
                before: around,
                size,
                step: step::DRAW,
                flags: heights,
                hints,
                ..shown
            };
            steps.push(draw, 400);
            all.append(&mut steps.all);
        }
        all.extend(packs(fine, &shown, room + places.halves, blocks));
        all
    }
}

/// The levels of a texture drawn finer, packed: from `halves`, the picture half as fine, and then from the texture's own.
pub(crate) fn packs(
    fine: &Fine,
    shown: &Job,
    halves: u64,
    blocks: u64,
) -> Vec<(Job, [u32; 3], u64)> {
    let (chain, ..) = levels(fine.drawn());
    let heights = if fine.heights { HEIGHTS } else { 0 };
    let mut steps = Steps { weights: 0, used: 0, size: [0; 2], all: Vec::new(), matrix: false };
    for (number, level) in (u32::from(fine.half)..).zip(&chain).skip(usize::from(!fine.half)) {
        let pack = Job {
            other: halves,
            to: blocks + level.blocks * BLOCK,
            before: level.size,
            size: level.size.map(|side| side.div_ceil(4)),
            step: step::PACK,
            flags: heights,
            kind: number,
            ..*shown
        };
        steps.push(pack, 400);
    }
    steps.all
}

/// All that the network says of a texture.
pub struct Answers {
    /// So many places across and down there are `each` for, of `EACH` numbers; and a fourth of both for `kinds`.
    pub size: [u32; 2],
    pub each: Vec<f32>,
    pub kinds: Vec<f32>,
    pub whole: Vec<f32>,
    /// The logarithms of how likely each kind is, then what is added to how likely metal is, and the light painted in.
    pub verdict: Vec<f32>,
}

impl Store {
    /// Looks at a texture at once, and waits for what there is to say. For tests and tools.
    pub fn judge(&self, net: &Net, texture: &Texture, clues: Clues) -> Result<Answers> {
        let gpu = &self.gpu;
        let image = gpu.once(|work| textures::upload(work, texture))?;
        let color = self.name_texture(&image)?;
        let size = Net::fitting([texture.width, texture.height], 512);
        let look = Look { clues, ..Look::of(size, color, texture.color) };
        let room = net.room(gpu, size)?;
        let mut thought = net.look(&look, &room);
        let [x, y] = thought.size.map(u64::from);
        // Where each answer begins there, and how many halves it is
        let parts = [
            (thought.each - room.address, x * y * u64::from(EACH)),
            (thought.kinds - room.address, x * y / 16 * u64::from(KINDS)),
            (thought.whole - room.address, u64::from(KINDS)),
            (0, VERDICT / 2),
        ];
        let all: u64 = parts.iter().map(|(_, halves)| halves * 2).sum();
        let told = vk::BufferUsageFlags::TRANSFER_DST;
        let mut back = gpu.buffer("answers", all, told, MemoryLocation::GpuToCpu)?;
        gpu.once(|work| {
            net.go_on(gpu, work.commands, self.texture_set, &mut thought, u64::MAX);
            let mut at = 0;
            let copies = parts.map(|(from, halves)| {
                let copy = vk::BufferCopy { src_offset: from, dst_offset: at, size: halves * 2 };
                at += halves * 2;
                copy
            });
            // SAFETY: the parts lie in both buffers, which live until the commands have run.
            unsafe { gpu.device.cmd_copy_buffer(work.commands, room.raw, back.raw, &copies) };
            Ok(())
        })?;
        let halves: Vec<f32> = back
            .bytes()
            .ok_or_else(|| Error("memory the CPU cannot reach".into()))?[..all as usize]
            .as_chunks()
            .0
            .iter()
            .map(|two| from_half(*two))
            .collect();
        // Without the margin
        let within = |from: usize, by: u32, numbers: u32| -> Vec<f32> {
            let wide = thought.size[0] / by;
            let rows = MARGIN / by..(MARGIN + size[1]) / by;
            let row = |y: u32| {
                let first = from + ((y * wide + MARGIN / by) * numbers) as usize;
                &halves[first..first + (size[0] / by * numbers) as usize]
            };
            rows.flat_map(row).copied().collect()
        };
        let [first, second, third, _] = parts.map(|(_, halves)| halves as usize);
        let third = first + second + third;
        let answers = Answers {
            size,
            each: within(0, 1, EACH),
            kinds: within(first, 4, KINDS),
            whole: halves[first + second..third].to_vec(),
            verdict: halves[third..].to_vec(),
        };
        gpu.free(back);
        self.free(&mut Held {
            buffers: vec![room],
            images: vec![image],
            textures: vec![color],
            ..Held::default()
        });
        Ok(answers)
    }

    /// The network with what it learned, and what it knows of how to draw textures finer and finer still, or nothing.
    pub fn net(&self, learned: &[u8], finer: [&[u8]; 2]) -> Result<Net> {
        Net::new(&self.gpu, self.texture_layout, learned, finer)
    }

    /// Draws a texture finer than it is, at once: how, and the blocks of all its levels. `heights`: its alpha says nothing;
    /// `finest`: by DAT, and not by SPAN. For tests and tools.
    pub fn draw(
        &self,
        net: &Net,
        texture: &Texture,
        heights: bool,
        finest: bool,
    ) -> Result<(Fine, Vec<u8>)> {
        let gpu = &self.gpu;
        let size = [texture.width, texture.height];
        let fine = Fine::of(size, heights).filter(|_| net.draws());
        let fine = fine.ok_or_else(|| Error("a texture that stays as it is".into()))?;
        let image = gpu.once(|work| textures::upload(work, texture))?;
        let color = self.name_texture(&image)?;
        let looked_at = Net::fitting(size, 512);
        let look = Look { fine: Some(fine), ..Look::of(looked_at, color, texture.color) };
        let (room, mut thought) = match net.finest().filter(|_| finest) {
            Some(dat) => {
                let room = gpu.once(|work| dat.room(work))?;
                let thought = dat.look(&look, &room);
                (room, thought.ok_or_else(|| Error("nothing to draw".into()))?)
            }
            None => {
                let room = net.room(gpu, looked_at)?;
                let thought = net.look(&look, &room);
                (room, thought)
            }
        };
        let at = thought.fine.map_or(0, |(_, at)| at);
        let told = vk::BufferUsageFlags::TRANSFER_DST;
        let size = fine.bytes();
        let mut back = gpu.buffer("drawn finer", size, told, MemoryLocation::GpuToCpu)?;
        gpu.once(|work| {
            net.go_on(gpu, work.commands, self.texture_set, &mut thought, u64::MAX);
            let copy = [vk::BufferCopy { src_offset: at, dst_offset: 0, size }];
            // SAFETY: both are as large as that, and live until the commands have run.
            unsafe { gpu.device.cmd_copy_buffer(work.commands, room.raw, back.raw, &copy) };
            Ok(())
        })?;
        let blocks = back.bytes().map(|bytes| bytes[..size as usize].to_vec());
        gpu.free(back);
        self.free(&mut Held {
            buffers: vec![room],
            images: vec![image],
            textures: vec![color],
            ..Held::default()
        });
        Ok((fine, blocks.ok_or_else(|| Error("memory the CPU cannot reach".into()))?))
    }

    pub fn free_net(&self, net: Net) {
        net.free(&self.gpu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_fits_what_every_card_takes() {
        assert_eq!(size_of::<Job>(), 128);
    }
}
