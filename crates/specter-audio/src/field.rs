//! Source-space impulse transport. Jobs are time sliced, not depth sliced.
//! An unfinished branch stays on the queue until it escapes or decays.
use super::*;
use sight::{Origin, Sound};
use std::collections::{BTreeMap, HashMap, VecDeque};
use world::World;

pub(super) const FLOOR: f32 = 1e-5; // pressure relative to a unit impulse at 1 m
const SPHERE: usize = 192;
const BELT: usize = 128;
const BIN: f32 = 0.010;
const RADIUS: f32 = 1.25;

#[derive(Clone)]
pub(super) struct Input {
    pub s: Sound,
    pub clip: Option<Arc<Clip>>,
    pub start: f64,
    pub phase: f64,
    pub step: f32,
}
impl Input {
    fn key(&self) -> (Origin, u64) {
        (self.s.origin, self.s.id)
    }
}
struct Request {
    world: Arc<World>,
    objects: Arc<[Obstacle]>,
    inputs: Vec<Input>,
    ears: Listener,
    echo: bool,
    wave: bool,
    binaural: bool,
    epoch: usize,
    tick: u64,
}
type Replies = HashMap<(Origin, u64), Arc<Response>>;
pub(super) struct Solver {
    send: SyncSender<Request>,
    recv: Receiver<Replies>,
    answers: Replies,
    alive: bool,
}
impl Solver {
    pub fn new(measure: bool) -> Self {
        let (send, requests) = sync_channel(1);
        let (returns, recv) = sync_channel(1);
        let alive = std::thread::Builder::new()
            .name("acoustic transport".into())
            .spawn(move || worker(requests, returns, measure))
            .is_ok();
        Self { send, recv, answers: Replies::new(), alive }
    }
    pub fn available(&self) -> bool {
        self.alive
    }
    pub fn poll(&mut self) {
        if let Ok(reply) = self.recv.try_recv() {
            self.answers = reply;
        }
    }
    pub fn response(
        &self,
        origin: Origin,
        id: u64,
        pose: Pose,
        ears: &Listener,
        echo: bool,
    ) -> Option<Arc<Response>> {
        let r = self.answers.get(&(origin, id))?;
        (echo
            && r.epoch == EPOCH.load(Relaxed)
            && r.wet == pose.wet
            && r.ear.wet == ears.pose.wet
            && len(sub(r.ear.at, ears.pose.at)) < 2.
            && len(sub(r.at, pose.at)) < 2.)
            .then(|| r.clone())
    }
    pub fn submit(
        &mut self,
        world: &Arc<World>,
        objects: &[Obstacle],
        p: &sight::Picture,
        frame: &Frame,
        cfg: &physics::Config,
    ) {
        if !self.alive {
            return;
        }
        let mut inputs = Vec::with_capacity(p.sources.len());
        for &s in &p.sources {
            if s.origin == Origin::Voice {
                let Some(v) = frame.voices.iter().find(|v| v.serial == s.id) else { continue };
                inputs.push(Input {
                    s,
                    clip: Some(v.clip.clone()),
                    start: v.start + sight::correction(v.slot, v.serial),
                    phase: v.phase,
                    step: v.step,
                });
            } else {
                inputs.push(Input { s, clip: None, start: 0., phase: 0., step: 1. });
            }
        }
        let q = Request {
            world: world.clone(),
            objects: Arc::from(objects),
            inputs,
            ears: p.ear,
            echo: cfg.echo,
            wave: cfg.wave,
            binaural: cfg.ears,
            epoch: EPOCH.load(Acquire),
            tick: frame.tick,
        };
        if let Err(std::sync::mpsc::TrySendError::Disconnected(_)) = self.send.try_send(q) {
            self.alive = false;
            say!("audio: field worker unavailable, retaining primary response");
        }
    }
}

