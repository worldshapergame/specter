//! What a screen can show of a colour, and the codes that make it give that light: the tables of shaders/screen.slang.
//!
//! A colour comes as linear sRGB, white 1, as an eye used to the screen sees it there (CAM16, Li et al. 2017, at the
//! viewing conditions of a screen in a room). One the screen cannot show keeps how light it looks (J) and its hue (h),
//! and loses only colourfulness (M): squeezed smoothly from [`KNEE`] of the most the screen shows at that lightness and
//! hue, so that all beyond, out to the most colourful light Specter makes (of one of its eight wavelengths alone), keeps
//! its gradations. What lies within the knee is shown exactly as it is.
//!
//! The most the screen shows at a lightness and hue, and the most there is, are a table over both ([`EDGE_J`] by
//! [`EDGE_H`]): all else is worked out for each pixel. (A table of whole colours, 33 or even 65 to a side, is off by up to
//! ΔE2000 12 at the screen's edge; this one by at most about 0.6, and nothing within the knee.)
//!
//! Then each of red, green and blue becomes one of 256 codes: of the two around it the one or the other, each as often
//! as makes the light the screen gives, as its own curve says, that light on average. One threshold for each pixel, fixed
//! on the screen and the same for all three: so a grey stays grey, and where there is no light the code is 0.

use crate::Result;
use crate::gpu::{Gpu, Image};
use ash::vk;
use specter_core::appearance::Room;
use specter_core::display::{self, Display, Matrix};
use specter_core::spectral;
use std::f64::consts::PI;

/// How many lightnesses (J, 0 to 100) the edge table has.
pub const EDGE_J: usize = 129;
/// How many hues (h, from -π to π, both ends) the edge table has.
pub const EDGE_H: usize = 361;
/// From this share of the most a screen shows at a lightness and hue on, colourfulness is squeezed.
pub const KNEE: f64 = 0.95;
/// How sharply it is: the power of ACES's gamut compression (Academy, 2020), from the knee to the most there is.
pub const POWER: f64 = 1.2;
/// The codes of each of red, green and blue.
pub const CODES: usize = 256;
/// How many of the screen numbers there are of each kind: a row of what each code gives, a row of all else.
pub const NUMBERS: usize = 2 * CODES;

/// The light around a screen, as CIECAM02 and CAM16 take it: their F, c and N_c.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surround {
    pub factor: f64,
    pub impact: f64,
    pub induction: f64,
}

/// A dark room.
pub const DARK: Surround = Surround { factor: 0.8, impact: 0.525, induction: 0.8 };
/// A dim room: a screen at home in the evening.
pub const DIM: Surround = Surround { factor: 0.9, impact: 0.59, induction: 0.9 };
/// A room as light as the screen.
pub const AVERAGE: Surround = Surround { factor: 1.0, impact: 0.69, induction: 1.0 };

/// How the screen is looked at: as the appearance model's screen is (shaders/appearance.slang). Its white is D65 at
/// `white` cd/m²; the eye is used to a fifth of that (L_A), the background is 20 (Y_b), and the eye is wholly used to
/// the screen's white (D = 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewing {
    pub white: f64,
    pub surround: Surround,
}

impl Default for Viewing {
    fn default() -> Self {
        Viewing { white: 200.0, surround: DIM }
    }
}

impl Viewing {
    /// A screen whose white is `white` cd/m², in a room: as `SPECTER_SCREEN` and `SPECTER_ROOM` say.
    pub fn of(white: f32, room: Room) -> Viewing {
        let surround = match room {
            Room::Dark => DARK,
            Room::Dim => DIM,
            Room::Average => AVERAGE,
        };
        Viewing { white: f64::from(white), surround }
    }
}

/// CAM16's cone responses (M16), from CIE XYZ.
const M16: Matrix = [
    [0.401288, 0.650173, -0.051461],
    [-0.250268, 1.204414, 0.045854],
    [-0.002079, 0.048952, 0.953127],
];

/// How a colour looks: lightness J (0 to 100), colourfulness M, hue h (radians, -π to π).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub lightness: f64,
    pub colourful: f64,
    pub hue: f64,
}

