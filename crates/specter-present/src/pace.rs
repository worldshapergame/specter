//! When frames start and when they are shown: numbers only, so they can be tested without a card or a screen.

use std::time::{Duration, Instant};

/// Places the starts of the game's frames no closer than an interval apart.
#[derive(Default)]
pub struct Limiter {
    /// When the last frame was let start.
    last: Option<Instant>,
}

impl Limiter {
    /// When the frame about to start may start, `interval` after the last one; at once where that is past. A frame that
    /// came more than an interval late starts the count anew, so the frames after it do not hurry to catch up.
    pub fn deadline(&mut self, now: Instant, interval: Duration) -> Instant {
        let at = match self.last {
            Some(last) if last + interval + interval >= now => (last + interval).max(now),
            _ => now,
        };
        // (kept as planned, not as woken: a sleep that wakes late does not move the frames after it)
        self.last = Some(at);
        at
    }

    /// Forget the last frame: the cap was turned off, or the game waited on something else.
    pub fn reset(&mut self) {
        self.last = None;
    }
}

/// An interval followed smoothly, so that one slow frame does not throw the pace.
#[derive(Clone, Copy, Debug, Default)]
pub struct Smooth {
    seconds: f64,
}

impl Smooth {
    /// Over about `over` many samples.
    pub fn add(&mut self, seconds: f64, over: f64) -> f64 {
        if !seconds.is_finite() || seconds <= 0.0 {
            return self.seconds;
        }
        // (the first sample is taken whole, and a sample far off the mean moves it at once: a new place, a new load)
        if self.seconds == 0.0 || seconds > self.seconds * 3.0 || seconds < self.seconds / 3.0 {
            self.seconds = seconds;
        } else {
            self.seconds += (seconds - self.seconds) / over.max(1.0);
        }
        self.seconds
    }

    pub fn get(&self) -> f64 {
        self.seconds
    }
}

/// How many frames the generator makes between the game's own, when that is left to Specter: as many as fill up to the
/// cap, and none while the game reaches it alone.
#[derive(Debug, Default)]
pub struct Auto {
    count: u32,
    /// What would be chosen now, and since when.
    wish: Option<(u32, Instant)>,
}

/// How long a new count has to be wanted before it is taken.
pub const SETTLE: Duration = Duration::from_millis(500);
/// The game's own frames come to so much of the cap and it counts as reached: a rate measured is never quite exact.
const REACHED: f64 = 0.97;
/// Frames made between the game's own are never bought with more than this share of the game's own frames: past it
/// the game would answer later than it does without.
const KEPT: f64 = 0.75;

/// How many frames to make between two of the game's: `rate` the game's own frames a second (what it could make,
/// uncapped), `cap` how many frames a second may be shown, `most` how many the generator can make.
pub fn wanted(rate: f64, cap: f64, most: u32) -> u32 {
    if !(rate > 0.0 && cap > 0.0) || most == 0 {
        return 0;
    }
    // The fewest that reach the cap
    let reach = ((cap * REACHED / rate).ceil() as i64 - 1).clamp(0, i64::from(most)) as u32;
    // With frames made between, the game's own are capped at cap / (count + 1): not where that costs it too many
    if reach > 0 && cap / f64::from(reach + 1) < KEPT * rate {
        return 0;
    }
    reach
}

impl Auto {
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Follows the game's rate; gives the count now.
    pub fn follow(&mut self, rate: f64, cap: f64, most: u32, now: Instant) -> u32 {
        let want = wanted(rate, cap, most);
        if want == self.count {
            self.wish = None;
        } else {
            match self.wish {
                Some((wish, since)) if wish == want => {
                    if now.duration_since(since) >= SETTLE {
                        self.count = want;
                        self.wish = None;
                    }
                }
                _ => self.wish = Some((want, now)),
            }
        }
        // (fewer than it can make, at once: the generator changed or the knob was turned down)
        self.count = self.count.min(most);
        self.count
    }
}

/// The moments, after a frame of the game's arrives at `arrived`, at which the frames made before it and then it are
/// shown: `count` made ones, then the game's own, evenly over one interval of the game's.
pub fn spaced(arrived: Instant, interval: Duration, count: u32) -> Vec<Instant> {
    let step = interval / (count + 1);
    (0..=count).map(|at| arrived + step * at).collect()
}

