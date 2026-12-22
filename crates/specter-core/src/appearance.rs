//! How light looks to someone: to a viewer standing in it, and to one looking at a screen. Colours are told by how light
//! they look (J), how colourful (M) and their hue (h), as CIE's colour appearance model CAM16 has it (Li et al. 2017;
//! CIE 248:2022). Going there with what the viewer in the scene is used to, and back with what the viewer at the screen
//! is used to, shows on the screen what one would see there. In the dark the eye sees partly by its rods: as much as
//! CIE 191:2010 says, and what they see of the colour Cao et al. 2008 give (as Kirk & O'Brien 2011 and Patry 2021 use it).

use crate::eye;

/// Three by three, by rows.
pub type Matrix = [[f32; 3]; 3];

/// From light as a screen tells it (linear, ITU-R BT.709) to CIE XYZ, where Y is how bright it is.
pub const TO_XYZ: Matrix = [
    [0.412_456_4, 0.357_576_1, 0.180_437_5],
    [0.212_672_9, 0.715_152_2, 0.072_175],
    [0.019_333_9, 0.119_192, 0.950_304_1],
];
pub const FROM_XYZ: Matrix = [
    [3.240_454_2, -1.537_138_5, -0.498_531_4],
    [-0.969_266, 1.876_010_8, 0.041_556],
    [0.055_643_4, -0.204_025_9, 1.057_225_2],
];
/// How bright, of light as a screen tells it.
pub const LUMINANCE: [f32; 3] = TO_XYZ[1];

/// What CAM16 adapts in: much as the cones see (M16).
const CONES: Matrix = [
    [0.401_288, 0.650_173, -0.051_461],
    [-0.250_268, 1.204_414, 0.045_854],
    [-0.002_079, 0.048_952, 0.953_127],
];

/// Daylight (CIE D65), the white of a screen, as bright as 100.
pub const D65: [f32; 3] = [95.047, 100.0, 108.883];

/// How bright the usual surroundings of what is looked at are, of white: CAM16's Y_b.
pub const BACKGROUND: f32 = 20.0;

/// The light around a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Room {
    /// None: a dark room, or a cinema.
    Dark,
    /// Less than what the screen shows: the usual room at home.
    #[default]
    Dim,
    /// As bright as what is on the screen, or more: and so all the world around one that is in it.
    Average,
}

impl Room {
    pub const ALL: [Room; 3] = [Room::Dark, Room::Dim, Room::Average];

    pub fn name(self) -> &'static str {
        match self {
            Room::Dark => "dark",
            Room::Dim => "dim",
            Room::Average => "average",
        }
    }

    pub fn named(name: &str) -> Option<Room> {
        Room::ALL.into_iter().find(|room| room.name().eq_ignore_ascii_case(name.trim()))
    }

    /// CAM16's F, c and N_c.
    fn surround(self) -> [f32; 3] {
        match self {
            Room::Dark => [0.8, 0.525, 0.8],
            Room::Dim => [0.9, 0.59, 0.9],
            Room::Average => [1.0, 0.69, 1.0],
        }
    }
}

pub fn times(matrix: &Matrix, v: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| (0..3).map(|k| a[row][k] * b[k][column]).sum())
    })
}

fn scaled(rows: [f32; 3], matrix: &Matrix) -> Matrix {
    std::array::from_fn(|row| matrix[row].map(|value| value * rows[row]))
}

pub fn inverse(m: &Matrix) -> Matrix {
    let cofactor = |row: usize, column: usize| {
        let (r0, r1) = ((row + 1) % 3, (row + 2) % 3);
        let (c0, c1) = ((column + 1) % 3, (column + 2) % 3);
        m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
    };
    let determinant: f32 = (0..3).map(|column| m[0][column] * cofactor(0, column)).sum();
    std::array::from_fn(|row| std::array::from_fn(|column| cofactor(column, row) / determinant))
}

