//! What the eye, or a camera, does to light on its way in, before anything sees it: by the optics of each, not by
//! pictures of what they do.
//!
//! - **Where a point's light lands** (its spread): an opening spreads each wavelength of it as the wave optics of that
//!   opening say (Fraunhofer: the Airy rings of a round pupil, the rays of an iris of straight-ish blades). The eye adds
//!   what was measured of real eyes: the CIE's glare spread function (CIE 146:2002, Vos and van den Berg), with its
//!   sharpest part given to the pupil's own diffraction, and the eye's chromatic aberration (Thibos 1992). A camera lens
//!   adds the glare that its glass scatters and reflects.
//! - **A lens's focus** (thin lens), and how a camera's moves.
//! - **What its glass does to colours**: each wavelength is bent a little differently (Sellmeier, Schott's catalogue),
//!   and what one kind of glass leaves another does not take away all of.
//! - **A sensor**: what light gives so many electrons, and the noise of counting them.
//!
//! Angles are in radians, distances in metres, unless said otherwise.

use std::f64::consts::PI;
use std::sync::OnceLock;

// ----- Wavelengths, and the colours they make -----

/// How many wavelengths a spread is worked out at, evenly between 400 and 700 nm.
pub const SAMPLES: usize = 16;

/// In nanometres.
pub fn wavelength(sample: usize) -> f64 {
    400.0 + (sample as f64 + 0.5) * 300.0 / SAMPLES as f64
}

/// From XYZ to the red, green and blue of the traced picture (ITU-R BT.2020, linear).
const FROM_XYZ: [[f64; 3]; 3] = [
    [1.7166512, -0.3556708, -0.2533663],
    [-0.6666844, 1.6164812, 0.0157685],
    [0.0176399, -0.0427706, 0.9421031],
];

/// The rows of data/spectral/cie.csv: nm, x, y, z, D65.
fn cie() -> &'static [[f64; 5]] {
    static ROWS: OnceLock<Vec<[f64; 5]>> = OnceLock::new();
    ROWS.get_or_init(|| {
        include_str!("../../../data/spectral/cie.csv")
            .lines()
            .skip(1)
            .map(|line| {
                let mut numbers =
                    line.split(',').map(|number| number.trim().parse().unwrap_or(0.0));
                std::array::from_fn(|_| numbers.next().unwrap_or(0.0))
            })
            .collect()
    })
}

/// A column of the CIE table at any wavelength, between its rows.
fn cie_at(nm: f64, column: usize) -> f64 {
    let rows = cie();
    let first = rows[0][0];
    let step = rows[1][0] - first;
    let at = ((nm - first) / step).clamp(0.0, (rows.len() - 1) as f64);
    let below = (at.floor() as usize).min(rows.len() - 2);
    let part = at - below as f64;
    rows[below][column] * (1.0 - part) + rows[below + 1][column] * part
}

/// How much each channel (red, green, blue) has of daylight at each wavelength, the parts of each adding to 1: what of a
/// channel's light is spread as that wavelength spreads. (What a channel takes below 0 is left out.)
pub fn shares() -> &'static [[f64; SAMPLES]; 3] {
    static SHARES: OnceLock<[[f64; SAMPLES]; 3]> = OnceLock::new();
    SHARES.get_or_init(|| {
        let mut shares = [[0.0; SAMPLES]; 3];
        let wide = 300.0 / SAMPLES as f64;
        for sample in 0..SAMPLES {
            // Each sample stands for the wavelengths around it, a nanometre at a time
            for step in 0..wide.round() as usize {
                let nm = wavelength(sample) - wide / 2.0 + step as f64 + 0.5;
                let xyz = [1, 2, 3].map(|column| cie_at(nm, column) * cie_at(nm, 4));
                for (channel, row) in shares.iter_mut().zip(&FROM_XYZ) {
                    let part: f64 = row.iter().zip(&xyz).map(|(a, b)| a * b).sum();
                    channel[sample] += part.max(0.0);
                }
            }
        }
        for channel in &mut shares {
            let sum: f64 = channel.iter().sum();
            channel.iter_mut().for_each(|share| *share /= sum);
        }
        shares
    })
}

// ----- Bessel functions (Numerical Recipes' rational fits, good to 1 part in 10^8) -----

fn j0(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 8.0 {
        let y = x * x;
        let a = 57568490574.0
            + y * (-13362590354.0
                + y * (651619640.7 + y * (-11214424.18 + y * (77392.33017 + y * -184.9052456))));
        let b = 57568490411.0
            + y * (1029532985.0 + y * (9494680.718 + y * (59272.64853 + y * (267.8532712 + y))));
        a / b
    } else {
        let z = 8.0 / ax;
        let y = z * z;
        let xx = ax - 0.785398164;
        let a = 1.0
            + y * (-0.1098628627e-2
                + y * (0.2734510407e-4 + y * (-0.2073370639e-5 + y * 0.2093887211e-6)));
        let b = -0.1562499995e-1
            + y * (0.1430488765e-3
                + y * (-0.6911147651e-5 + y * (0.7621095161e-6 - y * 0.934935152e-7)));
        (std::f64::consts::FRAC_2_PI / ax).sqrt() * (xx.cos() * a - z * xx.sin() * b)
    }
}

fn j1(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 8.0 {
        let y = x * x;
        let a = x
            * (72362614232.0
                + y * (-7895059235.0
                    + y * (242396853.1
                        + y * (-2972611.439 + y * (15704.48260 + y * -30.16036606)))));
        let b = 144725228442.0
            + y * (2300535178.0 + y * (18583304.74 + y * (99447.43394 + y * (376.9991397 + y))));
        a / b
    } else {
        let z = 8.0 / ax;
        let y = z * z;
        let xx = ax - 2.356194491;
        let a = 1.0
            + y * (0.183105e-2
                + y * (-0.3516396496e-4 + y * (0.2457520174e-5 + y * -0.240337019e-6)));
        let b = 0.04687499995
            + y * (-0.2002690873e-3
                + y * (0.8449199096e-5 + y * (-0.88228987e-6 + y * 0.105787412e-6)));
        let ans = (std::f64::consts::FRAC_2_PI / ax).sqrt() * (xx.cos() * a - z * xx.sin() * b);
        if x < 0.0 { -ans } else { ans }
    }
}

// ----- A round opening: the Airy pattern -----
//
// Angles here are in units of the wavelength over the opening's width (u = θ·D/λ); light is a share of all per u².

/// The share of a point's light per u² this far from where it lands, through a round opening (Airy).
pub fn airy(u: f64) -> f64 {
    let x = PI * u;
    if x < 1e-6 {
        return PI / 4.0;
    }
    let a = 2.0 * j1(x) / x;
    PI / 4.0 * a * a
}

/// The share of a point's light within this far (Rayleigh).
pub fn airy_within(u: f64) -> f64 {
    let x = PI * u;
    1.0 - j0(x).powi(2) - j1(x).powi(2)
}

/// From here on the rings are told by what they hold on average: any cell larger than one and any spread of wavelengths
/// sees no more of them.
const RINGS_END: f64 = 10.5;

/// The rings' average far out, a share per u²: 1/(π³u³), made to keep exactly what lies outside `RINGS_END`.
fn airy_far(u: f64) -> f64 {
    static SCALE: OnceLock<f64> = OnceLock::new();
    let scale = *SCALE.get_or_init(|| (1.0 - airy_within(RINGS_END)) * PI * PI * RINGS_END / 2.0);
    scale / (PI * PI * PI * u * u * u)
}

/// The Airy pattern, its rings averaged out from `RINGS_END` on.
fn airy_smooth(u: f64) -> f64 {
    if u <= RINGS_END { airy(u) } else { airy_far(u) }
}

/// What of it lies within u.
fn airy_smooth_within(u: f64) -> f64 {
    if u <= RINGS_END {
        airy_within(u)
    } else {
        let scale = airy_far(1.0) * PI * PI * PI;
        airy_within(RINGS_END) + scale * 2.0 / (PI * PI) * (1.0 / RINGS_END - 1.0 / u)
    }
}

