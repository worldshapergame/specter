//! The sun's light that water and clear solids bend, or mirrors turn: what the card keeps of it, and the passes that
//! send paths from the sun and keep what they bring. shaders/caustic_cells.slang says how, and works on it with
//! shaders/caustics_plan.slang, caustics_list.slang, caustics.slang and caustics_keep.slang.

use crate::Result;
use crate::gpu::{self, Buffer, Gpu};
use crate::kernel::Kernel;
use crate::renderer::SLOTS as FRAMES;
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;

/// `CAUSTIC_SLOTS` and `ALL_TILE_SLOTS` in shaders/caustic_cells.slang: the sun's tiles, and those of the lamps that
/// send paths.
const SLOTS: u64 = 1 << 20;
const SUN_TILES: u64 = 16 * 16 * 10;
const TILES: u64 = SUN_TILES + LAMP_SOURCES * LAMP_TILES;
/// `LAMP_SOURCES`, `LAMP_TILES` and `LAMPS_LIT_SLOTS` there, and how large a `CausticLamp` is.
const LAMP_SOURCES: u64 = 8;
const LAMP_TILES: u64 = 8 * 8;
const LAMPS_LIT: u64 = 1 << 14;
const SOURCE: u64 = 32;
/// How many bytes each of the lists in `Caustics` in shaders/scene.slang has for one place, and then for one tile (its
/// 8 by 8 squares in the last).
const EACH: [u64; 6] = [4, 32, 80, 4, 4, 4];
const EACH_TILE: [u64; 4] = [88, 4, 4, 4 * 64];
const TILE_GROUPS: u32 = TILES.div_ceil(64) as u32;
/// shaders/caustics_plan.slang picks the lamps with the whole group after the sun's tiles.
const _: () = assert!(SUN_TILES.is_multiple_of(64) && TILE_GROUPS as u64 * 64 >= SUN_TILES + 64);

/// The sun's way may jump by so much, in radians, from one frame to the next, before all the light that is kept is let
/// go. Less than that, as the sun goes round in a day, the plane the tiles lie on turns with it in every frame (by a
/// few hundredths of a degree, far less than a tile across), and the light where it changes takes the place of what
/// was kept as fast as anything that moves does. (Let go each time it had turned a little, and the tiles laid out
/// anew, the light was not trusted for a few frames: it flickered as the day went on)
const JUMPS: f32 = 0.05;

/// Whether a sun now `towards` jumped from the last frame's, or there was none: all that is kept is let go.
fn jumped(last: Option<[f32; 3]>, towards: [f32; 3]) -> bool {
    last.is_none_or(|last| {
        let cosine: f32 = last.iter().zip(towards).map(|(a, b)| a * b).sum();
        cosine < JUMPS.cos()
    })
}

/// For the slow way, so many times as many paths.
const SLOW: u32 = 64;

/// Where no tile was sent paths and no light was kept for so many frames, the passes run only in one frame in so many:
/// enough for the paths that look for what mirrors the sun to find it, and for surfaces under water to ask for light.
/// So where nothing bends or mirrors the sun near the eye, they take next to nothing of the card's time.
const QUIET_AFTER: u32 = 32;
const QUIET_EVERY: u32 = 4;

/// `CausticWork` there.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Work {
    cast: [u32; 3],
    sent: u32,
    keep: [u32; 3],
    laid: u32,
    squares: u32,
    explored: u32,
    cells: u32,
    lost: u32,
    lamp_light: f32,
}

/// Where in it the work of each counted pass is, and how much of it is new in each frame; and where it says how many
/// tiles were sent paths, and how many patches are taken.
const CAST: u64 = 0;
const KEEP: u64 = 16;
const NEW: u64 = 40;
const SENT: u64 = 12;
const CELLS: u64 = 40;

/// `Caustics` there: where those lists are.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Lists {
    keys: u64,
    sums: u64,
    held: u64,
    states: u64,
    reached: u64,
    squared: u64,
    tiles: u64,
    send: u64,
    list: u64,
    squares: u64,
    sources: u64,
    lamps_lit: u64,
    work: u64,
    towards: [f32; 3],
    paths: u32,
    truth: u32,
    round: u32,
}

pub struct Caustics {
    buffer: Buffer,
    pub(crate) work: Buffer,
    pub plan: Kernel,
    pub list: Kernel,
    pub cast: Kernel,
    pub screen: Kernel,
    pub keep: Kernel,
    pub resolve: Kernel,
    /// The way to the sun the tiles are laid out for: the last frame's.
    towards: Option<[f32; 3]>,
    /// Nothing in it is of use any more.
    stale: bool,
    /// For each frame that may be on its way: how many tiles its passes sent paths, and how many patches were taken
    /// after them; and which frame that was, 0: none.
    heard: Buffer,
    asked: [u32; FRAMES],
    /// The last frame in which tiles were sent paths, or light was kept; 0: none yet.
    busy: u32,
    /// In how many frames the passes ran.
    round: u32,
}