/// How strongly the cones answer light this bright where the eye is used to so many candela per square meter (F_L).
fn lit(adapting: f32) -> f32 {
    let k = 1.0 / (5.0 * adapting + 1.0);
    let k4 = k.powi(4);
    0.2 * k4 * (5.0 * adapting) + 0.1 * (1.0 - k4).powi(2) * (5.0 * adapting).cbrt()
}

/// How much of the way to its white a viewer used to so many candela per square meter has got: CAM16's D.
pub fn degree(adapting: f32, room: Room) -> f32 {
    let [f, ..] = room.surround();
    (f * (1.0 - ((-adapting - 42.0) / 92.0).exp() / 3.6)).clamp(0.0, 1.0)
}

/// What CAM16 needs to know of a viewer: how they are used to light, in what is around.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Viewing {
    /// What each of the three is multiplied by, for the white they are used to (and as much of that as they are).
    pub gains: [f32; 3],
    /// F_L.
    pub lit: f32,
    /// N_bb, which is also N_cb.
    pub bright: f32,
    /// c times z: the power lightness goes with.
    pub power: f32,
    /// A_w: what white sends on.
    pub white: f32,
    /// 50000 / 13 times N_c times N_cb.
    pub tint: f32,
    /// (1.64 - 0.29^n)^0.73.
    pub pale: f32,
    /// c, for brightness.
    pub surround: f32,
}

/// What the cones send on, from what CAM16 adapts in (after the gains).
fn answer(lit: f32, adapted: [f32; 3]) -> [f32; 3] {
    adapted.map(|value| {
        let f = (lit * value.abs() / 100.0).powf(0.42);
        400.0 * value.signum() * f / (f + 27.13) + 0.1
    })
}

/// The other way.
fn unanswer(lit: f32, sent: [f32; 3]) -> [f32; 3] {
    sent.map(|value| {
        let y = value - 0.1;
        let a = y.abs().min(399.99);
        y.signum() * (100.0 / lit) * (27.13 * a / (400.0 - a)).powf(1.0 / 0.42)
    })
}

/// How light, how colourful, and the hue in radians: of a colour CAM16 tells by J, M and h.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Seen {
    pub lightness: f32,
    pub colourful: f32,
    pub hue: f32,
}

impl Viewing {
    /// Of a viewer used to a `white` (XYZ, as bright as `white[1]`) in light of `adapting` candela per square meter,
    /// with `background` of white around what they look at, and all the way to that white, or as far as `degree`.
    pub fn with(
        white: [f32; 3],
        adapting: f32,
        background: f32,
        room: Room,
        degree: Option<f32>,
    ) -> Viewing {
        let [_, c, nc] = room.surround();
        let lit = lit(adapting);
        let n = background / white[1];
        let z = 1.48 + n.sqrt();
        let bright = 0.725 * n.powf(-0.2);
        let d = degree.unwrap_or_else(|| self::degree(adapting, room)).clamp(0.0, 1.0);
        let cones = times(&CONES, white);
        let gains = cones.map(|value| d * white[1] / value + 1.0 - d);
        let sent = answer(lit, std::array::from_fn(|i| cones[i] * gains[i]));
        Viewing {
            gains,
            lit,
            bright,
            power: c * z,
            white: (2.0 * sent[0] + sent[1] + sent[2] / 20.0 - 0.305) * bright,
            tint: 50000.0 / 13.0 * nc * bright,
            pale: (1.64 - 0.29_f32.powf(n)).powf(0.73),
            surround: c,
        }
    }

    /// Of one used to daylight white as a screen shows it, all the way, in light of `adapting` candela per square meter.
    pub fn new(adapting: f32, room: Room) -> Viewing {
        Viewing::with(D65, adapting, BACKGROUND, room, Some(1.0))
    }

    /// How a colour (XYZ, its white as bright as 100) looks.
    pub fn forward(&self, xyz: [f32; 3]) -> Seen {
        let cones = times(&CONES, xyz);
        self.look(std::array::from_fn(|i| cones[i] * self.gains[i]))
    }

