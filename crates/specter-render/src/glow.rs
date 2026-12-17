//! What shines of the game's own draws, as lights for everything around: which triangles those are, and what the card
//! makes of them.

use crate::gpu::{Buffer, Gpu, Held, Work};
use crate::moving::room;
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;

/// `Shiner` in shaders/scene.slang: one draw that shines.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Shiner {
    pub indices: u64,
    pub vertices: u64,
    pub material: u32,
    pub triangles: u32,
    first: u32,
    count: u32,
    how: u32,
    /// Where each of its triangles is followed by its turned copy: 2; else 1.
    every: u32,
}

/// For `how`: the viewer holds it.
const HELD: u32 = 16;

impl Shiner {
    /// Of so many `triangles`, each written so many times (`every`) in a row: once each way round where that is 2.
    pub fn new(
        (indices, vertices): (u64, u64),
        material: u32,
        (triangles, every): (u32, u32),
        held: bool,
    ) -> Self {
        let how = if held { HELD } else { 0 };
        Shiner { indices, vertices, material, triangles, how, every, ..Shiner::zeroed() }
    }
}

/// At most so many places are looked at in a frame, and each triangle in no more than 4 to the power of that.
const MOST: u32 = 1024;
const FINEST: u32 = 3;
/// `GROUPS`, and the sizes of `Ember` and `Glow`, there.
pub const GROUPS: u32 = 1024;
const EMBER: u64 = 32;
const GLOW: u64 = 192;

/// Gives each its places, and tells how many those are.
fn share(shiners: &mut [Shiner]) -> u32 {
    let all: u32 = shiners.iter().map(|shiner| shiner.triangles).sum();
    let steps = (0..=FINEST).rev().find(|steps| all << (2 * steps) <= MOST);
    let mut first = 0;
    for shiner in shiners {
        shiner.first = first;
        shiner.count = match steps {
            Some(steps) => shiner.triangles << (2 * steps),
            // (as many as there are, or its part of all, rounded up)
            None => {
                let part = u64::from(shiner.triangles) * u64::from(MOST) / u64::from(all);
                (part as u32 + 1).min(shiner.triangles)
            }
        };
        shiner.how = shiner.how & HELD | steps.unwrap_or(0);
        first += shiner.count;
    }
    first
}

/// The lights of this kind, for one frame after the other.
pub struct Glows {
    embers: Buffer,
    glows: Buffer,
}

/// What a frame has to say of them: where the lists are, and how much is in the first two.
#[derive(Clone, Copy, Default)]
pub struct Lists {
    pub shiners: u64,
    pub embers: u64,
    pub groups: u64,
    pub glows: u64,
    pub shiner_count: u32,
    pub ember_count: u32,
}

/// No more draws than this are asked; there can be one more place for each than is shared out.
const MOST_DRAWS: usize = 1024;
const EMBERS: u64 = MOST as u64 + MOST_DRAWS as u64;

impl Glows {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        // (behind them the number of each one's group)
        let embers = EMBERS * (EMBER + 4);
        Ok(Glows {
            embers: gpu.buffer("embers", embers, usage, MemoryLocation::GpuOnly)?,
            glows: gpu.buffer("glows", u64::from(GROUPS) * GLOW, usage, MemoryLocation::GpuOnly)?,
        })
    }

    /// Writes down what shines in a frame, into a list that nothing on the card may be reading any more.
    pub fn write(
        &self,
        work: &mut Work,
        list: &mut Buffer,
        shiners: impl Iterator<Item = Shiner>,
    ) -> Result<Lists> {
        let mut shiners: Vec<_> = shiners.take(MOST_DRAWS).collect();
        let ember_count = share(&mut shiners);
        let bytes: &[u8] = bytemuck::cast_slice(&shiners);
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let size = (bytes.len() as u64).max(4096);
        room(work, list, "shiners", size, usage, MemoryLocation::CpuToGpu)?;
        let address = list.address;
        let to = list.bytes().ok_or_else(|| Error("memory the CPU cannot reach".into()))?;
        to[..bytes.len()].copy_from_slice(bytes);
        Ok(Lists {
            shiners: address,
            embers: self.embers.address,
            groups: self.embers.address + EMBERS * EMBER,
            glows: self.glows.address,
            shiner_count: shiners.len() as u32,
            ember_count,
        })
    }

    pub fn retire(&mut self, held: &mut Held) {
        held.buffers.extend([&mut self.embers, &mut self.glows].map(std::mem::take));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(triangles: &[u32]) -> (u32, Vec<(u32, u32)>) {
        let of = |count: &u32| Shiner::new((0, 0), 0, (*count, 1), true);
        let mut shiners: Vec<_> = triangles.iter().map(of).collect();
        let all = share(&mut shiners);
        assert!(shiners.iter().all(|shiner| shiner.how & HELD != 0));
        (all, shiners.iter().map(|shiner| (shiner.first, shiner.count)).collect())
    }

    #[test]
    fn places_are_shared_out() {
        assert_eq!(size_of::<Shiner>(), 40);
        assert_eq!(shared(&[]), (0, vec![]));
        assert_eq!(shared(&[2, 1]), (192, vec![(0, 128), (128, 64)]));
        let (all, each) = shared(&[1, 100_000, 2]);
        assert!(all <= MOST + 3 && each.iter().all(|(_, count)| *count > 0));
        assert_eq!(each[2].0, each[1].0 + each[1].1);
    }
}