/// The screen's refresh rate from the numerator and denominator Windows gives it, if it is one that can be.
pub fn rate(numerator: u32, denominator: u32) -> Option<f64> {
    if numerator == 0 || denominator == 0 {
        return None;
    }
    let rate = f64::from(numerator) / f64::from(denominator);
    (10.0..=2000.0).contains(&rate).then_some(rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(milliseconds: f64) -> Duration {
        Duration::from_secs_f64(milliseconds / 1e3)
    }

    #[test]
    fn limiter_keeps_the_pace() {
        let start = Instant::now();
        let mut limiter = Limiter::default();
        let interval = ms(10.0);
        assert_eq!(limiter.deadline(start, interval), start);
        // Done early: waits for the interval
        assert_eq!(limiter.deadline(start + ms(4.0), interval), start + ms(10.0));
        // Woke a little late: the next is still planned from the last plan
        assert_eq!(limiter.deadline(start + ms(12.0), interval), start + ms(20.0));
        // A little late: at once, and the plan goes on from there
        assert_eq!(limiter.deadline(start + ms(33.0), interval), start + ms(33.0));
        assert_eq!(limiter.deadline(start + ms(35.0), interval), start + ms(43.0));
        // Far too late: the count starts anew
        let late = start + ms(100.0);
        assert_eq!(limiter.deadline(late, interval), late);
        assert_eq!(limiter.deadline(late + ms(1.0), interval), late + ms(10.0));
        limiter.reset();
        assert_eq!(limiter.deadline(late + ms(2.0), interval), late + ms(2.0));
    }

    #[test]
    fn smooth_follows() {
        let mut smooth = Smooth::default();
        assert_eq!(smooth.add(0.01, 8.0), 0.01);
        let after = smooth.add(0.012, 8.0);
        assert!(after > 0.01 && after < 0.012);
        // A new load: taken at once
        assert_eq!(smooth.add(0.05, 8.0), 0.05);
        assert_eq!(smooth.add(f64::NAN, 8.0), 0.05);
    }

    #[test]
    fn auto_fills_to_the_cap() {
        // The game reaches the cap: none
        assert_eq!(wanted(60.0, 60.0, 3), 0);
        assert_eq!(wanted(59.0, 60.0, 3), 0);
        assert_eq!(wanted(144.0, 60.0, 3), 0);
        // Half the cap: one between
        assert_eq!(wanted(30.0, 60.0, 3), 1);
        assert_eq!(wanted(40.0, 60.0, 3), 1);
        // A third: two; a quarter: three; less still: as many as the generator can
        assert_eq!(wanted(20.0, 60.0, 3), 2);
        assert_eq!(wanted(15.0, 60.0, 3), 3);
        assert_eq!(wanted(10.0, 60.0, 3), 3);
        assert_eq!(wanted(15.0, 60.0, 1), 1);
        // Not where the game's own frames would be cut by more than a quarter: 55 a second would become 30
        assert_eq!(wanted(55.0, 60.0, 3), 0);
        assert_eq!(wanted(50.0, 60.0, 3), 0);
        // Nothing known
        assert_eq!(wanted(0.0, 60.0, 3), 0);
        assert_eq!(wanted(30.0, 60.0, 0), 0);
        assert_eq!(wanted(30.0, 165.0, 3), 3);
    }

    #[test]
    fn auto_settles() {
        let start = Instant::now();
        let mut auto = Auto::default();
        assert_eq!(auto.follow(30.0, 60.0, 3, start), 0);
        assert_eq!(auto.follow(30.0, 60.0, 3, start + ms(300.0)), 0);
        assert_eq!(auto.follow(30.0, 60.0, 3, start + ms(500.0)), 1);
        // A short burst of speed does not flap it
        assert_eq!(auto.follow(70.0, 60.0, 3, start + ms(600.0)), 1);
        assert_eq!(auto.follow(30.0, 60.0, 3, start + ms(700.0)), 1);
        assert_eq!(auto.follow(70.0, 60.0, 3, start + ms(800.0)), 1);
        assert_eq!(auto.follow(70.0, 60.0, 3, start + ms(1400.0)), 0);
        // The generator can make fewer: at once
        auto.follow(15.0, 60.0, 3, start + ms(2000.0));
        assert_eq!(auto.follow(15.0, 60.0, 3, start + ms(2600.0)), 3);
        assert_eq!(auto.follow(15.0, 60.0, 1, start + ms(2700.0)), 1);
    }

    #[test]
    fn spacing() {
        let start = Instant::now();
        assert_eq!(spaced(start, ms(30.0), 0), vec![start]);
        assert_eq!(spaced(start, ms(30.0), 2), vec![start, start + ms(10.0), start + ms(20.0)]);
    }

    #[test]
    fn rates() {
        assert_eq!(rate(60, 1), Some(60.0));
        assert!((rate(60000, 1001).unwrap() - 59.94).abs() < 0.001);
        assert_eq!(rate(0, 1), None);
        assert_eq!(rate(1, 0), None);
        assert_eq!(rate(5, 1), None);
    }
}