    /// The same from what CAM16 adapts in, after the gains.
    pub fn look(&self, adapted: [f32; 3]) -> Seen {
        let [r, g, b] = answer(self.lit, adapted);
        let a = r - 12.0 * g / 11.0 + b / 11.0;
        let bb = (r + g - 2.0 * b) / 9.0;
        let hue = bb.atan2(a);
        let all = (2.0 * r + g + b / 20.0 - 0.305) * self.bright;
        let lightness = 100.0 * (all / self.white).max(0.0).powf(self.power);
        let eccentric = ((hue + 2.0).cos() + 3.8) / 4.0;
        let t = self.tint * eccentric * a.hypot(bb) / (r + g + 21.0 * b / 20.0);
        let chroma = t.max(0.0).powf(0.9) * (lightness / 100.0).sqrt() * self.pale;
        Seen { lightness, colourful: chroma * self.lit.powf(0.25), hue }
    }

    /// How bright that looks (Q).
    pub fn brightness(&self, seen: Seen) -> f32 {
        4.0 / self.surround
            * (seen.lightness / 100.0).sqrt()
            * (self.white + 4.0)
            * self.lit.powf(0.25)
    }

    /// What colour (XYZ, its white as bright as 100) looks so.
    pub fn back(&self, seen: Seen) -> [f32; 3] {
        let adapted = self.unlook(seen);
        times(&inverse(&CONES), std::array::from_fn(|i| adapted[i] / self.gains[i]))
    }

