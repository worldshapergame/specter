//! Draws textures finer still, once SPAN has: PBRify's DAT upscaler (tools/matter/export_dat.py), on the card's matrix
//! units (shaders/dat_times.slang, dat_windows.slang and dat.slang). It is some hundred times as slow as SPAN, so it
//! only gets the time that frames leave, and goes piece by piece: 128 by 128 places of a texture at most, each with a
//! margin round it that makes it a multiple of 32, as its windows need. What it says goes through the same DRAW and PACK
//! as SPAN's (shaders/net.slang).

use crate::gpu::{Buffer, Gpu, Work, full_barrier};
use crate::kernel::Kernel;
use crate::learned::{self, Fine, Job, Look, MARGIN, Thought, flag, step};
use crate::{Error, Result};
use ash::vk;
use bytemuck::Zeroable;
use gpu_allocator::MemoryLocation;
use specter_core::say;
use std::borrow::Cow;

const TIMES_CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dat_times.spv"));
const WINDOWS_CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dat_windows.spv"));
const REST_CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dat.spv"));

/// What it knows; `SPECTER_FINEST` names another file, or says `off`.
pub fn known() -> Cow<'static, [u8]> {
    match specter_settings::var("SPECTER_FINEST").as_deref() {
        Some("off") => Cow::Borrowed(&[]),
        Some(path) => Cow::Owned(std::fs::read(path).unwrap_or_else(|error| {
            say!("{path}: {error}");
            Vec::new()
        })),
        None => Cow::Borrowed(include_bytes!(concat!(env!("OUT_DIR"), "/dat.bin"))),
    }
}

/// What each place has: 6 heads of 30 numbers, each with room for 32; three times that for the queries, keys and values,
/// twice for what its feed forward part has in between; and what its upsampler has.
const PADDED: u32 = 192;
const QKV: u32 = 3 * PADDED;
const HIDDEN: u32 = 2 * PADDED;
const FEAT: u32 = 64;
/// What it is given of each place, and what it says of each new one: colours, and what the height is drawn from.
const GIVEN: u32 = 16;
const COLOURS: u32 = 16;
const HEADS: u32 = 6;
/// Places that a window, a POOL and a GRAM go over.
const CHUNK: u32 = 256;
/// Floats that GRAM says for each head of each 256 places.
const GRAMS: u64 = 32 * 32 + 2 * 32;
/// Parts of each block in the file, and of what comes after all residual groups.
const PARTS: usize = 12;
const LAST: usize = 6;
/// The largest piece, without its margin.
const PIECE: u32 = 128;
const MOST: u32 = PIECE + 32;

/// How large a piece of this side gets with its margin, and how wide that margin is: a multiple of 32, with at least 16
/// on each side.
fn margined(side: u32) -> (u32, u32) {
    let all = (side + 32).div_ceil(32) * 32;
    (all, (all - side) / 2)
}

pub struct Dat {
    weights: Buffer,
    /// Where each part begins on the card.
    parts: Vec<u64>,
    groups: usize,
    blocks: usize,
    /// shaders/dat_times.slang, dat_windows.slang and dat.slang.
    kernels: [Kernel; 3],
    /// What names what it draws on the shelf, beside what the texture shows.
    pub judge: u128,
}

/// Where everything lies while a texture is drawn, in bytes from where its room begins.
struct Room {
    read: u64,
    given: u64,
    /// Three of floats, one behind the other: what the first layer said, what each residual group begins with, and the
    /// running sum. At the end, the last of the upsampler takes the room of all three.
    shallow: u64,
    start: u64,
    x: u64,
    normed: u64,
    qkv: u64,
    conv: u64,
    attended: u64,
    mixed: u64,
    hidden: u64,
    sums: u64,
    gates: u64,
    grams: u64,
    /// The attention of the numbers of each head to each other, as a matrix with its bias, all nought but for that.
    matrix: u64,
    said: u64,
    halves: u64,
    blocks: u64,
    bytes: u64,
}

