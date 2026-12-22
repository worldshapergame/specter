//! How much of the card's time work that can wait may have, so that the game's frames come no less often than Specter
//! means them to.
//!
//! A frame leaves room in two ways. The card may do nothing for a while, as whoever hands it its work counts (DXVK counts
//! it for its own overlay): the game waits for something else, or for the screen. Or the frame comes sooner than the
//! frame rate Specter is built to keep: a game that runs as fast as it can gives what lies above that. Work that waits
//! gets a little more of each frame while the room stays above a margin, and half as much as soon as one frame's falls
//! below it. So when the card is what the game waits for and the frames are no sooner than that rate, it gets nothing.
//!
//! A queue of its own, of the lowest priority, was tried for this work: kept full it made the game's frames 1.5 ms
//! slower (6.4 to 7.9) for 1.2 G multiplications a millisecond, as much as the same work in the frame costs. The card does
//! not keep such work out of the game's way, so it is given time here instead.

use specter_core::say;

/// The frame rate Specter is built to keep (README): what a frame leaves below its time may go to work that waits.
const KEPT_RATE: f32 = 150.0;
/// What a frame leaves is left at least this, in milliseconds.
const MARGIN: f32 = 0.3;
/// Work that waits gets at most this a frame, and so much more each frame that there is room.
const MOST: f32 = 2.0;
const STEP: f32 = 0.05;
/// How many frames' room is kept: there must be room in all of them to give more.
const KEPT: usize = 8;
/// About so many multiplications the network does in a millisecond, until it has been measured: less than it does.
const FIRST_RATE: f32 = 400e6;

#[derive(Debug)]
pub struct Spare {
    /// How long the card had done nothing, as last said, in microseconds, and when that was, in seconds.
    last: Option<(u64, f64)>,
    /// The room in the last frames, in milliseconds.
    lately: [f32; KEPT],
    count: usize,
    /// What work that waits may have, in milliseconds a frame.
    given: f32,
    /// Last completed Specter GPU sample, including time on external queues.
    rendered_ms: f32,
    /// Intervals from the same window as `lately`, including DXVK.
    intervals: [f32; KEPT],
    /// Multiplications in a millisecond, as measured.
    rate: f32,
    /// Frames said, the room they left together, in milliseconds, and how many of them stood still.
    frames: u32,
    all: f32,
    stood: u32,
}

impl Default for Spare {
    fn default() -> Self {
        Spare {
            last: None,
            lately: [0.0; KEPT],
            count: 0,
            given: 0.0,
            rendered_ms: 0.0,
            intervals: [0.0; KEPT],
            rate: FIRST_RATE,
            frames: 0,
            all: 0.0,
            stood: 0,
        }
    }
}

impl Spare {
    /// A frame begins at `now`, in seconds; the card has done nothing in so many microseconds since it began.
    pub fn frame(&mut self, idle: u64, now: f64) {
        let Some((idle_before, before)) = self.last.replace((idle, now)) else { return };
        let idle = idle.saturating_sub(idle_before) as f32 / 1000.0;
        let took = ((now - before) * 1000.0) as f32;
        self.frames += 1;
        if self.frames.is_multiple_of(1024) {
            say!(
                "spare: {:.2} ms ceiling before pacing, {:.2} reported ({} frames stood still), {:.0} M multiplications a \
                 millisecond",
                self.given,
                self.all / 1024.0,
                self.stood,
                self.rate / 1e6
            );
            (self.all, self.stood) = (0.0, 0);
        }
        // (a game that stood still, or showed something else, says nothing of what a frame leaves)
        if took > 100.0 {
            self.count = 0;
            self.stood += 1;
            return;
        }
        self.intervals[self.count % KEPT] = took;
        let room = idle.max(1000.0 / KEPT_RATE - took);
        self.all += room;
        self.lately[self.count % KEPT] = room;
        self.count += 1;
        if room < MARGIN {
            self.given = if self.given < STEP { 0.0 } else { self.given / 2.0 };
        } else if self.count >= KEPT {
            let least = self.lately.iter().copied().fold(f32::MAX, f32::min);
            if least > MARGIN {
                self.given = (self.given + STEP.min((least - MARGIN) / 2.0)).min(MOST);
            }
        }
    }

