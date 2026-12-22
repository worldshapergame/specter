//! A sampled energy field, independent of presentation and camera direction.
//! Camera and emitter patches refine the permanent multiscale domain.
//! The ray bank is in world metres. Cells integrate path length per volume.
use super::*;
pub use crate::spectrum::LAYERS;
use field::{Input, Paths};
use spectrum::Energy;
use std::collections::HashMap;
use std::sync::Mutex;
use world::World;

pub const XY: usize = 21;
pub const Z: usize = 11;
pub const GRID: usize = XY * XY * Z;
pub const EAR_CELL: usize = GRID / 2 + 4 * XY * XY;
pub const MAX_GRIDS: usize = 7;
pub const FLOWS: usize = 2;
pub const SIZE: usize = GRID * MAX_GRIDS;
pub struct Volume {
    pub data: Vec<[f32; 4]>,
    pub grids: Vec<[f32; 4]>,
    pub directions: bool,
    pub units: f32,
    pub tick: u64,
    pub epoch: usize,
    pub at: Instant,
    pub ear: V,
    pub ear_power: [f32; spectrum::BINS],
    sources: Vec<(sight::Origin, usize, u64, f32)>,
    pub active: bool,
}
// The receiver is an exact probe. Sample its already mixed, queued PCM
// at display time even if a large spatial update has not finished yet.
pub struct ReceiverSample {
    pub tick: u64,
    pub layers: [[f32; 4]; LAYERS],
    pub power: [f32; spectrum::BINS],
}
impl Volume {
    pub fn receiver(&self, goal: u64) -> ReceiverSample {
        let tick = goal.min(written().saturating_sub(1));
        let mut energy =
            live::read(sight::EAR, 0).map(|p| p.energy(tick as i64)).unwrap_or_default();
        for &(kind, slot, id, gain) in &self.sources {
            if kind == sight::Origin::Render
                && let Some(s) = live::read(slot, id)
            {
                energy.add(&s.energy(tick as i64), [gain * gain; 3]);
            }
        }
        ReceiverSample { tick, layers: energy.project(), power: energy.0 }
    }
    pub fn onsets(&self, tick: u64) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.sources.iter().filter_map(move |&(kind, slot, id, _)| {
            if kind != sight::Origin::Voice {
                return None;
            }
            Some((id, sight::observed(slot, id, tick)?))
        })
    }
}
// Two time domains, both expressed in spatial output samples. The endpoint
// reports what has played. The presenter supplies the next scan-out forecast.
static OFFSET: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MAX);
static NEXT: AtomicU64 = AtomicU64::new(0);
static PERIOD: AtomicU64 = AtomicU64::new(0);
static PAINT: AtomicU64 = AtomicU64::new(0);
// Only swap or clone four pointers while locked. In particular, never
// deallocate a multi-megabyte tile or skip a frame while publishing one.
static LATEST: Mutex<[Option<Arc<Volume>>; 4]> = Mutex::new([const { None }; 4]);
pub(super) fn anchor(wall: i64, played: u64) {
    OFFSET.store(wall - played as i64, Release);
}
pub fn clock() -> u64 {
    let Some(s) = STATS.get() else {
        return 0;
    };
    s.wall().saturating_sub(OFFSET.load(Acquire)).max(0) as u64
}
pub fn written() -> u64 {
    STATS.get().map_or(0, |s| s.now.load(Acquire))
}
pub fn forecast(target: u64, period: u64, paint: u64) {
    PERIOD.store(period, Relaxed);
    PAINT.store(paint, Relaxed);
    NEXT.store(target, Release);
}
fn target(now: u64, work: u64) -> u64 {
    let t = NEXT.load(Acquire);
    let p = PERIOD.load(Relaxed);
    let paint = PAINT.load(Relaxed);
    if p == 0 || t.abs_diff(now) > p * 3 {
        return now;
    }
    // Assets can be evaluated at the predicted interval centre even when
    // the endpoint hasn't written that interval yet. If this solve will
    // miss that paint deadline, move to the next reachable presentation.
    // Allow half an update of slack for scheduling jitter.
    let finish = now.saturating_add(work.min(p * 2));
    let late = finish.saturating_sub(paint);
    t + ((late + p / 4) / p) * p
}
pub fn latest(goal: u64) -> Option<Arc<Volume>> {
    let epoch = EPOCH.load(Acquire);
    LATEST
        .lock()
        .ok()?
        .iter()
        .rev()
        .flatten()
        .filter(|v| v.epoch == epoch)
        .min_by_key(|v| v.tick.abs_diff(goal))
        .cloned()
}
pub(super) fn clear() {
    NEXT.store(0, Release);
    let retired = LATEST.lock().map(|mut g| std::mem::take(&mut *g));
    drop(retired);
}
pub(super) struct Job {
    pub world: Arc<World>,
    pub ear: Listener,
    pub emitters: Vec<Emitter>,
    pub epoch: usize,
    pub wave: bool,
}
pub(super) struct Emitter {
    pub input: Input,
    pub paths: Paths,
    pub objects: Arc<[Obstacle]>,
    pub serial: u64,
}
impl Emitter {
    fn energy(&self, bank: &mut Bank, tick: u64, seconds: f32) -> Incident {
        let i = &self.input;
        let time = tick as f64 - (seconds * RATE) as f64;
        if time < 0. {
            return Incident::default();
        }
        if let Some(c) = &i.clip {
            let x = (time - i.start) * i.step as f64 + i.phase;
            if x < 0. {
                return Incident::default();
            }
            let rate = i.step * RATE;
            let hop = (rate * 0.0025).round().max(1.) as usize;
            let n = c.samples.len();
            let wrap =
                |x: usize| if x < n { Some(x) } else { c.repeat.map(|a| a + (x - a) % (n - a)) };
            let Some(k) = wrap(x as usize) else {
                return Incident::default();
            };
            let mid = k / hop * hop + hop / 2;
            *bank.entry(mid).or_insert_with(|| {
                Incident::new(Energy::analyze(
                    |j| {
                        let Some(idx) = mid.checked_add_signed(j).and_then(wrap) else {
                            return [0.; 2];
                        };
                        let l = c.samples[idx];
                        [l, c.right.as_ref().map_or(l, |v| v[idx])]
                    },
                    rate,
                ))
            })
        } else {
            let Some(r) = live::read(i.s.meter, i.s.id) else {
                return Incident::default();
            };
            let t = time as u64;
            if t < r.first || t >= r.last {
                return Incident::default();
            }
            let mid = (t / spectrum::HOP * spectrum::HOP + spectrum::HOP / 2).min(r.end - 1);
            *bank.entry(mid as usize).or_insert_with(|| Incident::new(r.energy(mid as i64)))
        }
    }
}
// Keep the spectrum and its material weights together in the emission
// cache. Most probes reuse both. A non-unit Doppler shift changes both.
#[derive(Clone, Copy, Default)]
struct Incident {
    power: Energy,
    bands: V,
}
impl Incident {
    fn new(power: Energy) -> Self {
        Self { bands: power.material_power(), power }
    }
    fn shifted(self, doppler: f32) -> Self {
        if (doppler - 1.).abs() < 0.0001 { self } else { Self::new(self.power.shift(doppler)) }
    }
}
type Bank = HashMap<usize, Incident>;

