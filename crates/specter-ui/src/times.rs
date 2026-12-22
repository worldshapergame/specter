//! How long frames take, from one shown picture to the next, as the tours count it: the mean over the last 1000 frames,
//! and the slowest 1% as the mean of the slowest tenth of a hundred of them.

use std::collections::VecDeque;
use std::time::Instant;

/// So many frames are counted.
pub const KEPT: usize = 1000;
/// So many are drawn in the graph.
pub const DRAWN: usize = 240;

#[derive(Default)]
pub struct Times {
    last: Option<Instant>,
    /// Milliseconds, the newest last.
    frames: VecDeque<f32>,
}

impl Times {
    /// A picture is shown now.
    pub fn shown(&mut self, now: Instant) {
        if let Some(last) = self.last.replace(now) {
            // (a frame of seconds is a pause, a loading or a window in front, not a frame)
            let took = now.duration_since(last).as_secs_f32() * 1000.0;
            if took < 2000.0 {
                if self.frames.len() == KEPT {
                    self.frames.pop_front();
                }
                self.frames.push_back(took);
            }
        }
    }

    pub fn count(&self) -> usize {
        self.frames.len()
    }

    /// Current presentation rate, independent of the long-term statistics.
    pub fn fps(&self) -> f32 {
        self.frames.back().map_or(0.0, |ms| 1000.0 / ms.max(0.01))
    }

    pub fn mean(&self) -> f32 {
        self.frames.iter().sum::<f32>() / self.frames.len().max(1) as f32
    }

    /// The mean of the slowest 1%, at least one frame.
    pub fn slowest(&self) -> f32 {
        let mut all: Vec<f32> = self.frames.iter().copied().collect();
        let count = all.len().div_ceil(100).max(1);
        if all.is_empty() {
            return 0.0;
        }
        all.sort_by(|a, b| b.total_cmp(a));
        all[..count].iter().sum::<f32>() / count as f32
    }

    /// The last ones, oldest first.
    pub fn recent(&self) -> impl Iterator<Item = f32> + '_ {
        self.frames.iter().skip(self.frames.len().saturating_sub(DRAWN)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn slowest_hundredth() {
        let mut times = Times::default();
        let mut now = Instant::now();
        times.shown(now);
        for frame in 0..KEPT + 50 {
            let took = if frame % 100 == 7 { 20 } else { 5 };
            now += Duration::from_millis(took);
            times.shown(now);
        }
        assert_eq!(times.count(), KEPT);
        assert!((times.slowest() - 20.0).abs() < 0.01, "{}", times.slowest());
        assert!((times.mean() - 5.15).abs() < 0.01, "{}", times.mean());
        assert_eq!(times.recent().count(), DRAWN);
        // A pause is no frame
        now += Duration::from_secs(5);
        times.shown(now);
        assert_eq!(times.count(), KEPT);
    }
}