/// CAM16 under one viewing, from and to linear sRGB (white 1).
#[derive(Debug, Clone)]
pub struct Cam16 {
    /// From linear sRGB to the cone responses, adapted: white is 100 in each.
    to_cones: Matrix,
    /// And back.
    from_cones: Matrix,
    /// F_L, the luminance level adaptation factor.
    level: f64,
    /// N_bb (= N_cb).
    induction: f64,
    /// A_w, the achromatic response to white.
    white: f64,
    /// c z, the power of lightness.
    power: f64,
    /// 50000/13 N_c N_cb.
    hue_scale: f64,
    /// (1.64 - 0.29^n)^0.73.
    chroma_scale: f64,
}

impl Cam16 {
    pub fn new(viewing: Viewing) -> Self {
        let adapting = viewing.white / 5.0;
        let k = 1.0 / (5.0 * adapting + 1.0);
        let k4 = k.powi(4);
        let level =
            0.2 * k4 * (5.0 * adapting) + 0.1 * (1.0 - k4).powi(2) * (5.0 * adapting).cbrt();
        let n: f64 = 20.0 / 100.0;
        let z = 1.48 + n.sqrt();
        let induction = 0.725 * n.powf(-0.2);
        let cones =
            display::times(&M16, &display::srgb_to_xyz()).map(|row| row.map(|value| value * 100.0));
        let white = display::apply(&cones, [1.0; 3]);
        let to_cones: Matrix =
            std::array::from_fn(|row| cones[row].map(|value| value * 100.0 / white[row]));
        let from_cones = display::inverse(&to_cones).unwrap_or(display::IDENTITY);
        let mut cam = Cam16 {
            to_cones,
            from_cones,
            level,
            induction,
            white: 1.0,
            power: viewing.surround.impact * z,
            hue_scale: 50000.0 / 13.0 * viewing.surround.induction * induction,
            chroma_scale: (1.64 - 0.29f64.powf(n)).powf(0.73),
        };
        cam.white = 3.05 * cam.response(100.0) * induction;
        cam
    }

    /// A cone signal after the eye's compression (without CAM16's +0.1, which cancels everywhere but in t).
    fn response(&self, x: f64) -> f64 {
        let f = (self.level * x.abs() / 100.0).powf(0.42);
        x.signum() * 400.0 * f / (f + 27.13)
    }

    fn unresponse(&self, y: f64) -> f64 {
        let y = y.clamp(-399.999, 399.999);
        y.signum() * 100.0 / self.level * (27.13 * y.abs() / (400.0 - y.abs())).powf(1.0 / 0.42)
    }

    pub fn forward(&self, rgb: [f64; 3]) -> Seen {
        let [r, g, b] = display::apply(&self.to_cones, rgb).map(|x| self.response(x));
        let a = r - 12.0 * g / 11.0 + b / 11.0;
        let yb = (r + g - 2.0 * b) / 9.0;
        let hue = yb.atan2(a);
        let achromatic = (2.0 * r + g + b / 20.0) * self.induction;
        let lightness = 100.0 * (achromatic / self.white).max(0.0).powf(self.power);
        let eccentric = 0.25 * ((hue + 2.0).cos() + 3.8);
        let t = self.hue_scale * eccentric * a.hypot(yb) / (r + g + 1.05 * b + 0.305);
        let chroma = t.max(0.0).powf(0.9) * (lightness / 100.0).sqrt() * self.chroma_scale;
        Seen { lightness, colourful: chroma * self.level.powf(0.25), hue }
    }

