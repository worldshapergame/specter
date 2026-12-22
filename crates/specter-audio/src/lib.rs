//! Physical sound propagation. Game adapters supply dry samples, metres
//! and timestamped poses. The rendering clock never drives sample playback.
mod cache;
#[cfg(windows)]
mod capture;
mod clip;
#[cfg(windows)]
mod device;
mod field;
pub mod flyby;
mod live;
mod mix;
mod pcm;
mod physics;
mod pipe;
pub mod sight;
mod spectrum;
mod tail;
pub mod volume;
mod wave;
mod world;
pub use cache::{Asset, Cache};
pub use clip::Clip;
use mix::{Frame, Mixer};
use specter_core::{say, scene::Scene};
use std::io::{BufWriter, Write};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering::*},
    mpsc::{Receiver, SyncSender, sync_channel},
};
use std::time::{Duration, Instant};
pub use world::{Obstacle, Surface};

pub const RATE: f32 = 48000.;
const BLOCK: usize = 256;
const CAP: usize = 128;
pub type V = [f32; 3];
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V, f: f32) -> V {
    [a[0] * f, a[1] * f, a[2] * f]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len(a: V) -> f32 {
    dot(a, a).sqrt()
}
fn norm(a: V) -> V {
    mul(a, 1. / len(a).max(0.00001))
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn times(a: V, b: V) -> V {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

#[derive(Clone, Copy, Default)]
pub struct Pose {
    pub at: V,
    pub velocity: V,
    pub wet: bool,
}
#[derive(Clone, Copy, Default)]
pub struct Listener {
    /// Body to which the listening point is attached. Zero for a free camera.
    pub id: i32,
    pub pose: Pose,
    pub right: V,
    pub forward: V,
    pub volume: f32,
    pub paused: bool,
}
pub struct Source {
    pub id: i32,
    /// False for an explicit world-space emission such as a contact point.
    pub follows: bool,
    /// Attached ambience whose owner can stop it implicitly on surfacing.
    pub submerged_ambience: bool,
    pub channel: i32,
    pub asset: u64,
    pub pose: Pose,
    pub volume: f32,
    pub pitch: f32,
    pub offset: f32,
    pub clip: Arc<Asset>,
}
pub enum Event {
    Motion(flyby::Motion),
    Motions(Arc<[flyby::Motion; 128]>, usize),
    Gone(i32),
    Play(Source),
    Move {
        id: i32,
        independent: bool,
        pose: Pose,
    },
    Ears(Listener),
    Change {
        id: i32,
        channel: i32,
        asset: u64,
        volume: Option<f32>,
        pitch: Option<f32>,
        stop: bool,
        loops_only: bool,
    },
    Objects(Vec<Obstacle>),
    Reset,
}
static READY: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(true);
static SENDER: OnceLock<SyncSender<(u64, Event)>> = OnceLock::new();
static SCENE: std::sync::Mutex<Option<world::World>> = std::sync::Mutex::new(None);
static EPOCH: AtomicUsize = AtomicUsize::new(0);
#[derive(Default)]
struct Stats {
    now: AtomicU64,
    clock_origin: OnceLock<Instant>,
    epoch_samples: std::sync::atomic::AtomicI64,
    active: AtomicUsize,
    reserved: AtomicUsize,
    streams: AtomicUsize,
    starved: AtomicUsize,
    missed: AtomicUsize,
    blocks: AtomicUsize,
    sum: AtomicU64,
    peak: AtomicU64,
    late: AtomicUsize,
    mix_hist: [AtomicUsize; 32],
    high_water: AtomicUsize,
    listener_us: AtomicU64,
    frame_ns: AtomicU64,
    frame_peak: AtomicU64,
    flight_ns: AtomicU64,
    flight_peak: AtomicU64,
    listeners: AtomicUsize,
    emit_ns: AtomicU64,
    emit_peak: AtomicU64,
    events: AtomicUsize,
    admitted: AtomicUsize,
}
impl Stats {
    fn wall(&self) -> i64 {
        (self.clock_origin.get_or_init(Instant::now).elapsed().as_secs_f64() * RATE as f64).round()
            as i64
    }

    /// The endpoint advances in packets. Map every game pose to an individual
    /// sample, slowly following device clock drift without following wake jitter.
    fn align(&self) {
        let now = self.now.load(Acquire);
        let offset = self.wall() - now as i64;
        let old = self.epoch_samples.load(Relaxed);
        let delta = offset - old;
        let correction = if now == 0 || delta.abs() > 1440 { delta } else { delta / 32 };
        self.epoch_samples.store(old + correction, Release);
    }
    fn timestamp(&self) -> u64 {
        let wall = self.wall() - self.epoch_samples.load(Acquire);
        let now = self.now.load(Acquire);
        (wall.max(0) as u64).clamp(now.saturating_sub(480), now + 960)
    }
}
// A stale bit is harmless. It just keeps position updates for another tick.
static ACTIVE_IDS: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];
pub fn active(id: i32) -> bool {
    let hash = (id as usize) & 16383;
    ACTIVE_IDS[hash / 64].load(Relaxed) & (1u64 << (hash % 64)) != 0
}
static STATS: OnceLock<Stats> = OnceLock::new();
struct Bus {
    next: pipe::Reader<Frame>,
    used: pipe::Writer<Frame>,
    record: Option<pipe::Writer<Recording>>,
}
struct Recording {
    tick: u64,
    n: usize,
    samples: [[f32; 2]; BLOCK],
}

impl Recording {
    fn write(&self, f: &mut impl Write) {
        // Sparse timestamped blocks, including the output sample clock.
        let _ = f.write_all(&self.tick.to_le_bytes());
        let _ = f.write_all(&(self.n as u32).to_le_bytes());
        // SAFETY: two adjacent f32 values, no padding, and n <= BLOCK.
        let bytes = unsafe { std::slice::from_raw_parts(self.samples.as_ptr().cast(), self.n * 8) };
        let _ = f.write_all(bytes);
    }
}

/// Build a CPU acceleration structure off both the game and render threads.
pub fn install(mut scene: Scene, kinds: Arc<[AtomicU8]>) {
    sight::units(scene.units_per_meter);
    scene.textures.clear();
    let epoch = EPOCH.fetch_add(1, AcqRel) + 1;
    let _ = std::thread::Builder::new().name("acoustic geometry".into()).spawn(move || {
        let now = Instant::now();
        let world = world::World::new(scene, kinds);
        let mut slot = SCENE.lock().unwrap();
        if EPOCH.load(Acquire) == epoch {
            say!(
                "audio: {} acoustic faces ready in {:.1} ms",
                world.count(),
                now.elapsed().as_secs_f32() * 1000.
            );
            *slot = Some(world);
        }
    });
}
pub fn unload() {
    EPOCH.fetch_add(1, AcqRel);
    *SCENE.lock().unwrap() = None;
    let _ = submit(Event::Reset);
}
pub fn start() {
    SENDER.get_or_init(|| {
        let (tx, rx) = sync_channel(2048);
        let stats = STATS.get_or_init(Stats::default);
        let _ = std::thread::Builder::new()
            .name("acoustic paths".into())
            .spawn(move || worker(rx, stats));
        tx
    });
}
/// Optional timing of the adapter's pose and hull collection.
pub fn listener_cost(seconds: f64, listener_update: bool, motion: bool) {
    if let Some(stats) = STATS.get() {
        let ns = (seconds * 1e9) as u64;
        stats.listener_us.fetch_add((seconds * 1e6) as u64, Relaxed);
        stats.frame_ns.fetch_add(ns, Relaxed);
        if motion {
            stats.flight_ns.fetch_add(ns, Relaxed);
            stats.flight_peak.fetch_max(ns, Relaxed);
        }
        // Server pose maintenance contributes time to the same game frame.
        if listener_update {
            stats.listeners.fetch_add(1, Relaxed);
            stats.frame_peak.fetch_max(stats.frame_ns.swap(0, Relaxed), Relaxed);
        }
    }
}
pub fn event_cost(seconds: f64, admitted: bool) {
    if let Some(stats) = STATS.get() {
        let ns = (seconds * 1e9) as u64;
        stats.emit_ns.fetch_add(ns, Relaxed);
        stats.frame_ns.fetch_add(ns, Relaxed);
        stats.emit_peak.fetch_max(ns, Relaxed);
        stats.events.fetch_add(1, Relaxed);
        stats.admitted.fetch_add(admitted as usize, Relaxed);
    }
}
pub fn ready() -> bool {
    READY.load(Acquire) && ENABLED.load(Acquire)
}
/// Only suppress native playback after a decoded sample has a reserved voice.
pub fn submit(event: Event) -> bool {
    let (Some(tx), Some(stats)) = (SENDER.get(), STATS.get()) else { return false };
    let play = matches!(event, Event::Play(_));
    if play
        && (!ready()
            || stats
                .reserved
                .fetch_update(AcqRel, Acquire, |n| (n < CAP).then_some(n + 1))
                .is_err())
    {
        return false;
    }
    let tick = stats.timestamp();
    if tx.try_send((tick, event)).is_err() {
        if play {
            stats.reserved.fetch_sub(1, Release);
        }
        return false;
    }
    true
}

struct Playing {
    sound: Source,
    serial: u64,
    start: f64,
    phase: f64,
    issued: u64,
    pose_tick: u64,
    expires: f64,
}
impl Playing {
    fn adjust(&mut self, now: u64, pitch: f32) {
        self.phase += (now as f64 - self.start) * self.sound.pitch as f64;
        self.start = now as f64;
        self.sound.pitch = pitch;
        self.lifetime();
    }
    fn lifetime(&mut self) {
        let s = &self.sound;
        let clip = s.clip.decoded();
        self.expires = if clip.repeat.is_some() {
            f64::INFINITY
        } else {
            self.start
                + (clip.samples.len() as f64 * RATE as f64 / clip.rate as f64 - self.phase)
                    / s.pitch as f64
        };
    }
}
fn worker(rx: Receiver<(u64, Event)>, stats: &'static Stats) {
    if std::env::var("SPECTER_AUDIO").as_deref() == Ok("off") {
        say!("audio: native playback selected");
        return;
    }
    let (mut send, next) = pipe::ring(4);
    let (used, mut recycle) = pipe::ring(6);
    let (record, mut recorded) = pipe::ring::<Recording>(512);
    let mut file = std::env::var_os("SPECTER_AUDIO_RECORD")
        .and_then(|path| std::fs::File::create(path).ok())
        .map(BufWriter::new);
    let measure = file.is_some() || std::env::var_os("SPECTER_AUDIO_STATS").is_some();
    live::init();
    let mut flight = flyby::Engine::new(measure, stats);
    let bus = Bus { next, used, record: file.is_some().then_some(record) };
    #[cfg(windows)]
    std::thread::Builder::new()
        .name("audio endpoint".into())
        .spawn(move || device::run(bus, stats))
        .unwrap();
    let mut frames: Vec<_> = (0..4).map(|_| Frame::new()).collect();
    let mut voices: Vec<Option<Playing>> = (0..CAP).map(|_| None).collect();
    let mut scene = Arc::new(world::World::default());
    let mut solver = field::Solver::new(measure);
    let mut blockers = Vec::new();
    let mut ears = Listener::default();
    let mut objects = Vec::new();
    let mut serial = 0;
    let mut reported = 0;
    let mut then = Instant::now();
    let mut last = then;
    let mut updates = 0u32;
    let mut work = 0u128;
    let mut view = 0;
    let mut config = physics::Config::default();
    let mut generation = u64::MAX;
    let mut pending = false;
    let mut epoch = 0;
    let mut ranked = Vec::<(usize, f32)>::with_capacity(CAP);
    let mut echoes = [false; CAP];
    let mut room = physics::Room::default();
    let mut visual = sight::Picture::new();
    let mut fading = std::collections::HashMap::<usize, (sight::Sound, u64)>::new();
    loop {
        let until_update =
            Duration::from_secs_f32(1. / config.hz.max(30.)).saturating_sub(last.elapsed());
        let first = rx
            .recv_timeout(until_update.clamp(Duration::from_micros(300), Duration::from_millis(8)))
            .ok();
        if generation != specter_settings::generation() {
            generation = specter_settings::generation();
            config = physics::Config::read();
            flight.settings(config.on);
            sight::setting(
                config.on && specter_settings::var("SPECTER_SEE_SOUND").as_deref() == Some("on"),
            );
            ENABLED.store(config.on, Release);
            pending = true;
        }
        let current = EPOCH.load(Acquire);
        if current != epoch {
            scene = Arc::new(world::World::default());
            epoch = current;
            fading.clear();
            room = physics::Room::default();
        }
        if let Ok(mut slot) = SCENE.try_lock()
            && let Some(s) = slot.take()
        {
            scene = Arc::new(s);
            room = physics::Room::default();
            pending = true;
        }
        for (tick, event) in first.into_iter().chain(rx.try_iter().take(2048)) {
            match event {
                Event::Motion(m) => flight.update(m, tick, &ears),
                Event::Motions(batch, n) => {
                    for &m in batch.iter().take(n) {
                        flight.update(m, tick, &ears);
                    }
                }
                Event::Gone(id) => flight.forget(id),
                Event::Ears(e) => {
                    if e.paused && !ears.paused {
                        flight.reset();
                    }
                    if ears.pose.wet != e.pose.wet {
                        fading.clear();
                        // Publish the boundary immediately, even if a path update
                        // just ran. The camera can surface before its owner.
                        pending = true;
                        if measure {
                            say!(
                                "audio: listener tick {tick} wet {} -> {} at {:?}",
                                ears.pose.wet,
                                e.pose.wet,
                                e.pose.at
                            );
                        }
                    }
                    ears = e;
                    view = tick;
                }
                Event::Objects(v) => objects = v,
                Event::Move { id, independent, pose } => {
                    if independent && id != ears.id && flyby::enabled() && len(pose.velocity) >= 8.
                    {
                        flight.update(
                            flyby::Motion { id, pose, ..Default::default() },
                            tick,
                            &ears,
                        );
                    }
                    for slot in &mut voices {
                        let Some(v) = slot else { continue };
                        if v.sound.id != id || !v.sound.follows || tick as f64 > v.expires {
                            continue;
                        }
                        // A change of medium can be the only stop signal for
                        // a game-owned ambient loop. Normal loops keep playing.
                        if v.sound.submerged_ambience && !pose.wet {
                            if measure {
                                say!(
                                    "audio: submerged loop {} end tick {tick} owner {id}",
                                    v.serial
                                );
                            }
                            *slot = None;
                            stats.reserved.fetch_sub(1, Release);
                            pending = true;
                            continue;
                        }
                        v.sound.pose = pose;
                        v.pose_tick = tick;
                    }
                }
                Event::Reset => {
                    flight.reset();
                    for v in &mut voices {
                        if v.take().is_some() {
                            stats.reserved.fetch_sub(1, Release);
                        }
                    }
                    room = physics::Room::default();
                    objects.clear();
                    ears = Listener::default();
                    view = 0;
                    pending = true;
                }
                Event::Change { id, channel, asset, volume, pitch, stop, loops_only } => {
                    for v in voices.iter_mut().filter(|v| {
                        v.as_ref().is_some_and(|p| {
                            p.sound.id == id
                                && (!loops_only || p.sound.clip.repeats())
                                && (channel == 0 || p.sound.channel == channel)
                                && (asset == 0 || asset == p.sound.asset)
                        })
                    }) {
                        if stop {
                            *v = None;
                            stats.reserved.fetch_sub(1, Release);
                        } else if let Some(v) = v {
                            if let Some(g) = volume {
                                v.sound.volume = g
                            }
                            if let Some(p) = pitch {
                                v.adjust(tick, p)
                            }
                        }
                    }
                    pending = true;
                }
                Event::Play(sound) => {
                    if sound.channel > 0 && sound.id > 0 {
                        for v in &mut voices {
                            if v.as_ref().is_some_and(|v| {
                                v.sound.id == sound.id
                                    && v.sound.channel == sound.channel
                                    && v.sound.submerged_ambience == sound.submerged_ambience
                            }) {
                                *v = None;
                                stats.reserved.fetch_sub(1, Release);
                            }
                        }
                    }
                    if let Some(v) = voices.iter_mut().find(|p| p.is_none()) {
                        serial += 1;
                        let mut p = Playing {
                            serial,
                            start: tick as f64 + sound.offset as f64 * RATE as f64,
                            pose_tick: tick,
                            phase: 0.,
                            issued: tick,
                            sound,
                            expires: 0.,
                        };
                        p.lifetime();
                        if measure && p.sound.submerged_ambience {
                            say!(
                                "audio: submerged loop {serial} start tick {tick} owner {}",
                                p.sound.id
                            );
                        }
                        *v = Some(p);
                    }
                    pending = true;
                }
            }
        }
        while let Some(mut f) = recycle.pop() {
            f.voices.clear();
            f.live.clear();
            frames.push(f)
        }
        while let Some(rec) = recorded.pop() {
            if let Some(f) = &mut file {
                rec.write(f);
            }
        }
        let now = stats.timestamp();
        if (pending || last.elapsed() >= Duration::from_secs_f32(1. / config.hz))
            && !frames.is_empty()
        {
            last = Instant::now();
            pending = false;
            let mut frame = frames.pop().unwrap();
            frame.tick = now;
            frame.paused = ears.paused;
            frame.underwater = ears.pose.wet;
            visual.begin(ears);
            solver.poll();
            let streaming = stats.streams.load(Relaxed) != 0 && view > 0;
            let flying = flight.moving(now) && !ears.paused;
            if config.on
                && (streaming || flying || stats.reserved.load(Acquire) > 0)
                && !ears.paused
            {
                room.update(&scene, &objects, &ears, now, &config);
                if flying {
                    flight.publish(now, &ears, view, &scene, &objects, &room, &config, &mut visual);
                }
            }
            #[cfg(windows)]
            if config.on {
                capture::publish(config.gain);
                if streaming && !ears.paused {
                    let mut local = ears;
                    local.volume = 1.;
                    for (slot, id) in capture::sources() {
                        let Some(pcm) = live::read(slot, id) else {
                            continue;
                        };
                        if now.saturating_sub(pcm.last) >= (1 << 20) - 2048 {
                            continue;
                        }
                        physics::trace(
                            &scene,
                            &objects,
                            &room,
                            &local,
                            view,
                            ears.pose,
                            view,
                            1.,
                            now,
                            &config,
                            true,
                            visual.source(sight::Origin::Render, slot, id),
                        );
                    }
                }
            }
            if config.on && flyby::enabled() && !ears.paused {
                // Retain the last emission pose through ring-down. Stop on
                // reassignment, a medium boundary or exhaustion of live PCM.
                for s in &visual.sources {
                    if s.origin == sight::Origin::Air {
                        fading.insert(s.meter, (*s, now));
                    }
                }
                fading.retain(|&slot, (s, stamp)| {
                    if *stamp == now {
                        return true;
                    }
                    let Some(read) = live::read(slot, s.id) else {
                        return false;
                    };
                    if now.saturating_sub(read.last) >= (1 << 17) - 2048 {
                        return false;
                    }
                    let mut p = s.pose;
                    p.velocity = [0.; 3];
                    physics::trace(
                        &scene,
                        &objects,
                        &room,
                        &ears,
                        view,
                        p,
                        now,
                        1.,
                        now,
                        &config,
                        false,
                        visual.source(s.origin, slot, s.id),
                    );
                    true
                });
                if let Some(read) = live::read(sight::BED, 0)
                    && now.saturating_sub(read.last) < (1 << 17) - 2048
                {
                    physics::trace(
                        &scene,
                        &objects,
                        &room,
                        &ears,
                        view,
                        ears.pose,
                        view,
                        1.,
                        now,
                        &config,
                        true,
                        visual.source(sight::Origin::Bed, sight::BED, 0),
                    );
                }
            } else {
                fading.clear();
            }
            for s in &visual.sources {
                let late = solver.response(s.origin, s.id, s.pose, &ears, config.echo);
                // Entirely silent transport intervals need no callback work.
                // Keep the worker's response until history is exhausted, so
                // the next packet can use the completed impulse immediately.
                if let Some(pcm) = live::read(s.meter, s.id)
                    && let Some(r) = &late
                    && r.complete
                    && now.saturating_sub(pcm.last)
                        > r.duration.max(s.primary.duration) as u64 + 2400
                    && s.primary.mode[0] == 0.
                {
                    continue;
                }
                frame.live.push(mix::Live {
                    slot: s.meter,
                    id: s.id,
                    primary: s.primary,
                    original: s.origin == sight::Origin::Render,
                    late,
                });
            }
            // The strongest early arrivals get explicit image sources. Even
            // under saturation every emitter retains travel time, Doppler,
            // transmission, both ears and the diffuse room response.
            ranked.clear();
            for (slot, v) in voices.iter().enumerate() {
                if let Some(v) = v {
                    let d = sub(v.sound.pose.at, ears.pose.at);
                    let energy = v.sound.volume * v.sound.volume * v.sound.clip.decoded().power;
                    ranked.push((slot, energy / dot(d, d).max(1.)));
                }
            }
            const EARLY: usize = 20;
            if ranked.len() > EARLY {
                ranked
                    .select_nth_unstable_by(EARLY, |a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            }
            echoes.fill(false);
            for &(i, _) in ranked.iter().take(EARLY) {
                echoes[i] = true
            }
            let mut active = [0u64; 256];
            for (slot, item) in voices.iter_mut().enumerate() {
                let Some(v) = item else { continue };
                if !config.on || !READY.load(Acquire) {
                    *item = None;
                    stats.reserved.fetch_sub(1, Release);
                    continue;
                }
                // A detached view can be above water for a whole swim. Keep
                // tracking the owner for a later dive or a real stop, without
                // including this voice in the audible frame.
                if v.sound.submerged_ambience && v.sound.id == ears.id && !ears.pose.wet {
                    let id = (v.sound.id as usize) & 16383;
                    active[id / 64] |= 1u64 << (id % 64);
                    continue;
                }
                // A server-side owner and its predicted local listener can be
                // a frame apart. A varying delay between two samples of the
                // same head would resample every attached sound on each tick.
                // The already emitted tail stays at its last emission pose.
                // Following a fast owner forever would continuously restart
                // the impulse solve and keep the voice reserved indefinitely.
                if now as f64 <= v.expires
                    && v.sound.follows
                    && ears.id != 0
                    && v.sound.id == ears.id
                {
                    v.sound.pose = ears.pose;
                    v.pose_tick = view;
                }
                let (pose, stamp) = if now as f64 > v.expires {
                    (Pose { velocity: [0.; 3], ..v.sound.pose }, v.pose_tick)
                } else if v.sound.follows && ears.id != 0 && v.sound.id == ears.id {
                    (ears.pose, view)
                } else {
                    (v.sound.pose, v.pose_tick)
                };
                blockers.clear();
                blockers.extend(
                    objects
                        .iter()
                        .copied()
                        .filter(|o| !o.contains(pose.at) && !o.contains(ears.pose.at)),
                );
                let voice = physics::trace(
                    &scene,
                    &blockers,
                    &room,
                    &ears,
                    view,
                    pose,
                    stamp,
                    v.sound.volume,
                    now,
                    &config,
                    echoes[slot],
                    visual.source(sight::Origin::Voice, slot, v.serial),
                );
                if measure && serial == v.serial && reported != serial {
                    reported = serial;
                    say!(
                        "audio: voice {} start {} path {:.4}ms gains {:?} taps {} times {:?} rt {:?} mode {:?} path types {:?}",
                        v.serial,
                        v.start,
                        voice.paths[0].delay * 1000. / RATE,
                        voice.paths[0].band,
                        voice.count,
                        voice.paths[..voice.count]
                            .iter()
                            .map(|p| p.delay * 1000. / RATE)
                            .collect::<Vec<_>>(),
                        room.tail(),
                        voice.mode,
                        voice.paths[..voice.count].iter().map(|p| p.key).collect::<Vec<_>>()
                    );
                }
                let late =
                    solver.response(sight::Origin::Voice, v.serial, pose, &ears, config.echo);
                let extra = late.as_ref().map_or(0., |r| r.duration);
                if (!config.echo
                    || late.as_ref().is_some_and(|r| r.complete)
                    || !solver.available()
                    || ears.paused)
                    && now as f64
                        > v.expires
                            + voice.duration.max(extra) as f64
                            + RATE as f64 * (if voice.mode[0] != 0. { 0.35 } else { 0.05 })
                {
                    *item = None;
                    stats.reserved.fetch_sub(1, Release);
                } else {
                    let id = (v.sound.id as usize) & 16383;
                    active[id / 64] |= 1u64 << (id % 64);
                    let s = &v.sound;
                    let clip = s.clip.decoded();
                    frame.voices.push(mix::Voice {
                        response: voice,
                        late,
                        serial: v.serial,
                        slot,
                        clip: clip.clone(),
                        start: v.start,
                        phase: v.phase * clip.rate as f64 / RATE as f64,
                        step: s.pitch * clip.rate / RATE,
                        issued: v.issued,
                    })
                }
            }
            for (word, bits) in ACTIVE_IDS.iter().zip(active) {
                word.store(bits, Relaxed)
            }
            solver.submit(&scene, &objects, &visual, &frame, &config);
            if let Err(f) = send.push(frame) {
                frames.push(f);
                pending = true
            }
            updates += 1;
            work += last.elapsed().as_micros();
        }
        if then.elapsed().as_secs_f32() >= 2. {
            let count = stats.blocks.swap(0, Relaxed);
            if measure {
                #[cfg(windows)]
                capture::report();
                flight.report(now);
                let events = stats.events.swap(0, Relaxed);
                let listeners = stats.listeners.swap(0, Relaxed);
                let total = stats.listener_us.swap(0, Relaxed);
                let dispatch = stats.emit_ns.swap(0, Relaxed);
                say!(
                    "audio: game {listeners} updates {total}us + {events} callbacks {dispatch}ns peak {}ns claimed {}",
                    stats.emit_peak.swap(0, Relaxed),
                    stats.admitted.swap(0, Relaxed)
                );
                say!(
                    "flyby: main {}ns peak {}ns all_peak {}ns",
                    stats.flight_ns.swap(0, Relaxed),
                    stats.flight_peak.swap(0, Relaxed),
                    stats.frame_peak.swap(0, Relaxed)
                );
                let mut n = 0;
                let mut p99 = 0;
                for (i, b) in stats.mix_hist.iter().enumerate() {
                    if n * 100 < count * 99 {
                        p99 = (i + 1) * 50;
                    }
                    n += b.swap(0, Relaxed);
                }
                say!(
                    "audio: high water {} voices, block p99 bucket {}us, listener mean {}us",
                    stats.high_water.swap(0, Relaxed),
                    p99,
                    total / listeners.max(1) as u64
                );
            }
            if measure || stats.starved.load(Relaxed) > 0 {
                say!(
                    "audio: tick {now} classified {} objects {} voices {} played {serial} updates {:.1}/s paths {}us mix {} blocks mean {}us peak {}us over1ms {} empty {} record_lost {}",
                    scene.recognized(),
                    objects.len(),
                    stats.active.load(Relaxed),
                    updates as f32 / then.elapsed().as_secs_f32(),
                    work / (updates as u128).max(1),
                    count,
                    stats.sum.swap(0, Relaxed) / count.max(1) as u64,
                    stats.peak.swap(0, Relaxed),
                    stats.late.swap(0, Relaxed),
                    stats.starved.load(Relaxed),
                    stats.missed.load(Relaxed)
                );
            }
            if let Some(f) = &mut file {
                let _ = f.flush();
            }
            updates = 0;
            work = 0;
            then = Instant::now();
        }
    }
}