/// The Airy pattern of a lens that spreads each point over a disc of radius `b` too (out of focus by so much): the two
/// one after the other, a share per u² at u.
fn defocused_exactly(u: f64, b: f64) -> f64 {
    if b < 1e-3 {
        return airy_smooth(u);
    }
    let area = PI * b * b;
    if u < 1e-9 {
        return airy_smooth_within(b) / area;
    }
    // What lies all within the disc, and then the rings around the point that cross its edge
    let inside = if u < b { airy_smooth_within(b - u) } else { 0.0 };
    let (low, high) = ((u - b).abs(), u + b);
    let rings = (high.min(RINGS_END) - low).max(0.0);
    let steps = (48.0 + 8.0 * rings).min(600.0) as usize;
    let (middle, half) = ((low + high) / 2.0, (high - low) / 2.0);
    let mut across = 0.0;
    for step in 0..steps {
        let t = (step as f64 + 0.5) * PI / steps as f64;
        let r = middle - half * t.cos();
        let cos = ((u * u + r * r - b * b) / (2.0 * u * r)).clamp(-1.0, 1.0);
        across += airy_smooth(r) * 2.0 * cos.acos() * r * half * t.sin();
    }
    (inside + across * PI / steps as f64) / area
}

/// Discs the table below is worked out for: 0.25 doubling every 4 steps.
const DISCS: usize = 41;
/// Places along each: evenly to `FAR_OUT` disc radii and 24 more.
const ALONG: usize = 512;
const FAR_OUT: f64 = 3.0;

fn disc(step: usize) -> f64 {
    0.25 * 2f64.powf(step as f64 / 4.0)
}

fn reach(b: f64) -> f64 {
    FAR_OUT * b + 24.0
}

/// `defocused_exactly` worked out once, at so many places for each of `DISCS`.
fn defocused_table() -> &'static Vec<f32> {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = Vec::with_capacity(DISCS * ALONG);
        for step in 0..DISCS {
            let b = disc(step);
            table.extend(
                (0..ALONG).map(|at| {
                    defocused_exactly(at as f64 * reach(b) / (ALONG - 1) as f64, b) as f32
                }),
            );
        }
        table
    })
}

/// The same, from the table: far out, the rings' average spread over the disc (1 + 9b²/8u² of it).
pub fn defocused(u: f64, b: f64) -> f64 {
    let first = disc(0);
    if b < first {
        // Between in focus and the first disc of the table
        let part = b / first;
        return airy_smooth(u) * (1.0 - part) + defocused(u, first) * part;
    }
    let last = disc(DISCS - 1);
    if b > last {
        // Much wider than the rings: the same shape, larger
        let scale = b / last;
        return defocused(u / scale, last) / (scale * scale);
    }
    let at = (4.0 * (b / first).log2()).min((DISCS - 1) as f64 - 1e-9);
    let below = at.floor() as usize;
    let part = at - below as f64;
    let read = |step: usize| {
        let b = disc(step);
        let end = reach(b);
        if u >= end {
            return airy_far(u) * (1.0 + 9.0 * b * b / (8.0 * u * u));
        }
        let place = u / end * (ALONG - 1) as f64;
        let low = place.floor() as usize;
        let row = &defocused_table()[step * ALONG..];
        let high = (low + 1).min(ALONG - 1);
        let p = place - low as f64;
        row[low] as f64 * (1.0 - p) + row[high] as f64 * p
    };
    read(below) * (1.0 - part) + read((below + 1).min(DISCS - 1)) * part
}

// ----- The eye -----

/// What lies this many degrees from a point an eye looks at, per steradian, for each steradian of it that is lit: the
/// CIE's general disability glare equation (CIE 146:2002). Its parts: the sharpest, the near and what the eye's media and
/// the back of the eye scatter. `pigment`: 0 for very dark eyes, 0.5 brown, 1 blue-green, 1.2 very light blue.
pub fn cie_spread(degrees: f64, age: f64, pigment: f64) -> [f64; 3] {
    let t = degrees;
    let older = (age / 70.0).powi(4);
    let sharp = 1.0 - 0.08 * older;
    let q = 1.0 + (t / 0.1).powi(2);
    [
        sharp * 9.2e6 / (1.0 + (t / 0.0046).powi(2)).powf(1.5),
        sharp * 1.5e5 / (1.0 + (t / 0.045).powi(2)).powf(1.5),
        (1.0 + 1.6 * older)
            * (400.0 / q + 3e-8 * t * t + pigment * (1300.0 / q.powf(1.5) + 0.8 / q.sqrt()))
            + 2.5e-3 * pigment,
    ]
}

/// What of all the light each part of `cie_spread` holds, over every direction.
pub fn cie_parts(age: f64, pigment: f64) -> [f64; 3] {
    // Steps that double every 64, from a ten-thousandth of a degree to the back of the head
    let mut parts = [0.0; 3];
    let (from, steps) = (1e-5f64, 64.0 * (180.0f64 / 1e-5).log2());
    let mut below = 0.0;
    for step in 0..=steps as usize {
        let degrees = (from * 2f64.powf(step as f64 / 64.0)).min(180.0);
        let (middle, wide) = ((below + degrees) / 2.0, degrees - below);
        let steradians = 2.0 * PI * middle.to_radians().sin() * wide.to_radians();
        let spread = cie_spread(middle, age, pigment);
        for (part, each) in parts.iter_mut().zip(spread) {
            *part += each * steradians;
        }
        below = degrees;
    }
    parts
}

/// How much more the eye's lens bends light of this wavelength (nm) than at 570 nm, in dioptres: its chromatic
/// aberration, as Thibos et al. (1992) measured it ("chromatic eye").
pub fn eye_bends(nm: f64) -> f64 {
    let bends = |nm: f64| 1.68524 - 633.46 / (nm - 214.102);
    bends(570.0) - bends(nm)
}

/// The eye that sees a picture: its pupil (diameter in metres), its age in years and how dark its iris is (as
/// `cie_spread`), and whether its lens's fibres ring lights with a halo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    pub pupil: f64,
    pub age: f64,
    pub pigment: f64,
    pub halo: bool,
}

/// The eye's lens is grown of fibres laid out from its middle, about this wide (metres); light diffracts off them as off
/// a grating, into a ring wavelength / width from a light: the lenticular halo (Simpson 1953), seen round lights in the
/// dark at about 3.5° in yellow, red outside, blue inside.
pub const FIBRE: f64 = 9.4e-6;
/// How much the fibres' widths differ, over their width: how wide the ring is.
pub const FIBRE_SPREAD: f64 = 0.1;
/// The share of the light the fibres put into the ring, with the pupil open as wide as it goes: faint, an estimate
/// (Simpson saw it only round small bright lights against the dark).
pub const HALO: f64 = 0.002;
/// Above this pupil diameter in metres, additional peripheral fibres contribute to the ring.
pub const HALO_FROM: f64 = 3e-3;

/// The share of the light an eye's lens puts into its halo.
pub fn halo_share(eye: &Eye) -> f64 {
    if !eye.halo {
        return 0.0;
    }
    // A display cannot reproduce the eye's own response to a bright
    // source. Keep a weak ring through a constricted pupil as well.
    let open = (1.0 - (HALO_FROM / eye.pupil.max(1e-6)).powi(2)).max(0.0);
    HALO * (0.18 + 0.82 * open)
}

/// The lenticular halo's light at this angle (radians) from a light, per steradian, as a share of the light, at this
/// wavelength (nm): a ring at wavelength / FIBRE, as wide as the fibres differ.
pub fn halo_at(angle: f64, nm: f64) -> f64 {
    let middle = nm * 1e-9 / FIBRE;
    let sigma = FIBRE_SPREAD * middle;
    let apart = (angle - middle) / sigma;
    (-0.5 * apart * apart).exp() / ((2.0 * PI).powf(1.5) * middle * sigma)
}

/// Pigments for `Eye::pigment`, by the colour of the iris.
pub const PIGMENTS: [(&str, f64); 4] =
    [("dark", 0.0), ("brown", 0.5), ("blue-green", 1.0), ("light blue", 1.2)];

// ----- The camera -----

/// A lens's iris of rounded blades: each blade's edge an arc as round as the lens at its widest (as they are made),
/// the blades as far in as the opening wanted. Lengths in any unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Iris {
    pub blades: u32,
    /// The radius of the opening at its widest: the blades' edges are arcs this round.
    pub widest: f64,
    /// How far in the blades reach now: the radius of the largest circle in the opening.
    pub inner: f64,
}

impl Iris {
    /// How far each blade's arc has its middle from the lens's.
    fn off(&self) -> f64 {
        self.widest - self.inner
    }

    /// How far from the middle the corners between blades are.
    pub fn corner(&self) -> f64 {
        let (r, c, half) = (self.widest, self.off(), PI / self.blades as f64);
        -c * half.cos() + (r * r - c * c * half.sin().powi(2)).sqrt()
    }