impl Caustics {
    /// Plan, list, world transport, camera transport keep and resolve kernels, in order.
    pub fn new(gpu: &Gpu, [plan, list, cast, screen, keep, resolve]: [Kernel; 6]) -> Result<Self> {
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        let size = EACH.iter().sum::<u64>() * SLOTS
            + EACH_TILE.iter().sum::<u64>() * TILES
            + SOURCE * LAMP_SOURCES
            + 4 * (LAMPS_LIT + SLOTS); // lamp grid, then receiver block timestamps
        let buffer = gpu.buffer("caustics", size, usage, MemoryLocation::GpuOnly)?;
        let usage =
            usage | vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC;
        let work =
            gpu.buffer("caustic work", size_of::<Work>() as u64, usage, MemoryLocation::GpuOnly)?;
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let heard =
            gpu.buffer("caustics heard", 8 * FRAMES as u64, usage, MemoryLocation::GpuToCpu)?;
        Ok(Caustics {
            buffer,
            work,
            plan,
            list,
            cast,
            screen,
            keep,
            resolve,
            towards: None,
            stale: true,
            heard,
            asked: [0; FRAMES],
            busy: 0,
            round: 0,
        })
    }

    /// Whether the passes run in frame `number`, which is on its way as the `at`th of those that may be: the card is
    /// done with the frame that was that one before. Always for the slow way, which is to send as many paths in each.
    pub fn wanted(&mut self, number: u32, at: usize, truth: bool) -> bool {
        let was = std::mem::take(&mut self.asked[at]);
        if was != 0
            && let Some(bytes) = self.heard.bytes()
        {
            let [sent, cells]: [u32; 2] = bytemuck::pod_read_unaligned(&bytes[at * 8..at * 8 + 8]);
            if sent > 0 || cells > 0 {
                self.busy = was;
            }
        }
        truth
            || (self.busy != 0 && number.wrapping_sub(self.busy) <= QUIET_AFTER)
            || number.is_multiple_of(QUIET_EVERY)
    }

    /// Where the lists are, for a frame that sends `paths` paths (or for the slow way, so many times as many).
    pub fn lists(&self, paths: u32, truth: bool) -> Lists {
        let mut next = self.buffer.address;
        let mut take = |each: u64, count: u64| {
            next += each * count;
            next - each * count
        };
        let [keys, sums, held, states, reached, squared] = EACH.map(|each| take(each, SLOTS));
        let [tiles, send, list, squares] = EACH_TILE.map(|each| take(each, TILES));
        let sources = take(SOURCE, LAMP_SOURCES);
        let lamps_lit = take(4, LAMPS_LIT + SLOTS);
        Lists {
            keys,
            sums,
            held,
            states,
            reached,
            squared,
            tiles,
            send,
            list,
            squares,
            sources,
            lamps_lit,
            work: self.work.address,
            towards: self.towards.unwrap_or([0.0, 0.0, 1.0]),
            paths: if truth { paths.saturating_mul(SLOW) } else { paths },
            truth: truth.into(),
            round: self.round,
        }
    }

    /// Another scene: nothing of this one is to be remembered.
    pub fn forget(&mut self) {
        self.stale = true;
    }

    /// Records what has to be done before a frame's passes, where the sun is `towards`, if there is one.
    pub fn begin(&mut self, gpu: &Gpu, commands: vk::CommandBuffer, towards: Option<[f32; 3]>) {
        // (without a sun, what is kept of the lamps' light stays, and the sun's tiles lie as they did)
        let towards = towards.or(self.towards).unwrap_or([0.0, 0.0, 1.0]);
        self.stale |= jumped(self.towards, towards);
        self.towards = Some(towards);
        let fresh = Work { cast: [0, 1, 1], keep: [0, 1, 1], ..Work::zeroed() };
        // SAFETY: both buffers are as large as that, and the renderer keeps them until the card is done with every
        // frame.
        unsafe {
            if std::mem::take(&mut self.stale) {
                gpu::full_barrier(&gpu.device, commands);
                gpu.device.cmd_fill_buffer(commands, self.buffer.raw, 0, vk::WHOLE_SIZE, 0);
                gpu.device.cmd_fill_buffer(commands, self.work.raw, 0, vk::WHOLE_SIZE, 0);
            }
            let bytes = &bytemuck::bytes_of(&fresh)[..NEW as usize];
            gpu.device.cmd_update_buffer(commands, self.work.raw, 0, bytes);
        }
    }