    pub fn inverse(&self, seen: Seen) -> [f64; 3] {
        let Seen { lightness, colourful, hue } = seen;
        if lightness <= 0.0 {
            return [0.0; 3];
        }
        let chroma = colourful / self.level.powf(0.25);
        let t = (chroma / ((lightness / 100.0).sqrt() * self.chroma_scale)).powf(1.0 / 0.9);
        let eccentric = 0.25 * ((hue + 2.0).cos() + 3.8);
        let achromatic = self.white * (lightness / 100.0).powf(1.0 / self.power);
        let p2 = achromatic / self.induction + 0.305;
        let (sin, cos) = hue.sin_cos();
        let gamma = if t > 0.0 {
            23.0 * p2 * t / (23.0 * self.hue_scale * eccentric + 11.0 * t * cos + 108.0 * t * sin)
        } else {
            0.0
        };
        let (a, b) = (gamma * cos, gamma * sin);
        let responses = [
            (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0 - 0.1,
            (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0 - 0.1,
            (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0 - 0.1,
        ];
        display::apply(&self.from_cones, responses.map(|y| self.unresponse(y)))
    }
}

/// The most colourful light Specter makes, as CIE XYZ, each as bright as Y = 1: its light is of eight wavelengths
/// ([`spectral::TO_COLOR`]), so that is light of one of them alone, or of two side by side (and of the first and last,
/// the purples): all else lies between.
fn locus() -> Vec<[f64; 3]> {
    let to_xyz = display::srgb_to_xyz();
    let bands: Vec<[f64; 3]> = (0..spectral::WAVELENGTHS.len())
        .map(|band| display::apply(&to_xyz, spectral::TO_COLOR.map(|row| f64::from(row[band]))))
        .collect();
    let mut all = Vec::new();
    for (band, one) in bands.iter().enumerate() {
        let next = bands[(band + 1) % bands.len()];
        let sum = |xyz: &[f64; 3]| xyz.iter().sum::<f64>();
        if sum(one) <= 0.0 || sum(&next) <= 0.0 {
            continue;
        }
        // (along the straight line between their colours)
        for step in 0..16 {
            let share = step as f64 / 16.0;
            let xyz: [f64; 3] = std::array::from_fn(|i| {
                (1.0 - share) * one[i] / sum(one) + share * next[i] / sum(&next)
            });
            if xyz[1] > 0.0 {
                all.push(xyz.map(|part| part / xyz[1]));
            }
        }
    }
    all
}

/// Squeezes a colourfulness, as a share of the most the screen shows (`x`), where the most there is lies at `most`: what
/// is below [`KNEE`] stays, `most` goes to 1, and all between smoothly between.
pub fn squeezed(x: f64, most: f64) -> f64 {
    if x <= KNEE {
        return x;
    }
    let most = most.max(1.0001);
    let room = (most - KNEE)
        / (((most - KNEE) / (1.0 - KNEE)).powf(POWER) - 1.0).max(1e-9).powf(1.0 / POWER);
    let d = (x - KNEE) / room;
    (KNEE + room * d / (1.0 + d.powf(POWER)).powf(1.0 / POWER)).min(1.0)
}

/// All shaders/screen.slang needs, for one screen.
#[derive(Debug, Clone)]
pub struct Tables {
    /// For each lightness (row) and hue (column): the most colourful the screen shows, and the most Specter makes.
    pub edge: Vec<[f32; 2]>,
    /// A row of the light each code gives (red, green, blue), then a row of all else (see `numbers`).
    pub numbers: Vec<[f32; 4]>,
    pub display: Display,
    pub viewing: Viewing,
    cam: Cam16,
    /// The light each code gives.
    lights: [Vec<f64>; 3],
}

impl Tables {
    pub fn new(display: &Display, viewing: Viewing) -> Self {
        let cam = Cam16::new(viewing);
        let edge = edge(&cam, &display.from_srgb);
        let lights: [Vec<f64>; 3] = std::array::from_fn(|channel| {
            (0..CODES)
                .map(|code| display.curves[channel].light(code as f64 / (CODES - 1) as f64))
                .collect()
        });
        let numbers = numbers(&cam, display, &lights);
        Tables { edge, numbers, display: display.clone(), viewing, cam, lights }
    }

    /// The most colourful the screen shows, and the most there is, at a lightness and hue: as the card reads the table.
    pub fn edge_at(&self, lightness: f64, hue: f64) -> [f64; 2] {
        let across =
            ((hue + PI) / (2.0 * PI) * (EDGE_H - 1) as f64).clamp(0.0, (EDGE_H - 1) as f64);
        let down = (lightness / 100.0 * (EDGE_J - 1) as f64).clamp(0.0, (EDGE_J - 1) as f64);
        let (x, y) = ((across as usize).min(EDGE_H - 2), (down as usize).min(EDGE_J - 2));
        let (fx, fy) = (across - x as f64, down - y as f64);
        let at = |x: usize, y: usize| self.edge[y * EDGE_H + x].map(f64::from);
        let mix =
            |a: [f64; 2], b: [f64; 2], f: f64| [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
        mix(mix(at(x, y), at(x + 1, y), fx), mix(at(x, y + 1), at(x + 1, y + 1), fx), fy)
    }

    /// What the screen is to show of a colour (linear sRGB, white 1), in its own linear red, green and blue: as the
    /// card does it (shaders/screen.slang's `shown`).
    pub fn shown(&self, c: [f64; 3]) -> [f64; 3] {
        self.shown_with(c, |seen| self.edge_at(seen.lightness, seen.hue))
    }

    /// The same, with the edge worked out for this colour alone: what the table stands for.
    pub fn shown_exactly(&self, c: [f64; 3]) -> [f64; 3] {
        self.shown_with(c, |seen| {
            let reach = self.edge_at(seen.lightness, seen.hue)[1];
            [
                most_shown(&self.cam, &self.display.from_srgb, seen.lightness.min(100.0), seen.hue),
                reach,
            ]
        })
    }

    fn shown_with(&self, c: [f64; 3], edge: impl Fn(Seen) -> [f64; 2]) -> [f64; 3] {
        let seen = self.cam.forward(c);
        if seen.lightness <= 0.0 {
            return [0.0; 3];
        }
        let seen = Seen { lightness: seen.lightness.min(100.0), ..seen };
        let [most, reach] = edge(seen);
        let most = most.max(1e-6);
        let x = seen.colourful / most;
        let shown = if x <= KNEE {
            display::apply(&self.display.from_srgb, c)
        } else {
            let colourful = squeezed(x, reach / most) * most;
            display::apply(&self.display.from_srgb, self.cam.inverse(Seen { colourful, ..seen }))
        };
        shown.map(|part| if part.is_finite() { part.clamp(0.0, 1.0) } else { 0.0 })
    }

    /// The light the screen gives for a code, as a share of its white.
    pub fn light(&self, channel: usize, code: u8) -> f64 {
        self.lights[channel][usize::from(code)]
    }

    /// The code for this light (the screen's own linear red, green or blue) where the pixel's threshold is this: as
    /// shaders/screen.slang's `screenCurve`.
    pub fn code(&self, channel: usize, light: f64, threshold: f64) -> u8 {
        let lights = &self.lights[channel];
        let below = lights[1..CODES - 1].partition_point(|given| *given <= light);
        let (low, high) = (lights[below], lights[below + 1]);
        let share = if high > low { ((light - low) / (high - low)).clamp(0.0, 1.0) } else { 0.0 };
        (below + usize::from(threshold < share)) as u8
    }

    pub fn cam(&self) -> &Cam16 {
        &self.cam
    }
}

/// The tables on the card: the edge, and the numbers.
pub(crate) fn images(gpu: &Gpu, tables: &Tables) -> Result<Vec<Image>> {
    let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
    let extent = vk::Extent2D { width: EDGE_H as u32, height: EDGE_J as u32 };
    let edge = gpu.image("screen edge", extent, vk::Format::R32G32_SFLOAT, 1, usage)?;
    let edge = crate::light::fill(gpu, edge, extent.into(), bytemuck::cast_slice(&tables.edge))?;
    let extent = vk::Extent2D { width: CODES as u32, height: (NUMBERS / CODES) as u32 };
    let numbers = gpu.image("screen numbers", extent, vk::Format::R32G32B32A32_SFLOAT, 1, usage)?;
    let numbers =
        crate::light::fill(gpu, numbers, extent.into(), bytemuck::cast_slice(&tables.numbers))?;
    Ok(vec![edge, numbers])
}

/// The threshold of a pixel: Jimenez's interleaved gradient noise (2014), as shaders/screen.slang has it.
pub fn threshold(x: u32, y: u32) -> f64 {
    let fract = |v: f32| v - v.floor();
    f64::from(fract(52.982_918 * fract(0.067_110_56 * x as f32 + 0.005_837_15 * y as f32)))
}

/// The most colourful a screen shows at this lightness and hue: where a colour of them leaves its red, green and blue.
fn most_shown(cam: &Cam16, from_srgb: &Matrix, lightness: f64, hue: f64) -> f64 {
    let lightness = lightness.clamp(1e-4, 100.0);
    let within = |colourful: f64| {
        let rgb = display::apply(from_srgb, cam.inverse(Seen { lightness, colourful, hue }));
        rgb.iter().all(|part| part.is_finite() && (-1e-7..=1.0 + 1e-7).contains(part))
    };
    let (mut low, mut high) = (0.0, 16.0);
    while within(high) && high < 1e4 {
        (low, high) = (high, high * 2.0);
    }
    for _ in 0..40 {
        let middle = (low + high) / 2.0;
        if within(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// The most colourful any light Specter makes is at each hue of the table, at this lightness: of [`locus`], each made as
/// light as that.
fn most_there_is(cam: &Cam16, locus: &[[f64; 3]], to_srgb: &Matrix, lightness: f64) -> Vec<f64> {
    let mut found: Vec<(f64, f64)> = Vec::with_capacity(locus.len());
    for xyz in locus {
        let rgb = display::apply(to_srgb, *xyz);
        let seen = |bright: f64| cam.forward(rgb.map(|part| part * bright));
        let (mut low, mut high) = (0.0, 1.0);
        while seen(high).lightness < lightness && high < 1e6 {
            (low, high) = (high, high * 2.0);
        }
        if seen(high).lightness < lightness {
            continue;
        }
        for _ in 0..44 {
            let middle = (low + high) / 2.0;
            if seen(middle).lightness < lightness {
                low = middle;
            } else {
                high = middle;
            }
        }
        let there = seen(high);
        found.push((there.hue, there.colourful));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    (0..EDGE_H)
        .map(|column| {
            let hue = -PI + 2.0 * PI * column as f64 / (EDGE_H - 1) as f64;
            let after = found.partition_point(|(h, _)| *h < hue);
            let count = found.len();
            if count == 0 {
                return 0.0;
            }
            // (around the circle)
            let (before, next) = (found[(after + count - 1) % count], found[after % count]);
            let (start, end) = (
                if after == 0 { before.0 - 2.0 * PI } else { before.0 },
                if after == count { next.0 + 2.0 * PI } else { next.0 },
            );
            let share = if end > start { (hue - start) / (end - start) } else { 0.0 };
            before.1 + (next.1 - before.1) * share
        })
        .collect()
}

/// The edge table, worked out on as many threads as the computer has (up to 8).
fn edge(cam: &Cam16, from_srgb: &Matrix) -> Vec<[f32; 2]> {
    let locus = locus();
    let to_srgb = display::inverse(&display::srgb_to_xyz()).unwrap_or(display::IDENTITY);
    let row = |down: usize| -> Vec<[f32; 2]> {
        let lightness = 100.0 * down as f64 / (EDGE_J - 1) as f64;
        if down == 0 {
            return vec![[0.0; 2]; EDGE_H];
        }
        let reach = most_there_is(cam, &locus, &to_srgb, lightness);
        (0..EDGE_H)
            .map(|column| {
                let hue = -PI + 2.0 * PI * column as f64 / (EDGE_H - 1) as f64;
                let most = most_shown(cam, from_srgb, lightness, hue);
                [most as f32, reach[column].max(most * 1.0001) as f32]
            })
            .collect()
    };
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get()).clamp(1, 8);
    let mut rows: Vec<Vec<[f32; 2]>> = vec![Vec::new(); EDGE_J];
    std::thread::scope(|scope| {
        let row = &row;
        let parts: Vec<_> = (0..threads)
            .map(|part| {
                scope.spawn(move || {
                    (part..EDGE_J)
                        .step_by(threads)
                        .map(|down| (down, row(down)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for part in parts {
            for (down, values) in part.join().unwrap_or_default() {
                rows[down] = values;
            }
        }
    });
    rows.into_iter()
        .flat_map(|row| if row.len() == EDGE_H { row } else { vec![[0.0; 2]; EDGE_H] })
        .collect()
}

/// The screen numbers: first what each code gives; then CAM16's matrices and numbers, the screen's matrix, how colours
/// are squeezed and where to start looking for a code (the order shaders/screen.slang reads them in).
fn numbers(cam: &Cam16, display: &Display, lights: &[Vec<f64>; 3]) -> Vec<[f32; 4]> {
    let mut numbers: Vec<[f32; 4]> = (0..CODES)
        .map(|code| [lights[0][code] as f32, lights[1][code] as f32, lights[2][code] as f32, 0.0])
        .collect();
    let to_screen = display::times(&display.from_srgb, &cam.from_cones);
    let rows =
        |matrix: &Matrix| matrix.map(|row| [row[0] as f32, row[1] as f32, row[2] as f32, 0.0]);
    numbers.extend(rows(&cam.to_cones));
    numbers.extend(rows(&to_screen));
    numbers.extend(rows(&display.from_srgb));
    numbers.push([cam.level, cam.induction, cam.white, cam.power].map(|n| n as f32));
    numbers.push([cam.hue_scale, cam.chroma_scale, cam.level.powf(0.25), KNEE].map(|n| n as f32));
    // (a code's light is near the code to this power: where looking starts)
    let power = |channel: usize| {
        let half = lights[channel][128];
        let power = half.ln() / (128.0 / 255.0f64).ln();
        if power.is_finite() && power > 0.2 { power } else { 2.2 }
    };
    numbers.push([POWER, power(0), power(1), power(2)].map(|n| n as f32));
    numbers.resize(NUMBERS, [0.0; 4]);
    numbers
}

/// CIELAB, of XYZ under this white.
pub fn lab(xyz: [f64; 3], white: [f64; 3]) -> [f64; 3] {
    let f: [f64; 3] = std::array::from_fn(|i| {
        let t = xyz[i] / white[i];
        if t > 216.0 / 24389.0 { t.cbrt() } else { (24389.0 / 27.0 * t + 16.0) / 116.0 }
    });
    [116.0 * f[1] - 16.0, 500.0 * (f[0] - f[1]), 200.0 * (f[1] - f[2])]
}

/// How far apart two colours look: CIEDE2000 (Sharma, Wu and Dalal's statement of it, 2005).
pub fn delta_e(one: [f64; 3], other: [f64; 3]) -> f64 {
    let ([l1, a1, b1], [l2, a2, b2]) = (one, other);
    let mean_chroma = (a1.hypot(b1) + a2.hypot(b2)) / 2.0;
    let seventh = mean_chroma.powi(7);
    let g = 0.5 * (1.0 - (seventh / (seventh + 25f64.powi(7))).sqrt());
    let (a1, a2) = (a1 * (1.0 + g), a2 * (1.0 + g));
    let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
    let hue = |b: f64, a: f64| {
        if a == 0.0 && b == 0.0 { 0.0 } else { b.atan2(a).to_degrees().rem_euclid(360.0) }
    };
    let (h1, h2) = (hue(b1, a1), hue(b2, a2));
    let dl = l2 - l1;
    let dc = c2 - c1;
    let mut dh = h2 - h1;
    if c1 * c2 == 0.0 {
        dh = 0.0;
    } else if dh > 180.0 {
        dh -= 360.0;
    } else if dh < -180.0 {
        dh += 360.0;
    }
    let dhh = 2.0 * (c1 * c2).sqrt() * (dh / 2.0).to_radians().sin();
    let l = (l1 + l2) / 2.0;
    let c = (c1 + c2) / 2.0;
    let h = if c1 * c2 == 0.0 {
        h1 + h2
    } else if (h1 - h2).abs() <= 180.0 {
        (h1 + h2) / 2.0
    } else if h1 + h2 < 360.0 {
        (h1 + h2 + 360.0) / 2.0
    } else {
        (h1 + h2 - 360.0) / 2.0
    };
    let t = 1.0 - 0.17 * (h - 30.0).to_radians().cos()
        + 0.24 * (2.0 * h).to_radians().cos()
        + 0.32 * (3.0 * h + 6.0).to_radians().cos()
        - 0.20 * (4.0 * h - 63.0).to_radians().cos();
    let turn = 30.0 * (-((h - 275.0) / 25.0).powi(2)).exp();
    let rc = 2.0 * (c.powi(7) / (c.powi(7) + 25f64.powi(7))).sqrt();
    let sl = 1.0 + 0.015 * (l - 50.0).powi(2) / (20.0 + (l - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * c;
    let sh = 1.0 + 0.015 * c * t;
    let rt = -(2.0 * turn).to_radians().sin() * rc;
    ((dl / sl).powi(2) + (dc / sc).powi(2) + (dhh / sh).powi(2) + rt * (dc / sc) * (dhh / sh))
        .sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 24 colours of the ColorChecker (ISO 17321-1, as Ohta measured them), each as light as it reflects of each
    /// wavelength, every 5 nm from 380 to 780: data/colour/colorchecker.csv.
    fn colorchecker() -> Vec<(String, Vec<f64>)> {
        let file = include_str!("../../../data/colour/colorchecker.csv");
        let mut lines = file.lines();
        let names: Vec<String> =
            lines.next().unwrap_or_default().split(',').skip(1).map(str::to_owned).collect();
        let rows: Vec<Vec<f64>> = lines
            .map(|line| line.split(',').skip(1).filter_map(|n| n.trim().parse().ok()).collect())
            .collect();
        names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                (name.clone(), rows.iter().map(|row| row.get(i).copied().unwrap_or(0.0)).collect())
            })
            .collect()
    }

    /// CIE 1931 XYZ of a reflectance (every 5 nm from 380 to 780) under a light (a function of the wavelength in nm), a
    /// perfect white being Y = 1.
    fn seen_under(reflects: &[f64], light: &dyn Fn(f64) -> f64) -> [f64; 3] {
        let file = include_str!("../../../data/spectral/cie.csv");
        let (mut xyz, mut white) = ([0.0; 3], 0.0);
        for (line, reflects) in file.lines().skip(1).zip(reflects) {
            let row: Vec<f64> = line.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            let power = light(row[0]);
            for (i, part) in xyz.iter_mut().enumerate() {
                *part += row[1 + i] * power * reflects;
            }
            white += row[2] * power;
        }
        xyz.map(|part| part / white)
    }

    /// Daylight D65, relative (CIE), at a wavelength in nm, from data/spectral/cie.csv.
    fn d65(nm: f64) -> f64 {
        let file = include_str!("../../../data/spectral/cie.csv");
        file.lines()
            .skip(1)
            .map(|line| line.split(',').filter_map(|n| n.trim().parse().ok()).collect::<Vec<f64>>())
            .find(|row| (row[0] - nm).abs() < 0.5)
            .map_or(0.0, |row| row[4])
    }

    fn tables() -> Tables {
        Tables::new(&Display::assumed(), Viewing::default())
    }

    /// A few thousand colours of all kinds: within the screen, and mixes of spectral colours at all brightnesses.
    fn colours(count: usize) -> Vec<[f64; 3]> {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let locus = locus();
        let to_srgb = display::inverse(&display::srgb_to_xyz()).unwrap();
        let mut all = Vec::new();
        for _ in 0..count {
            all.push(std::array::from_fn(|_| next().powi(2)));
            let picks: [usize; 3] =
                std::array::from_fn(|_| (next() * locus.len() as f64) as usize % locus.len());
            let weights: [f64; 3] = std::array::from_fn(|_| next().powi(4));
            let sum: f64 = weights.iter().sum::<f64>().max(1e-9);
            let bright = (0.002 + 0.998 * next()).powf(1.5);
            let xyz: [f64; 3] = std::array::from_fn(|i| {
                picks
                    .iter()
                    .zip(&weights)
                    .map(|(pick, weight)| locus[*pick][i] * weight)
                    .sum::<f64>()
                    / sum
                    * bright
            });
            all.push(display::apply(&to_srgb, xyz));
        }
        all
    }

    fn lab_of(rgb: [f64; 3]) -> [f64; 3] {
        let to_xyz = display::srgb_to_xyz();
        lab(display::apply(&to_xyz, rgb), display::apply(&to_xyz, [1.0; 3]))
    }

    #[test]
    fn there_and_back() {
        let cam = Cam16::new(Viewing::default());
        for rgb in colours(500) {
            let seen = cam.forward(rgb);
            if seen.lightness < 0.01 {
                continue;
            }
            let back = cam.inverse(seen);
            let off = (0..3).map(|i| (back[i] - rgb[i]).abs()).fold(0.0, f64::max);
            assert!(off < 1e-9, "{rgb:?} {back:?}");
        }
    }

    #[test]
    fn white_is_100() {
        let cam = Cam16::new(Viewing::default());
        let white = cam.forward([1.0; 3]);
        assert!((white.lightness - 100.0).abs() < 1e-9 && white.colourful < 1e-6, "{white:?}");
    }

    #[test]
    fn table_as_good_as_worked_out() {
        let tables = tables();
        let (mut sum, mut worst, mut count) = (0.0, 0.0f64, 0.0);
        for rgb in colours(10000) {
            let off = delta_e(lab_of(tables.shown_exactly(rgb)), lab_of(tables.shown(rgb)));
            (sum, worst, count) = (sum + off, worst.max(off), count + 1.0);
        }
        eprintln!("table against worked out: mean ΔE2000 {:.4}, most {worst:.3}", sum / count);
        assert!(sum / count < 0.01 && worst < 1.0, "{} {worst}", sum / count);
    }

    #[test]
    fn within_the_knee_unchanged() {
        let tables = tables();
        let mut kept = 0;
        for rgb in colours(3000) {
            let seen = tables.cam.forward(rgb);
            let [most, _] = tables.edge_at(seen.lightness.min(100.0), seen.hue);
            if seen.lightness > 0.0 && seen.colourful <= KNEE * most {
                let shown = tables.shown(rgb);
                assert!(
                    (0..3).all(|i| (shown[i] - rgb[i].clamp(0.0, 1.0)).abs() < 1e-12),
                    "{rgb:?} {shown:?}"
                );
                kept += 1;
            }
        }
        assert!(kept > 2000, "{kept}");
    }

    #[test]
    fn beyond_stays_apart() {
        // Two colours beyond the screen, one 5% more colourful than the other, still look apart
        let tables = tables();
        let cam = &tables.cam;
        for hue in [-2.5f64, -1.0, 0.5, 1.5, 2.8] {
            let [most, reach] = tables.edge_at(50.0, hue);
            let colour = |colourful: f64| cam.inverse(Seen { lightness: 50.0, colourful, hue });
            let a = (most * 1.2).min(reach * 0.9);
            let off =
                delta_e(lab_of(tables.shown(colour(a))), lab_of(tables.shown(colour(a * 1.05))));
            assert!(off > 0.005, "{hue}: {off}");
        }
    }

    #[test]
    fn colorchecker_in_daylight() {
        let tables = tables();
        let (mut sum, mut worst) = (0.0, (0.0f64, String::new()));
        let to_srgb = display::inverse(&display::srgb_to_xyz()).unwrap();
        let white = display::apply(&display::srgb_to_xyz(), [1.0; 3]);
        let chart = colorchecker();
        // (the screen's white is daylight's: D65 as these sums have it goes to sRGB's own white)
        let daylight = seen_under(&[1.0; 81], &d65);
        for (name, reflects) in &chart {
            let xyz = seen_under(reflects, &d65);
            let xyz = std::array::from_fn(|i| xyz[i] * white[i] / daylight[i]);
            let shown = tables.shown(display::apply(&to_srgb, xyz));
            let off = delta_e(lab(xyz, white), lab_of(shown));
            sum += off;
            if off > worst.0 {
                worst = (off, name.clone());
            }
        }
        let mean = sum / chart.len() as f64;
        eprintln!("ColorChecker: mean ΔE2000 {mean:.3}, most {:.2} ({})", worst.0, worst.1);
        assert!(mean < 0.15 && worst.0 < 2.5, "{mean} {worst:?}");
    }

    #[test]
    fn codes_give_the_light() {
        let tables = tables();
        for light in [0.0, 1e-5, 1e-4, 0.001, 0.003, 0.01, 0.05, 0.18, 0.5, 0.9, 0.999, 1.0] {
            let mut sum = 0.0;
            for y in 0..64 {
                for x in 0..64 {
                    sum += tables.light(0, tables.code(0, light, threshold(x, y)));
                }
            }
            let mean = sum / 4096.0;
            let below = tables.code(0, light, 1.0);
            let step = tables.light(0, below.saturating_add(1)) - tables.light(0, below);
            assert!((mean - light).abs() <= 0.02 * step + 1e-12, "{light}: {mean}");
        }
        assert!((0..64).all(|x| tables.code(0, 0.0, threshold(x, 7)) == 0));
        assert_eq!(tables.code(1, 1.0, 0.999), 255);
        // (gamma 2.2: what a code gives)
        assert!((tables.light(2, 128) - (128.0f64 / 255.0).powf(2.2)).abs() < 1e-12);
    }

    #[test]
    fn grey_stays_grey() {
        let tables = tables();
        for value in [0.0, 0.0007, 0.02, 0.18, 0.6, 1.0] {
            let shown = tables.shown([value; 3]);
            for (x, y) in [(0, 0), (5, 9), (100, 3)] {
                let codes = [0, 1, 2].map(|i| tables.code(i, shown[i], threshold(x, y)));
                assert!(codes[0] == codes[1] && codes[1] == codes[2], "{value}: {codes:?}");
            }
        }
    }

    #[test]
    fn numbers_fit() {
        let tables = tables();
        assert_eq!(tables.numbers.len(), NUMBERS);
        assert_eq!(tables.edge.len(), EDGE_J * EDGE_H);
        assert!(tables.edge.iter().all(|[most, reach]| most.is_finite() && reach >= most));
    }
}
