//! Runs the small network that tells what a texture shows (shaders/net.slang). What it knows is in data/matter/net.bin,
//! which tools/matter/export.py made.

use crate::gpu::{Buffer, Gpu, Held, from_half, full_barrier, to_half};
use crate::kernel::Kernel;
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
    match std::env::var("SPECTER_NET").as_deref() {
        Ok("off") => Cow::Borrowed(&[]),
        Ok(path) => Cow::Owned(std::fs::read(path).unwrap_or_else(|error| {
            say!("{path}: {error}");
            Vec::new()
        })),
        Err(_) => Cow::Borrowed(include_bytes!(concat!(env!("OUT_DIR"), "/net.bin"))),
    }
}

/// What runs it.
pub const CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/net.spv"));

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

/// `Job` in shaders/net.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Job {
    from: u64,
    other: u64,
    to: u64,
    weights: u64,
    before: [u32; 2],
    size: [u32; 2],
    into: u32,
    outof: u32,
    step: u32,
    flags: u32,
    inner: [u32; 2],
    texture: i32,
    leans: i32,
    kind: u32,
    linear: u32,
    places: u32,
    first: u32,
    hints: [u32; 8],
}

mod step {
    pub const READ: u32 = 0;
    pub const CLOSE: u32 = 1;
    pub const AROUND: u32 = 2;
    pub const MIX: u32 = 3;
    pub const POINT: u32 = 4;
    pub const SMALLER: u32 = 5;
    pub const LARGER: u32 = 6;
    pub const WHOLE: u32 = 7;
    pub const JUDGE: u32 = 8;
}
const ONLY_MORE: u32 = 1;
const ADDS: u32 = 2;
const HAS_HOLES: u32 = 4;

pub struct Net {
    layout: vk::PipelineLayout,
    kernel: Kernel,
    weights: Buffer,
    wide: [u32; LEVELS],
    deep: [u32; LEVELS],
    clues: Vec<[f32; CLUE]>,
}

/// So much room there is before the answers for each place.
pub const VERDICT: u64 = 64;
/// What a kind is judged by: what the network says of all of a texture and, on average, of its parts; how much is metal,
/// how rough that is and how unevenly so; how evenly it lets through what is behind it, how much of it is more open than
/// not where it does, and where it has holes; and what is so for all of them.
const SEEN: u64 = 2 * KINDS as u64 + 7;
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
}

impl Look {
    pub fn of(size: [u32; 2], color: u32, linear: bool) -> Self {
        Look { size, color, linear, leans: None, clues: Clues::default() }
    }
}

/// One picture on its way through the network.
pub struct Thought {
    steps: Vec<(Job, [u32; 3], u64)>,
    next: usize,
    /// And the row of groups to go on with there.
    row: u32,
    /// So large it is with its margin.
    pub size: [u32; 2],
    /// What follows from all answers, `Verdict` in shaders/net.slang.
    pub room: u64,
    /// Where those are: `EACH` halves for each place, right behind that; `KINDS` for every 4 by 4 of them; and `KINDS`
    /// for all of it.
    pub each: u64,
    pub kinds: u64,
    pub whole: u64,
}

impl Thought {
    pub fn done(&self) -> bool {
        self.next == self.steps.len()
    }
}

