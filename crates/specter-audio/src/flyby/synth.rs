//! Independent, sample-clock driven synth. Control packets only, never scene
//! operations, in the WASAPI callback. Publish dry PCM on the common sample clock.
use super::*;
pub(super) const N: usize = 240; // 200 Hz at 48 kHz
#[derive(Clone, Copy, Default)]
pub(super) struct Target {
    pub serial: u64,
    pub meter: usize,
    pub tick: u64,
    pub m: Motion,
    pub speed: f32,
    pub modes: [f32; 3],
    pub spectrum: shape::Spectrum,
    pub crack: u64,
    pub reduced: bool,
    pub batch: u64,
    pub bed: [f32; 2],
}
impl Target {
    pub fn pressure(&self) -> f32 {
        3. * 1.204 * self.speed.powi(3) * self.spectrum.area.sqrt()
            / (3.5449 * world::AIR * world::AIR)
    }
}
pub(super) struct Packet {
    tick: u64,
    active: usize,
}
#[derive(Clone, Copy, Default)]
struct Voice {
    t: Target,
    born: u64,
    noise: u32,
    lp: f32,
    hp: f32,
    hi: f32,
    mid: f32,
    noise2: u32,
    phase: [f32; 3],
    ring: [f32; 3],
    last: f32,
    played: u64,
    shock: u64,
    omega: V,
}
impl Voice {
    fn control(&mut self, mut t: Target) {
        if t.serial != self.t.serial {
            *self = Voice {
                born: t.tick,
                noise2: (t.serial as u32).wrapping_mul(0x9e3779b9).rotate_right(13),
                noise: (t.serial as u32).wrapping_mul(2654435761) | 1,
                ..Default::default()
            };
        }
        if t.reduced && !self.t.reduced {
            self.ring[1..].fill(0.);
        }
        if t.speed == 0. && self.t.modes[0] > 0. {
            t.modes = self.t.modes;
            t.spectrum = self.t.spectrum;
        }
        let stiffness = t.m.substance.properties();
        let coupling =
            (stiffness.young / 200e9).sqrt().clamp(0.08, 1.) / (1. + stiffness.loss * 4.);
        for i in 0..if t.reduced { 1 } else { 3 } {
            if t.modes[i] > 0. && t.modes[i] < 15000. {
                // Impulse from a change of aerodynamic load, followed by
                // freely decaying modes of the cross-section.
                let dv = (t.speed * t.speed - self.t.speed * self.t.speed).abs();
                let drive = coupling * (dv / 900.).min(2.) * (t.m.size[0] * t.m.size[1]).sqrt();
                self.ring[i] = (self.ring[i] + drive * [0.05, 0.12, 0.12][i]).min(0.13);
            }
        }
        self.t = t;
    }
    fn render(&mut self, p: &mut Packet) {
        let t = self.t;
        if t.serial == 0 {
            return;
        }
        let age = age(p.tick, t.tick);
        if p.tick > self.born + (2. * RATE) as u64 && age < FRESH {
            self.born = t.tick;
        }
        if p.tick > self.born + (2. * RATE) as u64 {
            self.t.serial = 0;
            return;
        }
        let m = t.m;
        let env = ((FRESH - age) / 0.045).clamp(0., 1.);
        let spec = t.spectrum;

        // Dipole power ~ rho U^6 A / c^3. Convert intensity to pressure
        // using rho*c and 4*pi*r^2. Overall pressure-to-mix calibration.
        let pressure = t.pressure();
        let level = env * pressure;
        let loss = m.substance.properties().loss;
        let beam = t.modes[0] > 0.;
        let mut y = [0.; 3];
        let mut q = [0.; 3];
        let mut step = [0.; 3];
        let mut change = [0.; 3];
        let mut dec = [1.; 3];
        let mut amp = [0.; 3];
        let count = if t.reduced { 1 } else { 3 };
        for i in 0..count {
            let f = if beam { t.modes[i] } else { spec.hz[i] };
            if f <= 0. || f >= 19000. {
                continue;
            }
            let end = f.min(20000.) * std::f32::consts::TAU / RATE;
            let begin = if self.omega[i] > 0. { self.omega[i] } else { end };
            step[i] = 2. * (0.5 * begin).sin();
            change[i] = (2. * (0.5 * end).sin() - step[i]) / N as f32;
            y[i] = self.phase[i].sin();
            q[i] = (self.phase[i] + 0.5 * begin).cos();
            if beam {
                dec[i] = (-std::f32::consts::PI * f * loss / RATE).exp();
                amp[i] = self.ring[i];
                self.ring[i] *= dec[i].powi(N as i32);
                if self.ring[i].is_subnormal() {
                    self.ring[i] = 0.;
                }
            }
            self.phase[i] =
                (self.phase[i] + (begin + end) * 0.5 * N as f32) % std::f32::consts::TAU;
            self.omega[i] = end;
        }
        if age >= FRESH && self.ring.into_iter().all(|x| x < 0.00001) {
            self.t.serial = 0;
            return;
        }
        let d = (level.min(2.) - self.last) / N as f32;
        let band = 1. - (-std::f32::consts::TAU * spec.low / RATE).exp();
        let top = 1. - (-std::f32::consts::TAU * spec.high / RATE).exp();
        let edge = if t.reduced { 0. } else { spec.edge };
        if t.crack > self.played && t.crack < p.tick + N as u64 {
            self.played = t.crack;
            self.shock = t.crack.max(p.tick);
        }
        let mut mono = [0.; N];
        for o in &mut mono {
            self.noise = self.noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = (self.noise as i32 as f32) * (1. / 2147483648.);
            self.lp += band * (n - self.lp);
            self.hp += band * 0.2 * (self.lp - self.hp);
            if !t.reduced {
                self.noise2 = self.noise2.wrapping_mul(22695477).wrapping_add(1);
                let high = (self.noise2 as i32 as f32) * (1. / 2147483648.);
                self.hi += top * (high - self.hi);
                self.mid += top * 0.38 * (self.hi - self.mid);
            }
            self.last += d;
            let mut s = ((self.lp - self.hp) * spec.rumble
                + (self.hi - self.mid) * edge
                + dot(y, spec.level))
                * self.last;
            for i in 0..count {
                s += y[i] * amp[i];
                y[i] += step[i] * q[i];
                q[i] -= step[i] * y[i];
                step[i] += change[i];
                amp[i] *= dec[i];
            }
            *o = s;
        }
        // Land exactly on the target. Re-ramping the roundoff left at
        // zero creates a persistent subnormal signal in every delayed tap.
        self.last = level.min(2.);
        if self.shock != 0 {
            let from = self.shock.saturating_sub(p.tick) as usize;
            let to = (self.shock + 13).saturating_sub(p.tick).min(N as u64) as usize;
            for j in from..to {
                let x = (p.tick + j as u64 - self.shock) as f32 / 13.;
                mono[j] += 0.5 * (1. - 2. * x) * (x * 6.).min(1.).min((1. - x) * 6.);
            }
            if self.shock + 13 <= p.tick + N as u64 {
                self.shock = 0;
            }
        }
        live::write(t.meter, t.serial, p.tick, N, |i| [mono[i]; 2]);
        p.active += 1;
    }
}
static BLOCKS: AtomicU64 = AtomicU64::new(0);
static VOICES: AtomicU64 = AtomicU64::new(0);
static NS: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicUsize = AtomicUsize::new(0);
static SHED: AtomicU64 = AtomicU64::new(0);
static MERGE: AtomicU64 = AtomicU64::new(0);
pub(super) fn quality(now: u64) -> usize {
    if MERGE.load(Relaxed) > now {
        2
    } else if SHED.load(Relaxed) > now {
        1
    } else {
        0
    }
}
pub(super) fn report() {
    let ns = NS.swap(0, Relaxed);
    let b = BLOCKS.swap(0, Relaxed);
    let n = VOICES.swap(0, Relaxed);
    say!(
        "flyby: worker {b} blocks {n} voices mean {}ns peak {}ns per_voice {}ns late {} quality {}",
        ns / b.max(1),
        PEAK.swap(0, Relaxed),
        ns / n.max(1),
        LATE.swap(0, Relaxed),
        quality(STATS.get().unwrap().now.load(Relaxed))
    );
}