// First angular moment (energy times travel direction), in world coordinates.
// Keep the post-bounce field separate so the returning front at a reflector
// doesn't disappear under the opposite incident front.
#[derive(Default, Clone, Copy)]
struct Flow {
    vector: V,
    power: f32,
}
impl Flow {
    fn offer(&mut self, direction: V, power: f32) {
        self.vector = add(self.vector, mul(direction, power));
        self.power += power;
    }
    fn word(self) -> [f32; 4] {
        let [x, y, z] = self.vector;
        [x, y, z, self.power]
    }
}
#[derive(Default, Clone, Copy)]
struct Link {
    delay: f32,
    gain: V,
    edge: f32,
    bend: V,
    travel: V,
    edge_travel: V,
    doppler: f32,
}
#[derive(Default)]
struct Cache {
    spectra: Bank,
    tiles: Vec<Tile>,
    step: f32,
}
#[derive(Default)]
struct Tile {
    returns: Impulses,
    cooked: usize,
    links: Vec<(usize, Link)>,
    grid: [f32; 4],
}
fn origin(g: [f32; 4]) -> V {
    [g[0], g[1], g[2]]
}
fn point(i: usize, g: [f32; 4]) -> V {
    add(origin(g), mul([(i % XY) as f32, (i / XY % XY) as f32, (i / (XY * XY)) as f32], g[3]))
}
fn grid(p: V, step: f32) -> [f32; 4] {
    let c = p.map(|x| (x / step).round());
    [(c[0] - 10.) * step, (c[1] - 10.) * step, (c[2] - 5.) * step, step]
}
fn connect(w: &World, e: &Emitter, p: V, wave: bool) -> Link {
    let s = &e.input.s;
    let v = sub(s.pose.at, p);
    let mut wet = s.pose.wet;
    if w.water() {
        let hits = w.cast(&e.objects, p, norm(v), len(v), false);
        for h in &hits.list[..hits.n] {
            if h.surface == Surface::Water {
                wet = !wet;
            }
        }
    }
    let d =
        physics::direct(w, &e.objects, Pose { at: p, wet, ..Default::default() }, s.pose, 1., None);
    let mut link = Link {
        // flight() points from the receiver to the retarded emitter.
        travel: mul(d.n, -1.),
        doppler: (1. - d.slope).clamp(0.125, 8.),
        delay: d.seconds,
        gain: times(d.bands, d.bands),
        ..Default::default()
    };
    if wave
        && !wet
        && !s.pose.wet
        && d.loss[1] < 0.8
        && d.d > 0.1
        && let Some((toward_edge, length, _, _)) =
            physics::bend(w, &e.objects, p, s.pose.at, d.n, d.d)
    {
        let excess = (length - d.d).max(0.);
        link.edge_travel = mul(toward_edge, -1.);
        link.edge = length / world::AIR;
        link.bend = physics::BANDS
            .map(|f| 1. / ((3. + 40. * excess * f / world::AIR) * length.max(1.).powi(2)));
    }
    link
}
// Track-length estimator. Clip before stepping so a ray to infinity is a
// finite piece of work. No surface can bounce after an escape.
type Impulses = std::collections::BTreeMap<u32, Arrivals>;