impl Net {
    pub fn new(gpu: &Gpu, textures: vk::DescriptorSetLayout, learned: &[u8]) -> Result<Self> {
        let bad = || Error("the recogniser's file is broken".into());
        let (head, rest) = learned.split_at_checked(8 + 8 * LEVELS).ok_or_else(bad)?;
        let numbers: Vec<u32> =
            head[8..].as_chunks().0.iter().map(|four| u32::from_le_bytes(*four)).collect();
        if &head[..8] != b"matter 4" {
            return Err(bad());
        }
        let last = rest.len().checked_sub(CLUES * CLUE * 4).ok_or_else(bad)?;
        let (rest, clues) = rest.split_at(last);
        let clues: Vec<f32> =
            clues.as_chunks().0.iter().map(|four| f32::from_le_bytes(*four)).collect();
        let clues = clues.as_chunks().0.to_vec();
        let wide = std::array::from_fn(|level| numbers[level]);
        let deep = std::array::from_fn(|level| numbers[LEVELS + level]);
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        let weights =
            gpu.buffer("what is learned", rest.len() as u64, usage, MemoryLocation::GpuOnly)?;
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
        let net = Net { layout, kernel, weights, wide, deep, clues };
        let (_, used) = net.steps(&Look::of([32; 2], 0, false), 0);
        if used != rest.len() as u64 {
            return Err(bad());
        }
        let staging = gpu.staging("what is learned", rest)?;
        gpu.once(|work| {
            let copy = [vk::BufferCopy::default().size(rest.len() as u64)];
            // SAFETY: both are as large as that, and live until the commands have run.
            unsafe {
                gpu.device.cmd_copy_buffer(work.commands, staging.raw, net.weights.raw, &copy)
            };
            work.held.buffers.push(staging);
            Ok(())
        })?;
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

    /// Memory for pictures as large as this to go through, one after another.
    pub fn room(&self, gpu: &Gpu, inner: [u32; 2]) -> Result<Buffer> {
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC;
        gpu.buffer("thought", self.bytes(inner), usage, MemoryLocation::GpuOnly)
    }

    /// So many bytes are needed for one, its answers with them.
    fn bytes(&self, inner: [u32; 2]) -> u64 {
        let [x, y] = inner.map(|side| u64::from(side + 2 * MARGIN));
        // (the kinds of all of it, how much each place matters for those, and the kinds of every few places)
        let besides = (u64::from(KINDS) + x * y / 256 + x * y / 16 * u64::from(KINDS)) * 2 + 64;
        self.places([x as u32, y as u32]).1 + besides
    }

    /// Where each level's two layers begin, then the answers of each place, of the kinds, and of all; and what it all takes.
    fn places(&self, size: [u32; 2]) -> ([[u64; 2]; LEVELS], u64) {
        let mut at = VERDICT;
        let mut take = |numbers: u64| {
            let here = at;
            at += (numbers * 2).next_multiple_of(16);
            here
        };
        let area = |level: usize| u64::from(size[0] >> level) * u64::from(size[1] >> level);
        let layers = std::array::from_fn(|level| {
            let wide = u64::from(self.wide[level].max(TOLD));
            [take(area(level) * wide), take(area(level) * wide)]
        });
        (layers, at)
    }

    /// All that is to be done for a picture, and so many bytes of what is learned are used for it.
    fn steps(&self, look: &Look, room: u64) -> (Thought, u64) {
        let size = look.size.map(|side| side + 2 * MARGIN);
        let (layers, end) = self.places(size);
        let at = |level: usize, which: usize| room + layers[level][which];
        let wide = self.wide;
        let mut used = 0;
        let mut steps: Vec<(Job, [u32; 3], u64)> = Vec::new();
        let of = |level: usize| size.map(|side| side >> level);
        // `weights`: how many it takes; `cost`: how many multiplications there are for each place
        let mut add = |level: usize, mut job: Job, weights: u64, cost: u64| {
            let [x, y] = of(level);
            job.size = [x, y];
            if job.before == [0; 2] {
                job.before = job.size;
            }
            job.weights = self.weights.address + used;
            used += weights * 2;
            // So many that all threads of a group have something to do, and it has room for what they look at
            job.places = match job.outof {
                0..=8 => 32,
                9..=48 => 16,
                49..=160 => 8,
                _ => 4,
            };
            let groups = match job.step {
                step::READ => [x.div_ceil(8), y.div_ceil(8), 1],
                step::WHOLE | step::JUDGE => [1; 3],
                _ => [x.div_ceil(job.places), y, 1],
            };
            steps.push((job, groups, u64::from(x) * u64::from(y) * cost));
        };
        macro_rules! close {
            ($level:expr, $from:expr, $to:expr, $into:expr, $outof:expr, $flags:expr) => {{
                let (from, to, into, outof, flags) = ($from, $to, $into, $outof, $flags);
                let weights = u64::from(outof) * (u64::from(into) * 9 + 1);
                let job = Job { from, to, into, outof, step: step::CLOSE, flags, ..Job::zeroed() };
                add($level, job, weights, weights)
            }};
        }
        macro_rules! point {
            ($level:expr, $job:expr) => {{
                let job = Job { step: step::POINT, ..$job };
                let weights = u64::from(job.outof) * (u64::from(job.into) + 1);
                add($level, job, weights, weights)
            }};
        }
        macro_rules! block {
            ($level:expr) => {{
                let (level, n) = ($level, wide[$level]);
                let (a, b) = (at(level, 0), at(level, 1));
                let back = Job { from: b, other: a, to: a, into: n, outof: n, ..Job::zeroed() };
                if level == 1 {
                    close!(level, a, b, n, n, ONLY_MORE);
                    point!(level, Job { flags: ADDS, ..back });
                } else {
                    let job = Job { from: a, to: b, into: n, outof: n, ..Job::zeroed() };
                    let weights = u64::from(n) * 50;
                    add(level, Job { step: step::AROUND, ..job }, weights, weights);
                    let weights = u64::from(n) * u64::from(6 * n + 4);
                    add(level, Job { step: step::MIX, ..back }, weights, weights);
                }
            }};
        }

        let (leans, kind) =
            look.leans.map_or((-1, 0), |(number, kind)| (number as i32, kind as u32));
        let (inner, linear) = (look.size, u32::from(look.linear));
        // How much of it lets through what is behind it, and how much has holes
        let [through, cut] =
            [Clue::Through, Clue::Cut].map(|clue| look.clues.get(clue).unwrap_or(0.0));
        let flags = if through + cut > 0.0 { HAS_HOLES } else { 0 };
        let job = Job { to: at(0, 0), outof: TOLD, step: step::READ, inner, ..Job::zeroed() };
        let job = Job { flags, ..job };
        let job = Job { texture: look.color as i32, linear, leans, kind, ..job };
        add(0, job, 0, 16);
        close!(0, at(0, 0), at(0, 1), TOLD, wide[0], ONLY_MORE);
        close!(0, at(0, 1), at(0, 0), wide[0], wide[0], ONLY_MORE);
        for level in 1..LEVELS {
            let (into, outof) = (wide[level - 1], wide[level]);
            let weights = u64::from(outof) * (u64::from(into) * 4 + 1);
            let (from, to) = (at(level - 1, 0), at(level, 0));
            let job = Job { from, to, into, outof, before: of(level - 1), ..Job::zeroed() };
            add(level, Job { step: step::SMALLER, ..job }, weights, weights);
            for _ in 0..self.deep[level] {
                block!(level);
            }
        }
        let top = LEVELS - 1;
        let into = wide[top];
        // (behind all layers there is room for how much each place matters, and behind that for what is said of all)
        let matters = room + end;
        let places = u64::from(of(top)[0]) * u64::from(of(top)[1]);
        let whole = matters + (places * 2).next_multiple_of(16);
        let kinds = whole + u64::from(KINDS) * 2;
        let weights = u64::from(into) + 4 + HIDDEN * (2 * u64::from(into) + 1);
        let weights = weights + u64::from(KINDS) * (HIDDEN + 1);
        let job = Job { from: at(top, 0), other: matters, to: whole, into, ..Job::zeroed() };
        let job = Job { outof: KINDS, step: step::WHOLE, ..job };
        add(top, job, weights, 4 * u64::from(into));
        for level in (0..top).rev() {
            let (into, outof) = (wide[level + 1], wide[level]);
            let (from, to) = (at(level + 1, 0), at(level + 1, 1));
            point!(level + 1, Job { from, to, into, outof, ..Job::zeroed() });
            let (from, to) = (at(level + 1, 1), at(level, 0));
            let job = Job { from, other: to, to, into: outof, outof, ..Job::zeroed() };
            let job = Job { before: of(level + 1), step: step::LARGER, ..job };
            add(level, job, 0, u64::from(outof) * 4);
            if level > 0 {
                block!(level);
            } else {
                close!(0, at(0, 0), at(0, 1), wide[0], wide[0], ONLY_MORE);
            }
            if level == 2 {
                let (from, to) = (at(2, 0), kinds);
                point!(2, Job { from, to, into: wide[2], outof: KINDS, ..Job::zeroed() });
            }
        }
        close!(0, at(0, 1), at(0, 0), wide[0], EACH, 0);
        let each = at(0, 0);
        let two = |a: f32, b: f32| u32::from(to_half(a)) | u32::from(to_half(b)) << 16;
        let hints = self.hints(&look.clues);
        let hints = std::array::from_fn(|at| two(hints[2 * at], hints[2 * at + 1]));
        let job = Job { from: each, other: kinds, to: room, outof: KINDS, inner, ..Job::zeroed() };
        let job = Job { texture: look.color as i32, flags: two(through, cut), hints, ..job };
        add(0, Job { step: step::JUDGE, ..job }, SEEN * u64::from(KINDS), 16);
        (Thought { steps, next: 0, row: 0, size, room, each, kinds, whole }, used)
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

    /// Begins to look at a texture. At `room` there is to be as much memory as `room` makes for a picture so large.
    pub fn look(&self, look: &Look, room: u64) -> Thought {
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
    ) {
        let device = &gpu.device;
        // SAFETY: the kernel and the list belong together, and who calls holds all it works on until the commands have run.
        unsafe {
            let point = vk::PipelineBindPoint::COMPUTE;
            device.cmd_bind_pipeline(commands, point, self.kernel.pipeline);
            device.cmd_bind_descriptor_sets(commands, point, self.layout, 0, &[textures], &[]);
            while let Some((job, [x, y, z], cost)) = thought.steps.get(thought.next) {
                let row = (cost / u64::from(*y)).max(1);
                let rows = (most / row).clamp(1, u64::from(y - thought.row)) as u32;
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
    }

    pub fn free(self, gpu: &Gpu) {
        // SAFETY: the caller knows the card is done with all that was made with it.
        unsafe {
            gpu.device.destroy_pipeline(self.kernel.pipeline, None);
            gpu.device.destroy_pipeline_layout(self.layout, None);
        }
        gpu.free(self.weights);
    }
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
        let mut thought = net.look(&look, room.address);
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

    /// The network with what it learned.
    pub fn net(&self, learned: &[u8]) -> Result<Net> {
        Net::new(&self.gpu, self.texture_layout, learned)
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