impl Room {
    fn of(fine: &Fine) -> Room {
        let places = u64::from(MOST * MOST);
        let around = u64::from(PIECE + 2 * MARGIN).pow(2);
        let mut at = 0;
        let mut take = |bytes: u64| {
            let here = at;
            at += bytes.next_multiple_of(256);
            here
        };
        let floats = |numbers: u32| places * u64::from(numbers) * 4;
        let halves = |numbers: u32| places * u64::from(numbers) * 2;
        let read = take(around * 8 * 2);
        let given = take(halves(GIVEN));
        let [shallow, start, x] = [(); 3].map(|_| take(floats(PADDED)));
        let normed = take(halves(PADDED));
        let qkv = take(halves(QKV));
        let [conv, attended, mixed] = [(); 3].map(|_| take(halves(PADDED)));
        let hidden = take(halves(HIDDEN));
        let chunks = places / u64::from(CHUNK);
        let sums = take(chunks * u64::from(PADDED) * 4);
        let gates = take(u64::from(PADDED) * 4);
        let grams = take(chunks * u64::from(HEADS) * GRAMS * 4);
        let matrix = take(u64::from(PADDED * (PADDED + 1)) * 2);
        let said = take(around * u64::from(learned::SAID) * 2);
        let area = u64::from(fine.size[0]) * u64::from(fine.size[1]);
        let halves = take(4 * area * 8);
        let blocks = take(fine.bytes());
        Room {
            read,
            given,
            shallow,
            start,
            x,
            normed,
            qkv,
            conv,
            attended,
            mixed,
            hidden,
            sums,
            gates,
            grams,
            matrix,
            said,
            halves,
            blocks,
            bytes: at,
        }
    }
}

/// So many bytes a picture as large as the largest piece has, with so many halves for each place.
#[cfg(test)]
const fn halves_of(numbers: u32) -> u64 {
    (MOST * MOST) as u64 * numbers as u64 * 2
}

/// Where a layer is: its address, how many numbers each place has there, and where its own begin.
type At = (u64, [u32; 2]);

/// All steps of a texture, each with how many groups it takes and about how many multiplications.
struct Plan {
    all: Vec<(Job, [u32; 3], u64)>,
    size: [u32; 2],
}

impl Plan {
    /// A step of the kernels here, on a picture of the piece's size, or `by` times as large.
    fn put(&mut self, job: Job, by: u32) {
        let size = self.size.map(|side| side * by);
        let job = Job { size, ..job };
        let places = size[0] * size[1];
        let chunks = places / CHUNK;
        let (groups, each) = match job.step {
            step::DAT_TIMES => {
                ([job.outof.div_ceil(64), places.div_ceil(64), 1], job.into * job.outof)
            }
            step::DAT_CLOSE => {
                ([job.outof.div_ceil(64), places.div_ceil(64), 1], 9 * job.into * job.outof)
            }
            step::DAT_WINDOWS => ([HEADS, chunks, 1], 2 * CHUNK * PADDED),
            step::DAT_GRAM => ([HEADS, chunks, 1], PADDED * 34),
            step::DAT_GIVEN => ([1, places.div_ceil(128), 1], 2000),
            step::DAT_NORM | step::DAT_MIX => ([1, places.div_ceil(32), 1], 30_000),
            step::DAT_AROUND => ([1, (places * PADDED / 4).div_ceil(128), 1], 20_000),
            step::DAT_POOL => ([1, chunks, 1], 10_000),
            _ => ([if job.step == step::DAT_SOFTMAX { HEADS } else { 1 }, 1, 1], 1),
        };
        self.all.push((job, groups, u64::from(places) * u64::from(each)));
    }

    fn job(step: u32, (from, before): At, (to, inner): At) -> Job {
        Job { from, before, to, inner, step, ..Job::zeroed() }
    }

    /// The numbers of each place by a matrix (or of the 3 by 3 around it), with its bias; `other` is added as floats.
    #[allow(clippy::too_many_arguments)]
    fn times(
        &mut self,
        close: bool,
        from: At,
        to: At,
        [into, outof]: [u32; 2],
        weights: u64,
        flags: u32,
        other: Option<At>,
        by: u32,
    ) {
        let step = if close { step::DAT_CLOSE } else { step::DAT_TIMES };
        let mut job = Job { into, outof, weights, flags, ..Self::job(step, from, to) };
        if let Some((other, [count, first])) = other {
            (job.other, job.flags) = (other, job.flags | flag::ADDS);
            (job.hints[2], job.hints[3]) = (count, first);
        }
        self.put(job, by);
    }

    fn norm(&mut self, from: At, to: At, weights: u64, flags: u32) {
        self.put(Job { weights, flags, ..Self::job(step::DAT_NORM, from, to) }, 1);
    }

    fn around(&mut self, from: At, to: At, weights: u64, flags: u32, other: Option<At>) {
        let mut job = Job { weights, flags, ..Self::job(step::DAT_AROUND, from, to) };
        if let Some((other, [count, first])) = other {
            (job.other, job.flags) = (other, job.flags | flag::TIMES_OTHER);
            (job.hints[2], job.hints[3]) = (count, first);
        }
        self.put(job, 1);
    }

