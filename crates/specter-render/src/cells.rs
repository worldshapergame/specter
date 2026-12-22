//! What the card remembers of the light on each patch of the scene: shaders/cells.slang works on it.

use crate::Result;
use crate::gpu::{self, Buffer, Gpu};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;

/// `CELLS`, `LAMPS` and, for `keep`, how many are gone through at once, in the shaders.
const CELLS: u64 = 1 << 18;
const LAMPS: u64 = 16;
pub const GROUPS: u32 = CELLS as u32 / 64;

/// How many bytes each of the lists in `Cells` in shaders/scene.slang has for one patch.
const EACH: [u64; 10] = [4, 4, 4, 24, 100, 64, 4 * LAMPS, 4 * LAMPS, 8 * LAMPS, 4];

/// `Cells` there: where those lists are.
pub type Lists = [u64; EACH.len()];

/// `Count` there: the work for a pass that finds out only on the card.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Count {
    groups: [u32; 3],
    items: u32,
}

/// Which of the counts is for what, as bytes into them.
pub const LEARN: u64 = 0;
pub const LATER: u64 = size_of::<Count>() as u64;
pub const SHINE: u64 = 2 * LATER;
pub const MIRRORED: u64 = 3 * LATER;
const COUNTS: u64 = 4;

pub struct Cells {
    buffer: Buffer,
    pub counts: Buffer,
    /// Nothing in it is of use any more.
    stale: bool,
}

impl Cells {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        let size = EACH.iter().sum::<u64>() * CELLS;
        let buffer = gpu.buffer("cells", size, usage, MemoryLocation::GpuOnly)?;
        let usage = usage | vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC;
        let counts = gpu.buffer("counts", COUNTS * LATER, usage, MemoryLocation::GpuOnly)?;
        Ok(Cells { buffer, counts, stale: true })
    }

    pub fn lists(&self) -> Lists {
        let mut next = self.buffer.address;
        EACH.map(|each| {
            next += each * CELLS;
            next - each * CELLS
        })
    }

    /// Another scene: nothing of this one is to be remembered.
    pub fn forget(&mut self) {
        self.stale = true;
    }

    /// Records what has to be done before a frame's passes; a barrier has to follow.
    pub fn begin(&mut self, gpu: &Gpu, commands: vk::CommandBuffer) {
        let none = Count { groups: [0, 1, 1], items: 0 };
        // SAFETY: both buffers are as large as that, and the renderer keeps them until the card is done with every
        // frame.
        unsafe {
            if std::mem::take(&mut self.stale) {
                gpu::full_barrier(&gpu.device, commands);
                gpu.device.cmd_fill_buffer(commands, self.buffer.raw, 0, vk::WHOLE_SIZE, 0);
            }
            let bytes = [none; COUNTS as usize];
            let bytes = bytemuck::bytes_of(&bytes);
            gpu.device.cmd_update_buffer(commands, self.counts.raw, 0, bytes);
        }
    }

    pub fn retire(&mut self) -> [Buffer; 2] {
        [&mut self.buffer, &mut self.counts].map(std::mem::take)
    }
}
