//! The card's own clock: how long each part of a frame takes.

use crate::Result;
use crate::gpu::{Buffer, Gpu};
use ash::vk;
use gpu_allocator::MemoryLocation;

// Live RR + neural + lens can exceed 24 parts. Otherwise the most
// important output passes are silently missing from profiles.
const MOST: usize = 40;

/// The times of one frame, taken as the card gets to them.
pub struct Clock {
    pool: vk::QueryPool,
    sample: bool,
    every_frame: bool,
    pub hitch_ms: f32,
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
        let reached = gpu.buffer("reached", 4 * MOST as u64, usage, MemoryLocation::GpuToCpu)?;
        let every_frame = std::env::var_os("SPECTER_TIMES").is_some();
        let hitch_ms = std::env::var("SPECTER_HITCH_MS").ok()
            .and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(f32::INFINITY);
        Ok(Clock {
            pool, parts: Vec::with_capacity(MOST), reached, sample: true,
            every_frame: every_frame || hitch_ms.is_finite(), hitch_ms,
        })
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
    pub fn start(&mut self, gpu: &Gpu, commands: vk::CommandBuffer, number: u32, live: bool) {
        // Keep full profiling for offline renders, the launch check and SPECTER_TIMES.
        // During play sample the pass breakdown periodically, retaining crash markers.
        self.sample = self.every_frame || !live || number <= 8 || number.is_multiple_of(16);
        self.parts.clear();
        if let Some(bytes) = self.reached.bytes() {
            bytes.fill(0);
        }
        if !self.sample {
            return;
        }
        // SAFETY: the card is done with the last frame that used the pool.
        unsafe { gpu.device.cmd_reset_query_pool(commands, self.pool, 0, MOST as u32 + 1) };
        self.stamp(gpu, commands, 0);
    }

    /// Everything since the last time was this.
    pub fn part(&mut self, gpu: &Gpu, commands: vk::CommandBuffer, name: &'static str) {
        if !self.sample
            && !matches!(
                name,
                "top" | "caustic paths" | "first" | "light" | "cleaning" | "stabilize" | "finish"
            )
        {
            return;
        }
        if self.parts.len() < MOST {
            self.parts.push(name);
            if self.sample {
                self.stamp(gpu, commands, self.parts.len());
            }
            // Each marker owns one word until this frame slot retires. There is
            // no write-after-write dependency between unrelated diagnostic fills.
            let offset = 4 * (self.parts.len() - 1) as u64;
            // SAFETY: outside of any drawing and within the MOST words above.
            unsafe { gpu.device.cmd_fill_buffer(commands, self.reached.raw, offset, 4, 1) };
        }
    }

    /// Each part's milliseconds, if the card is through with the frame.
    /// Return the raw endpoints too, so gaps can be measured on the same queue.
    pub fn read(
        &self, gpu: &Gpu, times: &mut Vec<(&'static str, f32)>,
    ) -> Option<(u64, u64)> {
        if !self.sample || self.parts.is_empty() {
            return None;
        }
        let mut storage = [0u64; MOST + 1];
        let ticks = &mut storage[..=self.parts.len()];
        let flags = vk::QueryResultFlags::TYPE_64;
        // SAFETY: the pool is live and holds that many times; before they are written this fails, which is no harm.
        unsafe { gpu.device.get_query_pool_results(self.pool, 0, ticks, flags).ok()? };
        let elapsed =
            ticks.windows(2).map(|two| two[1].saturating_sub(two[0]) as f32 * gpu.tick * 1e-6);
        times.clear();
        times.extend(self.parts.iter().copied().zip(elapsed));
        Some((ticks[0], ticks[self.parts.len()]))
    }

    /// The part the card is at, or stands still at.
    pub fn at(&mut self) -> Option<&'static str> {
        let bytes = self.reached.bytes()?;
        // Only a contiguous prefix is evidence of progress if the GPU stopped.
        let mut reached = 0;
        for word in bytes.chunks_exact(4).take(self.parts.len()) {
            // SAFETY: mapped buffer starts aligned. Each marker is a whole u32.
            if unsafe { word.as_ptr().cast::<u32>().read_volatile() } == 0 {
                break;
            }
            reached += 1;
        }
        self.parts.get(reached).copied()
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
