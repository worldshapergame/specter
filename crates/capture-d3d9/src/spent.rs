//! How long the game's own thread spends in Specter, said in the log with `SPECTER_TIMES`: what Specter costs the game on
//! the processor, apart from what the card does. Each part counts only its own time: a part inside another (Specter's
//! picture, put down from within a draw) is taken out of the one around it.

use std::cell::Cell;
use std::sync::OnceLock;
use std::time::Instant;

/// Where the game's thread is in Specter.
#[derive(Clone, Copy)]
pub enum On {
    /// Its draws: caught, left out or let through.
    Draws,
    /// Specter's picture put into the game's, and the copies of it made again.
    Picture,
    /// The menu, open.
    Menu,
    /// The end of its frame, but for those two.
    Ends,
    /// All its other calls Specter looks at: states, textures, constants, shaders.
    Others,
    /// Of its draws, what their shaders and textures make them look like.
    Looks,
    /// Of those, the looks worked out anew: not found as they were.
    LooksAnew,
    /// Of its draws, what light gets through them.
    Through,
    /// Of its draws, which vertices their indices name.
    Indices,
    /// Of its draws, whether one is as it was in frames before.
    Resting,
    /// Of its draws, those caught handed to Specter's DXVK.
    Captures,
    /// Of its draws, those caught: all else of catching them.
    Catching,
    /// Of its draws, those behind it all drawn as Specter's sky.
    Sky,
    /// Of its draws, those into pictures other than the one shown.
    Elsewhere,
    /// Of its draws, whether one is of what the game's adapter knows already.
    Known,
    /// Of what light gets through them, what is worked out anew: where they read the picture behind, and what moves that.
    ThroughAnew,
}
const PARTS: usize = 16;
const NAMES: [&str; PARTS] = [
    "draws",
    "Specter's picture",
    "menu",
    "frame ends",
    "other calls",
    "looks",
    "looks anew",
    "through",
    "indices",
    "resting",
    "captures",
    "catching",
    "sky",
    "elsewhere",
    "known",
    "through anew",
];

thread_local! {
    /// Nanoseconds and calls for each part since the log last said them.
    static SPENT: Cell<[(u64, u32); PARTS]> = const { Cell::new([(0, 0); PARTS]) };
    /// All the time spent in parts so far, so that one inside another is taken out of it.
    static INNER: Cell<u64> = const { Cell::new(0) };
}

/// Whether the time is counted (`SPECTER_TIMES`): asking the clock twice a call costs time too.
pub fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| std::env::var_os("SPECTER_TIMES").is_some())
}

/// Does `act`, counting its time to `on`.
pub fn timed<T>(on: On, act: impl FnOnce() -> T) -> T {
    if !wanted() {
        return act();
    }
    let before = INNER.get();
    let start = Instant::now();
    let done = act();
    let took = start.elapsed().as_nanos() as u64;
    let inside = INNER.get() - before;
    let mut spent = SPENT.get();
    spent[on as usize].0 += took.saturating_sub(inside);
    spent[on as usize].1 += 1;
    SPENT.set(spent);
    INNER.set(before + took);
    done
}

/// What was spent in each part, in milliseconds a frame over `frames` frames, and how many calls there were; counted
/// anew from here.
pub fn told(frames: u64) -> Option<String> {
    if !wanted() || frames == 0 {
        return None;
    }
    let spent = SPENT.replace([(0, 0); PARTS]);
    let each = |nanos: u64| nanos as f64 / 1e6 / frames as f64;
    let all: u64 = spent.iter().map(|(nanos, _)| nanos).sum();
    let parts = NAMES.iter().zip(spent).map(|(name, (nanos, calls))| {
        format!("{name} {:.3} ({} calls)", each(nanos), u64::from(calls) / frames)
    });
    let parts: Vec<_> = parts.collect();
    Some(format!("the game's thread in Specter: {:.3} ms a frame: {}", each(all), parts.join(", ")))
}