    /// The same, to what CAM16 adapts in, after the gains.
    pub fn unlook(&self, seen: Seen) -> [f32; 3] {
        if seen.lightness <= 0.0 {
            return [0.0; 3];
        }
        let root = (seen.lightness / 100.0).sqrt();
        let chroma = seen.colourful / self.lit.powf(0.25);
        let mut t = (chroma / (root * self.pale)).powf(1.0 / 0.9);
        let all = self.white * (seen.lightness / 100.0).powf(1.0 / self.power);
        let p2 = all / self.bright + 0.305;
        let (sin, cos) = seen.hue.sin_cos();
        let eccentric = ((seen.hue + 2.0).cos() + 3.8) / 4.0;
        // (so colourful a colour is no colour at all: as colourful as can be, then)
        let lean = 11.0 * cos + 108.0 * sin;
        if lean < 0.0 {
            t = t.min(0.9 * 23.0 * self.tint * eccentric / -lean);
        }
        let gamma = 23.0 * p2 * t / (23.0 * self.tint * eccentric + t * lean);
        let (a, b) = (gamma * cos, gamma * sin);
        let sent = [
            (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0,
            (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0,
            (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0,
        ];
        unanswer(self.lit, sent)
    }
}

/// What the cones and rods take of light as a screen tells it, of each candela per square meter: L, M, S and the rods,
/// each by its own sensitivity to wavelengths, 1 at its most. (Least squares over smooth spectra of reflection under
/// daylight and lamps from 1900 to 10000 K; the cones are exact, the rods within 7 % for most.)
const RECEPTORS: [[f32; 3]; 4] = [
    [0.280_937_7, 0.691_068_1, 0.056_491_87],
    [0.086_130_67, 0.701_066_8, 0.092_250_94],
    [0.010_845_9, 0.066_864_15, 0.533_1],
    [0.004_154_49, 0.612_296_9, 0.369_999_8],
];
/// The colour of what rods see, in light as a screen tells it, for each of the gains of the three cones: Cao et al.'s
/// rod input into the three opponent channels (with K 45, S 10, k3 0.6, r_w 0.139, p 0.6189, k 0.2, 0.2, 0.29 and m
/// 0.63721, 0.39242, 1.6064), from opponents to cones and from cones to light. (Cao's m are the most of each cone's
/// sensitivity where L and M add up to photopic trolands, so what a cone takes over its m is what `RECEPTORS` has; the
/// rods take scotopic trolands, 1700 / 683 of theirs.)
const ROD_LIGHT: Matrix = [
    [21.353_115, -23.230_042, 0.677_005_6],
    [5.496_369, 17.311_902, -0.590_203_2],
    [42.138_11, 41.558_2, 3.853_196],
];
/// How each cone's gain falls with light, in trolands: 0.33 of what it takes, and of what the rods take by k / m.
const ROD_GAINS: Matrix = [
    [0.093_780_48, 0.385_905, 0.114_029_73],
    [0.030_162_28, 0.487_672_4, 0.185_332_5],
    [0.004_195_18, 0.112_857_37, 0.230_787_06],
];

/// Scotopic candela per square meter, of each photopic one of light as a screen tells it.
pub fn scotopic(c: [f32; 3]) -> f32 {
    1700.0 / 683.0 * dot(RECEPTORS[3], c).max(0.0)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The colour of what the rods see, of luminance 1, to an eye used to light of the colour `colour` (of luminance 1) that
/// comes to it as `trolands`. The cones' gains are those of the light the eye is used to (as in Cao et al., where they
/// are the background's), not of each spot: so a dark grey looks no bluer than white.
pub fn rod_colour(colour: [f32; 3], trolands: f32) -> [f32; 3] {
    let gains = ROD_GAINS.map(|row| 1.0 / (1.0 + dot(row, colour).max(0.0) * trolands).sqrt());
    let seen = times(&ROD_LIGHT, gains);
    let bright = dot(LUMINANCE, seen).max(1e-12);
    seen.map(|value| value / bright)
}

/// What the eye sees of light `c`: `cones` of it as the cones see it, and what the rods take of it times `rods`.
pub fn rods(c: [f32; 3], cones: f32, rods: [f32; 3]) -> [f32; 3] {
    // (no light makes a rod answer less than none: what lies beyond the colours a screen shows may seem to)
    let rod = dot(RECEPTORS[3], c).max(0.0);
    std::array::from_fn(|i| cones * c[i] + rods[i] * rod)
}

/// How much of what an eye sees it sees by cones, used to light of so many photopic and scotopic candela per square
/// meter: CIE 191:2010's m, 0 where it is all rods (0.005 and darker) and 1 where it is all cones (5 and brighter).
pub fn photopic(photopic: f32, scotopic: f32) -> f32 {
    const A: f32 = 0.767;
    const B: f32 = 0.3334;
    let peak = 683.0 / 1699.0;
    let mut m = 0.5;
    for _ in 0..20 {
        let mesopic = (m * photopic + (1.0 - m) * scotopic * peak) / (m + (1.0 - m) * peak);
        m = (A + B * mesopic.max(1e-9).log10()).clamp(0.0, 1.0);
    }
    m
}

/// Lightness above what a screen holds comes nearer and nearer to its white, from here on.
const KNEE: f32 = 70.0;

/// A finite shoulder with unit slope at the knee and zero slope at peak
/// white. Keep in step with appearance.slang.
pub fn rolled(lightness: f32) -> f32 {
    if lightness <= KNEE {
        return lightness;
    }
    let room = 100.0 - KNEE;
    let t = ((lightness - KNEE) / (2.5 * room)).min(1.0);
    KNEE + room * t * (2.5 + t * (0.5 * t - 2.0))
}

/// All a frame needs to be shown as it looks: from light where 1 is the white the eye is used to, to light where 1 is
/// the screen's white.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Look {
    /// From that light, with the rods' share, to what CAM16 adapts in for the viewer in the scene: its colour brought
    /// to daylight's as far as they get there, and the gains of a viewer used to daylight.
    pub to_cones: Matrix,
    pub scene: Viewing,
    pub screen: Viewing,
    /// From what CAM16 adapts in for the viewer at the screen, after the gains, to light as the screen tells it.
    pub from_cones: Matrix,
    /// How much of what the eye sees the cones see: CIE 191's m.
    pub cones: f32,
    /// What the rods see, of each of what they take of light: of the colour they see it, and as bright as CIE 191 weighs
    /// scotopic luminance beside photopic, 1 - m of it.
    pub rods: [f32; 3],
    /// Lightness from here on is rolled into the screen's white.
    pub knee: f32,
    /// What the screen's light is multiplied by at last: the eye sees less in the dark than a screen shows.
    pub shown: f32,
}

/// As bright a share of its white as a screen shows white, to an eye used to light of so many candela per square meter:
/// all of it in daylight, and less, as an eye never gets used to the dark so well that night looks like day. (The
/// brightness the eye of old was used to: 0.11 of each power of two of light, below that of a lit room.)
pub fn shown(adapting: f32) -> f32 {
    const FULL: f32 = 366.0;
    const DIMMER: f32 = 0.11;
    (adapting.max(1e-6) / FULL).powf(DIMMER).min(1.0)
}

/// For an eye used to light where a white surface is as bright and of the colour of `white` (light as a screen tells
/// it, in candela per square meter), of `adapting` candela per square meter, looking at a screen whose white is
/// `screen` candela per square meter, in a `room`.
pub fn look(white: [f32; 3], adapting: f32, screen: f32, room: Room) -> Look {
    look_with_night_colour(white, adapting, screen, room, 0.0)
}

/// Retain some cone colour at low illumination for display. At zero this
/// follows the original mesopic model, including fully scotopic vision.
pub fn look_with_night_colour(
    white: [f32; 3], adapting: f32, screen: f32, room: Room, retain: f32,
) -> Look {
    let bright = dot(LUMINANCE, white).max(1e-12);
    let colour = white.map(|value| value / bright);
    let cones = photopic(adapting, adapting * scotopic(colour));
    let cones = cones + (1.0 - cones) * retain.clamp(0.0, 1.0);
    // Of the mesopic luminance (CIE 191), the rods' part: 1 - m of the scotopic luminance, which is 1700 / 683 of what
    // they take, times V'(555 nm) 683 / 1699
    let rod_part = (1.0 - cones) * 1700.0 / 1699.0;
    let rods_see =
        rod_colour(colour, adapting * eye::pupil_area(adapting)).map(|value| value * rod_part);
    // The white as it looks, with what the rods see: what the eye gets used to
    let seen = rods(colour, cones, rods_see);
    let xyz = times(&TO_XYZ, seen);
    let lightness = xyz[1].max(1e-12);
    let scene = Viewing::new(adapting, Room::Average);
    let d = degree(adapting, Room::Average);
    let toward = times(&CONES, D65);
    let from = times(&CONES, xyz.map(|value| value * 100.0 / lightness));
    let balance: [f32; 3] = std::array::from_fn(|i| d * toward[i] / from[i] + 1.0 - d);
    let gains = std::array::from_fn(|i| balance[i] * scene.gains[i] * 100.0 / lightness);
    let to_cones = scaled(gains, &product(&CONES, &TO_XYZ));
    let screen_viewing = Viewing::new(0.2 * screen, room);
    let back = product(&FROM_XYZ, &inverse(&CONES));
    let from_cones: Matrix = std::array::from_fn(|row| {
        std::array::from_fn(|i| back[row][i] / screen_viewing.gains[i] / 100.0)
    });
    Look {
        to_cones,
        scene,
        screen: screen_viewing,
        from_cones,
        cones,
        rods: rods_see,
        knee: KNEE,
        shown: shown(adapting),
    }
}

impl Look {
    /// What the screen shows of light `c`, where 1 is the white the eye is used to: as finish.slang does it.
    pub fn show(&self, c: [f32; 3]) -> [f32; 3] {
        self.show_with_saturation(c, 1.0)
    }

    /// The same CAM16 saturation multiplier as the live Picture control.
    pub fn show_with_saturation(&self, c: [f32; 3], saturation: f32) -> [f32; 3] {
        let c = rods(c, self.cones, self.rods);
        let mut seen = self.scene.look(times(&self.to_cones, c));
        seen.colourful *= saturation * saturation;
        let lightness = seen.lightness;
        seen.lightness = rolled(lightness);
        // (as saturated as it was: what the screen cannot show of how bright it is, it does not make up for by colour)
        if seen.lightness < lightness {
            seen.colourful *= (seen.lightness / lightness).sqrt();
        }
        let adapted = self.screen.unlook(seen);
        let rgb = fitted(times(&self.from_cones, adapted).map(|value| value * self.shown));
        // Night adaptation dims diffuse white but cannot cap a bright emitter.
        let chroma = ((seen.colourful - 3.0) / 18.0).clamp(0.0, 1.0);
        let daylight = ((self.shown - 0.5) * 2.0).clamp(0.0, 1.0);
        let neutral = daylight * daylight * (3.0 - 2.0 * daylight)
            * (1.0 - chroma * chroma * (3.0 - 2.0 * chroma));
        let shoulder = 100.0 - self.knee;
        let start = 100.0 - 0.32 * neutral * shoulder;
        let end = 100.0 + (1.5 - 0.85 * neutral) * shoulder;
        let t = ((lightness - start) / (end - start)).clamp(0.0, 1.0);
        let peak = t * t * (3.0 - 2.0 * t);
        rgb.map(|value| value * (1.0 - peak) + peak)
    }
}

/// A colour brighter in one of the three than the screen can show loses as much of how intense it is as it has to, as
/// light and of the same hue as it is.
pub fn fitted(c: [f32; 3]) -> [f32; 3] {
    let most = c[0].max(c[1]).max(c[2]);
    if most <= 1.0 {
        return c;
    }
    let bright = dot(LUMINANCE, c);
    if bright >= 1.0 {
        return [1.0; 3];
    }
    c.map(|value| bright + (value - bright) * (1.0 - bright) / (most - bright))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32, within: f32) -> bool {
        (a - b).abs() <= within
    }

    #[test]
    fn as_cie_works_it_out() {
        // CIE 248:2022's example, as colour-science has it
        let viewing = Viewing::with([95.05, 100.0, 108.88], 318.31, 20.0, Room::Average, None);
        let seen = viewing.forward([19.01, 20.0, 21.78]);
        assert!(near(seen.lightness, 41.731_21, 2e-3), "{seen:?}");
        assert!(near(seen.colourful, 0.107_436_76, 2e-4), "{seen:?}");
        assert!(near(seen.hue.to_degrees().rem_euclid(360.0), 217.067_96, 0.1), "{seen:?}");
        assert!(near(viewing.brightness(seen), 195.371_7, 0.05));
    }

    #[test]
    fn there_and_back() {
        let viewing = Viewing::with([95.05, 100.0, 108.88], 318.31, 20.0, Room::Average, None);
        for xyz in [
            [19.01, 20.0, 21.78],
            [23.31, 14.57, 6.31],
            [18.0, 30.0, 5.0],
            [40.0, 20.0, 90.0],
            [5.0, 10.0, 40.0],
        ] {
            let back = viewing.back(viewing.forward(xyz));
            assert!(
                (0..3).all(|i| near(back[i], xyz[i], 1e-3 * xyz[i].max(1.0))),
                "{xyz:?} {back:?}"
            );
        }
        assert_eq!(viewing.back(viewing.forward([0.0; 3])), [0.0; 3]);
    }

    #[test]
    fn matrices_turn_back() {
        let one = product(&TO_XYZ, &FROM_XYZ);
        let mine = product(&CONES, &inverse(&CONES));
        for row in 0..3 {
            for column in 0..3 {
                let wanted = if row == column { 1.0 } else { 0.0 };
                assert!(
                    near(one[row][column], wanted, 1e-5) && near(mine[row][column], wanted, 1e-5)
                );
            }
        }
    }

    #[test]
    fn black_stays_black_and_white_white() {
        for (white, adapting) in
            [([30000.0; 3], 6000.0), ([100.0; 3], 20.0), ([0.05; 3], 0.01), ([1e-4; 3], 2e-5)]
        {
            let look = look(white, adapting, 200.0, Room::Dim);
            assert_eq!(look.show([0.0; 3]), [0.0; 3]);
            let shown = look.show([1.0; 3]).map(|value| value / look.shown);
            // (white is rolled a little into the screen's: there is room above it for what is brighter)
            assert!(shown.iter().all(|value| (0.6..0.95).contains(value)), "{adapting} {shown:?}");
            let colour = shown.map(|value| value / shown[1]);
            assert!(colour.iter().all(|value| near(*value, 1.0, 0.15)), "{adapting} {shown:?}");
        }
    }

    #[test]
    fn lamplight_is_mostly_white_but_not_all() {
        // A white wall under a lamp of 2856 K (CIE A)
        let a = times(&FROM_XYZ, [1.0985, 1.0, 0.355_85]).map(|value| value * 100.0);
        let look = look(a, 20.0, 200.0, Room::Dim);
        let wall = look.show(a.map(|value| value / 100.0));
        let (red, blue) = (wall[0] / wall[1], wall[2] / wall[1]);
        let (plain_red, plain_blue) = (a[0] / a[1], a[2] / a[1]);
        assert!(
            red > 1.02 && red < plain_red * 0.8 && blue < 0.98 && blue > plain_blue * 1.5,
            "{wall:?} {a:?}"
        );
    }

    #[test]
    fn night_is_dark_grey_and_red_goes_first() {
        let moon = [1.05, 1.0, 0.85];
        let red = [0.5, 0.06, 0.05];
        let day = look(moon.map(|value| value * 30000.0), 6000.0, 200.0, Room::Dim);
        let night = look(moon.map(|value| value * 0.05), 0.01, 200.0, Room::Dim);
        let colourful = |c: [f32; 3]| {
            let max = c.iter().fold(f32::MIN, |a, b| a.max(*b));
            let min = c.iter().fold(f32::MAX, |a, b| a.min(*b));
            (max - min) / max
        };
        let [by_day, by_night] = [day, night].map(|look| look.show(red));
        assert!(colourful(by_night) < 0.5 * colourful(by_day), "{by_day:?} {by_night:?}");
        let white_night = night.show([1.0; 3]);
        assert!(dot(LUMINANCE, white_night) < 0.6 * dot(LUMINANCE, day.show([1.0; 3])));
        // Red is darker beside white by night than by day (Purkinje)
        let share =
            |look: Look| dot(LUMINANCE, look.show(red)) / dot(LUMINANCE, look.show([1.0; 3]));
        assert!(share(night) < 0.8 * share(day), "{} {}", share(night), share(day));
        // In daylight the rods add nothing
        assert_eq!((day.cones, day.rods), (1.0, [0.0; 3]));
    }

    #[test]
    fn mesopic_as_cie_191() {
        assert_eq!(photopic(10.0, 25.0), 1.0);
        assert_eq!(photopic(1e-3, 2e-3), 0.0);
        let m = photopic(0.5, 1.0);
        assert!((0.6..0.75).contains(&m), "{m}");
    }

    #[test]
    fn rolled_keeps_what_fits() {
        assert_eq!(rolled(50.0), 50.0);
        assert!(rolled(100.0) < 100.0);
        assert_eq!(rolled(145.0), 100.0);
        for n in 0..200 {
            assert!(rolled(n as f32) <= rolled(n as f32 + 1.0));
        }
        let dim = look([20.0; 3], 20.0, 200.0, Room::Dim);
        assert_eq!(dim.show([32.0; 3]), [1.0; 3]);
    }
}