// Split once per distinct sample, never per reflection in the callback.
// The same crossover samples supply both the delay lines and grid energy.
pub(super) struct Signal {
    bands: Vec<V>,
    right: Option<Vec<V>>,
}
impl Signal {
    fn new(c: &Clip) -> Self {
        let poles = tail::filters(c.rate);
        let split = |samples: &[f32]| {
            let (mut a, mut b) = (0., 0.);
            samples
                .iter()
                .map(|&x| {
                    a += poles[0] * (x - a);
                    b += poles[1] * (x - b);
                    [a, b - a, x - b]
                })
                .collect::<Vec<_>>()
        };
        let bands = split(&c.samples);
        let right = c.right.as_ref().map(|r| split(r));
        Self { bands, right }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Segment {
    pub at: V,
    pub dir: V,
    pub length: f32,
    pub prefix: f32,
    pub pressure: V,
    pub speed: f32,
    pub solid: f32,
    pub order: u32,
    pub initial: V,
    // Signed lateral separation per launch radian and its derivative.
    spread: [f32; 2],
}
impl Segment {
    // Unfold the path along its launch direction. In this coordinate
    // system the source's radial velocity changes travel time on every leg.
    pub fn seconds(&self, length: f32, velocity: V) -> f32 {
        length / (self.speed - dot(velocity, self.initial)).max(1.)
    }
    pub fn pressure_at(self, x: f32) -> V {
        times(self.pressure, physics::spreading_loss(x))
    }
    // A planar image spreads in two axes. A curved vertical wall leaves
    // vertical spreading intact but can compress the horizontal ray tube.
    // Integrate over at least the receiver footprint, even at a caustic.
    pub fn density(&self, x: f32, area: f32) -> f32 {
        let r = (self.prefix + x).max(1.);
        if self.spread == [0.; 2] {
            return (self.solid / area).min(r.powi(-2));
        }
        let aperture = area.sqrt();
        let width = self.width(x) * (std::f32::consts::TAU / BELT as f32);
        let height = r * self.solid * (BELT as f32 / std::f32::consts::TAU);
        self.solid / (aperture.max(width) * aperture.max(height))
    }
    fn width(&self, x: f32) -> f32 {
        (self.spread[0] + x * self.spread[1]).abs()
    }
    fn reflect(&mut self, n: V, curvature: f32) {
        // Paraxial reflection. In a transverse frame carried through the
        // mirror, J travels linearly and J' changes by -2 kappa J / cos(i).
        if curvature != 0. || self.spread != [0.; 2] {
            let [j, rate] = self.spread;
            let (j, rate) = if self.spread == [0.; 2] {
                (self.prefix, 1.)
            } else {
                (j + self.length * rate, rate)
            };
            let next = rate - 2. * curvature * j / dot(n, self.dir).abs().max(0.001);
            self.spread = if next.is_finite() && j.is_finite() { [j, next] } else { [0.; 2] };
        }
        self.dir = norm(sub(self.dir, mul(n, 2. * dot(self.dir, n))));
    }
    fn gather(&self, p: V) -> Option<(f32, V)> {
        let v = sub(p, self.at);
        let x = dot(v, self.dir);
        if x < 0. || x > self.length {
            return None;
        }
        let miss2 = (dot(v, v) - x * x).max(0.);
        let u = miss2 / (RADIUS * RADIUS);
        if u >= 1. {
            return None;
        }
        let gain = self.pressure_at(x);
        let k = self.density(x, 0.5 * std::f32::consts::PI * RADIUS * RADIUS);
        Some((self.prefix + x, mul(times(gain, gain), k * (1. - u))))
    }
}
#[derive(Clone, Copy)]
struct Branch {
    leg: Segment,
    outside: bool,
    fan: bool,
}
pub(super) type Paths = Vec<Arc<[Segment]>>;
struct Transport {
    at: V,
    wet: bool,
    objects: Arc<[Obstacle]>,
    queue: VecDeque<Branch>,
    paths: Paths,
    max_order: u32,
    rays: usize,
    echo: bool,
    serial: u64,
}
impl Transport {
    fn new(s: &Sound, q: &Request, serial: u64) -> Self {
        let mut queue = VecDeque::with_capacity(SPHERE + BELT + 2);
        let mut push = |dir: V, weight: f32| {
            queue.push_back(Branch {
                outside: false,
                fan: dir[2] == 0.,
                leg: Segment {
                    spread: [0.; 2],
                    at: s.pose.at,
                    dir,
                    length: 0.,
                    prefix: 0.,
                    pressure: [1.; 3],
                    speed: s.wave_speed.max(1.),
                    solid: 4. * std::f32::consts::PI * weight,
                    order: 0,
                    initial: dir,
                },
            });
        };
        // Stratify the sphere. Give the grazing belt extra angular resolution
        // without assigning a full sphere of energy to that belt.
        let belt = 0.025;
        for i in 0..SPHERE {
            let z = (i as f32 + 0.5) * 2. / SPHERE as f32 - 1.;
            let z = belt * z.signum() + (1. - belt) * z;
            let (y, x) = (i as f32 * 2.3999631).sin_cos();
            let r = (1. - z * z).sqrt();
            push([x * r, y * r, z], (1. - belt) / SPHERE as f32);
        }
        for i in 0..BELT {
            let (y, x) = (i as f32 * std::f32::consts::TAU / BELT as f32).sin_cos();
            push([x, y, 0.], belt / BELT as f32);
        }
        let objects = q
            .objects
            .iter()
            .filter(|o| !o.contains(s.pose.at) && !o.contains(q.ears.pose.at))
            .copied()
            .collect::<Vec<_>>()
            .into();
        Self {
            at: s.pose.at,
            wet: s.pose.wet,
            objects,
            queue,
            paths: Vec::new(),
            max_order: 0,
            rays: 0,
            echo: q.echo,
            serial,
        }
    }
    fn advance(&mut self, w: &World, walls: &mut world::Profiles) -> usize {
        let mut batch = Vec::with_capacity(256);
        for _ in 0..256 {
            let Some(Branch { mut leg, outside, mut fan }) = self.queue.pop_front() else {
                break;
            };
            let (hits, outside) =
                w.cast_from(&self.objects, leg.at, leg.dir, f32::INFINITY, true, outside);
            leg.length = if hits.n == 0 { f32::INFINITY } else { hits.list[0].d };
            batch.push(leg);
            self.max_order = self.max_order.max(leg.order);
            if hits.n == 0 || !self.echo {
                continue;
            }
            let h = hits.list[0];
            let loss = h.surface.properties().absorption.map(|v| (1. - v).sqrt());
            leg.pressure = times(leg.pressure_at(leg.length), loss);
            leg.prefix += leg.length;
            if leg.pressure.iter().all(|v| *v <= FLOOR * leg.prefix.max(1.)) {
                continue;
            }
            leg.at = add(leg.at, mul(leg.dir, h.d));
            // One energy-preserving Monte Carlo direction per surface event.
            // Approximate scattering probability with the material loss
            // coefficient where the map has no measured angular scattering.
            let mut rng = leg.initial[0].to_bits()
                ^ leg.initial[1].to_bits().rotate_left(11)
                ^ leg.initial[2].to_bits().rotate_left(19)
                ^ leg.order.wrapping_mul(0x9e3779b9);
            let mut uniform = || {
                rng = rng.wrapping_add(0x9e3779b9);
                let mut x = rng;
                x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
                x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
                ((x ^ (x >> 16)) >> 8) as f32 / (1u32 << 24) as f32
            };
            let n = if dot(h.n, leg.dir) > 0. { mul(h.n, -1.) } else { h.n };
            if uniform() < h.surface.properties().loss {
                fan = false;
                leg.spread = [0.; 2];
                let u = uniform();
                let (s, c) = (std::f32::consts::TAU * uniform()).sin_cos();
                let a = norm(cross(n, if n[2].abs() < 0.9 { [0., 0., 1.] } else { [1., 0., 0.] }));
                let tangent = add(mul(a, c), mul(cross(n, a), s));
                leg.dir = add(mul(n, (1. - u).sqrt()), mul(tangent, u.sqrt()));
            } else {
                fan &= n[2].abs() < 1e-5 && !outside;
                if !fan {
                    leg.spread = [0.; 2];
                }
                let (normal, curvature) = if fan && dot(n, leg.dir) < -0.1 {
                    walls.sample(w, h, n, leg.at).unwrap_or((n, 0.))
                } else {
                    (n, 0.)
                };
                leg.reflect(normal, curvature);
            }
            leg.order += 1;
            self.queue.push_back(Branch { leg, outside, fan });
        }
        let count = batch.len();
        if count > 0 {
            self.rays += count;
            self.paths.push(batch.into());
        }
        count
    }
}

#[derive(Default)]
struct Bin {
    sum: V,
    dir: V,
    delay: f32,
    order: u32,
    best: f32,
    weight: f32,
    count: u32,
}
struct Tap {
    delay: f32,
    ear: [V; 2],
    itd: f32,
}
pub(super) struct Response {
    signal: Option<Arc<Signal>>,
    taps: Vec<Tap>,
    pub duration: f32,
    pub complete: bool,
    at: V,
    wet: bool,
    ear: Pose,
    epoch: usize,
    right: V,
    emission: f32,
    binaural: bool,
}
impl Response {
    // All non-file sources use these same gathered taps. Split the weighted
    // sum once, using linearity to move the crossovers outside the tap loop.
    pub fn live(&self, pcm: &live::Read<'_>, tick: u64, work: &mut [[V; 2]]) {
        let floor = tick.saturating_sub(pcm.last + 32) as f32;
        let begin = self.taps.partition_point(|t| t.delay < floor);
        for t in &self.taps[begin..] {
            let read = tick as i64 - t.delay as i64;
            if read + work.len() as i64 + 32 < pcm.first as i64 {
                break;
            }
            if read - 32 >= pcm.last as i64 {
                continue;
            }
            for e in 0..2 {
                let d = t.delay - (e as f32 - 0.5) * t.itd;
                let start = tick as i64 - d.ceil() as i64;
                let f = d.ceil() - d;
                let mut a = pcm.at(start)[e];
                for (j, p) in work.iter_mut().enumerate() {
                    let b = pcm.at(start + j as i64 + 1)[e];
                    p[e] = add(p[e], mul(t.ear[e], a + (b - a) * f));
                    a = b;
                }
            }
        }
    }
    pub fn mix(&self, out: &mut [[f32; 2]], tick: u64, v: &mix::Voice, late: f64) {
        let Some(signal) = &self.signal else {
            return;
        };
        let now = tick as f64 - v.start - late;
        let n = signal.bands.len();
        let phase = v.phase;
        let step = v.step as f64;
        let repeat = v.clip.repeat;
        // Taps are ordered. Skip complete impulse responses in logarithmic time.
        let first = if repeat.is_none() {
            self.taps.partition_point(|t| (now - t.delay as f64 - 32.) * step + phase >= n as f64)
        } else {
            0
        };
        for t in &self.taps[first..] {
            if (now + out.len() as f64 + 32. - t.delay as f64) * step + phase < 0. {
                break;
            }
            for e in 0..2 {
                let pcm = if e == 1 {
                    signal.right.as_ref().unwrap_or(&signal.bands)
                } else {
                    &signal.bands
                };
                let start = (now - t.delay as f64 + (e as f64 - 0.5) * t.itd as f64) * step + phase;
                if repeat.is_none() && start >= n as f64 {
                    continue;
                }
                let mut x = if let Some(k) = repeat
                    && start >= n as f64
                {
                    k as f64 + (start - k as f64) % (n - k) as f64
                } else {
                    start
                } as f32;
                // Most taps cover a contiguous region of PCM. Use a fixed
                // point cursor and one bounds check per block on that path.
                if x >= 0. && x + (out.len() as f32) * v.step < (n - 2) as f32 {
                    const ONE: u64 = 1 << 24;
                    let mut p = (x * ONE as f32) as u64;
                    let step = (v.step * ONE as f32) as u64;
                    for sample in &mut *out {
                        let i = (p >> 24) as usize;
                        let f = (p & (ONE - 1)) as f32 / ONE as f32;
                        let a = pcm[i];
                        sample[e] += dot(t.ear[e], add(a, mul(sub(pcm[i + 1], a), f)));
                        p += step;
                    }
                    continue;
                }
                for sample in &mut *out {
                    if x >= n as f32 {
                        let Some(k) = repeat else {
                            break;
                        };
                        x = k as f32 + (x - k as f32) % (n - k) as f32;
                    }
                    if x >= 0. {
                        let i = x as usize;
                        let a = pcm[i];
                        let b =
                            if i + 1 < n { pcm[i + 1] } else { repeat.map_or([0.; 3], |k| pcm[k]) };
                        sample[e] += dot(t.ear[e], add(a, mul(sub(b, a), x - i as f32)));
                    }
                    x += v.step;
                }
            }
        }
    }
}
struct State {
    field: Transport,
    signal: Option<Arc<Signal>>,
    response: Option<Arc<Response>>,
    // Key zero keeps the ordinary late field on its inexpensive time grid.
    // Converging bundles have independent, onset-relative delay clusters.
    bins: BTreeMap<(u32, u32), Bin>,
    processed: usize,
    reported: bool,
}
impl State {
    fn listen(&mut self, q: &Request, input: &Input, measure: bool) -> Option<Arc<Response>> {
        let signal = &self.signal;
        let s = &input.s;
        let t = &self.field;
        let done = t.queue.is_empty();
        let ear = q.ears.pose;
        if self
            .response
            .as_ref()
            .is_some_and(|r| r.ear.wet != ear.wet || len(sub(r.ear.at, ear.at)) > 0.20)
        {
            self.bins.clear();
            self.processed = 0;
        }
        let fresh = self.processed != t.paths.len() || self.response.is_none();
        if !fresh
            && self.response.as_ref().is_some_and(|r| {
                r.complete == done
                    && r.right == q.ears.right
                    && r.emission == s.emission
                    && r.binaural == q.binaural
            })
        {
            return self.response.clone();
        }
        for seg in t.paths[self.processed..].iter().flat_map(|b| b.iter()) {
            if seg.order == 0 || seg.speed != if ear.wet { world::WATER } else { world::AIR } {
                continue;
            }
            let Some((length, energy)) = seg.gather(ear.at) else {
                continue;
            };
            let delay = seg.seconds(length, s.pose.velocity);
            let focused = seg.spread != [0.; 2] && seg.width(length - seg.prefix) < length * 0.5;
            // Keep the existing planar image. On curved walls many different
            // directions can have the same delay. Reject only the angular
            // cell already represented by that image.
            if seg.order == 1
                && s.paths[..s.count].iter().any(|r| {
                    r.kind == sight::Kind::Reflection
                        && (r.delay - delay).abs() < 0.0025
                        && (!focused
                            || dot(norm(sub(ear.at, r.via)), seg.dir)
                                >= (std::f32::consts::PI / BELT as f32).cos())
                })
            {
                continue;
            }
            let key = if focused {
                // A moving anchor would allow a chain of neighbouring
                // arrivals to merge an entire tail. Keep the first sample
                // fixed and cluster only within 0.25 ms of that anchor.
                let at = (delay * RATE).round() as u32;
                let half = (RATE * 0.00025) as u32;
                let range =
                    (seg.order, at.saturating_sub(half))..=(seg.order, at.saturating_add(half));
                self.bins.range(range).next().map_or((seg.order, at), |(&k, _)| k)
            } else {
                (0, (delay / BIN).round() as u32)
            };
            let bin = self.bins.entry(key).or_default();
            let w = energy.iter().sum::<f32>();
            bin.count += 1;
            bin.sum = add(bin.sum, energy);
            bin.dir = sub(bin.dir, mul(seg.dir, w));
            if focused && w > 0. {
                bin.weight += w;
                bin.delay += (delay - bin.delay) * (w / bin.weight);
                bin.order = seg.order;
            } else if w > bin.best {
                bin.best = w;
                bin.delay = delay;
                bin.order = seg.order;
            }
        }
        self.processed = t.paths.len();
        let mut taps = Vec::with_capacity(self.bins.len());
        let mut duration = 0f32;
        let first = measure && done && !self.reported;
        if first {
            self.reported = true;
            say!(
                "field: id={} tick={} start={} pos={:?} ear={:?} speed={} direct_ms={:.4} gain={:?} legs={} max_order={} returns={} frame={} repeat={:?} origin={:?}",
                s.id,
                q.tick,
                input.start,
                s.pose.at,
                ear.at,
                s.wave_speed,
                s.paths[0].delay * 1000.,
                s.paths[0].gain,
                t.rays,
                t.max_order,
                self.bins.len(),
                signal.as_ref().map_or(0, |v| v.bands.len()),
                input.clip.as_ref().and_then(|c| c.repeat),
                s.origin
            );
        }
        let detail = first && std::env::var_os("SPECTER_FIELD_LOG").is_some();
        let mut trace = String::new();
        for b in self.bins.values() {
            let side = dot(mul(b.dir, len(b.dir).max(f32::MIN_POSITIVE).recip()), q.ears.right);
            let band = mul(b.sum.map(f32::sqrt), s.emission);
            let (itd, g) = mix::head(side, q.binaural, s.wave_speed, RATE, band);
            let delay = b.delay * RATE;
            duration = duration.max(delay + itd.abs());
            taps.push(Tap { delay, ear: g, itd });
            if detail {
                use std::fmt::Write as _;
                let _ = writeln!(
                    &mut trace,
                    "return: id={} ms={:.4} order={} pressure={:?} db={:.2} rays={} converging={}",
                    s.id,
                    1000. * b.delay,
                    b.order,
                    band,
                    20. * (len(band) / 3f32.sqrt()).log10(),
                    b.count,
                    b.weight > 0.
                );
            }
        }
        if self.bins.last_key_value().is_some_and(|(key, _)| key.0 != 0) {
            taps.sort_unstable_by(|a, b| a.delay.total_cmp(&b.delay));
        }
        if !trace.is_empty() {
            say!("{}", trace);
        }
        let response = Arc::new(Response {
            signal: signal.clone(),
            taps,
            duration,
            complete: done,
            at: t.at,
            wet: t.wet,
            ear,
            epoch: q.epoch,
            right: q.ears.right,
            emission: s.emission,
            binaural: q.binaural,
        });
        self.response = Some(response.clone());
        Some(response)
    }
}

fn worker(rx: Receiver<Request>, tx: SyncSender<Replies>, measure: bool) {
    let grid = volume::start(measure);
    let mut states = HashMap::<(Origin, u64), State>::new();
    let mut scene = 0;
    let mut walls = world::Profiles::default();
    let mut cursor = 0;
    let mut next = 0;
    let mut last = Instant::now();
    let (mut count, mut total, mut high, mut traced) = (0u64, 0u64, 0u64, 0usize);
    let mut prev = None;
    while let Ok(q) = rx.recv() {
        let start = Instant::now();
        let key = Arc::as_ptr(&q.world) as usize;
        if scene != key {
            states.clear();
            walls.clear();
            scene = key;
        }
        if measure && !q.ears.paused && prev.is_none_or(|x: V| len(sub(x, q.ears.pose.at)) > 3.) {
            prev = Some(q.ears.pose.at);
            let (sky, far) =
                q.world.cast_from(&[], q.ears.pose.at, [0., 0., 1.], f32::INFINITY, true, false);
            say!(
                "field: upward tick={} ear={:?} wet={} portal={} first={:?}",
                q.tick,
                q.ears.pose.at,
                q.ears.pose.wet,
                far,
                (sky.n != 0).then(|| (sky.list[0].d, sky.list[0].surface))
            );
        }
        states.retain(|k, _| q.inputs.iter().any(|i| i.key() == *k));
        for input in &q.inputs {
            let s = &input.s;
            if states.get(&input.key()).is_some_and(|e| {
                e.field.wet == s.pose.wet
                    && e.field.echo == q.echo
                    && len(sub(e.field.at, s.pose.at)) < 0.45
            }) {
                continue;
            }
            let signal = input.clip.as_ref().map(|c| {
                q.inputs
                    .iter()
                    .filter(|i| i.clip.as_ref().is_some_and(|x| Arc::ptr_eq(c, x)))
                    .find_map(|i| states.get(&i.key())?.signal.clone())
                    .unwrap_or_else(|| Arc::new(Signal::new(c)))
            });
            next += 1;
            let field = Transport::new(s, &q, next);
            states.insert(
                input.key(),
                State {
                    field,
                    signal,
                    response: None,
                    bins: BTreeMap::new(),
                    processed: 0,
                    reported: false,
                },
            );
        }
        // Fair round robin. Bound wall time per request, never truncate a ray.
        let mut idle = 0;
        while idle < q.inputs.len() {
            cursor = (cursor + 1) % q.inputs.len();
            let t = &mut states.get_mut(&q.inputs[cursor].key()).unwrap().field;
            if t.queue.is_empty() {
                idle += 1;
                continue;
            }
            idle = 0;
            traced += t.advance(&q.world, &mut walls);
            if start.elapsed() >= Duration::from_micros(4500) {
                break;
            }
        }
        let mut replies = Replies::new();
        let mut fields = Vec::new();
        for input in &q.inputs {
            let e = states.get_mut(&input.key()).unwrap();
            if let Some(r) = e.listen(&q, input, measure) {
                replies.insert(input.key(), r);
            }
            if sight::enabled() {
                fields.push(volume::Emitter {
                    input: input.clone(),
                    paths: e.field.paths.clone(),
                    objects: e.field.objects.clone(),
                    serial: e.field.serial,
                });
            }
        }
        let _ = tx.try_send(replies);
        if sight::enabled() {
            let _ = grid.try_send(volume::Job {
                world: q.world,
                ear: q.ears,
                emitters: fields,
                epoch: q.epoch,
                wave: q.wave,
            });
        }
        let us = start.elapsed().as_micros() as u64;
        total += us;
        high = high.max(us);
        count += 1;
        if last.elapsed().as_secs_f32() >= 2. {
            if measure {
                say!(
                    "field: transport updates={} seconds={:.3} us={} peak={} legs={} sources={} pending={}",
                    count,
                    last.elapsed().as_secs_f32(),
                    total / count,
                    high,
                    traced,
                    states.len(),
                    states.values().map(|e| e.field.queue.len()).sum::<usize>()
                );
            }
            last = Instant::now();
            count = 0;
            total = 0;
            high = 0;
            traced = 0;
        }
    }
}