// All rays with the same emitter, delay bin and receiver read the same
// source spectrum. Sum their three linear energy transfers once, including
// non-adjacent visits scattered throughout a long reflection sequence.
#[derive(Default)]
struct Arrivals {
    taps: Vec<(u32, V)>,
    moments: Vec<[V; 3]>,
    dirty: bool,
}
impl Arrivals {
    fn deposit<const LINES: bool>(&mut self, cell: u32, transfer: V, direction: V) {
        self.taps.push((cell, transfer));
        if LINES {
            self.moments.push(transfer.map(|gain| mul(direction, gain)));
        }
        self.dirty = true;
    }
    fn combine<const LINES: bool>(&mut self, slots: &mut [usize]) {
        if self.dirty {
            let mut used = 0;
            for k in 0..self.taps.len() {
                let (cell, energy) = self.taps[k];
                let idx = &mut slots[cell as usize];
                // An entry from an earlier row is valid only when both the
                // row prefix and the cell match. No per-delay table clear.
                if *idx < used && self.taps[*idx].0 == cell {
                    let sum = &mut self.taps[*idx].1;
                    *sum = add(*sum, energy);
                    if LINES {
                        let m = self.moments[k];
                        for (a, b) in self.moments[*idx].iter_mut().zip(m) {
                            *a = add(*a, b);
                        }
                    }
                } else {
                    self.taps[used] = (cell, energy);
                    if LINES {
                        self.moments[used] = self.moments[k];
                    }
                    *idx = used;
                    used += 1;
                }
            }
            self.taps.truncate(used);
            self.moments.truncate(used);
            self.dirty = false;
        }
    }
}
fn bake<const LINES: bool>(
    impulses: &mut Impulses,
    g: [f32; 4],
    leg: &field::Segment,
    velocity: V,
) {
    let h = g[3];
    let rel = sub(leg.at, origin(g));
    let Some((a, dx, n)) = clip(leg, h, rel) else {
        return;
    };
    for i in 0..n {
        let x = a + (i as f32 + 0.5) * dx;
        let u = mul(add(rel, mul(leg.dir, x)), 1. / h);
        let ix = (u[0].round() as usize).min(XY - 1);
        let iy = (u[1].round() as usize).min(XY - 1);
        let iz = (u[2].round() as usize).min(Z - 1);
        let cell = (ix + XY * (iy + XY * iz)) as u32;
        let gain = leg.pressure_at(x);
        let transfer = mul(times(gain, gain), dx / h * leg.density(x, h * h));
        let delay = (400. * leg.seconds(leg.prefix + x, velocity)).round() as u32;
        // initial is the launch direction for source motion. dir is
        // the actual travel direction on this side of the last surface.
        impulses.entry(delay).or_default().deposit::<LINES>(cell, transfer, leg.dir);
    }
}
fn clip(leg: &field::Segment, h: f32, rel: V) -> Option<(f32, f32, usize)> {
    let (mut a, mut b) = (0f32, leg.length);
    for j in 0..3 {
        let inv =
            if leg.dir[j].abs() < 1e-10 { 1e10f32.copysign(leg.dir[j]) } else { 1. / leg.dir[j] };
        let lo = -rel[j] * inv;
        let hi = ((if j == 2 { Z } else { XY }) as f32 * h - h - rel[j]) * inv;
        a = a.max(lo.min(hi));
        b = b.min(lo.max(hi));
    }
    if b <= a {
        return None;
    }
    let n = ((b - a) * 1.5 / h).ceil().max(1.) as usize;
    let dx = (b - a) / n as f32;
    Some((a, dx, n))
}
fn integrate<const LINES: bool>(
    bank: &mut Bank,
    exact: &[bool],
    dst: &mut [Energy],
    flow: &mut [Flow],
    g: [f32; 4],
    leg: &field::Segment,
    e: &Emitter,
    tick: u64,
) {
    let h = g[3];
    let rel = sub(leg.at, origin(g));
    let Some((a, dx, n)) = clip(leg, h, rel) else {
        return;
    };
    let weight = dx * leg.solid / (h * h * h) * e.input.s.emission.powi(2);
    for i in 0..n {
        let x = a + (i as f32 + 0.5) * dx;
        let incident = e.energy(bank, tick, leg.seconds(leg.prefix + x, e.input.s.pose.velocity));
        if incident.power.sum() == 0. {
            continue;
        }
        let gain = leg.pressure_at(x);
        let value = mul(times(gain, gain), weight);
        let u = mul(add(rel, mul(leg.dir, x)), 1. / h);
        let ix = (u[0] as usize).min(XY - 2);
        let iy = (u[1] as usize).min(XY - 2);
        let iz = (u[2] as usize).min(Z - 2);
        let ix0 = ix + XY * (iy + XY * iz);
        let [fx, fy, fz] = sub(u, [ix as f32, iy as f32, iz as f32]).map(|v| v.clamp(0., 1.));
        for (k, z) in [(0, 1. - fz), (XY * XY, fz)] {
            for (j, y) in [(0, 1. - fy), (XY, fy)] {
                for (i, x) in [(0, 1. - fx), (1, fx)] {
                    let cell = ix0 + k + j + i;
                    if !exact[cell] {
                        let gain = mul(value, x * y * z);
                        dst[cell].add(&incident.power, gain);
                        if LINES {
                            flow[cell].offer(leg.dir, dot(incident.bands, gain));
                        }
                    }
                }
            }
        }
    }
}
fn hierarchy(q: &Job, tick: u64) -> Vec<[f32; 4]> {
    let ear = q.ear.pose.at;
    let (center, step) = q.world.domain();
    let mut local = grid(ear, 0.2);
    // Keep both the head and the floor at foot level in this slab.
    local[2] -= 0.8;
    let mut grids = vec![local];
    let mut sources = q
        .emitters
        .iter()
        .filter(|e| {
            let i = &e.input;
            if let Some(c) = &i.clip {
                c.repeat.is_some()
                    || ((tick as f64 - i.start) * i.step as f64 + i.phase) < c.samples.len() as f64
            } else {
                live::read(i.s.meter, i.s.id).is_some_and(|r| tick.saturating_sub(r.last) < 4800)
            }
        })
        .map(|e| e.input.s.pose.at)
        .collect::<Vec<_>>();
    sources.sort_by(|a, b| len(sub(*a, ear)).total_cmp(&len(sub(*b, ear))));
    for p in sources {
        let cell = grid(p, 0.10);
        if grids[1..].iter().all(|other| len(sub(origin(cell), origin(*other))) > 0.6) {
            grids.push(cell);
            if grids.len() == MAX_GRIDS - 3 {
                break;
            }
        }
    }
    grids.extend([grid(ear, 1.), grid(ear, 5.), grid(center, step.max(10.))]);
    grids
}
fn solve<const LINES: bool>(q: &Job, caches: &mut HashMap<u64, Cache>, tick: u64) -> Volume {
    let ear = q.ear.pose.at;
    let grids = hierarchy(q, tick);
    let size = GRID * grids.len();
    let mut data = vec![Energy::default(); size];
    let mut flow = vec![Flow::default(); if LINES { size * FLOWS } else { 0 }];
    let mut exact = vec![false; GRID];
    let mut slots = vec![0; GRID];
    caches.retain(|id, _| q.emitters.iter().any(|e| e.serial == *id));
    let quota = Duration::from_secs_f64(0.0025 / q.emitters.len().max(1) as f64);
    for e in &q.emitters {
        let live_pcm =
            if e.input.clip.is_none() { live::read(e.input.s.meter, e.input.s.id) } else { None };
        if e.input.clip.is_none() && live_pcm.is_none() {
            continue;
        }
        // Never invent a future live packet. Limit only the live
        // contribution, leaving known file sources on the presentation clock.
        let tick = live_pcm.as_ref().map_or(tick, |r| {
            if r.last == r.end && r.end >= clock() {
                tick.min(r.end.saturating_sub(1))
            } else {
                tick
            }
        });
        let cache = caches.entry(e.serial).or_default();
        if cache.step != e.input.step || cache.spectra.len() > 16384 {
            cache.spectra.clear();
            cache.step = e.input.step;
        }
        // Keep stable tiles across source ranking changes and camera steps.
        cache.tiles.retain(|t| grids.contains(&t.grid));
        for &g in &grids {
            if !cache.tiles.iter().any(|t| t.grid == g) {
                cache.tiles.push(Tile { grid: g, ..Default::default() });
            }
        }
        let start = Instant::now();
        // Centre first, then a different spatially distributed permutation
        // on each scale. New patches never evict a complete coarser tile.
        loop {
            let mut work = false;
            for tile in &mut cache.tiles {
                if tile.links.len() == GRID {
                    continue;
                }
                work = true;
                for _ in 0..16 {
                    let i = (GRID / 2 + tile.links.len() * 4157) % GRID;
                    let p = point(i, tile.grid);
                    tile.links.push((i, connect(&q.world, e, p, q.wave)));
                    if tile.links.len() == GRID {
                        break;
                    }
                }
            }
            if !work || start.elapsed() >= quota {
                break;
            }
        }
        let now =
            ((tick as f64 - e.input.start) + e.input.phase / e.input.step as f64) as f32 / RATE;
        let oldest = if let Some(c) = &e.input.clip
            && c.repeat.is_none()
        {
            now - c.samples.len() as f32 / e.input.step / RATE
        } else if let Some(r) = &live_pcm {
            tick.saturating_sub(r.last) as f32 / RATE
        } else {
            0.
        };
        let first = (oldest * 400.).floor() as u32;
        let last = (now * 400.).ceil() as u32;
        let amp = e.input.s.emission.powi(2);
        let began = Instant::now();
        loop {
            let mut work = false;
            for t in &mut cache.tiles {
                if t.cooked >= e.paths.len() {
                    continue;
                }
                work = true;
                for leg in e.paths[t.cooked].iter() {
                    if leg.order != 0 {
                        bake::<LINES>(&mut t.returns, t.grid, leg, e.input.s.pose.velocity);
                    }
                }
                t.cooked += 1;
            }
            if !work || began.elapsed() >= quota {
                break;
            }
        }
        let ended = e.input.clip.as_ref().is_some_and(|c| c.repeat.is_none() && oldest > 0.)
            || live_pcm.as_ref().is_some_and(|pcm| tick >= pcm.last);
        for t in &mut cache.tiles {
            let start = grids.iter().position(|g| *g == t.grid).unwrap() * GRID;
            let dst = &mut data[start..start + GRID];
            let bank = &mut cache.spectra;
            if first <= last {
                for (&bin, row) in t.returns.range_mut(first..=last) {
                    let incident = e.energy(bank, tick, bin as f32 / 400.);
                    if incident.power.sum() == 0. {
                        continue;
                    }
                    row.combine::<LINES>(&mut slots);
                    let bands = mul(incident.bands, amp);
                    for (k, &(i, weight)) in row.taps.iter().enumerate() {
                        dst[i as usize].add(&incident.power, mul(weight, amp));
                        if LINES {
                            let [a, b, c] = row.moments[k];
                            let v = add(add(mul(a, bands[0]), mul(b, bands[1])), mul(c, bands[2]));
                            let f = &mut flow[size + start + i as usize];
                            f.vector = add(f.vector, v);
                            f.power += dot(bands, weight);
                        }
                    }
                }
            }
            for &(i, link) in &t.links {
                if ended && link.delay.max(link.edge) < oldest {
                    exact[i] = true;
                    continue;
                }
                let mut deposit = |delay, transfer, travel| {
                    let value = e.energy(bank, tick, delay).shifted(link.doppler);
                    let gain = mul(transfer, amp);
                    dst[i].add(&value.power, gain);
                    if LINES {
                        flow[start + i].offer(travel, dot(value.bands, gain));
                    }
                };
                deposit(link.delay, link.gain, link.travel);
                if link.edge > 0. {
                    deposit(link.edge, link.bend, link.edge_travel);
                }
                exact[i] = true;
            }
            if t.links.len() < GRID {
                for leg in e.paths.iter().flat_map(|x| x.iter()).take_while(|l| l.order == 0) {
                    let local = if LINES { &mut flow[start..start + GRID] } else { &mut [] };
                    integrate::<LINES>(bank, &exact, dst, local, t.grid, leg, e, tick);
                }
            }
            exact.fill(false);
        }
    }
    // The ear is bound at paint time from actual PCM. Keep the forecast
    // probe independent of the endpoint's shorter write horizon.
    let ear_power = data[EAR_CELL].0;
    let mut active = false;
    let mut words = Vec::with_capacity(size * LAYERS + flow.len());
    words.resize(size * LAYERS, [0.; 4]);
    for (i, p) in data.iter().enumerate() {
        let layers = p.project();
        active |= layers[0][3] > 0.;
        for (j, v) in layers.into_iter().enumerate() {
            words[j * size + i] = v;
        }
    }
    words.extend(flow.into_iter().map(Flow::word));
    let active = active && !q.ear.paused;
    Volume {
        data: words,
        directions: LINES,
        grids,
        units: sight::scale(),
        tick,
        at: Instant::now(),
        epoch: q.epoch,
        ear,
        ear_power,
        sources: q
            .emitters
            .iter()
            .map(|e| {
                let s = &e.input.s;
                (s.origin, s.meter, s.id, s.emission)
            })
            .collect(),
        active,
    }
}
pub(super) fn start(measure: bool) -> SyncSender<Job> {
    let (tx, rx) = sync_channel::<Job>(3);
    let _ = std::thread::Builder::new().name("acoustic probes".into()).spawn(move || {
        let mut caches = HashMap::new();
        let mut last = Instant::now();
        let (mut n, mut sum, mut high, mut prev) = (0u64, 0u64, 0u64, 0u64);
        let mut work = 0u64;
        let mut previous = Vec::new();
        let mut last_ear = [0.; 3];
        let mut generation = u64::MAX;
        let mut lines = true;
        while let Ok(mut q) = rx.recv() {
            if !sight::enabled() || q.epoch != EPOCH.load(Acquire) {
                continue;
            }
            while let Ok(new) = rx.try_recv() {
                q = new;
            }
            if q.epoch != EPOCH.load(Acquire) {
                continue;
            }
            if generation != specter_settings::generation() {
                generation = specter_settings::generation();
                let enabled =
                    specter_settings::var("SPECTER_SOUND_LINES").as_deref() != Some("off");
                if lines != enabled {
                    // A/B diagnostics. Cached taps without moments must never
                    // be interpreted as direction-bearing arrivals.
                    caches.clear();
                    prev = 0;
                    lines = enabled;
                }
            }
            let tick = target(clock(), work);
            // New sounds must invalidate even an identical forecast. Selecting
            // only on timestamp could skip an entire presentation on attack.
            if tick == prev
                && q.ear.pose.at == last_ear
                && previous.iter().copied().eq(q.emitters.iter().map(|e| e.serial))
            {
                continue;
            }
            previous.clear();
            previous.extend(q.emitters.iter().map(|e| e.serial));
            last_ear = q.ear.pose.at;
            prev = tick;
            let start = Instant::now();
            let v = if lines {
                solve::<true>(&q, &mut caches, tick)
            } else {
                solve::<false>(&q, &mut caches, tick)
            };
            let us = start.elapsed().as_micros() as u64;
            work = (work * 3 + us * 48 / 1000) / 4;
            n += 1;
            sum += us;
            high = high.max(us);
            if measure && std::env::var_os("SPECTER_FIELD_LOG").is_some() {
                say!(
                    "probe: tick={} ready={} at={:?} power={:?} us={} active={} tiles={}",
                    tick,
                    clock(),
                    v.ear,
                    v.ear_power,
                    us,
                    v.active,
                    v.grids.len()
                );
            }
            let next = Arc::new(v);
            let retired = LATEST.lock().map(|mut out| {
                let slot = out
                    .iter()
                    .position(|p| p.as_ref().is_some_and(|p| p.tick == tick))
                    .unwrap_or(0);
                out[slot..].rotate_left(1);
                out.last_mut().unwrap().replace(next)
            });
            drop(retired);
            if last.elapsed().as_secs_f32() >= 2. {
                if measure {
                    say!(
                        "field: probes updates={} seconds={:.3} us={} peak={} sources={} exact={}",
                        n,
                        last.elapsed().as_secs_f32(),
                        sum / n,
                        high,
                        q.emitters.len(),
                        caches
                            .values()
                            .flat_map(|x| &x.tiles)
                            .map(|t| t.links.len())
                            .sum::<usize>()
                    );
                }
                last = Instant::now();
                n = 0;
                sum = 0;
                high = 0;
            }
        }
    });
    tx
}
