//! Time-addressed PCM for non-file sources and the actual ear. One producer
//! per lane, independent readers for the endpoint and spectral worker.
use super::*;
static PCM: [OnceLock<Lane>; sight::EAR + 1] = [const { OnceLock::new() }; sight::EAR + 1];
pub fn init() {
    ensure(sight::EAR);
    ensure(sight::BED);
}
pub fn ensure(slot: usize) {
    // Called at stream creation / motion assignment, never by the mixer.
    PCM[slot].get_or_init(|| {
        let frames = if slot == sight::EAR {
            16384
        } else if slot >= sight::STREAM && slot < sight::BED {
            1 << 20
        } else {
            1 << 17
        };
        Lane { pcm: (0..frames).map(|_| AtomicU64::new(0)).collect(), ..Default::default() }
    });
}
#[derive(Default)]
struct Lane {
    pcm: Box<[AtomicU64]>,
    id: AtomicU64,
    first: AtomicU64,
    end: AtomicU64,
    last: AtomicU64,
}
pub fn write(slot: usize, id: u64, tick: u64, n: usize, mut sample: impl FnMut(usize) -> [f32; 2]) {
    let Some(r) = PCM[slot].get() else { return };
    if r.id.load(Relaxed) != id || r.end.load(Relaxed) != tick {
        r.end.store(0, Release);
        r.last.store(0, Relaxed);
        r.first.store(tick, Relaxed);
        r.id.store(id, Release);
    }
    let mut active = false;
    for i in 0..n {
        let [l, h] = sample(i);
        active |= l != 0. || h != 0.;
        let bits = l.to_bits() as u64 | ((h.to_bits() as u64) << 32);
        r.pcm[(tick as usize + i) & (r.pcm.len() - 1)].store(bits, Relaxed);
    }
    if active {
        r.last.store(tick + n as u64, Relaxed);
    }
    r.end.store(tick + n as u64, Release);
}
pub struct Read<'a> {
    lane: &'a Lane,
    pub first: u64,
    pub end: u64,
    pub last: u64,
}
pub fn read(slot: usize, id: u64) -> Option<Read<'static>> {
    let lane = PCM[slot].get()?;
    let end = lane.end.load(Acquire);
    if end == 0 || lane.id.load(Acquire) != id {
        return None;
    }
    let first = lane.first.load(Relaxed).max(end.saturating_sub(lane.pcm.len() as u64 - 2048));
    let last = lane.last.load(Relaxed);
    (last > first).then_some(Read { lane, first, end, last })
}
impl Read<'_> {
    #[inline]
    pub fn at(&self, t: i64) -> [f32; 2] {
        if (t as u64) < self.first || t as u64 >= self.end {
            return [0.; 2];
        }
        let pcm = &self.lane.pcm;
        let x = pcm[t as usize & (pcm.len() - 1)].load(Relaxed);
        [f32::from_bits(x as u32), f32::from_bits((x >> 32) as u32)]
    }
    pub fn energy(&self, t: i64) -> spectrum::Energy {
        if t < self.first as i64 || t >= self.last as i64 {
            return spectrum::Energy::default();
        }
        spectrum::Energy::analyze(|k| self.at(t + k as i64), RATE)
    }
}