    /// A frame's work that waits did so many multiplications in so many milliseconds.
    pub fn did(&mut self, multiplications: u64, milliseconds: f32) {
        // (too little says more about what goes round it than about itself)
        if multiplications < 64 << 20 || milliseconds < 0.05 {
            return;
        }
        let rate = multiplications as f32 / milliseconds;
        self.rate += (rate - self.rate) * 0.1;
    }

    pub fn rendered(&mut self, milliseconds: f32) {
        self.rendered_ms = milliseconds;
    }

    /// DXVK may count our entire dispatch as idle on its queue. When our work already
    /// fills the interval, only advance background DAT in small slices. Leave first-use
    /// recognition and the eventual texture unchanged. Use the normal budget when capped.
    pub fn busy(&self) -> bool {
        self.rendered_ms > 1000.0 / KEPT_RATE
            // One long Reflex wait is not sustained room for an extra dispatch.
            && self.intervals[..self.count.min(KEPT)]
                .iter()
                .any(|&ms| ms - self.rendered_ms < MOST + MARGIN)
    }

    /// So many multiplications fit into the room frames leave.
    pub fn multiplications(&self) -> u64 {
        (self.given * self.rate) as u64
    }

    /// Pace background refinements in GPU time at the measured throughput.
    pub fn limited(&self, milliseconds: f32) -> u64 {
        (self.given.min(milliseconds) * self.rate) as u64
    }

    /// Whether anybody says what the card does nothing in.
    pub fn told(&self) -> bool {
        self.last.is_some()
    }

    #[cfg(test)]
    pub fn given(&self) -> f32 {
        self.given
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames of a game whose card is busy for `busy` ms and that shows one at most every `every` ms, with what is given
    /// done on the card too.
    fn run(spare: &mut Spare, (idle, now): &mut (u64, f64), busy: f32, every: f32, frames: usize) {
        for _ in 0..frames {
            let card = busy + spare.given();
            *idle += ((every - card).max(0.0) * 1000.0) as u64;
            *now += f64::from(card.max(every)) / 1000.0;
            spare.frame(*idle, *now);
        }
    }

    #[test]
    fn a_waiting_game_gives_what_its_card_leaves() {
        let (mut spare, mut at) = (Spare::default(), (0, 0.0));
        run(&mut spare, &mut at, 5.0, 16.7, 400);
        assert_eq!(spare.given(), MOST, "a frame of 60 a second leaves more than there may be");
        run(&mut spare, &mut at, 15.7, 16.7, 400);
        let given = spare.given();
        assert!(given > 0.3 && given < 1.0 - MARGIN + 0.01, "{given}");
    }

    #[test]
    fn a_fast_game_gives_what_lies_above_the_rate() {
        let (mut spare, mut at) = (Spare::default(), (0, 0.0));
        run(&mut spare, &mut at, 5.5, 0.0, 400);
        let given = spare.given();
        let room = 1000.0 / KEPT_RATE - 5.5 - MARGIN;
        assert!(given > room / 2.0 && given <= room + 0.01, "{given} of {room}");
        run(&mut spare, &mut at, 7.0, 0.0, 10);
        assert_eq!(spare.given(), 0.0, "slower than the rate already: nothing");
    }

    #[test]
    fn one_slow_frame_halves() {
        let (mut spare, mut at) = (Spare::default(), (0, 0.0));
        run(&mut spare, &mut at, 5.0, 16.7, 400);
        at.1 += 0.0167;
        spare.frame(at.0, at.1);
        assert_eq!(spare.given(), MOST / 2.0);
    }

    #[test]
    fn learns_how_fast() {
        let mut spare = Spare::default();
        for _ in 0..200 {
            spare.did(1000 << 20, 0.5);
        }
        let rate = (1000 << 20) as f32 / 0.5;
        assert!((spare.rate - rate).abs() < rate * 0.01);
        spare.did(1, 0.5);
        assert!((spare.rate - rate).abs() < rate * 0.01, "too little to say");
    }
}