    /// Records the passes of frame `number`, the `at`th of those that may be on their way, each kernel made ready by
    /// `ready`; they read what the frame says of the sun and the eye. `done` is told when the tiles, the paths and what
    /// is kept of them are done, by the part of the card's time they took.
    pub fn record(
        &mut self,
        device: &ash::Device,
        commands: vk::CommandBuffer,
        (number, at, screen): (u32, usize, bool),
        ready: impl Fn(&Kernel),
        mut done: impl FnMut(&'static str),
    ) {
        self.round = self.round.wrapping_add(1);
        self.asked[at] = number;
        // SAFETY: the caller records `commands` now, with the frame's bindings.
        unsafe {
            // The caller has already made the tile list, carried lamps and
            // optional visible surfaces available on every route here.
            for kernel in [&self.plan, &self.list] {
                ready(kernel);
                device.cmd_dispatch(commands, TILE_GROUPS, 1, 1);
                gpu::full_barrier(device, commands);
            }
            done("caustic tiles");
            let cast = if screen { &self.screen } else { &self.cast };
            for (kernel, offset, part) in
                [
                    (cast, CAST, "caustic paths"),
                    (&self.keep, KEEP, "caustic keep"),
                    (&self.resolve, KEEP, "caustic resolve"),
                ]
            {
                ready(kernel);
                device.cmd_dispatch_indirect(commands, self.work.raw, offset);
                gpu::full_barrier(device, commands);
                done(part);
            }
            // (what the CPU reads once the card is done with the frame)
            let copies = [SENT, CELLS].map(|from| {
                let to = at as u64 * 8 + if from == SENT { 0 } else { 4 };
                vk::BufferCopy::default().src_offset(from).dst_offset(to).size(4)
            });
            device.cmd_copy_buffer(commands, self.work.raw, self.heard.raw, &copies);
            // (before surfaces seen take patches, which counts them)
            gpu::full_barrier(device, commands);
        }
    }

    /// What the passes found in the last frame the card is done with: how many tiles were sent paths, how many paths
    /// laid their light down, how many patches are taken, how often one found no room, ever, and how many squares
    /// were sent many paths and how many one. For tests.
    pub fn counts(&self, gpu: &Gpu) -> Result<[u32; 6]> {
        let size = size_of::<Work>() as u64;
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let mut back = gpu.buffer("caustic work back", size, usage, MemoryLocation::GpuToCpu)?;
        gpu.once(|work| {
            gpu::full_barrier(&gpu.device, work.commands);
            let copy = vk::BufferCopy::default().size(size);
            // SAFETY: both are as large as that, and live until `once` returns.
            unsafe { gpu.device.cmd_copy_buffer(work.commands, self.work.raw, back.raw, &[copy]) };
            gpu::full_barrier(&gpu.device, work.commands);
            Ok(())
        })?;
        let found =
            back.bytes().map(|bytes| bytemuck::pod_read_unaligned::<Work>(&bytes[..size as usize]));
        gpu.free(back);
        let found = found.ok_or_else(|| crate::Error("memory the CPU cannot reach".into()))?;
        Ok([found.sent, found.laid, found.cells, found.lost, found.squares, found.explored])
    }

    /// The kernel made from the shader NAME, if it is one of these.
    pub fn pipeline(&mut self, name: &str) -> Option<&mut vk::Pipeline> {
        Some(match name {
            "caustics_plan" => &mut self.plan.pipeline,
            "caustics_list" => &mut self.list.pipeline,
            "caustics" => &mut self.cast.pipeline,
            "caustics_screen" => &mut self.screen.pipeline,
            "caustics_keep" => &mut self.keep.pipeline,
            "caustics_resolve" => &mut self.resolve.pipeline,
            _ => return None,
        })
    }

    pub fn pipelines(&self) -> [vk::Pipeline; 6] {
        [&self.plan, &self.list, &self.cast, &self.screen, &self.keep, &self.resolve].map(|kernel| kernel.pipeline)
    }

    pub fn retire(&mut self) -> [Buffer; 3] {
        [&mut self.buffer, &mut self.work, &mut self.heard].map(std::mem::take)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sun that goes round a little in each frame keeps the light; one that jumps lets all of it go, as the first one
    /// does.
    #[test]
    fn a_sun_going_round_keeps_its_light() {
        let way = |degrees: f32| {
            let r = degrees.to_radians();
            [r.cos(), 0.0, r.sin()]
        };
        assert!(jumped(None, way(30.0)));
        // A day of a minute, seen at 30 frames a second: a fifth of a degree in each frame
        let mut last = way(30.0);
        for frame in 1..=450 {
            let now = way(30.0 + 0.2 * frame as f32);
            assert!(!jumped(Some(last), now), "let go at frame {frame}");
            last = now;
        }
        assert!(jumped(Some(last), way(150.0)));
    }

    /// The records are as large as the shaders have them.
    #[test]
    fn sizes() {
        assert_eq!(size_of::<Work>(), 52);
        assert_eq!(size_of::<Lists>(), 13 * 8 + 12 + 3 * 4);
        assert_eq!(EACH_TILE[0], 88);
    }
}