#[derive(Default)]
struct Bed {
    tick: u64,
    level: [f32; 2],
    last: [f32; 2],
    noise: u32,
    low: f32,
    dc: f32,
}
impl Bed {
    fn active(&self, now: u64) -> bool {
        (age(now, self.tick) < FRESH && self.level != [0.; 2]) || self.last != [0.; 2]
    }
    fn mix(&mut self, p: &mut Packet) {
        if !self.active(p.tick) {
            return;
        }
        let target = if age(p.tick, self.tick) >= FRESH { [0.; 2] } else { self.level };
        let d = [(target[0] - self.last[0]) / N as f32, (target[1] - self.last[1]) / N as f32];
        let mut stereo = [[0.; 2]; N];
        for o in &mut stereo {
            self.noise = self.noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = (self.noise as i32 as f32) * (1. / 2147483648.);
            self.low += 0.19 * (n - self.low);
            self.dc += 0.035 * (self.low - self.dc);
            for e in 0..2 {
                self.last[e] += d[e];
                o[e] += (self.low - self.dc) * self.last[e];
            }
        }
        live::write(sight::BED, 0, p.tick, N, |i| stereo[i]);
        self.last = target;
        p.active += 1;
    }
}
pub(super) fn start(stats: &'static Stats) -> pipe::Writer<Target> {
    let (tx, mut rx) = pipe::ring::<Target>(1024);
    std::thread::Builder::new()
        .name("air sound".into())
        .spawn(move || {
            let mut voices = [Voice::default(); 64];
            let mut tick = 0;
            let mut pending = [Target::default(); 64];
            let mut count = 0;
            let mut bed = Bed::default();
            let mut running = false;
            let mut last_late = 0;
            loop {
                let now = stats.now.load(Acquire);
                while let Some(t) = rx.pop() {
                    if t.serial == 0 {
                        voices.fill(Voice::default());
                        bed = Bed::default();
                        running = false;
                        count = 0;
                    } else if t.serial != u64::MAX {
                        if count > 0 && pending[0].batch != t.batch {
                            count = 0;
                        }
                        if count < 64 {
                            pending[count] = t;
                            count += 1;
                        }
                    } else {
                        // Keep filter state when two emitters exchange rank. First
                        // reserve all retained slots, then replace the oldest tails.
                        for u in &mut pending[..count] {
                            if let Some(v) = voices.iter_mut().find(|v| v.t.serial == u.serial) {
                                v.control(*u);
                                u.serial = 0;
                            }
                        }
                        for &u in pending[..count].iter().filter(|u| u.serial != 0) {
                            if let Some(v) = voices
                                .iter_mut()
                                .filter(|v| v.t.batch != t.batch || v.t.serial == 0)
                                .min_by_key(|v| if v.t.serial == 0 { 0 } else { v.t.tick })
                            {
                                v.control(u);
                            }
                        }
                        if t.bed != [0.; 2] {
                            for v in &mut voices {
                                if v.t.batch != t.batch {
                                    v.t.serial = 0;
                                }
                            }
                        }
                        bed.level = t.bed;
                        bed.tick = t.tick;
                        count = 0;
                    }
                }
                let active = bed.active(now) || voices.iter().any(|v| v.t.serial != 0);
                if running && active && now > tick {
                    LATE.fetch_add(1, Relaxed);
                    SHED.store(now + 48000, Relaxed);
                    if last_late != 0 && now - last_late < 48000 {
                        MERGE.store(now + 24000, Relaxed);
                    }
                    last_late = now;
                }
                running = active;
                tick = tick.max(now);
                if !active || tick >= now + 960 {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                let start = Instant::now();
                let mut p = Packet { tick, active: 0 };
                for v in &mut voices {
                    v.render(&mut p);
                }
                bed.mix(&mut p);
                let n = p.active;
                tick += N as u64;
                if n > 0 {
                    let ns = start.elapsed().as_nanos() as u64;
                    NS.fetch_add(ns, Relaxed);
                    PEAK.fetch_max(ns, Relaxed);
                    VOICES.fetch_add(n as u64, Relaxed);
                    BLOCKS.fetch_add(1, Relaxed);
                    if ns > 3500000 {
                        SHED.store(now + 24000, Relaxed);
                    }
                }
            }
        })
        .expect("air worker");
    tx
}
/// A repeatable lower-level timing check. The release acceptance figures
/// come from the full engine counters, including queues and clock jitter.
#[cfg(test)]
#[test]
fn block_timing() {
    let mut voices = [Voice::default(); 64];
    for (i, v) in voices.iter_mut().enumerate() {
        let m = Motion {
            pose: Pose {
                at: [3., (i as f32) * 0.25 - 8., 0.],
                velocity: [0., 25., 0.],
                wet: false,
            },
            size: [0.3, 0.025, 0.025],
            substance: Substance::Steel,
            ..Default::default()
        };
        live::ensure(CAP + i);
        v.control(Target {
            meter: CAP + i,
            serial: i as u64 + 1,
            tick: 1,
            m,
            speed: 25.,
            reduced: i >= 32,
            spectrum: shape::spectrum(m, 25., 0., 0.),
            ..Default::default()
        });
    }
    let now = Instant::now();
    for b in 0..400 {
        let mut p = Packet { tick: (b % 20) * 240 + 1, active: 0 };
        for v in &mut voices {
            v.render(&mut p);
        }
        assert_eq!(p.active, 64);
        assert!(live::read(CAP, 1).unwrap().at(p.tick as i64).iter().all(|v| v.is_finite()));
        std::hint::black_box(p);
    }
    println!("mean {} ns per voice per 240-frame block", now.elapsed().as_nanos() / (400 * 64));
}