    /// Half the range of ways each blade's edge faces.
    pub fn faces(&self) -> f64 {
        (self.corner() * (PI / self.blades as f64).sin() / self.widest).clamp(-1.0, 1.0).asin()
    }

    pub fn area(&self) -> f64 {
        let (r, c, d) = (self.widest, self.off(), self.faces());
        self.blades as f64 * (d * r * r - c * r * d.sin())
    }

    pub fn perimeter(&self) -> f64 {
        2.0 * self.blades as f64 * self.faces() * self.widest
    }

    /// The iris open as far as an opening of this area.
    pub fn opened(blades: u32, widest: f64, area: f64) -> Iris {
        let (mut low, mut high) = (0.0, widest);
        for _ in 0..60 {
            let inner = (low + high) / 2.0;
            if (Iris { blades, widest, inner }).area() < area { low = inner } else { high = inner }
        }
        Iris { blades, widest, inner: (low + high) / 2.0 }
    }

    /// How much more of the light that its edges spread goes this way (angle on the picture, from the blade whose
    /// edge faces 0) than on average: the edges spread light at right angles to them, so where they are straighter, more
    /// (stationary phase: by the edge's radius of curvature where it faces this way and where it faces the other way).
    pub fn rays(&self, angle: f64) -> f64 {
        let (n, d) = (self.blades as f64, self.faces());
        let each = 2.0 * PI / n;
        let on = |angle: f64| {
            let from = angle.rem_euclid(each);
            if from.min(each - from) <= d { 1.0 } else { 0.0 }
        };
        PI * (on(angle) + on(angle + PI)) / (2.0 * n * d)
    }
}

/// How much of a disc of radius `a` another of radius `b`, its middle `apart` away, covers.
pub fn overlap(a: f64, b: f64, apart: f64) -> f64 {
    if apart >= a + b {
        return 0.0;
    }
    if apart <= (a - b).abs() {
        return (b.min(a) / a).powi(2);
    }
    let alpha = ((apart * apart + a * a - b * b) / (2.0 * apart * a)).clamp(-1.0, 1.0).acos();
    let beta = ((apart * apart + b * b - a * a) / (2.0 * apart * b)).clamp(-1.0, 1.0).acos();
    let lens =
        a * a * (alpha - alpha.sin() * alpha.cos()) + b * b * (beta - beta.sin() * beta.cos());
    lens / (PI * a * a)
}

/// Sensors a camera may have: their names, width (mm) and how many pixels across.
pub const SENSORS: [(&str, f64, f64); 4] = [
    ("full frame", 36.0, 6000.0),
    ("APS-C", 23.5, 6000.0),
    ("1-inch", 13.2, 5472.0),
    ("phone", 6.4, 4000.0),
];

/// The widest the lens opens: f-number.
pub const WIDEST: f64 = 2.8;
/// How far its exit pupil is in front of the sensor, in focal lengths (the light reaches the picture's edges less aslant
/// than it came in).
pub const EXIT_PUPIL: f64 = 3.0;

/// Of the light that comes to a lens, how much a good coated one lets through.
pub const LENS_PASSES: f64 = 0.9;

/// How much of the light that comes through a coated camera lens it spreads over the picture: by what its glass
/// scatters (Harvey: falling as the square of the angle, from `SCATTER_FROM` on), and by what reflects between its
/// surfaces, evenly. Together they are the 2 % that ISO 9358 measures as veiling glare of a good coated lens.
pub const SCATTERED: f64 = 0.01;
pub const REFLECTED: f64 = 0.01;
pub const SCATTER_FROM: f64 = 2e-4;

/// A camera: its sensor (width in metres, pixels across), the opening of its lens as an f-number, and its iris.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub sensor: f64,
    pub pixels: f64,
    pub f_number: f64,
    pub blades: u32,
    /// Whether the brightest ghosts of its lens are drawn (`ghosts`): their light is then taken from what reflects
    /// between its surfaces evenly.
    pub ghosts: bool,
}

impl Camera {
    /// The lens's focal length (m) where the picture is so wide (the tangent of half its width) and is in focus so far.
    pub fn focal(&self, tangent: f64, focused: f64) -> f64 {
        // What it is focused on is drawn as far behind the lens as the sensor is: 1/f = 1/far + 1/behind
        let behind = self.sensor / (2.0 * tangent);
        behind * focused / (focused + behind)
    }

    /// How wide its opening is, as seen from in front (m).
    pub fn opening(&self, tangent: f64, focused: f64) -> f64 {
        self.focal(tangent, focused) / self.f_number
    }

    /// Its iris now, in units of the widest radius.
    pub fn iris(&self) -> Iris {
        let open = WIDEST / self.f_number;
        Iris::opened(self.blades, 1.0, PI * open * open)
    }
}

/// How wide (an angle) a point this far is spread, through an opening this wide focused so far: in front of the lens,
/// as it is drawn (thin lens).
pub fn blur_angle(opening: f64, focused: f64, far: f64) -> f64 {
    opening * (1.0 / far - 1.0 / focused).abs()
}

/// How a camera's focus moves: so long after it saw where to (its delay), at most so fast, in dioptres a second, and
/// slowing as it comes near (no overshoot).
#[derive(Debug, Clone, PartialEq)]
pub struct Focus {
    /// Dioptres: 1 over how far it is focused.
    pub at: f64,
    /// What it was asked for and when, newest last.
    asked: Vec<(f64, f64)>,
    /// Seconds since it began.
    now: f64,
}

/// Seconds between seeing where to focus and moving there; dioptres a second at most; seconds to come the last part.
pub const FOCUS_DELAY: f64 = 0.05;
pub const FOCUS_SPEED: f64 = 12.0;
pub const FOCUS_SETTLES: f64 = 0.04;
/// The nearest it focuses, in metres.
pub const NEAREST: f64 = 0.25;

impl Default for Focus {
    fn default() -> Self {
        Focus { at: 0.5, asked: Vec::new(), now: 0.0 }
    }
}

impl Focus {
    /// Asked to focus so far (m) after so many seconds: where it is focused now.
    pub fn follow(&mut self, far: f64, seconds: f64) -> f64 {
        self.now += seconds.max(0.0);
        let wanted = 1.0 / far.max(NEAREST);
        self.asked.push((self.now, wanted));
        // What it saw a delay ago
        let seen = self
            .asked
            .iter()
            .rev()
            .find(|(when, _)| *when <= self.now - FOCUS_DELAY)
            .map(|(_, at)| *at);
        let keep =
            self.asked.iter().rposition(|(when, _)| *when <= self.now - FOCUS_DELAY).unwrap_or(0);
        self.asked.drain(..keep);
        if let Some(target) = seen {
            let gap = target - self.at;
            let settle = gap * (1.0 - (-seconds / FOCUS_SETTLES).exp());
            let most = FOCUS_SPEED * seconds;
            self.at += settle.clamp(-most, most);
        }
        1.0 / self.at.max(1e-6)
    }
}

// ----- Glass -----

/// Schott's Sellmeier coefficients: B1..B3, C1..C3 (µm²).
pub type Sellmeier = [f64; 6];
pub const N_BK7: Sellmeier =
    [1.03961212, 0.231792344, 1.01046945, 0.00600069867, 0.0200179144, 103.560653];
pub const F2: Sellmeier =
    [1.34533359, 0.209073176, 0.937357162, 0.00997743871, 0.0470450767, 111.886764];

pub fn index(glass: &Sellmeier, nm: f64) -> f64 {
    let l2 = (nm / 1000.0).powi(2);
    let [b1, b2, b3, c1, c2, c3] = *glass;
    (1.0 + b1 * l2 / (l2 - c1) + b2 * l2 / (l2 - c2) + b3 * l2 / (l2 - c3)).sqrt()
}

/// The Fraunhofer lines that colours of glass are told by: d (yellow helium), F and C (hydrogen blue and red).
const D: f64 = 587.5618;
const F: f64 = 486.1327;
const C: f64 = 656.2725;

/// How much larger a lens of crown and flint glass (N-BK7 and F2) made sharp at F and C draws things of this wavelength
/// than at those two: the colour that is left (its secondary spectrum), as a share.
pub fn left_colour(nm: f64) -> f64 {
    let part = |glass: &Sellmeier| {
        let (d, f, c) = (index(glass, D), index(glass, F), index(glass, C));
        ((index(glass, nm) - f) / (f - c), (d - 1.0) / (f - c))
    };
    let ((crown, crown_abbe), (flint, flint_abbe)) = (part(&N_BK7), part(&F2));
    // Its power at this wavelength is more than at F and C by this share. A lens made for a sensor sends light at it
    // nearly straight (telecentric): what it draws off the middle is as large as its focal length, so smaller by as much.
    -(crown - flint) / (crown_abbe - flint_abbe)
}

