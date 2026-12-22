//! All times in output samples. Each propagation path reads a different
//! continuously varying emission time. No pitch adjustment for motion.
use super::*;
pub const PATHS: usize = 9;
#[derive(Clone, Copy, Default)]
pub struct Path {
    pub key: u32,
    pub delay: f32,
    pub slope: f32,
    pub band: V,
    pub side: f32,
}
#[derive(Clone, Copy, Default)]
pub struct Response {
    pub binaural: bool,
    pub head_speed: f32,
    pub mode: V,
    pub paths: [Path; PATHS],
    pub count: usize,
    pub duration: f32,
}
pub struct Voice {
    pub late: Option<Arc<field::Response>>,
    pub response: Response,
    pub serial: u64,
    pub slot: usize,
    pub clip: Arc<Clip>,
    pub start: f64,
    pub phase: f64,
    pub step: f32,
    pub issued: u64,
}
impl Response {
    pub fn path(&mut self, p: Path) {
        if self.count >= PATHS
            || !p.delay.is_finite()
            || p.delay < 0.
            || !p.band.iter().all(|v| v.is_finite())
        {
            return;
        }
        self.duration = self.duration.max(p.delay);
        self.paths[self.count] = p;
        self.count += 1;
    }
}
pub(super) struct Live {
    pub slot: usize,
    pub id: u64,
    pub primary: Response,
    pub original: bool,
    pub late: Option<Arc<field::Response>>,
}
pub struct Frame {
    pub(super) live: Vec<Live>,
    pub voices: Vec<Voice>,
    pub tick: u64,
    pub paused: bool,
    pub underwater: bool,
}
impl Frame {
    pub fn new() -> Self {
        Self {
            voices: Vec::with_capacity(CAP),
            tick: 0,
            paused: false,
            underwater: false,
            live: Vec::with_capacity(65 + sight::STREAMS),
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Ear {
    low: f32,
    mid: f32,
    ring: [f32; 2],
}
#[derive(Clone, Copy, Default)]
struct Tap {
    key: u32,
    delay: f32,
    gain: [V; 2],
    ear: [Ear; 2],
    itd: f32,
}
#[derive(Clone, Copy, Default)]
struct Track {
    arrived: bool,
    serial: u64,
    late: f64,
    taps: [Tap; PATHS],
}
pub(super) fn head(side: f32, binaural: bool, speed: f32, rate: f32, band: V) -> (f32, [V; 2]) {
    // Woodworth spherical head. Both ears hear the source. The
    // path to the far ear follows the tangent and the head arc.
    let side = side.clamp(-1., 1.);
    let radius = 0.0875;
    let itd = if binaural { radius * (side.asin() + side) * rate / speed } else { 0. };
    let gain = [-side, side].map(|s| {
        if !binaural {
            return mul(band, ((1. + s) * 0.5).sqrt());
        }
        let shadow = physics::BANDS.map(|f| {
            let kr = std::f32::consts::TAU * f * radius / speed;
            let shade = kr / (1. + kr * kr).sqrt();
            ((1. + s * shade) * 0.5).sqrt()
        });
        times(band, shadow)
    });
    (itd, gain)
}
impl Tap {
    fn prepare(
        &mut self,
        p: &Path,
        v: &Response,
        elapsed: f32,
        frames: f32,
        rate: f32,
        settle: f32,
    ) -> (f32, f32, [V; 2]) {
        let end = (p.delay + p.slope * (elapsed + frames)).max(0.);
        let (itd, gain) = head(p.side, v.binaural, v.head_speed, rate, p.band);
        let fresh = self.key != p.key;
        if fresh || (self.delay - end).abs() > 0.05 * rate {
            *self = Tap {
                key: p.key,
                delay: (p.delay + p.slope * elapsed).max(0.),
                gain,
                itd,
                ..Tap::default()
            };
        }
        // Continue at the physical delay derivative. Spread only the
        // residual position error over time so pose jitter cannot
        // frequency-modulate a tone travelling at constant velocity.
        let predicted = (self.delay + p.slope * frames).max(0.);
        let end = if (end - predicted).abs() > rate * 0.012 {
            end
        } else {
            predicted + settle * (end - predicted)
        };
        (end, itd, gain)
    }
}
mod stream;
use stream::Running;
fn resonance(ring: &mut [f32; 2], mode: V, x: f32) -> f32 {
    let response = mode[0] * ring[0] + mode[1] * ring[1] + mode[2] * x;
    *ring = [response, ring[0]];
    response
}
pub struct Mixer {
    live: Vec<Running>,
    frame: Frame,
    tracks: Vec<Track>,
    tick: u64,
    limiter: f32,
    underwater: bool,
}
impl Mixer {
    pub fn new() -> Self {
        Self {
            live: vec![Running::default(); sight::EAR + 1 - CAP],
            frame: Frame::new(),
            tracks: vec![Track::default(); CAP],
            tick: 0,
            limiter: 1.,
            underwater: false,
        }
    }
    pub fn fill(&mut self, out: &mut [[f32; 2]], bus: &mut Bus, stats: &Stats) {
        if sight::enabled() {
            self.mix_block::<true>(out, bus, stats)
        } else {
            self.mix_block::<false>(out, bus, stats)
        }
    }
    // Specialise the hot loop so the normal mixer has no per-sample meter branches.
    fn mix_block<const VIEW: bool>(&mut self, out: &mut [[f32; 2]], bus: &mut Bus, stats: &Stats) {
        let began = Instant::now();
        while let Some(frame) = bus.next.pop() {
            // Four reusable frames and the initial empty frame fit the return ring.
            let old = std::mem::replace(&mut self.frame, frame);
            let _ = bus.used.push(old);
        }
        let frame = &self.frame;
        if frame.underwater != self.underwater {
            // Discard the old medium's filter and delay history, keeping
            // each source's transport, including its initial start offset.
            self.underwater = frame.underwater;
            self.live.fill(Running::default());
            for track in &mut self.tracks {
                track.taps.fill(Tap::default());
            }
        }
        let count = frame.voices.len();
        stats.active.store(count, Release);
        stats.high_water.fetch_max(count, Relaxed);
        out.fill([0.; 2]);
        if frame.paused {
            return;
        }
        let elapsed =
            ((self.tick as f64 - frame.tick as f64) as f32).clamp(-0.02 * RATE, RATE * 0.1);
        let settle = 1. - (-(out.len() as f32) / (RATE * 0.035)).exp();
        for v in &frame.voices {
            let r = &v.response;
            let track = &mut self.tracks[v.slot];
            if track.serial != v.serial {
                // A new voice may arrive partway through an endpoint packet.
                // Preserve its attack, including for a co-located listener.
                let first = v.start.max(v.issued as f64) + r.paths[0].delay as f64;
                let late = (self.tick as f64 - first).max(0.);
                sight::started(v.slot, v.serial, late);
                *track = Track { serial: v.serial, late, ..Track::default() };
            }
            for (i, p) in r.paths[..r.count].iter().enumerate() {
                let tap = &mut track.taps[i];
                let frames = out.len() as f32;
                let (end, itd, gain) = tap.prepare(p, r, elapsed, frames, RATE, settle);
                let mode = if i == 0 { r.mode } else { [0.; 3] };
                for e in 0..2 {
                    let pcm = if e == 1 {
                        v.clip.right.as_deref().unwrap_or(&v.clip.samples)
                    } else {
                        &v.clip.samples
                    };
                    let factor = if e == 0 { 0.5 } else { -0.5 };
                    let old = (tap.delay + factor * tap.itd).max(0.);
                    let new = (end + factor * itd).max(0.);
                    let adv = (1. - (new - old) / frames) * v.step;
                    let mut pos = (self.tick as f64 - v.start - track.late - old as f64)
                        * v.step as f64
                        + v.phase;
                    // Wrap in double precision before interpolation. Long-running
                    // loops otherwise lose fractional samples, then whole frames.
                    if let Some(first) = v.clip.repeat
                        && pos >= pcm.len() as f64
                    {
                        pos = first as f64 + (pos - first as f64) % (pcm.len() - first) as f64;
                    }
                    let pos = pos as f32;
                    if pos + frames * adv < 0. {
                        continue;
                    }
                    let mut g = tap.gain[e];
                    let dg = mul(sub(gain[e], g), 1. / frames);
                    let ear = &mut tap.ear[e];
                    // The common case is a whole block within a clip. A 24-bit
                    // fractional phase avoids two float-to-integer conversions
                    // per sample and keeps interpolation continuous.
                    if mode[0] == 0.
                        && pos >= 0.
                        && adv > 0.
                        && pos + frames * adv < (pcm.len() - 2) as f32
                    {
                        const ONE: u64 = 1 << 24;
                        let mut phase = (pos * ONE as f32) as u64;
                        let step = (adv * ONE as f32) as u64;
                        let mut low = ear.low;
                        let mut mid = ear.mid;
                        for (j, stereo) in out.iter_mut().enumerate() {
                            let k = (phase >> 24) as usize;
                            let f = (phase & (ONE - 1)) as f32 * (1. / ONE as f32);
                            phase += step;
                            let x = pcm[k] + (pcm[k + 1] - pcm[k]) * f;
                            low += 0.0448 * (x - low);
                            mid += 0.325 * (x - mid);
                            let bands = [low, mid - low, x - mid];
                            let arrived = dot(g, bands);
                            stereo[e] += arrived;
                            if VIEW && !track.arrived && arrived != 0. {
                                sight::arrival(v.slot, v.serial, self.tick + j as u64);
                                track.arrived = true;
                            }
                            g = add(g, dg);
                        }
                        ear.low = low;
                        ear.mid = mid;
                        continue;
                    }
                    for (j, stereo) in out.iter_mut().enumerate() {
                        let at = pos + adv * j as f32;
                        if at < 0. {
                            continue;
                        }
                        let mut k = at as usize;
                        let mut sample = 0.;
                        let tail = k >= pcm.len() && v.clip.repeat.is_none();
                        if !tail {
                            if k >= pcm.len() {
                                let first = v.clip.repeat.unwrap_or(0);
                                k = first + (k - first) % (pcm.len() - first);
                            }
                            let next = if k + 1 < pcm.len() {
                                pcm[k + 1]
                            } else {
                                v.clip.repeat.map_or(0., |first| pcm[first])
                            };
                            sample = pcm[k] + (next - pcm[k]) * (at - at.floor());
                        } else if mode[0] == 0. {
                            break;
                        }
                        if mode[0] != 0. {
                            // Excitation and damping use the same material as the
                            // transmitted wave. Continue ringing after the sample ends.
                            sample += resonance(&mut ear.ring, mode, sample);
                        }
                        ear.low += 0.0448 * (sample - ear.low);
                        ear.mid += 0.325 * (sample - ear.mid);
                        let bands = [ear.low, ear.mid - ear.low, sample - ear.mid];
                        let arrived = dot(g, bands);
                        stereo[e] += arrived;
                        if VIEW && !track.arrived && arrived != 0. {
                            sight::arrival(v.slot, v.serial, self.tick + j as u64);
                            track.arrived = true;
                        }
                        g = add(g, dg);
                    }
                }
                tap.delay = end;
                tap.itd = itd;
                tap.gain = gain;
            }
            if let Some(response) = &v.late {
                response.mix(out, self.tick, v, track.late);
            }
        }
        let flying = frame.live.len();
        for src in &frame.live {
            self.live[src.slot - CAP].render(src, self.tick, out, elapsed, settle);
        }
        if flying > 0 {
            stats.active.store(count + flying, Release);
        }
        for s in &mut *out {
            let peak = s[0].abs().max(s[1].abs());
            self.limiter = (self.limiter * 0.9998).max(peak).max(1.);
            s[0] /= self.limiter;
            s[1] /= self.limiter;
        }
        if VIEW {
            live::write(sight::EAR, 0, self.tick, out.len(), |i| out[i]);
        }
        if let Some(w) = &mut bus.record {
            let mut r = Recording { tick: self.tick, n: out.len(), samples: [[0.; 2]; BLOCK] };
            r.samples[..out.len()].copy_from_slice(out);
            if w.push(r).is_err() {
                stats.missed.fetch_add(1, Relaxed);
            }
        }
        self.tick += out.len() as u64;
        stats.now.store(self.tick, Release);
        if count + flying > 0 {
            let us = began.elapsed().as_micros() as u64;
            stats.mix_hist[(us as usize / 50).min(31)].fetch_add(1, Relaxed);
            stats.blocks.fetch_add(1, Relaxed);
            stats.sum.fetch_add(us, Relaxed);
            stats.peak.fetch_max(us, Relaxed);
            if us >= 1000 {
                stats.late.fetch_add(1, Relaxed);
            }
        }
    }
}
