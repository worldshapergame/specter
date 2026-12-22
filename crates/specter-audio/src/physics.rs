//! Solve for emission time, including motion of the source during flight.
use super::*;
#[path = "flyby/spatial.rs"]
mod elevation;
use mix::{Path, Response};
use world::{AIR, WATER, World};

#[derive(Default)]
pub struct Config {
    pub on: bool,
    pub echo: bool,
    pub wave: bool,
    pub ears: bool,
    pub hz: f32,
    pub gain: f32,
}
impl Config {
    pub fn read() -> Self {
        let var = specter_settings::var;
        Self {
            wave: var("SPECTER_AUDIO_WAVES").as_deref() != Some("off"),
            ears: var("SPECTER_AUDIO_BINAURAL").as_deref() != Some("off"),
            echo: var("SPECTER_AUDIO_ECHO").as_deref() != Some("off"),
            on: var("SPECTER_AUDIO").as_deref() != Some("off"),
            hz: var("SPECTER_AUDIO_HZ")
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|x| x.is_finite())
                .unwrap_or(60.)
                .clamp(30., 60.),
            gain: var("SPECTER_AUDIO_GAIN")
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|x| x.is_finite())
                .unwrap_or(1.)
                .clamp(0., 2.),
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Plane {
    n: V,
    distance: f32,
    surface: Surface,
    key: u32,
    hits: u32,
}
#[derive(Default)]
pub struct Room {
    field: wave::Field,
    planes: Vec<Plane>,
    rt: V,
    tick: u64,
    underwater: bool,
    origin: V,
    coverage: f32,
}
impl Room {
    pub fn update(
        &mut self,
        scene: &World,
        objects: &[Obstacle],
        ear: &Listener,
        now: u64,
        cfg: &Config,
    ) {
        if cfg.wave && !ear.pose.wet {
            self.field.update(scene, objects, ear.pose.at, now)
        }
        if !cfg.echo {
            self.rt = [0.; 3];
            self.planes.clear();
            return;
        }
        let o = ear.pose.at;
        if self.underwater == ear.pose.wet
            && now.wrapping_sub(self.tick) < (RATE / 24.) as u64
            && len(sub(self.origin, o)) < 0.24
        {
            return;
        }
        self.underwater = ear.pose.wet;
        self.origin = o;
        self.tick = now;
        self.planes.clear();
        let mut energy = [0.; 3];
        let mut distances = 0.;
        let mut hits = 0;
        // Six axis probes keep thin rooms, then equal solid angle sampling.
        const PROBES: usize = 64;
        for i in 0..PROBES + 6 {
            let dir = if i < 6 {
                let mut v = [0.; 3];
                v[i / 2] = if i % 2 == 0 { 1. } else { -1. };
                v
            } else {
                let z = 1. - 2. * (i as f32 - 5.5) / (PROBES as f32);
                let r = (1. - z * z).sqrt();
                let (s, c) = (2.399963 * i as f32).sin_cos();
                [c * r, s * r, z]
            };
            let found = scene.cast(objects, o, dir, 85., true);
            if found.n == 0 {
                continue;
            }
            let hit = found.list[0];
            let n = if dot(hit.n, dir) < 0. { hit.n } else { mul(hit.n, -1.) };
            let distance = dot(n, add(o, mul(dir, hit.d)));
            if i >= 6 {
                hits += 1;
                distances += hit.d;
                energy = add(energy, sub([1.; 3], hit.surface.properties().absorption));
            }
            if let Some(p) = self
                .planes
                .iter_mut()
                .find(|p| dot(p.n, n) > 0.99997 && (p.distance - distance).abs() < 0.025)
            {
                p.hits += 1;
            } else {
                self.planes.push(Plane {
                    n,
                    distance,
                    surface: hit.surface,
                    key: hit.key,
                    hits: 1,
                });
            }
        }
        self.planes.sort_unstable_by_key(|p| std::cmp::Reverse(p.hits));
        self.coverage = hits as f32 / PROBES as f32;
        // Per-bounce energy survival includes sound escaping through openings.
        let speed = if ear.pose.wet { WATER } else { AIR };
        let mean_path = 2. * distances / (hits as f32).max(1.);
        self.rt = if hits < 3 {
            [0.; 3]
        } else {
            energy.map(|e| {
                let survive = (e / PROBES as f32).clamp(0.001, 0.985);
                (-13.81551 * mean_path / (speed * survive.ln())).clamp(0.04, 5.)
            })
        };
    }
    pub fn tail(&self) -> V {
        self.rt
    }
    fn echoes(
        &self,
        scene: &World,
        objects: &[Obstacle],
        o: V,
        src: V,
        velocity: V,
        ear: &Listener,
        amp: f32,
        voice: &mut Response,
        mut visual: Option<&mut sight::Sound>,
    ) {
        // Image sources give exact single-bounce paths on finite planar faces.
        // Test the plane hit and the entire second leg to reject virtual walls.
        let speed = if ear.pose.wet { WATER } else { AIR };
        for p in self.planes.iter().take(16) {
            if voice.count >= 7 {
                break;
            }
            let offset = dot(p.n, src) - p.distance;
            if offset <= 0.002 {
                continue;
            }
            let image = sub(src, mul(p.n, 2. * offset));
            let vel = velocity;
            let vel = sub(vel, mul(p.n, 2. * dot(vel, p.n)));
            let (n, tau, slope) = flight(sub(image, o), vel, ear.pose.velocity, speed);
            let d = tau * speed;
            let along = dot(n, p.n);
            if along >= -0.001 {
                continue;
            }
            let first = (p.distance - dot(o, p.n)) / along;
            if first < 0.005 || first > d - 0.005 {
                continue;
            }
            let test = scene.cast(objects, o, n, first + 0.006, true);
            if test.n == 0
                || (test.list[0].d - first).abs() > 0.005
                || dot(test.list[0].n, p.n).abs() < 0.999
            {
                continue;
            }
            let reflected = sub(n, mul(p.n, 2. * along));
            if scene.cast(objects, add(o, mul(n, first)), reflected, d - first - 0.004, true).n > 0
            {
                continue;
            }
            let m = p.surface.properties();
            let polarity = if ear.pose.wet && p.surface == Surface::Water { -1. } else { 1. };
            let gain = m.absorption.map(|a| polarity * (1. - a).sqrt());
            let air = spreading_loss(d);
            if let Some(s) = visual.as_deref_mut() {
                s.path(voice.count, sight::Kind::Reflection, add(o, mul(n, first)), p.n);
            }
            voice.path(Path {
                key: p.key,
                delay: tau * RATE,
                slope,
                band: mul(times(gain, air), amp / d.max(1.)),
                side: dot(n, ear.right).clamp(-1., 1.),
            });
        }
    }
}
fn predicted(p: Pose, now: u64, t: u64) -> V {
    add(p.at, mul(p.velocity, ((now as f64 - t as f64) as f32 / RATE).clamp(-0.02, 0.06)))
}
pub(crate) fn flight(vector: V, source: V, listener: V, speed: f32) -> (V, f32, f32) {
    let a = (speed * speed - dot(source, source)).max(1.);
    let b = dot(vector, source);
    let tau = ((b * b + a * dot(vector, vector)).sqrt() - b) / a;
    let offset = sub(vector, mul(source, tau));
    let n = norm(offset);
    let slope = dot(n, sub(source, listener)) / (speed + dot(n, source)).max(1.);
    (n, tau, slope)
}
pub const BANDS: V = [125., 1000., 6000.];
pub const AIR_LOSS: V = [0.00004, 0.00038, 0.0025];
pub(super) fn spreading_loss(d: f32) -> V {
    AIR_LOSS.map(|a| (-a * d).exp())
}
fn through(
    scene: &World,
    objects: &[Obstacle],
    o: V,
    n: V,
    d: f32,
    wet: bool,
    visual: Option<&mut sight::Sound>,
) -> (V, f32, V) {
    let hits = scene.cast(objects, o, n, d - 0.005, false);
    if hits.n > 0
        && let Some(s) = visual
    {
        s.blocker = Some(add(o, mul(n, hits.list[0].d)));
        s.boundary = hits.list[0].n;
    }
    let mut gain = [1.; 3];
    let mut time = 0.;
    let mut mode = [0.; 3];
    let mut water = wet;
    let mut last = 0.;
    let mut i = 0;
    while i < hits.n {
        let h = hits.list[i];
        i += 1;
        if h.surface == Surface::Water {
            if water {
                time += (h.d - last) * (1. / WATER - 1. / AIR)
            }
            water = !water;
            last = h.d;
            let ratio = 998. * WATER / (1.204 * AIR);
            gain = mul(gain, 2. * ratio.sqrt() / (1. + ratio));
            continue;
        }
        let m = h.surface.properties();
        let incidence = dot(h.n, n).abs().max(0.12);
        // Opposite faces of the same volume delimit the material segment.
        // Fall back to the material's sheet model on an open mesh.
        let thickness =
            if i < hits.n && h.object == hits.list[i].object && dot(h.n, hits.list[i].n) < -0.25 {
                i += 1;
                hits.list[i - 1].d - h.d
            } else {
                m.thickness / incidence
            };
        let thickness = thickness.min(d - h.d);
        time += thickness * (1. / m.speed - 1. / AIR);
        let mass = m.density * thickness * incidence;
        // First flexural mode of a simply supported panel. Use a
        // longitudinal half-wave across the slab when its span is unknown.
        let mut frequency = m.speed / (2. * thickness.max(0.001));
        if h.object & 0x80000000 != 0
            && let Some(box_) = objects.iter().find(|b| (b.id as u32 | 0x80000000) == h.object)
        {
            let mut size = box_.half.map(|v| 2. * v);
            size.sort_unstable_by(f32::total_cmp);
            frequency = std::f32::consts::PI * m.speed * size[0] / (2. * 12.0f32.sqrt())
                * (size[1].powi(-2) + size[2].powi(-2));
        }
        if (35.0..9000.).contains(&frequency) && mode[0] == 0. {
            let w = std::f32::consts::TAU * frequency / RATE;
            let pole = (-0.5 * w * m.loss).exp();
            mode = [2. * pole * w.cos(), -pole * pole, (1. - pole) * w.sin()];
        }
        for j in 0..3 {
            // Plane mass law, pressure amplitude. Internal attenuation from
            // the complex wave number. Sum interfaces in dB via products.
            let k = std::f32::consts::PI * BANDS[j];
            let reactance = k * mass * incidence / (1.204 * AIR);
            gain[j] *=
                (-k * m.loss * thickness / m.speed).exp() / (1. + reactance * reactance).sqrt();
        }
    }
    if water {
        time += (d - last) * (1. / WATER - 1. / AIR)
    }
    (gain, time, mode)
}
pub(super) struct Direct {
    pub n: V,
    pub tau: f32,
    pub slope: f32,
    pub d: f32,
    pub loss: V,
    pub mode: V,
    pub seconds: f32,
    pub bands: V,
}
/// The exact receiver (including the moving ear) and spatial probes share
/// the retarded-time solve, interface traversal and pressure transfer.
pub(super) fn direct(
    scene: &World,
    objects: &[Obstacle],
    receiver: Pose,
    pose: Pose,
    amp: f32,
    mut visual: Option<&mut sight::Sound>,
) -> Direct {
    let listener = receiver.at;
    let emitter = pose.at;
    let speed = if receiver.wet && pose.wet { WATER } else { AIR };
    let (n, tau, slope) = flight(sub(emitter, listener), pose.velocity, receiver.velocity, speed);
    let d = tau * speed;
    let (loss, mut delta, mode) =
        through(scene, objects, listener, n, d, receiver.wet, visual.as_deref_mut());
    if let Some(s) = visual.as_deref_mut() {
        s.pose = Pose { at: emitter, ..pose };
        s.distance = d;
        s.transmission = loss;
        s.wave_speed = if pose.wet { WATER } else { AIR };
    }
    if speed == WATER {
        delta += d * (1. / AIR - 1. / WATER)
    }
    if let Some(s) = visual {
        s.emission = amp;
    }
    let bands = mul(times(loss, spreading_loss(d)), amp / d.max(1.));
    Direct { n, tau, slope, d, loss, mode, seconds: (tau + delta).max(0.), bands }
}
pub fn trace(
    scene: &World,
    objects: &[Obstacle],
    room: &Room,
    ear: &Listener,
    view: u64,
    pose: Pose,
    pose_tick: u64,
    volume: f32,
    now: u64,
    cfg: &Config,
    early: bool,
    mut visual: Option<&mut sight::Sound>,
) -> Response {
    let listener = predicted(ear.pose, now, view);
    let emitter = predicted(pose, now, pose_tick);
    let amp = ear.volume * cfg.gain * volume;
    let Direct { n, tau, slope, d, loss, mode, seconds, bands } = direct(
        scene,
        objects,
        Pose { at: listener, ..ear.pose },
        Pose { at: emitter, ..pose },
        amp,
        visual.as_deref_mut(),
    );
    let mut voice = Response {
        binaural: cfg.ears,
        mode,
        head_speed: if ear.pose.wet { WATER } else { AIR },
        paths: [Path::default(); mix::PATHS],
        count: 0,
        duration: 0.,
    };
    voice.path(Path {
        key: 1,
        delay: seconds * RATE,
        slope,
        band: if cfg.ears {
            times(bands, elevation::vertical(dot(n, cross(ear.right, ear.forward))))
        } else {
            bands
        },
        side: dot(n, ear.right).clamp(-1., 1.),
    });
    if cfg.wave && !ear.pose.wet && !pose.wet && loss[1] < 0.8 && d > 0.1 {
        let pressure = room.field.around(emitter);
        let edge = bend(scene, objects, listener, emitter, n, d);
        if let Some((dir, distance, outgoing, point)) = edge {
            if let Some(s) = visual.as_deref_mut() {
                s.path(voice.count, sight::Kind::Edge, point, dir);
            }
            let excess = (distance - d).max(0.);
            let mut gain = BANDS.map(|f| (3. + 40. * excess * f / AIR).sqrt().recip());
            if pressure.is_some() {
                gain[0] = 0.;
            }
            let speed = dot(outgoing, pose.velocity);
            let slope = (speed - dot(dir, ear.pose.velocity)) / (AIR + speed);
            voice.path(Path {
                key: 2,
                delay: distance * RATE / AIR,
                slope,
                band: mul(gain, amp / distance.max(1.)),
                side: dot(dir, ear.right).clamp(-1., 1.),
            });
        }
        if let Some((extra, share)) = pressure {
            if let Some(s) = visual.as_deref_mut() {
                s.path(voice.count, sight::Kind::Pressure, emitter, n);
            }
            voice.path(Path {
                key: 3,
                delay: (tau + extra) * RATE,
                slope,
                band: [share * amp / d.max(1.), 0., 0.],
                side: dot(n, ear.right).clamp(-1., 1.),
            });
        }
    }
    if cfg.echo {
        if early {
            room.echoes(
                scene,
                objects,
                listener,
                emitter,
                pose.velocity,
                ear,
                amp,
                &mut voice,
                visual.as_deref_mut(),
            );
        }
    }
    if let Some(s) = visual {
        s.finish(&voice);
    }
    voice
}
/// Find a visible edge of a blocker in the two transverse directions. A
/// diffracted ray has to clear both segments. The Fresnel path difference
/// determines frequency-dependent loss and the extra time of flight.
pub(super) fn bend(
    scene: &World,
    objects: &[Obstacle],
    o: V,
    source: V,
    n: V,
    d: f32,
) -> Option<(V, f32, V, V)> {
    let first = scene.cast(objects, o, n, d - 0.005, true);
    if first.n == 0 {
        return None;
    }
    let hit = first.list[0];
    let cross_axis = if n[2].abs() > 0.86 { [1., 0., 0.] } else { [0., 0., 1.] };
    let side = norm(cross(n, cross_axis));
    let up = cross(n, side);
    let mut best = None;
    let mut distance = f32::INFINITY;
    for axis in [side, mul(side, -1.), up, mul(up, -1.)] {
        let clear = |r| {
            let p = add(add(o, mul(n, hit.d)), mul(axis, r));
            let (a, b) = (sub(p, o), sub(source, p));
            if scene.cast(objects, o, norm(a), len(a) + 0.002, true).n == 0
                && scene.cast(objects, p, norm(b), len(b) - 0.005, true).n == 0
            {
                Some((a, b))
            } else {
                None
            }
        };
        let mut r = 0.1;
        while r <= 3.21 {
            if let Some((mut a, mut b)) = clear(r) {
                let mut low = 0.;
                let mut high = r;
                for _ in 0..5 {
                    let mid = (low + high) * 0.5;
                    if let Some((x, y)) = clear(mid) {
                        a = x;
                        b = y;
                        high = mid
                    } else {
                        low = mid
                    }
                }
                let length = len(a) + len(b);
                if length < distance {
                    distance = length;
                    best = Some((norm(a), length, norm(b), add(o, a)))
                }
                break;
            }
            r *= 2.;
        }
    }
    best
}