/// The same, for each channel's light, beside green's.
pub fn left_colours() -> [f64; 3] {
    let shares = shares();
    let each: [f64; 3] = std::array::from_fn(|channel| {
        (0..SAMPLES).map(|sample| shares[channel][sample] * left_colour(wavelength(sample))).sum()
    });
    each.map(|share| share - each[1])
}

// ----- The sensor -----

/// Photons of daylight (D65) that fall on a square micrometre in a second where it is lit by one lux.
pub fn photons_per_lux() -> f64 {
    let (h, c) = (6.62607015e-34, 2.99792458e8);
    let rows = cie();
    let photons: f64 = rows.iter().map(|row| row[4] * row[0] * 1e-9 / (h * c)).sum();
    let lux: f64 = 683.0 * rows.iter().map(|row| row[4] * row[2]).sum::<f64>();
    photons / lux * 1e-12
}

/// How many photons of daylight become an electron.
pub const QUANTUM: f64 = 0.5;
/// Electrons of noise each pixel's reading adds, as it is read.
pub const READ_NOISE: f64 = 1.5;
/// Of the sensor's pixels, the share under each colour filter (Bayer).
pub const BAYER: [f64; 3] = [0.25, 0.5, 0.25];

/// Of daylight, the share of photons that each colour filter lets through (what of each channel it takes: as the
/// channel takes the wavelength, at most all).
fn filtered() -> [f64; 3] {
    let shares = shares();
    let rows = cie();
    std::array::from_fn(|channel| {
        let most = shares[channel].iter().cloned().fold(0.0, f64::max);
        let all: f64 = rows.iter().map(|row| row[4] * row[0]).sum();
        let through: f64 = rows
            .iter()
            .filter(|row| (400.0..700.0).contains(&row[0]))
            .map(|row| {
                let sample =
                    (((row[0] - 400.0) / 300.0 * SAMPLES as f64) as usize).min(SAMPLES - 1);
                row[4] * row[0] * shares[channel][sample] / most
            })
            .sum();
        through / all
    })
}

/// How a shown pixel's light (cd/m² of each channel, where white is the same in all three) becomes electrons on a
/// camera's sensor, and the noise of reading them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grain {
    /// Electrons for each cd/m², in each channel of a shown pixel, at the middle of the picture.
    pub electrons: [f64; 3],
    /// The variance of what reading adds to each, in electrons².
    pub read: [f64; 3],
}

impl Camera {
    /// For a picture so many pixels across, taken in so many seconds.
    pub fn grain(&self, shown: f64, seconds: f64) -> Grain {
        let pixel = (self.sensor * 1e6 / self.pixels).powi(2);
        let binned = (self.pixels / shown).powi(2);
        // Lux on the sensor for each cd/m² in front of it (for what is far, as near as makes no matter)
        let lux = PI * LENS_PASSES / (4.0 * self.f_number * self.f_number);
        let filtered = filtered();
        let electrons = std::array::from_fn(|channel| {
            lux * seconds
                * photons_per_lux()
                * QUANTUM
                * filtered[channel]
                * pixel
                * binned
                * BAYER[channel]
        });
        let read = BAYER.map(|share| binned * share * READ_NOISE * READ_NOISE);
        Grain { electrons, read }
    }
}

/// So many electrons counted, where on average `mean` come: by Poisson, its noise from `uniform`, two numbers in [0, 1).
pub fn counted(mean: f64, uniform: [f64; 2]) -> f64 {
    if mean < 20.0 {
        // Count until the product of uniforms falls below e^-mean, by inversion on one uniform
        let (mut count, mut p) = (0.0, (-mean).exp());
        let mut sum = p;
        while uniform[0] > sum && count < 100.0 {
            count += 1.0;
            p *= mean / count;
            sum += p;
        }
        count
    } else {
        mean + mean.sqrt() * normal(uniform)
    }
}

/// A number from the normal distribution (Box-Muller), from two uniforms in [0, 1).
pub fn normal([a, b]: [f64; 2]) -> f64 {
    (-2.0 * (1.0 - a).ln()).sqrt() * (2.0 * PI * b).cos()
}

// ----- The spread as the card takes it -----

/// Angles the spread is told at: from `FIRST` on, doubling every `PER_DOUBLING`.
pub const RADII: usize = 704;
pub const FIRST: f64 = 1e-6;
pub const PER_DOUBLING: f64 = 32.0;

pub fn radius(step: usize) -> f64 {
    FIRST * 2f64.powf(step as f64 / PER_DOUBLING)
}

/// Cells of the picture next to where a point lands, as far as `INNER` across and down, that the card takes the light of
/// from here, worked out finely: there the spread changes too fast for it.
pub const INNER: usize = 4;
/// So many of them, one of each kind (by symmetry: across ≥ down).
pub const INNER_CELLS: usize = (INNER + 1) * (INNER + 2) / 2;

pub fn inner_index(across: usize, down: usize) -> usize {
    let (a, d) = (across.max(down), across.min(down));
    a * (a + 1) / 2 + d
}

/// Where a point's light lands, as the card takes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Spread {
    /// For each of `RADII`: the share of light per steradian in red, green and blue, and how much of it is spread by the
    /// edges of an iris (`Iris::rays` tells which way).
    pub table: Vec<[f32; 4]>,
    /// The share of light of each channel in the cells next to the point (`inner_index`), the point's own cell first.
    pub inner: Vec<[f32; 4]>,
}

impl Spread {
    /// What an eye spreads, for cells so wide (an angle).
    pub fn eye(eye: &Eye, cell: f64) -> Spread {
        let [sharp, near, scattered] = cie_parts(eye.age, eye.pigment);
        let all = sharp + near + scattered;
        let shares = shares();
        let halo = halo_share(eye);
        let older = (eye.age / 70.0).powi(4);
        let table = (0..RADII)
            .map(|step| {
                let angle = radius(step);
                let degrees = angle.to_degrees();
                let [_, n, s] = cie_spread(degrees, eye.age, eye.pigment);
                let measured = (n + s) / all;
                // What the lens scatters of that (CIE 146's 400 / (1 + (t / 0.1)^2), growing with age): off the
                // particles in it, which spread light into fine needles round a light (the ciliary corona)
                let lens = (1.0 + 1.6 * older) * 400.0 / (1.0 + (degrees / 0.1).powi(2)) / all;
                let each: [f64; SAMPLES] = std::array::from_fn(|sample| {
                    let nm = wavelength(sample);
                    let units = eye.pupil / (nm * 1e-9);
                    // Out of focus by its colour: the pupil spreads each point to a disc this wide
                    let b = eye.pupil * eye_bends(nm).abs() / 2.0 * units;
                    defocused(angle * units, b) * units * units
                });
                let mut out = [0.0f32; 4];
                let mut needles = 0.0;
                for (channel, out) in out.iter_mut().take(3).enumerate() {
                    let sharpest: f64 =
                        shares[channel].iter().zip(&each).map(|(share, each)| share * each).sum();
                    let ring: f64 = (0..SAMPLES)
                        .map(|sample| shares[channel][sample] * halo_at(angle, wavelength(sample)))
                        .sum();
                    let all = (1.0 - halo) * (sharp / all * sharpest + measured) + halo * ring;
                    *out = all as f32;
                    if channel == 1 {
                        needles = (1.0 - halo) * lens / all.max(1e-30);
                    }
                }
                out[3] = needles as f32;
                out
            })
            .collect();
        Spread::finish(table, cell)
    }

