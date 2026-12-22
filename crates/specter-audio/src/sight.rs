//! Read-only tap for the final presentation pass. No graphics back pressure,
//! allocation, clock queries or locks in either real-time audio callback.
use super::*;

static ON: AtomicBool = AtomicBool::new(false);
static SCALE: AtomicU64 = AtomicU64::new(1f32.to_bits() as u64);

pub const STREAM: usize = CAP + flyby::LIMIT;
pub(super) const STREAMS: usize = 8;
pub(super) const BED: usize = STREAM + STREAMS;
pub(super) const EAR: usize = BED + 1;
pub const AIR_LOSS: V = physics::AIR_LOSS;
pub fn enabled() -> bool {
    ON.load(Relaxed)
}
pub(super) fn units(scale: f32) {
    SCALE.store(scale.max(0.001).to_bits() as u64, Relaxed);
}
pub(super) fn setting(active: bool) {
    if active != enabled() {
        super::volume::clear();
        ON.store(active, Release);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Direct,
    Reflection,
    Edge,
    Pressure,
}
#[derive(Clone, Copy, Default)]
pub struct Ray {
    pub kind: Kind,
    key: u32,
    pub via: V,
    pub normal: V,
    pub gain: V,
    pub delay: f32,
    pub doppler: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Origin {
    #[default]
    Voice,
    Air,
    Render,
    Bed,
}
#[derive(Clone, Copy, Default)]
pub struct Sound {
    pub id: u64,
    pub origin: Origin,
    pub pose: Pose,
    pub distance: f32,
    pub transmission: V,
    pub blocker: Option<V>,
    pub boundary: V,
    pub wave_speed: f32,
    pub emission: f32,
    pub paths: [Ray; mix::PATHS],
    pub count: usize,
    pub(super) primary: mix::Response,
    pub(super) meter: usize,
}
impl Sound {
    pub(super) fn path(&mut self, index: usize, kind: Kind, via: V, normal: V) {
        if let Some(p) = self.paths.get_mut(index) {
            p.kind = kind;
            p.via = via;
            p.normal = normal;
        }
    }
    pub(super) fn finish(&mut self, r: &mix::Response) {
        self.count = r.count;
        self.primary = *r;
        for (p, g) in self.paths.iter_mut().zip(&r.paths[..r.count]) {
            p.key = g.key;
            p.gain = g.band;
            p.delay = g.delay / RATE;
            p.doppler = 1. - g.slope;
        }
    }
}
#[derive(Default)]
pub(super) struct Picture {
    pub ear: Listener,
    pub sources: Vec<Sound>,
}
impl Picture {
    pub fn new() -> Self {
        Self::default()
    }
    pub(super) fn source(&mut self, origin: Origin, slot: usize, id: u64) -> Option<&mut Sound> {
        if self.ear.paused {
            return None;
        }
        self.sources.push(Sound { origin, meter: slot, id, ..Default::default() });
        self.sources.last_mut()
    }
    pub(super) fn begin(&mut self, ear: Listener) {
        self.sources.clear();
        self.ear = ear;
    }
}
pub(super) fn scale() -> f32 {
    f32::from_bits(SCALE.load(Relaxed) as u32)
}

static ONSET: [AtomicU64; CAP] = [const { AtomicU64::new(0) }; CAP];
pub(super) fn arrival(slot: usize, id: u64, tick: u64) {
    ONSET[slot].store((id << 32) | (tick & 0xffff_ffff), Release);
}
pub(super) fn observed(slot: usize, id: u64, tick: u64) -> Option<u64> {
    let x = ONSET[slot].load(Acquire);
    if x >> 32 != id as u32 as u64 {
        return None;
    }
    let age = (tick as u32).wrapping_sub(x as u32);
    (age < i32::MAX as u32).then(|| tick.saturating_sub(age as u64))
}
static ALIGN: [AtomicU64; CAP] = [const { AtomicU64::new(0) }; CAP];
pub(super) fn started(slot: usize, id: u64, lag: f64) {
    ALIGN[slot].store((id << 32) | lag.round() as u32 as u64, Release)
}
pub(super) fn correction(slot: usize, id: u64) -> f64 {
    let x = ALIGN[slot].load(Acquire);
    if x >> 32 == id as u32 as u64 { x as u32 as f64 } else { 0. }
}
