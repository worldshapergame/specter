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

// Track isolated game-thread stalls separately from the GPU's queue.
// No clock reads on normal launches.
thread_local! {
    static LAST_SHOW: Cell<Option<Instant>> = const { Cell::new(None) };
    static SHOW_INTERVALS: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    static HANDOFF: Cell<[f64; 3]> = const { Cell::new([0.0; 3]) };
}

fn hitch_ms() -> Option<f64> {
    static LIMIT: OnceLock<Option<f64>> = OnceLock::new();
    *LIMIT.get_or_init(|| std::env::var("SPECTER_HITCH_MS").ok()
        .and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0 && v.is_finite()))
}

pub fn hitch_clock() -> Option<Instant> {
    hitch_ms().map(|_| Instant::now())
}

pub fn handoff(start: Option<Instant>, stage: usize) {
    if let Some(t) = start {
        let mut a = HANDOFF.get();
        a[stage] += t.elapsed().as_secs_f64() * 1e3;
        HANDOFF.set(a);
    }
}

pub fn presented(begin: Option<Instant>, before: Option<Instant>, after: Option<Instant>) {
    let (Some(limit), Some(begin), Some(before), Some(after)) = (hitch_ms(), begin, before, after) else { return };
    let end = Instant::now();
    let [lock, catch, submit] = HANDOFF.replace([0.0; 3]);
    let Some(last) = LAST_SHOW.replace(Some(end)) else { return };
    let elapsed = |t: Instant, from| t.saturating_duration_since(from).as_secs_f64() * 1e3;
    let interval = elapsed(end, last);
    // Cross-check the in-game hook against the end of real D3D9 Presents.
    // Log in batches so the logger never runs once per frame.
    SHOW_INTERVALS.with_borrow_mut(|intervals| {
        intervals.push((interval * 1e3).round() as u32);
        if intervals.len() == 64 {
            specter_core::say!("game present us {intervals:?}");
            intervals.clear();
        }
    });
    if interval > limit {
        let game = elapsed(begin,last);
        let prepare = elapsed(before,begin);
        let show = elapsed(after,before);
        let pace = elapsed(end,after);
        specter_core::say!("slow game {interval:.3} ms game {game:.3} prepare {prepare:.3} show {show:.3} pace {pace:.3} handoff {lock:.3} catch {catch:.3} submit {submit:.3}");
    }
}
