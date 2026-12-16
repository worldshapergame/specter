//! The card's own clock: how long each part of a frame takes.

use crate::Result;
use crate::gpu::{Buffer, Gpu};
use ash::vk;
use gpu_allocator::MemoryLocation;

const MOST: usize = 24;

/// The times of one frame, taken as the card gets to them.
pub struct Clock {
    pool: vk::QueryPool,
    /// What each part is called, in order.
    parts: Vec<&'static str>,
    /// How many of them the card has got through, which it writes itself: still there once it is lost, unlike its times.
    reached: Buffer,
}

impl Clock {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(MOST as u32 + 1);
        // SAFETY: made from the live device, and freed with `free`.
        let pool = unsafe { gpu.device.create_query_pool(&info, None)? };
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let reached = gpu.buffer("reached", 4, usage, MemoryLocation::GpuToCpu)?;
        Ok(Clock { pool, parts: Vec::new(), reached })
    }

    pub fn free(&mut self, gpu: &Gpu) {
        gpu.free(std::mem::take(&mut self.reached));
        // SAFETY: the caller knows the card is done with it.
        unsafe { gpu.device.destroy_query_pool(self.pool, None) };
    }

    fn stamp(&self, gpu: &Gpu, commands: vk::CommandBuffer, number: usize) {
        let stage = vk::PipelineStageFlags2::ALL_COMMANDS;
        // SAFETY: the commands are being recorded, and the pool has room for that many.
        unsafe { gpu.device.cmd_write_timestamp2(commands, stage, self.pool, number as u32) };
    }

    /// A frame begins.
    pub fn start(&mut self, gpu: &Gpu, commands: vk::CommandBuffer) {
        self.parts.clear();
        if let Some(bytes) = self.reached.bytes() {
            bytes.fill(0);
        }
        // SAFETY: as in `stamp`, and the card is done with the last frame that used the pool.
        unsafe { gpu.device.cmd_reset_query_pool(commands, self.pool, 0, MOST as u32 + 1) };
        self.stamp(gpu, commands, 0);
    }

    /// Everything since the last time was this.
    pub fn part(&mut self, gpu: &Gpu, commands: vk::CommandBuffer, name: &'static str) {
        if self.parts.len() < MOST {
            self.parts.push(name);
            self.stamp(gpu, commands, self.parts.len());
            // (after the one before, which nothing may have come between)
            let after = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)];
            // SAFETY: as in `stamp`, outside of any drawing.
            unsafe {
                let after = vk::DependencyInfo::default().memory_barriers(&after);
                gpu.device.cmd_pipeline_barrier2(commands, &after);
                gpu.device.cmd_fill_buffer(
                    commands,
                    self.reached.raw,
                    0,
                    4,
                    self.parts.len() as u32,
                )
            };
        }
    }

    /// Each part's milliseconds, if the card is through with the frame.
    pub fn read(&self, gpu: &Gpu) -> Option<Vec<(&'static str, f32)>> {
        if self.parts.is_empty() {
            return None;
        }
        let mut ticks = vec![0u64; self.parts.len() + 1];
        let flags = vk::QueryResultFlags::TYPE_64;
        // SAFETY: the pool is live and holds that many times; before they are written this fails, which is no harm.
        unsafe { gpu.device.get_query_pool_results(self.pool, 0, &mut ticks, flags).ok()? };
        let times =
            ticks.windows(2).map(|two| two[1].saturating_sub(two[0]) as f32 * gpu.tick * 1e-6);
        Some(self.parts.iter().copied().zip(times).collect())
    }

    /// The part the card is at, or stands still at.
    pub fn at(&mut self) -> Option<&'static str> {
        // SAFETY: the card writes the whole number at once; it is read anew each time.
        let read = |bytes: &mut [u8]| unsafe { bytes.as_ptr().cast::<u32>().read_volatile() };
        let reached = self.reached.bytes().map(read)?;
        self.parts.get(reached as usize).copied()
    }
}

/// The times of many frames, added up.
#[derive(Default)]
pub struct Times {
    frames: u32,
    parts: Vec<(&'static str, f32)>,
}

impl Times {
    pub fn add(&mut self, frame: &[(&'static str, f32)]) {
        self.frames += 1;
        for (name, time) in frame {
            match self.parts.iter_mut().find(|(known, _)| known == name) {
                Some((_, sum)) => *sum += time,
                None => self.parts.push((name, *time)),
            }
        }
    }

    /// For how many frames, and the mean of each part; then it begins anew.
    pub fn take(&mut self) -> (u32, Vec<(&'static str, f32)>) {
        let Times { frames, mut parts } = std::mem::take(self);
        parts.iter_mut().for_each(|(_, sum)| *sum /= frames.max(1) as f32);
        (frames, parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn means() {
        let mut times = Times::default();
        times.add(&[("a", 1.0), ("b", 2.0)]);
        times.add(&[("a", 3.0)]);
        assert_eq!(times.take(), (2, vec![("a", 2.0), ("b", 1.0)]));
        assert_eq!(times.take(), (0, Vec::new()));
    }
}