    /// What a camera spreads, its picture so wide (the tangent of half its width) and in focus so far, for cells so wide.
    pub fn camera(camera: &Camera, tangent: f64, focused: f64, cell: f64) -> Spread {
        let opening = camera.opening(tangent, focused);
        let iris = camera.iris();
        // An opening of the same area
        let round = opening * (iris.area() / PI).sqrt();
        let shares = shares();
        let widest = 1.0;
        let harvey = SCATTERED
            / (PI * SCATTER_FROM * SCATTER_FROM * (1.0 + (widest / SCATTER_FROM).powi(2)).ln());
        // What reflects between the surfaces lies over the picture nearly evenly, falling smoothly to nothing at the
        // widest (an edge there would draw a ring round a bright light): (1 - (angle/widest)^2)^2, a third of a disc
        let drawn = if camera.ghosts {
            ghosts(camera.f_number).iter().take(GHOSTS).map(|ghost| ghost.light[1]).sum()
        } else {
            0.0
        };
        let evenly = 3.0 * (REFLECTED - drawn).max(0.0) / (PI * widest * widest);
        let table = (0..RADII)
            .map(|step| {
                let angle = radius(step);
                let mut each = [0.0f32; 4];
                let veil = if angle < widest {
                    let fall = 1.0 - (angle / widest).powi(2);
                    harvey / (1.0 + (angle / SCATTER_FROM).powi(2)) + evenly * fall * fall
                } else {
                    0.0
                };
                let mut edges = 0.0;
                for (channel, out) in each.iter_mut().take(3).enumerate() {
                    let diffracted: f64 = (0..SAMPLES)
                        .map(|sample| {
                            let units = round / (wavelength(sample) * 1e-9);
                            shares[channel][sample] * airy_smooth(angle * units) * units * units
                        })
                        .sum::<f64>()
                        * (1.0 - SCATTERED - REFLECTED);
                    *out = (diffracted + veil) as f32;
                    if channel == 1 {
                        // Rays only where the rings are averaged out
                        let far = ((angle * round / 550e-9 - 2.0) / 4.0).clamp(0.0, 1.0);
                        edges = far * diffracted / (diffracted + veil).max(1e-30);
                    }
                }
                each[3] = edges as f32;
                each
            })
            .collect();
        Spread::finish(table, cell)
    }

    /// The share per steradian at this angle, in each channel, from the table (between its steps).
    pub fn at(&self, angle: f64) -> [f64; 4] {
        let place = ((angle / FIRST).max(1.0).log2() * PER_DOUBLING).min((RADII - 1) as f64);
        let low = place.floor() as usize;
        let high = (low + 1).min(RADII - 1);
        let part = place - low as f64;
        std::array::from_fn(|i| {
            self.table[low][i] as f64 * (1.0 - part) + self.table[high][i] as f64 * part
        })
    }

    /// Approximate two narrow optical kernels in one pass. Each core
    /// scatters the other kernel's incident light. Keep the centre
    /// normalised, and retain both tails outside the central pixel.
    pub fn combined(mut self, lens: Spread, cell: f64) -> Spread {
        for (i, (eye, camera)) in self.table.iter_mut().zip(lens.table).enumerate() {
            let tail = (radius(i) / cell).min(1.0) as f32;
            let share = (eye[1] * eye[3] + camera[1] * camera[3]) / (eye[1] + camera[1]).max(1e-20);
            for channel in 0..3 {
                eye[channel] = (eye[channel] + camera[channel]) * (0.5 + 0.5 * tail);
            }
            eye[3] = share;
        }
        let mut both = Self::finish(self.table, cell);
        for c in 0..3 {
            both.inner[0][c] = self.inner[0][c] * lens.inner[0][c];
        }
        both
    }

    fn finish(table: Vec<[f32; 4]>, cell: f64) -> Spread {
        let mut spread = Spread { table, inner: Vec::new() };
        spread.inner = (0..=INNER)
            .flat_map(|across| (0..=across).map(move |down| (across, down)))
            .map(|(across, down)| spread.in_cell(across as f64, down as f64, cell, 48))
            .collect();
        // (in the order of `inner_index`)
        spread
    }

    /// The share of light in a cell so many cells across and down from the point's, finely (`fine` steps a side, more
    /// where the point is).
    pub fn in_cell(&self, across: f64, down: f64, cell: f64, fine: usize) -> [f32; 4] {
        let mut sum = [0.0f64; 4];
        if across == 0.0 && down == 0.0 {
            // Its own cell: rings around the point, those that cross the cell's corners in part
            let half = cell / 2.0;
            let steps = 2000;
            let mut below = 0.0;
            for step in 1..=steps {
                let r = half * std::f64::consts::SQRT_2 * (step as f64 / steps as f64).powi(2);
                let (middle, wide) = ((below + r) / 2.0, r - below);
                let inside =
                    if middle <= half { 1.0 } else { 1.0 - 4.0 / PI * (half / middle).acos() };
                let value = self.at(middle);
                for (s, v) in sum.iter_mut().zip(value) {
                    *s += v * 2.0 * PI * middle * wide * inside;
                }
                below = r;
            }
            sum[3] = 0.0;
        } else {
            let step = cell / fine as f64;
            for i in 0..fine {
                for j in 0..fine {
                    let x = (across - 0.5) * cell + (i as f64 + 0.5) * step;
                    let y = (down - 0.5) * cell + (j as f64 + 0.5) * step;
                    let value = self.at(x.hypot(y));
                    for (s, v) in sum.iter_mut().zip(value).take(3) {
                        *s += v * step * step;
                    }
                }
            }
        }
        sum.map(|s| s as f32)
    }

    /// All the light it spreads within so far (an angle), in each channel: what it keeps.
    pub fn within(&self, far: f64) -> [f64; 3] {
        let mut sum = [0.0; 3];
        let mut below = 0.0;
        for step in 0..RADII {
            let r = radius(step).min(far);
            let middle = (below + r) / 2.0;
            let value = self.at(middle);
            for (s, v) in sum.iter_mut().zip(value) {
                // (on a sphere: sin, not the angle)
                *s += v * 2.0 * PI * middle.sin() * (r - below);
            }
            below = r;
        }
        sum
    }

    /// The spread of a disc of light (the sun) so wide (its radius, an angle), at `SUN_STEPS` distances from its middle
    /// evenly out to `SUN_REACH` radii: what its own spread is, averaged over the disc. Near a light as wide as the sun
    /// is a point no longer: its core spreads it evenly over its disc, and its rings and rays are smoothed by it. `.a` is
    /// as in `table`, of all the disc.
    pub fn over_disc(&self, disc: f64) -> Vec<[f32; 4]> {
        // All the light within each step of the table, for the part of the disc all round a place
        let mut kept = vec![[0.0f64; 4]; RADII + 1];
        let mut below = 0.0;
        for step in 0..RADII {
            let r = radius(step);
            let middle = (below + r) / 2.0;
            let value = self.at(middle);
            let ring = 2.0 * PI * middle * (r - below);
            kept[step + 1] = std::array::from_fn(|i| {
                kept[step][i] + if i < 3 { value[i] * ring } else { value[1] * value[3] * ring }
            });
            below = r;
        }
        let within = |far: f64| -> [f64; 4] {
            // (`kept[k]` holds what lies within `radius(k - 1)`, and the first nothing)
            let place = if far <= FIRST {
                (far / FIRST).powi(2)
            } else {
                (far / FIRST).log2() * PER_DOUBLING + 1.0
            };
            let place = place.min(RADII as f64);
            let low = (place.floor() as usize).min(RADII - 1);
            let part = place - low as f64;
            std::array::from_fn(|i| kept[low][i] * (1.0 - part) + kept[low + 1][i] * part)
        };
        let area = PI * disc * disc;
        (0..SUN_STEPS)
            .map(|step| {
                let d = step as f64 / (SUN_STEPS - 1) as f64 * SUN_REACH * disc;
                // Rings round the place, as far as the disc reaches: all of those nearer than its edge, and of the rest
                // the arc of each that lies on the disc
                let mut sum = if d < disc { within(disc - d) } else { [0.0; 4] };
                let (from, to) = ((d - disc).abs(), d + disc);
                let steps = 256;
                for i in 0..steps {
                    // (more steps where the rings begin: there the spread may change fast)
                    let (t0, t1) = (i as f64 / steps as f64, (i + 1) as f64 / steps as f64);
                    let (r0, r1) = (from + (to - from) * t0 * t0, from + (to - from) * t1 * t1);
                    let r = (r0 + r1) / 2.0;
                    let across = ((r * r + d * d - disc * disc) / (2.0 * r * d).max(1e-300))
                        .clamp(-1.0, 1.0);
                    let arc = 2.0 * r * across.acos();
                    let value = self.at(r);
                    for (s, v) in
                        sum.iter_mut().zip([value[0], value[1], value[2], value[1] * value[3]])
                    {
                        *s += v * arc * (r1 - r0);
                    }
                }
                let green = sum[1].max(1e-300);
                [sum[0] / area, sum[1] / area, sum[2] / area, sum[3] / green].map(|v| v as f32)
            })
            .collect()
    }
}