    /// The gate of each number, from its mean over all places of `from`, to `gates`.
    fn pooled(&mut self, from: At, room: &Room, base: u64, weights: u64) {
        let sums = (base + room.sums, [PADDED, 0]);
        self.put(Self::job(step::DAT_POOL, from, sums), 1);
        let chunks = self.size[0] * self.size[1] / CHUNK;
        let mut job =
            Job { weights, ..Self::job(step::DAT_POOLED, sums, (base + room.gates, [0; 2])) };
        job.hints[6] = chunks;
        self.put(job, 1);
    }

    /// What the attention says and what the convolution says, each through a gate.
    fn mix(
        &mut self,
        (attended, conv): (At, At),
        to: At,
        room: &Room,
        base: u64,
        weights: u64,
        flags: u32,
    ) {
        let mut job =
            Job { other: conv.0, weights, flags, ..Self::job(step::DAT_MIX, attended, to) };
        let gates = base + room.gates;
        job.hints[..4].copy_from_slice(&[gates as u32, (gates >> 32) as u32, conv.1[0], conv.1[1]]);
        self.put(job, 1);
    }
}

impl Dat {
    pub fn new(gpu: &Gpu, layout: vk::PipelineLayout, learned: &[u8]) -> Result<Self> {
        let bad = || Error("the file of what draws them finer still is broken".into());
        let (head, rest) = learned.split_at_checked(20).ok_or_else(bad)?;
        let number = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap()) as usize;
        let (groups, blocks, count) = (number(8), number(12), number(16));
        if &head[..8] != b"dat 01  " || count != 2 + groups * (blocks * PARTS + 1) + LAST {
            return Err(bad());
        }
        let table = rest.get(..8 * count).ok_or_else(bad)?;
        let table: Vec<[u32; 2]> = table
            .as_chunks::<8>()
            .0
            .iter()
            .map(|both| [0, 4].map(|at| u32::from_le_bytes(both[at..at + 4].try_into().unwrap())))
            .collect();
        // (where the halves begin, counted from the file's beginning)
        let first = table.first().map_or(0, |[at, _]| *at as usize);
        let fits =
            table.iter().all(|[at, halves]| (*at as usize + *halves as usize) * 2 <= learned.len());
        if !fits || first * 2 < 20 + 8 * count || !first.is_multiple_of(32) {
            return Err(bad());
        }
        if !gpu.matrix || gpu.lanes != 32 {
            return Err(Error("the card has no matrix units for it".into()));
        }
        let weights = learned::known_to(gpu, &learned[first * 2..])?;
        let parts = table
            .iter()
            .map(|[at, _]| weights.address + (u64::from(*at) - first as u64) * 2)
            .collect();
        let made = [TIMES_CODE, WINDOWS_CODE, REST_CODE]
            .map(|code| Kernel::new(&gpu.device, layout, code));
        let judge = crate::shelf::name_of(&[learned, TIMES_CODE, WINDOWS_CODE, REST_CODE]);
        match made {
            [Ok(times), Ok(windows), Ok(rest)] => {
                Ok(Dat { weights, parts, groups, blocks, kernels: [times, windows, rest], judge })
            }
            made => {
                for kernel in made.into_iter().flatten() {
                    // SAFETY: nothing has used it yet.
                    unsafe { gpu.device.destroy_pipeline(kernel.pipeline, None) };
                }
                gpu.free(weights);
                Err(Error("its kernels are not made".into()))
            }
        }
    }

    /// The kernel for a step of its own.
    pub fn kernel(&self, step: u32) -> &Kernel {
        match step {
            step::DAT_TIMES | step::DAT_CLOSE => &self.kernels[0],
            step::DAT_WINDOWS | step::DAT_GRAM => &self.kernels[1],
            _ => &self.kernels[2],
        }
    }

    /// Memory for any texture that SPAN draws finer to be drawn by DAT, one after another; its matrix is nought.
    pub fn room(&self, work: &mut Work) -> Result<Buffer> {
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_SRC
            | vk::BufferUsageFlags::TRANSFER_DST;
        let largest = Fine::largest().iter().map(|fine| Room::of(fine).bytes).max().unwrap_or(0);
        let room =
            work.gpu.buffer("thought finer still", largest, usage, MemoryLocation::GpuOnly)?;
        let matrix = Room::of(&Fine::largest()[0]);
        let size = u64::from(PADDED * (PADDED + 1)) * 2;
        // SAFETY: the buffer is as large as that, and held by who calls until the commands have run.
        unsafe { work.gpu.device.cmd_fill_buffer(work.commands, room.raw, matrix.matrix, size, 0) };
        full_barrier(&work.gpu.device, work.commands);
        Ok(room)
    }

    /// All that is to be done for a texture, in `room`; and where its blocks are there.
    pub fn look(&self, look: &Look, room: &Buffer) -> Option<Thought> {
        let fine = look.fine?;
        let places = Room::of(&fine);
        let base = room.address;
        let shown = Job {
            texture: look.color as i32,
            linear: u32::from(look.linear),
            inner: fine.size,
            leans: -1,
            ..Job::zeroed()
        };
        let mut all = Vec::new();
        let (across, down) = (fine.size[0].div_ceil(PIECE), fine.size[1].div_ceil(PIECE));
        for (x, y) in (0..down).flat_map(|y| (0..across).map(move |x| (x, y))) {
            let first = [x * PIECE, y * PIECE];
            let size = [0, 1].map(|i| (fine.size[i] - first[i]).min(PIECE));
            let [(wide, left), (high, top)] = size.map(margined);
            let around = size.map(|side| side + 2 * MARGIN);
            let hints = [first[0], first[1], 0, 0, 0, 0, 0, 0];
            let mut plan = Plan { all: Vec::new(), size: [wide, high] };
            // What it is given: what READ took of the piece, less DAT's mean
            let read = Job {
                to: base + places.read,
                step: step::READ,
                hints,
                size: around,
                before: around,
                ..shown
            };
            let [ax, ay] = around;
            plan.all.push((read, [ax.div_ceil(8), ay.div_ceil(8), 1], u64::from(ax * ay) * 16));
            let mut given = Plan::job(
                step::DAT_GIVEN,
                (base + places.read, around),
                (base + places.given, [0; 2]),
            );
            (given.hints[4], given.hints[7]) = (MARGIN - left, MARGIN - top);
            plan.put(given, 1);
            self.think(&mut plan, &places, base, [left, top], around[0]);
            let draw = Job {
                from: base + places.said,
                other: base + places.halves,
                to: if fine.half { 0 } else { base + places.blocks },
                before: around,
                size,
                step: step::DRAW,
                flags: if fine.heights { flag::HEIGHTS } else { 0 },
                hints,
                ..shown
            };
            plan.all.push((
                draw,
                [size[0].div_ceil(8), size[1].div_ceil(8), 1],
                u64::from(size[0] * size[1]) * 400,
            ));
            all.append(&mut plan.all);
        }
        all.extend(learned::packs(&fine, &shown, base + places.halves, base + places.blocks));
        Some(Thought::of(all, room, Some((fine, places.blocks)), look.linear))
    }

    /// What the network does with a piece that DAT_GIVEN put in `given`: until what is said of each place is where DRAW
    /// reads it. `margin`: how wide the piece's is, across and down; `wide`: how many places across DRAW's picture has.
    fn think(&self, plan: &mut Plan, room: &Room, base: u64, margin: [u32; 2], wide: u32) {
        let at = |offset: u64, numbers: u32| (base + offset, [numbers, 0]);
        let [given, shallow, start, x] =
            [(room.given, GIVEN), (room.shallow, PADDED), (room.start, PADDED), (room.x, PADDED)]
                .map(|(offset, numbers)| at(offset, numbers));
        let [normed, conv, attended, mixed] =
            [room.normed, room.conv, room.attended, room.mixed].map(|offset| at(offset, PADDED));
        let qkv = at(room.qkv, QKV);
        let values = (qkv.0, [QKV, 2 * PADDED]);
        let hidden = at(room.hidden, HIDDEN);
        let second = (hidden.0, [HIDDEN, PADDED]);
        let part = |number: usize| self.parts[number];
        use flag::{BY_CONV, FROM_FLOAT, GELU, LEAKY, SAID_OUT, SHIFTED, SHUFFLE, TO_FLOAT};
        plan.times(true, given, shallow, [GIVEN, PADDED], part(0), TO_FLOAT, None, 1);
        plan.norm(shallow, start, part(1), FROM_FLOAT | TO_FLOAT);
        let mut next = 2;
        for group in 0..self.groups {
            for block in 0..self.blocks {
                let part = |number: usize| self.parts[next + number];
                let now = if block == 0 { start } else { x };
                plan.norm(now, normed, part(0), FROM_FLOAT);
                plan.times(false, normed, qkv, [PADDED, QKV], part(1), 0, None, 1);
                if block % 2 == 0 {
                    // (which blocks shift their windows, as DAT has it)
                    let shifted = if group % 2 == 0 {
                        block > 0 && (block - 2) % 4 == 0
                    } else {
                        block % 4 == 0
                    };
                    let flags = if shifted { SHIFTED } else { 0 };
                    let job = Job {
                        into: PADDED,
                        weights: part(6),
                        flags,
                        ..Plan::job(step::DAT_WINDOWS, qkv, attended)
                    };
                    plan.put(job, 1);
                    plan.around(values, conv, part(3), GELU, None);
                    plan.pooled(conv, room, base, part(4));
                    plan.mix((attended, conv), mixed, room, base, part(5), 0);
                } else {
                    let job =
                        Job { into: PADDED, ..Plan::job(step::DAT_GRAM, qkv, at(room.grams, 0)) };
                    plan.put(job, 1);
                    let mut job = Job {
                        weights: part(6),
                        ..Plan::job(step::DAT_SOFTMAX, at(room.grams, 0), at(room.matrix, 0))
                    };
                    job.hints[6] = plan.size[0] * plan.size[1] / CHUNK;
                    plan.put(job, 1);
                    plan.times(
                        false,
                        values,
                        attended,
                        [PADDED; 2],
                        base + room.matrix,
                        0,
                        None,
                        1,
                    );
                    plan.around(values, conv, part(3), GELU, None);
                    plan.pooled(attended, room, base, part(4));
                    plan.mix((attended, conv), mixed, room, base, part(5), BY_CONV);
                }
                plan.times(false, mixed, x, [PADDED; 2], part(2), TO_FLOAT, Some(now), 1);
                plan.norm(x, normed, part(7), FROM_FLOAT);
                plan.times(false, normed, hidden, [PADDED, HIDDEN], part(8), GELU, None, 1);
                plan.norm(second, second, part(9), 0);
                plan.around(second, conv, part(10), 0, Some(hidden));
                plan.times(false, conv, x, [PADDED; 2], part(11), TO_FLOAT, Some(x), 1);
                next += PARTS;
            }
            plan.times(
                true,
                x,
                start,
                [PADDED; 2],
                part(next),
                FROM_FLOAT | TO_FLOAT,
                Some(start),
                1,
            );
            next += 1;
        }
        plan.norm(start, normed, part(next), FROM_FLOAT);
        plan.times(true, normed, mixed, [PADDED; 2], part(next + 1), 0, Some(shallow), 1);
        let small = (attended.0, [FEAT, 0]);
        plan.times(true, mixed, small, [PADDED, FEAT], part(next + 2), LEAKY, None, 1);
        let twice = (qkv.0, [FEAT, 0]);
        plan.times(true, small, twice, [FEAT, 4 * FEAT], part(next + 3), SHUFFLE, None, 1);
        let four = (shallow.0, [FEAT, 0]);
        plan.times(true, twice, four, [FEAT, 4 * FEAT], part(next + 4), SHUFFLE, None, 2);
        let mut job = Job {
            into: FEAT,
            outof: COLOURS,
            weights: part(next + 5),
            flags: SAID_OUT,
            ..Plan::job(step::DAT_CLOSE, four, at(room.said, 0))
        };
        job.hints[4..].copy_from_slice(&[margin[0], wide, 0, margin[1]]);
        plan.put(job, 4);
    }

    pub fn free(self, gpu: &Gpu) {
        for kernel in self.kernels {
            // SAFETY: the caller knows the card is done with it.
            unsafe { gpu.device.destroy_pipeline(kernel.pipeline, None) };
        }
        gpu.free(self.weights);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_have_margins_that_windows_fit() {
        for side in (16..=PIECE).step_by(4) {
            let (all, margin) = margined(side);
            assert!(all.is_multiple_of(32) && all <= MOST, "{side}");
            assert!((16..MARGIN).contains(&margin) && all == side + 2 * margin, "{side}");
        }
    }

    #[test]
    fn the_upsampler_fits_where_it_goes() {
        let room = Room::of(&Fine::largest()[1]);
        assert!(16 * halves_of(FEAT) <= room.normed - room.shallow);
        assert!(4 * halves_of(FEAT) <= room.conv - room.qkv);
        assert!(halves_of(FEAT) <= room.mixed - room.attended);
    }
}
