//! Upload the last complete acoustic volume. Only optical reprojection
//! and colour mapping run in the display pass.
use ash::vk;
use specter_audio::{V, volume};
use specter_core::{say, scene::Camera};
use std::time::Instant;
type Word = [f32; 4];
pub(super) const MAX: usize =
    10 + volume::MAX_GRIDS + volume::LAYERS + volume::SIZE * (volume::LAYERS + volume::FLOWS);
fn word(a: V, f: f32) -> Word {
    [a[0], a[1], a[2], f]
}
fn mul(a: V, x: f32) -> V {
    a.map(|v| v * x)
}
pub(super) struct Drawing {
    data: Vec<Word>,
    generation: u64,
    lens: u8,
    width: f32,
    report: bool,
    details: bool,
    last: Instant,
    micros: u64,
    n: u64,
    age: u64,
    prev: u64,
    observed: Vec<u64>,
}
impl Drawing {
    pub fn new() -> Self {
        Self {
            data: Vec::with_capacity(MAX),
            generation: u64::MAX,
            lens: 0,
            width: 1.,
            report: std::env::var_os("SPECTER_AUDIO_STATS").is_some(),
            details: std::env::var_os("SPECTER_FIELD_LOG").is_some(),
            last: Instant::now(),
            micros: 0,
            n: 0,
            age: 0,
            prev: 0,
            observed: Vec::new(),
        }
    }
    fn lens(&mut self) {
        let generation = specter_settings::generation();
        if self.generation == generation {
            return;
        }
        self.generation = generation;
        let var = specter_settings::var;
        self.lens = if var("SPECTER_WIDE").as_deref() == Some("off") {
            0
        } else {
            match var("SPECTER_LENS").as_deref() {
                Some("panini") => 2,
                Some("cylinder") => 3,
                Some("stereo") => 4,
                _ => 1,
            }
        };
        let half = 0.5
            * var("SPECTER_FOV").and_then(|s| s.parse::<f32>().ok()).unwrap_or(190.).to_radians();
        self.width = if self.lens == 3 { half } else { 2. * (half * 0.5).tan() };
    }
    pub fn paint(
        &mut self,
        c: Camera,
        recorded: Camera,
        extent: vk::Extent2D,
        traced: [u32; 2],
        zoom: [f32; 2],
        timing: &mut super::timing::Feedback,
    ) -> &[Word] {
        let start = Instant::now();
        self.data.clear();
        self.lens();
        let goal = timing.plan();
        let Some(p) = volume::latest(goal) else {
            return &self.data;
        };
        if p.at.elapsed().as_secs_f32() > 0.3 {
            return &self.data;
        }
        let ear = p.receiver(goal);
        if !p.active && ear.layers[0][3] <= 0. {
            return &self.data;
        }
        timing.sample = ear.tick;
        let [w, h] = [extent.width as f32, extent.height as f32];
        let width = if self.lens == 0 { c.tangent[0] * zoom[1] } else { self.width * zoom[0] };
        let height = if self.lens == 0 { c.tangent[1] * zoom[1] } else { width * h / w };
        self.data.extend([
            [1. / w, 1. / h, traced[0] as f32, traced[1] as f32],
            word(mul(c.position, p.units.recip()), 1. / p.units),
            word(c.forward, self.lens as f32),
            word(c.right, width),
            word(c.up, height),
            word(recorded.forward, 0.),
            word(recorded.right, 0.),
            word(recorded.up, 0.),
            [
                volume::XY as f32,
                volume::Z as f32,
                volume::GRID as f32,
                (p.grids.len() * volume::GRID) as f32,
            ],
            [
                p.grids.len() as f32,
                (10 + volume::LAYERS + p.grids.len()) as f32,
                u8::from(p.directions) as f32,
                0.,
            ],
        ]);
        self.data.extend_from_slice(&ear.layers);
        self.data.extend_from_slice(&p.grids);
        let grid_base = self.data.len();
        self.data.extend_from_slice(&p.data);
        for (i, sample) in ear.layers.iter().enumerate() {
            self.data[grid_base + i * p.grids.len() * volume::GRID + volume::EAR_CELL] = *sample;
        }
        if self.report {
            let now = volume::clock();
            self.age += goal.abs_diff(p.tick);
            self.micros += start.elapsed().as_micros() as u64;
            self.n += 1;
            if self.details && self.prev != ear.tick {
                say!(
                    "shown: field={} clock={} ear={:?} power={:?} spatial={} layers={:?}",
                    ear.tick,
                    now,
                    p.ear,
                    ear.power,
                    p.tick,
                    ear.layers
                );
                self.observed.retain(|v| p.onsets(ear.tick).any(|(id, _)| id == *v));
                for (id, tick) in p.onsets(ear.tick) {
                    if !self.observed.contains(&id) && ear.layers[0][3] > 0. {
                        say!(
                            "arrival: id={} pcm={} field={} submitted={} ear={:?}",
                            id,
                            tick,
                            ear.tick,
                            now,
                            ear.power
                        );
                        self.observed.push(id);
                    }
                }
                self.prev = ear.tick;
            }
            if self.last.elapsed().as_secs_f32() >= 2. {
                say!(
                    "field: display frames={} pack_us={} target_error_ms={:.3}",
                    self.n,
                    self.micros / self.n,
                    self.age as f32 / (self.n as f32 * 48.)
                );
                self.age = 0;
                self.micros = 0;
                self.n = 0;
                self.last = Instant::now();
            }
        }
        &self.data
    }
}