/// How finely `Spread::over_disc` is worked out, and how far.
pub const SUN_STEPS: usize = 128;
pub const SUN_REACH: f64 = 12.0;

// ----- Seeing in the dark -----

/// The finest detail an eye adapted to so much light (cd/m²) sees, in cycles per degree: as measured of real eyes, from
/// the cones' best in daylight to the rods' in the dark (Shaler 1937, as Ward Larson, Rushmeier and Piatko 1997 fit it).
pub fn acuity(luminance: f64) -> f64 {
    17.25 * (1.4 * luminance.max(1e-9).log10() + 0.35).atan() + 25.72
}

/// How far (a standard deviation, as an angle) an eye adapted to so much light smears what it sees: a Gaussian that
/// keeps a tenth of the contrast of the finest detail it sees, as Ward Larson et al. 1997 take it.
pub fn night_blur(luminance: f64) -> f64 {
    (0.3416 / acuity(luminance).max(0.5)).to_radians()
}

// ----- Ghosts of a camera's lens -----

/// A lens as a camera has it, of four groups about an iris (a double Gauss, as most normal lenses are: the Zemax sample
/// "Double Gauss 28 degree field", after Smith, Modern Lens Design): each surface's radius (mm, + its middle behind
/// it), the glass after it to the next (mm), the index of what lies after it (d line), and how wide it is (mm, half).
/// The iris is a surface of its own, flat, that lets through what falls within it and reflects nothing.
const DOUBLE_GAUSS: [(f64, f64, f64, f64); 11] = [
    (54.153246, 8.746658, 1.6074, 29.225),
    (152.52192, 0.5, 1.0, 28.141),
    (35.950624, 14.0, 1.6204, 24.296),
    (f64::INFINITY, 3.776966, 1.6034, 21.297),
    (22.269925, 14.25, 1.0, 14.919),
    (f64::INFINITY, 12.428, 1.0, 10.229),
    (-25.685033, 3.776966, 1.6034, 13.188),
    (f64::INFINITY, 10.833073, 1.6204, 16.6),
    (-36.980221, 0.5, 1.0, 18.592),
    (196.41767, 6.858, 1.6204, 21.448),
    (-67.14755, 0.0, 1.0, 22.268),
];
/// Which of them is the iris.
const IRIS_AT: usize = 5;
/// The coating on each surface between glass and air: a quarter wave of magnesium fluoride at 550 nm, as on most lenses
/// coated once (a lens coated many times over reflects less).
const COATING: f64 = 1.38;
/// How many ghosts are drawn: the brightest.
pub const GHOSTS: usize = 16;
/// The least a ghost is wide (radius, as a tangent): one drawn to a point by paraxial optics is no point, as the lens's
/// aberrations spread it.
const GHOST_LEAST: f64 = 2e-3;

/// The light of a ray going from one surface to the next, as (height, index × slope), as the paraxial optics of a lens
/// have it: what each surface and gap does to it is a 2 by 2 matrix.
type Ray = [[f64; 2]; 2];

fn times(a: Ray, b: Ray) -> Ray {
    [
        [a[0][0] * b[0][0] + a[0][1] * b[1][0], a[0][0] * b[0][1] + a[0][1] * b[1][1]],
        [a[1][0] * b[0][0] + a[1][1] * b[1][0], a[1][0] * b[0][1] + a[1][1] * b[1][1]],
    ]
}

/// Through a surface so curved (1 over its radius) from one index into another: a mirror is one into the negative of its
/// own index, and the light then goes backwards.
fn bent(curve: f64, from: f64, into: f64) -> Ray {
    [[1.0, 0.0], [-curve * (into - from), 1.0]]
}

/// Across a gap so long (signed: backwards below 0) in glass of this index (signed as the light goes).
fn across(gap: f64, index: f64) -> Ray {
    [[1.0, gap / index], [0.0, 1.0]]
}

/// What one surface between these two indices reflects of each wavelength (nm): coated between glass and air, bare
/// between two glasses (they are cemented).
fn reflects(from: f64, into: f64, nm: f64) -> f64 {
    if from > 1.0 && into > 1.0 {
        return ((from - into) / (from + into)).powi(2);
    }
    let (a, b) = ((from - COATING) / (from + COATING), (COATING - into) / (COATING + into));
    let twice = (PI * 550.0 / nm).cos();
    (a * a + b * b + 2.0 * a * b * twice) / (1.0 + a * a * b * b + 2.0 * a * b * twice)
}

/// A ghost: light reflected back by one surface of a lens and forth again by another, drawn as an image of the iris.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ghost {
    /// Where its middle is, as a share of where the light is drawn (both from the picture's middle, which it lies on a
    /// line with): below 0 on the other side.
    pub scale: f64,
    /// How wide it is (radius, as a tangent: a share of the focal length).
    pub radius: f64,
    /// The share of the light that comes in through the lens that it holds, in each channel.
    pub light: [f64; 3],
}

