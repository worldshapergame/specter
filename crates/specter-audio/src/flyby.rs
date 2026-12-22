//! Adapter-independent, timestamped rigid/segmented motion. SI throughout.
//! No names, entity classes, file accesses or engine pointers cross this interface.
use super::*;
mod blade;
mod flex;
mod material;
mod shape;
mod synth;
#[cfg(test)]
mod tests;

pub const LIMIT: usize = 512;
pub(super) const MIN_SPEED: f32 = 8.;
pub(super) const FRESH: f32 = 0.275;
static ENABLE: AtomicBool = AtomicBool::new(false);
static MISSED: AtomicUsize = AtomicUsize::new(0);
pub fn enabled() -> bool {
    ready() && ENABLE.load(Relaxed)
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Substance {
    #[default]
    Unknown,
    Steel,
    Aluminium,
    Wood,
    Plastic,
    Glass,
    Concrete,
    Fabric,
    Flesh,
    Rubber,
    Leather,
    Fibre,
}
#[derive(Clone, Copy, Default)]
pub struct Motion {
    pub id: i32,
    pub generation: u32,
    /// Optional monotonic simulation time, independent of render FPS.
    pub time: f64,
    pub pose: Pose,
    /// Full edge lengths and a local orthonormal basis, largest first.
    pub size: V,
    pub axes: [V; 3],
    pub angular: V,
    pub substance: Substance,
    pub fill: f32,
    pub blades: u8,
    /// Optional physical outline measurements from articulated parts.
    pub taper: f32,
    pub bend: f32,
    /// Simultaneous world position of an optional carrying body.
    pub carrier: Option<V>,
}
pub fn observe(m: Motion) {
    if enabled() && !submit(Event::Motion(m)) {
        MISSED.fetch_add(1, Relaxed);
    }
}
/// A few preallocated pages amortize the timestamp, wakeup and queue
/// operation across a frame. A busy page is never modified or reclaimed by
/// the producer. Callers with no free page can still submit single poses.
#[derive(Default)]
pub struct Batch {
    pages: Vec<Arc<[Motion; 128]>>,
    slot: usize,
    used: usize,
}
impl Batch {
    pub fn new() -> Self {
        Self {
            pages: (0..12).map(|_| Arc::new([Motion::default(); 128])).collect(),
            ..Default::default()
        }
    }
    pub fn append(&mut self, m: Motion) {
        if let Some(page) = self.pages.get_mut(self.slot).and_then(Arc::get_mut) {
            page[self.used] = m;
            self.used += 1;
            if self.used == page.len() {
                self.flush();
            }
        } else {
            observe(m);
        }
    }
    pub fn flush(&mut self) {
        if self.used == 0 {
            return;
        }
        if !submit(Event::Motions(self.pages[self.slot].clone(), self.used)) {
            MISSED.fetch_add(self.used, Relaxed);
        }
        self.slot = (self.slot + 1) % self.pages.len();
        self.used = 0;
    }
}
#[derive(Clone, Copy, Default)]
struct Point {
    at: V,
    time: f64,
}
#[derive(Clone, Copy, Default)]
struct Track {
    m: Motion,
    history: [Point; 5],
    count: u32,
    tick: u64,
    serial: u64,
    passed: bool,
    fast: bool,
    spin: f32,
    outline: f32,
    wave: flex::Wave,
    target: synth::Target,
}
fn age(now: u64, t: u64) -> f32 {
    now.saturating_sub(t) as f32 / RATE
}
/// Retarded ray for the leading wavefront. The ordinary clip solver
/// assumes a subsonic source. Ahead of a Mach cone there is no arrival.
fn arrival(r: V, v: V, listener: V) -> Option<(V, f32, f32)> {
    let c = world::AIR;
    let a = dot(v, v) - c * c;
    if a < 0. {
        return Some(physics::flight(r, v, listener, c));
    }
    let b = dot(r, v);
    let disc = b * b - a * dot(r, r);
    if b <= 0. || disc < 0. {
        return None;
    }
    let tau = dot(r, r) / (b + disc.sqrt());
    let n = norm(sub(r, mul(v, tau)));
    Some((n, tau, dot(n, sub(v, listener)) / (c + dot(v, n)).max(1.)))
}
/// Relative position swept over a finite time interval, including both ends.
fn nearest(p: V, v: V, dt: f32) -> (f32, f32) {
    let t = (-dot(p, v) / dot(v, v).max(1e-12)).clamp(0., dt);
    (t, len(add(p, mul(v, t))))
}
pub(super) struct Engine {
    tracks: Vec<Track>,
    serial: u64,
    measure: bool,
    cap: usize,
    logs: usize,
    tx: pipe::Writer<synth::Target>,
    obstacles: Vec<Obstacle>,
    ranked: Vec<(usize, f32)>,
    counts: [usize; 3],
}
impl Engine {
    pub fn new(measure: bool, stats: &'static Stats) -> Self {
        let tx = synth::start(stats);
        Self {
            tracks: vec![Track::default(); LIMIT],
            serial: 0,
            measure,
            cap: 64,
            logs: 0,
            tx,
            obstacles: Vec::with_capacity(128),
            ranked: Vec::with_capacity(LIMIT),
            counts: [0; 3],
        }
    }
    pub fn reset(&mut self) {
        self.tracks.fill(Track::default());
        let _ = self.tx.push(synth::Target::default());
        self.logs = 0;
    }
    pub fn settings(&mut self, on: bool) {
        let on = on && specter_settings::var("SPECTER_FLYBY").as_deref() != Some("off");
        self.cap = specter_settings::var("SPECTER_FLYBY_CAP")
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(64.)
            .round()
            .clamp(1., 64.) as usize;
        ENABLE.store(on, Release);
        if !on {
            self.reset();
        }
        say!("flyby: enabled {on} cap {}", self.cap);
    }
    pub fn forget(&mut self, id: i32) {
        if let Some(t) = self.tracks.iter_mut().find(|t| t.m.id == id && t.count > 0) {
            // Let the last finite segment and any in-flight sound drain.
            t.fast = false;
            t.count = 0;
            t.m.id = 0;
        }
    }
    pub fn update(&mut self, mut m: Motion, tick: u64, ear: &Listener) {
        if !enabled()
            || ear.paused
            || m.id == 0
            || m.id == ear.id
            || !m.pose.at.into_iter().all(f32::is_finite)
        {
            return;
        }
        let hash = (m.id as usize) & (LIMIT - 1);
        let mut slot = hash;
        let mut free = false;
        for i in 0..LIMIT {
            let j = (hash + i) & (LIMIT - 1);
            let t = &self.tracks[j];
            if t.m.id == m.id {
                slot = j;
                break;
            }
            if !free && (t.count == 0 || age(tick, t.tick) > 2.) {
                slot = j;
                free = true;
            }
            if !free && t.tick < self.tracks[slot].tick {
                slot = j;
            }
        }
        let t = &mut self.tracks[slot];
        // An authoritative body observation supersedes a sound-only pose.
        if m.generation == 0 && t.m.id == m.id && t.m.generation != 0 && age(tick, t.tick) < FRESH {
            return;
        }
        if !m.time.is_finite()
            || !m
                .size
                .into_iter()
                .chain(m.pose.velocity)
                .chain(m.angular)
                .chain(m.axes.into_iter().flatten())
                .chain(m.carrier.into_iter().flatten())
                .chain([m.fill, m.bend, m.taper])
                .all(f32::is_finite)
        {
            return;
        }
        let missing = m.size.into_iter().any(|a| a <= 0.);
        let partial = missing && m.size[0] > 0. && m.size[1] > 0. && m.size[0] > 4. * m.size[1];
        if partial {
            m.size[2] = 0.1 * m.size[1];
        } else if missing {
            m.size = [0.3; 3];
            m.axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        }
        if m.time <= 0. {
            m.time = tick as f64 / RATE as f64;
        }
        let old = t.m;
        let dt = (m.time - old.time) as f32;
        let delta = sub(m.pose.at, old.pose.at);
        let gap = age(tick, t.tick);
        if old.id != m.id
            || old.generation != m.generation
            || old.carrier.is_some() != m.carrier.is_some()
            || gap > FRESH
            || dt < 0.
            || dt > FRESH
            || (len(delta) > 8.
                && len(delta) > 2.5 * dt * len(m.pose.velocity).max(len(old.pose.velocity)) + 4.)
        {
            self.serial += 1;
            *t = Track { serial: self.serial, ..Track::default() };
        }
        if t.count > 0 && dt < 0.0001 {
            return;
        }
        let mut spin = len(cross(m.angular, m.axes[0])) * m.size[0] * 0.5;
        if t.count > 0 {
            let prev = t.history[0];
            let measured = mul(sub(m.pose.at, prev.at), 1. / (m.time - prev.time) as f32);
            if len(m.pose.velocity) < 0.1 {
                m.pose.velocity = measured;
            }
            let edge = len(sub(m.axes[0], old.axes[0])) * 0.5 * m.size[0] / dt;
            spin = spin.max(edge);
            let variation = (m.size[0] - old.size[0]).abs() / old.size[0].max(0.001);
            t.outline = (t.outline * 0.82).max(variation).max(m.bend);
        }
        // Keep the true world motion for the propagation ray. Excite the
        // local swish only with independent articulation. Subtract positions
        // sampled on the same simulation tick, never a delayed camera pose.
        let flow = match (m.carrier, old.carrier) {
            (Some(here), Some(prev)) if t.count > 0 => mul(sub(delta, sub(here, prev)), 1. / dt),
            (Some(_), _) => [0.; 3],
            _ => m.pose.velocity,
        };
        let speed = len(flow).hypot(spin);
        let fast = speed >= MIN_SPEED && !m.pose.wet;
        let rel = sub(m.pose.at, ear.pose.at);
        if fast && !t.fast {
            t.passed = false;
            if self.measure && self.logs < 200 {
                self.logs += 1;
                say!(
                    "flyby: track {} serial {} tick {tick} pos {:?} speed {:.2} spin {:.2} size {:?} surface {:?} fill {:.2} fallback {}",
                    m.id,
                    t.serial,
                    rel,
                    speed,
                    spin,
                    m.size,
                    m.substance,
                    m.fill,
                    if partial {
                        "estimated thickness"
                    } else if missing {
                        "0.30m"
                    } else if m.substance == Substance::Unknown {
                        "mid-density"
                    } else {
                        "none"
                    }
                );
            }
        }
        if fast && t.passed && dot(rel, sub(m.pose.velocity, ear.pose.velocity)) < -0.5 {
            t.passed = false;
        }
        if fast && t.count > 0 && !t.passed {
            let v = sub(mul(delta, 1. / dt), ear.pose.velocity);
            let start = sub(rel, mul(v, dt));
            if dot(start, v) < 0. && dot(rel, v) >= 0. {
                t.passed = true;
                let (time, d) = nearest(start, v, dt);
                let nearest_dir = norm(add(start, mul(v, time)));
                let side = dot(ear.right, nearest_dir);
                let height = dot(cross(ear.right, ear.forward), nearest_dir)
                    .clamp(-1., 1.)
                    .asin()
                    .to_degrees();
                if self.measure && self.logs < 240 {
                    say!(
                        "flyby: closest {} serial {} tick {} miss {:.4}m speed {:.2}m/s side {side:.4} elevation {height:.2}deg",
                        m.id,
                        t.serial,
                        tick.saturating_sub(((dt - time) * RATE) as u64),
                        d,
                        len(v)
                    );
                }
            }
        }
        let [l, _, h] = m.size;
        let section = Motion { pose: Pose { velocity: flow, ..m.pose }, ..m };
        let mut spectrum = shape::spectrum(section, speed, spin, t.outline);
        m.substance.couple(&mut spectrum);
        if fast && !t.fast && self.measure && self.logs < 200 {
            say!(
                "flyby: class {} {:?} effective D {:.5} area {:.5} tones {:?} blades {}",
                m.id,
                spectrum.kind,
                spectrum.diameter,
                spectrum.area,
                spectrum.hz,
                m.blades
            );
        }
        let mut modes = [0.; 3];
        if fast && matches!(spectrum.kind, shape::Kind::Beam | shape::Kind::Flexible) {
            let flexible = spectrum.kind == shape::Kind::Flexible;
            modes = if flexible { [0.; 3] } else { blade::modes(l, h, m.substance.properties()) };
            let shock = t.wave.advance(m, speed, tick, ear);
            if self.measure && (shock || !t.fast) && self.logs < 200 {
                say!(
                    "flyby: {} {} tick {tick} modes {:?} taper {:.2} bend {:.4} base {:.2} tip {:.2} crack {}",
                    m.id,
                    if flexible { "flex" } else { "beam" },
                    modes,
                    m.taper,
                    m.bend,
                    speed,
                    t.wave.tip,
                    t.wave.at
                );
            }
        }
        if !fast {
            t.wave.advance(m, 0., tick, ear);
        }
        // The envelope of spherical wavefronts intersects the listener
        // after geometric closest approach by d*sqrt(M^2-1)/U.
        let velocity = m.pose.velocity;
        let u = len(velocity);
        if u > world::AIR && t.wave.at == 0 && fast {
            let time = -dot(rel, velocity) / (u * u);
            let d = len(add(rel, mul(velocity, time)));
            let reach = time + d * ((u / world::AIR).powi(2) - 1.).sqrt() / u;
            if (-0.01..0.08).contains(&reach) {
                t.wave.at = tick + (reach.max(0.) * RATE) as u64;
            }
        }
        if fast || t.fast {
            t.target = synth::Target {
                serial: t.serial,
                tick,
                m,
                speed: if fast { speed } else { 0. },
                modes,
                spectrum,
                crack: t.wave.at,
                ..Default::default()
            };
        }
        t.history.rotate_right(1);
        t.history[0] = Point { at: m.pose.at, time: m.time };
        t.count = t.count.saturating_add(1);
        t.tick = tick;
        t.m = m;
        t.fast = fast;
        t.spin = spin;
    }
    pub fn moving(&self, now: u64) -> bool {
        enabled() && self.tracks.iter().any(|t| t.target.serial != 0 && age(now, t.tick) < FRESH)
    }
    pub fn publish(
        &mut self,
        now: u64,
        ear: &Listener,
        view: u64,
        scene: &world::World,
        objects: &[Obstacle],
        room: &physics::Room,
        cfg: &physics::Config,
        visual: &mut sight::Picture,
    ) {
        self.ranked.clear();
        for (i, t) in self.tracks.iter().enumerate() {
            let u = t.target;
            if u.serial == 0 || age(now, u.tick) >= FRESH {
                continue;
            }
            let delta = sub(u.m.pose.at, ear.pose.at);
            let velocity = sub(u.m.pose.velocity, ear.pose.velocity);
            let (time, d) = nearest(delta, velocity, 0.28);
            let level = u.speed.max(MIN_SPEED).powi(3) * u.spectrum.area.sqrt();
            let priority = level / (d.max(0.35) * (1. + 8. * time));
            self.ranked.push((i, priority));
        }
        self.ranked.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let quality = synth::quality(now);
        let full = self.cap.min(if quality == 0 { 32 } else { 8 });
        let cap = self.cap.min(if quality > 1 { 24 } else { 64 });
        let n = self.ranked.len();
        let counts = [full.min(n), cap.min(n).saturating_sub(full), n.saturating_sub(cap)];
        for i in 0..3 {
            self.counts[i] = self.counts[i].max(counts[i]);
        }
        let mut energy = [0.; 2];
        for (rank, &(i, _)) in self.ranked.iter().enumerate() {
            let mut u = self.tracks[i].target;
            if rank >= cap {
                let v = sub(u.m.pose.at, ear.pose.at);
                let a = dot(norm(v), ear.right).clamp(-1., 1.);
                let gain = (u.pressure() / len(v).max(0.4)).min(0.38);
                energy[0] += gain * gain * 0.5 * (1. - a);
                energy[1] += gain * gain * 0.5 * (1. + a);
                continue;
            }
            u.reduced = rank >= full;
            u.batch = now;

            // Exclude the moving body's own collision proxy on every leg.
            self.obstacles.clear();
            self.obstacles.extend(objects.iter().filter(|o| o.id != u.m.id).take(128).copied());
            let mut point = u.m.pose;
            if len(point.velocity) >= world::AIR {
                let r = sub(add(point.at, mul(point.velocity, age(now, u.tick))), ear.pose.at);
                let (n, d, _) = arrival(r, point.velocity, ear.pose.velocity).unwrap_or((
                    norm(r),
                    len(r) / world::AIR,
                    0.,
                ));
                point = Pose { at: add(ear.pose.at, mul(n, d * world::AIR)), ..Default::default() };
            }
            u.meter = CAP + i;
            live::ensure(u.meter);
            physics::trace(
                scene,
                &self.obstacles,
                room,
                ear,
                view,
                point,
                u.tick,
                1.,
                now,
                cfg,
                rank < 8,
                visual.source(sight::Origin::Air, u.meter, u.serial),
            );
            if self.tx.push(u).is_err() {
                MISSED.fetch_add(1, Relaxed);
            }
        }
        let marker = synth::Target {
            serial: u64::MAX,
            batch: now,
            tick: now,
            bed: energy.map(f32::sqrt),
            ..Default::default()
        };
        if self.tx.push(marker).is_err() {
            MISSED.fetch_add(1, Relaxed);
        }
    }
    pub fn report(&mut self, now: u64) {
        if self.measure {
            let n = self.tracks.iter().filter(|t| t.fast && age(now, t.tick) < FRESH).count();
            say!(
                "flyby: moving {n} missed {} full {} reduced {} merged {}",
                MISSED.load(Relaxed),
                self.counts[0],
                self.counts[1],
                self.counts[2]
            );
            self.counts = [0; 3];
            synth::report();
        }
    }
}