/// The ghosts of the lens, opened to this f-number, brightest first: as much light as each holds over its area.
pub fn ghosts(f_number: f64) -> Vec<Ghost> {
    let surfaces = DOUBLE_GAUSS;
    let count = surfaces.len();
    let index_before = |k: usize| if k == 0 { 1.0 } else { surfaces[k - 1].2 };
    let curve = |k: usize| 1.0 / surfaces[k].0;
    // Forward through all but the last surface's gap, with where the light crosses the iris
    let mut whole = [[1.0, 0.0], [0.0, 1.0]];
    let mut to_iris = whole;
    for (k, &(_, gap, index, _)) in surfaces.iter().enumerate() {
        if k == IRIS_AT {
            to_iris = whole;
        }
        whole = times(bent(curve(k), index_before(k), index), whole);
        if k + 1 < count {
            whole = times(across(gap, index), whole);
        }
    }
    let focal = -1.0 / whole[1][0];
    let behind = -whole[0][0] / whole[1][0];
    let entrance = focal / (2.0 * f_number);
    let iris = to_iris[0][0].abs() * entrance;
    let front = surfaces[0].3;
    let shares = shares();
    let mut found = Vec::new();
    for second in 0..count {
        for first in second + 1..count {
            if first == IRIS_AT || second == IRIS_AT {
                continue;
            }
            // Forward to `first`, reflected there back to `second`, reflected there forward again, to the sensor
            let mut m = [[1.0, 0.0], [0.0, 1.0]];
            let mut through: Option<Ray> = None;
            for (k, &(_, gap, index, _)) in surfaces.iter().enumerate().take(first) {
                if k == IRIS_AT && through.is_none() {
                    through = Some(m);
                }
                m = times(across(gap, index), times(bent(curve(k), index_before(k), index), m));
            }
            let n = index_before(first);
            m = times(bent(curve(first), n, -n), m);
            for k in (second + 1..first).rev() {
                m = times(across(-surfaces[k].1, -surfaces[k].2), m);
                if k == IRIS_AT && through.is_none() {
                    through = Some(m);
                }
                m = times(bent(curve(k), -surfaces[k].2, -index_before(k)), m);
            }
            let n = surfaces[second].2;
            m = times(across(-surfaces[second].1, -n), m);
            m = times(bent(curve(second), -n, n), m);
            m = times(across(surfaces[second].1, n), m);
            for (k, &(_, gap, index, _)) in surfaces.iter().enumerate().skip(second + 1) {
                if k == IRIS_AT && through.is_none() {
                    through = Some(m);
                }
                let gap = if k + 1 < count { gap } else { behind };
                m = times(across(gap, index), times(bent(curve(k), index_before(k), index), m));
            }
            let Some(at_iris) = through else { continue };
            if at_iris[0][0].abs() < 1e-9 {
                continue;
            }
            // The iris lets through light that came in this wide, as large as it is seen back through the lens
            let wide = (iris / at_iris[0][0].abs()).min(front);
            let held = (wide / entrance).powi(2);
            let radius = (m[0][0] * wide / focal).abs().max(GHOST_LEAST);
            let scale = (m[0][1] - m[0][0] * at_iris[0][1] / at_iris[0][0]) / focal;
            let light = std::array::from_fn(|channel| {
                (0..SAMPLES)
                    .map(|sample| {
                        let nm = wavelength(sample);
                        let (a, b) = (index_before(first), surfaces[first].2);
                        let (c, d) = (index_before(second), surfaces[second].2);
                        shares[channel][sample] * reflects(a, b, nm) * reflects(c, d, nm)
                    })
                    .sum::<f64>()
                    * held
            });
            found.push(Ghost { scale, radius, light });
        }
    }
    let bright = |ghost: &Ghost| ghost.light[1] / (ghost.radius * ghost.radius);
    found.sort_by(|a, b| bright(b).total_cmp(&bright(a)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn airy_first_dark_ring() {
        // Where J1 first is 0, between 1.1 and 1.35 wavelengths over the width
        let (mut low, mut high) = (1.1, 1.35);
        for _ in 0..60 {
            let middle = (low + high) / 2.0;
            if j1(PI * middle) > 0.0 { low = middle } else { high = middle }
        }
        assert!((low - 1.22).abs() / 1.22 < 0.01, "{low}");
        assert!(airy(low) < 1e-9 * airy(0.0));
        assert!((airy(0.0) - PI / 4.0).abs() < 1e-12);
    }

    #[test]
    fn airy_keeps_light() {
        // Within so far, summed from the pattern and as Rayleigh has it
        let mut sum = 0.0;
        let steps = 20000;
        let far = 6.0;
        for step in 0..steps {
            let u = (step as f64 + 0.5) * far / steps as f64;
            sum += airy(u) * 2.0 * PI * u * far / steps as f64;
        }
        assert!((sum - airy_within(far)).abs() < 1e-4, "{sum} {}", airy_within(far));
        assert!((airy_within(1e4) - 1.0).abs() < 1e-3);
        assert!((airy_smooth_within(1e6) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn defocus_keeps_light() {
        for b in [0.1, 0.6, 3.0, 20.0, 150.0, 600.0] {
            let mut sum = 0.0;
            let mut below = 0.0;
            for step in 1..6000 {
                let u = 1e-3 * 2f64.powf(step as f64 / 200.0);
                let middle = (below + u) / 2.0;
                sum += defocused(middle, b) * 2.0 * PI * middle * (u - below);
                below = u;
            }
            // (what lies out past where the steps end)
            sum += 2.0 / (PI * PI * below);
            assert!((sum - 1.0).abs() < 0.01, "{b}: {sum}");
            // And the table is what it was made of
            if b <= disc(DISCS - 1) {
                for u in [0.3, b * 0.5, b * 1.5 + 2.0] {
                    let (read, exact) = (defocused(u, b), defocused_exactly(u, b));
                    let most = defocused_exactly(0.0, b);
                    assert!(
                        (read - exact).abs() <= 0.05 * exact + 2e-3 * most,
                        "{b} {u}: {read} {exact}"
                    );
                }
            }
        }
    }

    #[test]
    fn cie_spread_is_all_the_light() {
        let parts = cie_parts(25.0, 0.5);
        let all: f64 = parts.iter().sum();
        assert!((all - 1.0).abs() < 0.08, "{parts:?}");
        // Older eyes and lighter ones scatter more
        assert!(cie_parts(70.0, 0.5)[2] > parts[2] && cie_parts(25.0, 1.2)[2] > parts[2]);
    }

    #[test]
    fn eye_is_out_of_focus_by_colour() {
        assert!(eye_bends(570.0).abs() < 1e-9);
        // Blue is bent more, red less: about a dioptre between 450 and 650 nm
        let between = eye_bends(450.0) - eye_bends(650.0);
        assert!(
            eye_bends(450.0) > 0.0 && eye_bends(650.0) < 0.0 && (0.9..1.5).contains(&between),
            "{between}"
        );
    }

    #[test]
    fn halo_rings_lights_red_outside() {
        // Each wavelength's ring holds all of its share
        for nm in [450.0, 550.0, 650.0] {
            let steps = 20000;
            let wide = 0.2 / steps as f64;
            let total: f64 = (0..steps)
                .map(|i| (i as f64 + 0.5) * wide)
                .map(|a| halo_at(a, nm) * 2.0 * PI * a.sin() * wide)
                .sum();
            assert!((total - 1.0).abs() < 0.01, "{nm} {total}");
        }
        let peak = |nm: f64| {
            (0..2000)
                .map(|i| i as f64 * 1e-4)
                .max_by(|a, b| halo_at(*a, nm).total_cmp(&halo_at(*b, nm)))
        };
        let yellow = peak(575.0).unwrap().to_degrees();
        assert!((yellow - 3.5).abs() < 0.1, "{yellow}");
        assert!(peak(650.0) > peak(450.0));
        // A narrow pupil still gives a weaker ring. The switch disables it entirely.
        let eye = Eye { pupil: 2.5e-3, age: 25.0, pigment: 0.5, halo: true };
        assert!(halo_share(&eye) > 0.0 && halo_share(&eye) < HALO * 0.5);
        assert!(halo_share(&Eye { pupil: 7e-3, ..eye }) > 0.0015);
        assert_eq!(halo_share(&Eye { pupil: 7e-3, halo: false, ..eye }), 0.0);
    }

    #[test]
    fn spreads_keep_light() {
        let eye = Eye { pupil: 4e-3, age: 25.0, pigment: 0.5, halo: false };
        let cell = 2.0 * 2.0 * 1.0 / 1366.0;
        let spread = Spread::eye(&eye, cell);
        for all in spread.within(PI) {
            assert!((all - 1.0).abs() < 0.01, "{all}");
        }
        // With the halo of a wide pupil too
        let haloed = Spread::eye(&Eye { pupil: 7e-3, halo: true, ..eye }, cell);
        for all in haloed.within(PI) {
            assert!((all - 1.0).abs() < 0.01, "{all}");
        }
        // The inner cells hold as much as the table says lies there
        let camera =
            Camera { sensor: 0.036, pixels: 6000.0, f_number: 8.0, blades: 9, ghosts: false };
        let spread_camera = Spread::camera(&camera, 1.0, 3.0, cell);
        for all in spread_camera.within(PI) {
            assert!((all - 1.0).abs() < 0.01, "{all}");
        }
        for spread in [&spread, &spread_camera] {
            // The point's own cell holds more than the circle in it, less than the one around it
            let own = spread.inner[0][1] as f64;
            let (inside, outside) =
                (spread.within(cell * 0.5)[1], spread.within(cell * 0.5 * 2f64.sqrt())[1]);
            assert!(own >= inside * 0.999 && own <= outside * 1.001, "{own} {inside} {outside}");
            let around: f64 = (0..=INNER)
                .flat_map(|a| (0..=INNER).map(move |d| (a, d)))
                .map(|(a, d)| {
                    let count = match (a, d) {
                        (0, 0) => 1.0,
                        (0, _) | (_, 0) => 2.0,
                        _ => 4.0,
                    };
                    count * spread.inner[inner_index(a, d)][1] as f64
                })
                .sum();
            let (inside, outside) = (
                spread.within(cell * (INNER as f64 + 0.5))[1],
                spread.within(cell * (INNER as f64 + 0.5) * 2f64.sqrt())[1],
            );
            assert!(
                around >= inside * 0.995 && around <= outside * 1.005,
                "{around} {inside} {outside}"
            );
        }
    }

    #[test]
    fn iris_is_round_wide_open_and_has_rays_stopped_down() {
        let open = Iris { blades: 9, widest: 1.0, inner: 1.0 };
        assert!((open.area() - PI).abs() < 1e-9 && (open.perimeter() - 2.0 * PI).abs() < 1e-9);
        assert!((open.rays(0.1) - 1.0).abs() < 1e-9 && (open.rays(2.0) - 1.0).abs() < 1e-9);
        let camera =
            Camera { sensor: 0.036, pixels: 6000.0, f_number: 8.0, blades: 9, ghosts: false };
        let iris = camera.iris();
        let wanted = PI * (WIDEST / 8.0f64).powi(2);
        assert!((iris.area() - wanted).abs() < 1e-6 * wanted);
        // On average as much as round; most where a blade faces, none between (for an odd number, 18 rays)
        let steps = 36000;
        let mean: f64 =
            (0..steps).map(|step| iris.rays(step as f64 * 2.0 * PI / steps as f64)).sum::<f64>()
                / steps as f64;
        assert!((mean - 1.0).abs() < 1e-3, "{mean}");
        // (rounded blades: broad fans, not thin spikes)
        assert!(
            iris.rays(0.0) > 1.2 && iris.rays(PI / 18.0 + 0.001) == 0.0,
            "{} {}",
            iris.rays(0.0),
            iris.faces()
        );
    }

    #[test]
    fn overlap_of_discs() {
        assert!((overlap(1.0, 1.0, 0.0) - 1.0).abs() < 1e-12);
        assert_eq!(overlap(1.0, 1.0, 2.0), 0.0);
        // Two equal discs as far apart as their radius: 39.1 % (2π/3 - √3/2 over π)
        let wanted = (2.0 * PI / 3.0 - 3f64.sqrt() / 2.0) / PI;
        assert!((overlap(1.0, 1.0, 1.0) - wanted).abs() < 1e-9);
    }

    #[test]
    fn blur_is_the_thin_lens_circle() {
        // On the sensor: c = A f |S2 - S1| / (S2 (S1 - f)); in pixels, over the pixel's width
        let camera =
            Camera { sensor: 0.036, pixels: 6000.0, f_number: 2.8, blades: 9, ghosts: false };
        let (tangent, focused, far, shown) = (1.0, 2.0, 0.6, 1366.0);
        let f = camera.focal(tangent, focused);
        let opening = f / camera.f_number;
        let on_sensor = opening * f * (far - focused).abs() / (far * (focused - f));
        let pixels = on_sensor / (camera.sensor / shown);
        let angle_per_pixel = 2.0 * tangent / shown;
        let ours = blur_angle(opening, focused, far) / angle_per_pixel;
        assert!((ours - pixels).abs() < 1e-9 * pixels, "{ours} {pixels}");
        // With the sensor where the lens draws what it is focused on
        assert!((1.0 / f - 1.0 / focused - 2.0 * tangent / camera.sensor).abs() < 1e-9);
    }

    #[test]
    fn focus_waits_then_moves_no_faster_than_it_can() {
        let mut focus = Focus::default();
        let step = 1.0 / 120.0;
        for _ in 0..240 {
            focus.follow(10.0, step);
        }
        assert!((focus.at - 0.1).abs() < 1e-3, "{}", focus.at);
        // Something comes near: for the delay nothing moves
        let before = focus.at;
        for _ in 0..5 {
            focus.follow(0.5, step);
        }
        assert!((focus.at - before).abs() < 1e-9);
        let mut last = focus.at;
        let mut steps = 0;
        while (focus.at - 2.0).abs() > 0.01 && steps < 1000 {
            focus.follow(0.5, step);
            assert!(focus.at - last <= FOCUS_SPEED * step + 1e-12 && focus.at <= 2.0 + 1e-12);
            last = focus.at;
            steps += 1;
        }
        // 1.9 dioptres at 12 a second, then settling: a few tenths of a second
        assert!((0.1..0.4).contains(&(steps as f64 * step)), "{steps}");
    }

    #[test]
    fn glass_is_as_schott_measured() {
        assert!((index(&N_BK7, D) - 1.5168).abs() < 1e-4);
        assert!((index(&F2, D) - 1.62004).abs() < 1e-4);
        // Made sharp at F and C, it is at both
        assert!(left_colour(F).abs() < 1e-12 && left_colour(C).abs() < 1e-12);
        // What is left is small: a few parts in ten thousand
        let left = left_colours();
        assert!(
            left.iter().all(|share| share.abs() < 2e-3) && left[1] == 0.0 && left[2] != 0.0,
            "{left:?}"
        );
    }

    #[test]
    fn grain_counts_photons() {
        // Daylight: about 1.4e4 photons per lux, second and µm² from 380 to 780 nm (4090 at 555 nm alone)
        let photons = photons_per_lux();
        assert!((1.2e4..1.6e4).contains(&photons), "{photons}");
        // Counted as Poisson: mean and variance as many as came
        let mut state = 12345u64;
        let mut uniform = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        for mean in [0.5, 4.0, 15.0, 80.0] {
            let n = 200000;
            let counts: Vec<f64> = (0..n).map(|_| counted(mean, [uniform(), uniform()])).collect();
            let average = counts.iter().sum::<f64>() / n as f64;
            let variance = counts.iter().map(|c| (c - average).powi(2)).sum::<f64>() / n as f64;
            assert!((average - mean).abs() < 0.02 * mean.max(1.0), "{mean}: {average}");
            assert!((variance - mean).abs() < 0.04 * mean.max(1.0), "{mean}: {variance}");
        }
        // A full-frame camera at f/2.8, 1/60 s: thousands of electrons in a shown pixel of a dim room (1 cd/m²)
        let camera =
            Camera { sensor: 0.036, pixels: 6000.0, f_number: 2.8, blades: 9, ghosts: false };
        let grain = camera.grain(1366.0, 1.0 / 60.0);
        assert!((300.0..5000.0).contains(&grain.electrons[1]), "{grain:?}");
        assert!(grain.read[1] > 1.0);
    }

    #[test]
    fn sun_disc_spreads_evenly_over_itself() {
        let eye = Eye { pupil: 3e-3, age: 25.0, pigment: 0.5, halo: false };
        let spread = Spread::eye(&eye, 2.0 * 2.0 / 1366.0);
        let radius = 0.00465;
        let disc = spread.over_disc(radius);
        assert_eq!(disc.len(), SUN_STEPS);
        // Within the disc nearly all its light, spread evenly over it: as bright as the disc is
        let even = 1.0 / (PI * radius * radius);
        let middle = f64::from(disc[0][1]);
        assert!((0.8 * even..1.05 * even).contains(&middle), "{middle} {even}");
        // Falling smoothly past its edge, and as a point's far out
        for pair in disc.windows(2) {
            assert!(pair[1][1] <= pair[0][1] * 1.0001, "{pair:?}");
        }
        let last = SUN_REACH * radius;
        let point = spread.at(last)[1];
        let far = f64::from(disc[SUN_STEPS - 1][1]);
        assert!((far / point - 1.0).abs() < 0.03, "{far} {point}");
    }

    #[test]
    fn eyes_see_less_in_the_dark() {
        // Daylight: near 50 cycles per degree; moonlight about 5 (Shaler 1937)
        assert!((44.0..50.0).contains(&acuity(100.0)), "{}", acuity(100.0));
        assert!((3.0..8.0).contains(&acuity(0.01)), "{}", acuity(0.01));
        assert!(night_blur(0.001) > 10.0 * night_blur(1000.0));
    }

    #[test]
    fn ghosts_of_a_double_gauss() {
        let found = ghosts(2.8);
        // Every two surfaces that reflect: ten of them
        assert_eq!(found.len(), 45);
        for ghost in &found {
            assert!(ghost.radius >= GHOST_LEAST && ghost.radius.is_finite(), "{ghost:?}");
            assert!(ghost.scale.is_finite(), "{ghost:?}");
            // Two coated reflections: a few in 100 000 of the light at most, but for the cemented ones far less
            for light in ghost.light {
                assert!((0.0..1e-3).contains(&light), "{ghost:?}");
            }
        }
        // A quarter wave of magnesium fluoride on crown glass reflects about 0.65 % at 550 nm, more at both ends:
        // ghosts are purple
        let middle = reflects(1.0, 1.62, 550.0);
        assert!((0.006..0.007).contains(&middle), "{middle}");
        assert!(
            reflects(1.0, 1.62, 420.0) > 2.0 * middle && reflects(1.0, 1.62, 690.0) > 1.5 * middle
        );
        let brightest = found[0];
        assert!(
            brightest.light[0] > brightest.light[1] && brightest.light[2] > brightest.light[1],
            "{brightest:?}"
        );
        // All the light in them is a small part of what reflects between the surfaces (ISO 9358)
        let all: f64 = found.iter().map(|ghost| ghost.light[1]).sum();
        assert!((1e-4..REFLECTED).contains(&all), "{all}");
    }

    #[test]
    fn double_gauss_focuses() {
        // Light from far away along the axis comes together behind the lens, a focal length on from where it seems to
        // bend; light that comes aslant is drawn as far from the middle as the tangent times the focal length
        let surfaces = DOUBLE_GAUSS;
        let mut whole: Ray = [[1.0, 0.0], [0.0, 1.0]];
        for (k, &(r, gap, index, _)) in surfaces.iter().enumerate() {
            let before = if k == 0 { 1.0 } else { surfaces[k - 1].2 };
            whole = times(bent(1.0 / r, before, index), whole);
            if k + 1 < surfaces.len() {
                whole = times(across(gap, index), whole);
            }
        }
        let focal = -1.0 / whole[1][0];
        let behind = -whole[0][0] / whole[1][0];
        assert!((80.0..120.0).contains(&focal), "{focal}");
        assert!((20.0..80.0).contains(&behind), "{behind}");
        let image = times(across(behind, 1.0), whole);
        assert!(image[0][0].abs() < 1e-9);
        assert!((image[0][1] / focal - 1.0).abs() < 1e-9, "{image:?}");
    }
}
