//! How bright things really are. Games state their lights against each other, so that all of them fit on a screen at
//! once; here they become what is measured in the world: lux, and candela per square meter.

use crate::scene::{Blend, Camera, Sun};
use crate::spectral::{self, brightness};

/// How a game's numbers for light are taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Levels {
    /// The sun, the sky, lamps and what glows are as bright as such things are. Their colours stay the game's.
    #[default]
    Real,
    /// All are as bright beside each other as the game has them.
    Game,
}

/// What is usual in a game, in the numbers of [`crate::scene::Lamp`]: as strong as 1 is the light a white surface has to
/// send out to be shown as plain white.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usual {
    /// What falls on a surface that faces the sun, on a day it calls clear, or more.
    pub sun: f32,
    /// What its sky then sends down from everywhere.
    pub sky: f32,
    /// What falls on a surface facing one of its lamps, a meter away from it.
    pub lamp: f32,
}

impl Default for Usual {
    fn default() -> Self {
        // Plain white in the sun, and two meters from a lamp
        Usual { sun: PI, sky: 0.4, lamp: 4.0 * PI }
    }
}

const PI: f32 = std::f32::consts::PI;

/// What falls on a surface facing a usual lamp from a meter away, in lux: that of a 36 W fluorescent tube, 3350 lumens,
/// if it went all round.
const LAMP: f32 = 3350.0 / (4.0 * PI);
/// What a sign or a screen sends out where it is white, in candela per square meter.
const SCREEN: f32 = 500.0;
/// And a flame, as everything is taken to be whose light is added to what is behind it, where that is as bright as the
/// game's screen can be.
const FLAME: f32 = 10_000.0;
/// As bright is the game's plain white if all is to stay as it has it: a white wall outside on a dull day.
pub const GAME_WHITE: f32 = 1000.0;

/// Screens and games' numbers get darker far less than the world does: a night that is drawn 20 times darker than the
/// day is 400,000 times darker. So much steeper the world is.
const STEEP: f32 = 4.3;

/// How bright games draw the sky of a clear day, white being 1.
const DAY_SKY: f32 = 0.4;

/// What a light stated as `stated` has of its usual strength.
fn part(stated: f32, usual: f32) -> f32 {
    (stated / usual.max(1e-6)).clamp(0.0, 1.0)
}

/// What lights a place from outside.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Outside {
    /// What falls on a surface facing the sun, in lux.
    pub sun: [f32; 3],
    /// What the sky sends down on average, in candela per square meter.
    pub sky: [f32; 3],
}

/// Lux on a surface facing the sun at this sine of its height, under a clear sky (Illuminating Engineering Society).
fn sun_at(height: f32) -> f32 {
    if height <= 0.0 { 0.0 } else { 127_500.0 * (-0.21 / height).exp() }
}

/// And lux from the rest of that sky on a surface facing up.
fn sky_at(height: f32) -> f32 {
    800.0 + 15_500.0 * height.max(0.0).sqrt()
}

/// A sun that is not stated is taken to stand this high: its sine.
const HEIGHT: f32 = 0.7;

/// The sun's light where it leaves it, against daylight: as a black body as hot as the sun's face, 5772 K (IAU 2015 B3).
/// (The measured spectrum, with its dark lines, is up to a tenth off that in one band or another)
fn sun_leaves(nm: f32) -> f32 {
    let metres = nm * 1e-9;
    metres.powi(-5) / ((0.014_387_77 / (metres * 5772.0)).exp() - 1.0)
}

/// What clear air takes of light going straight up through it, at a wavelength: what its molecules scatter (Rayleigh, at
/// sea level, as Hansen and Travis 1974 have it) and what the haze of a clear day does (Angstrom: 0.04 at 1 micrometre,
/// falling as its 1.3rd power). Ozone takes less than 0.05 more around 600 nm, which is left out.
fn air_takes(nm: f32) -> f32 {
    let um = nm / 1000.0;
    let rayleigh = 0.008_569 * um.powi(-4) * (1.0 + 0.0113 * um.powi(-2) + 0.000_13 * um.powi(-4));
    let haze = 0.04 * um.powf(-1.3);
    rayleigh + haze
}

/// How many times as much air light goes through from the sun as from straight above, at this sine of its height
/// (Kasten and Young 1989: the earth is round, and air bends light, so it stays finite at the horizon).
fn air_mass(height: f32) -> f32 {
    let degrees = height.clamp(0.0, 1.0).acos().to_degrees();
    1.0 / (height.max(0.0) + 0.50572 * (96.07995 - degrees).powf(-1.6364))
}

/// The colour of sunlight that has come through a clear sky, as bright as 1, where the sun stands at this sine of its
/// height: white beside daylight high up, and redder the lower it is, as the air on the way scatters blue more.
pub fn sunlight(height: f32) -> [f32; 3] {
    let mass = air_mass(height);
    let bands = std::array::from_fn(|band| {
        let nm = spectral::WAVELENGTHS[band];
        sun_leaves(nm) / spectral::D65[band] * (-mass * air_takes(nm)).exp()
    });
    as_bright(spectral::color(&bands).map(|part| part.max(0.0)), 1.0)
}

fn as_bright(color: [f32; 3], to: f32) -> [f32; 3] {
    let now = brightness(color);
    if now > 0.0 { color.map(|part| part / now * to) } else { [0.0; 3] }
}

/// Which way is up in a world nothing tells that of, learned from its camera. Games keep the camera's sides level, so
/// however it turns, its right stays across up: two rights far enough apart say which way up is, across both, on the side
/// of the camera's own up. Each such pair counts for as much as they are apart. Until the camera has turned so far, its
/// own up is taken. (A camera that leans now and then, as one that sways, adds a little that the others outweigh)
#[derive(Debug, Clone, Copy, Default)]
pub struct Upright {
    /// The camera's right when up was last learned.
    right: Option<[f32; 3]>,
    /// What is across each two rights, summed.
    sum: [f64; 3],
}

impl Upright {
    /// How far apart two rights must be to say anything: the sine of about 10 degrees.
    const APART: f32 = 0.17;

    pub fn learn(&mut self, camera: &Camera) {
        let right = unit(camera.right);
        let Some(before) = self.right else {
            self.right = Some(right);
            return;
        };
        let across = cross(before, right);
        if length(across) < Self::APART {
            return;
        }
        let side = if dot(across, camera.up) < 0.0 { -1.0 } else { 1.0 };
        (0..3).for_each(|i| self.sum[i] += f64::from(across[i] * side));
        self.right = Some(right);
    }

    /// Up, as far as it was learned; else that of this camera.
    pub fn up(&self, camera: &Camera) -> [f32; 3] {
        let sum = self.sum.map(|part| part as f32);
        if length(sum) > 0.0 { unit(sum) } else { unit(camera.up) }
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = length(a);
    if l > 0.0 { a.map(|part| part / l) } else { [0.0, 0.0, 1.0] }
}

impl Levels {
    /// The light from outside, by everything that tells of it: the sun, what the sky is said to send down, and how bright
    /// its `picture` is on average, white being 1. Makers state the second as it suits a place, and often next to nothing
    /// under a blue sky; but what one sees there is what lights the place. The brightest of the three says what time of
    /// day it is, and beside it the others are as the game has them. `up`: which way is up where the sun is told of.
    pub fn outside(
        self,
        sun: Option<&Sun>,
        sky: Option<[f32; 3]>,
        picture: f32,
        usual: &Usual,
        up: [f32; 3],
    ) -> Outside {
        let strength = sun.map_or([0.0; 3], |sun| sun.strength);
        let stated = sky.map_or(0.0, brightness);
        let color = sky.filter(|_| stated > 0.0).unwrap_or([1.0; 3]);
        match self {
            Levels::Real => {
                let height = sun.map_or(HEIGHT, |sun| dot(sun.towards, up));
                let of_sun = part(brightness(strength), usual.sun);
                let of_sky = part(stated, usual.sky).max(part(picture, DAY_SKY));
                let day = of_sun.max(of_sky).powf(STEEP - 1.0);
                Outside {
                    sun: as_bright(strength, sun_at(height) * of_sun * day),
                    sky: as_bright(color, sky_at(height) / PI * of_sky * day),
                }
            }
            Levels::Game => Outside {
                sun: strength.map(|part| part * GAME_WHITE),
                sky: as_bright(color, stated.max(picture) * GAME_WHITE),
            },
        }
    }

    /// By how much lamps are made stronger. It is the same for all of a game's, so that they stay as they are beside
    /// each other.
    pub fn lamps(self, usual: &Usual) -> f32 {
        match self {
            Levels::Real => LAMP / usual.lamp.max(1e-6),
            Levels::Game => GAME_WHITE,
        }
    }

    /// How bright something is that glows by itself, where it is white.
    pub fn glow(self, blend: Blend) -> f32 {
        match (blend, self) {
            // (nothing that takes light away sends any out)
            (Blend::Multiply(_), _) => 1.0,
            (_, Levels::Game) => GAME_WHITE,
            (Blend::Add | Blend::AddByAlpha | Blend::Premultiplied, _) => FLAME,
            _ => SCREEN,
        }
    }

    /// How bright a flame is where the game shows it white, and whether it is as bright as one anywhere else.
    pub fn flame(self) -> (f32, bool) {
        match self {
            Levels::Real => (FLAME, true),
            Levels::Game => (GAME_WHITE, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::SUN_RADIUS;

    const UP: [f32; 3] = [0.0, 0.0, 1.0];

    fn sun(height: f32, strength: f32) -> Sun {
        let towards = [(1.0 - height * height).sqrt(), 0.0, height];
        Sun { towards, strength: [strength; 3], radius: SUN_RADIUS, style: 0 }
    }

    #[test]
    fn a_day_and_a_night() {
        let usual = Usual::default();
        let facing = |height, strength| {
            Levels::Real.outside(Some(&sun(height, strength)), None, 0.0, &usual, UP).sun[0]
        };
        assert!((95_000.0..105_000.0).contains(&facing(0.83, 5.0)));
        assert!(facing(0.1, 5.0) < 0.2 * facing(0.83, 5.0) && facing(-0.1, 5.0) == 0.0);
        // Moonlight
        assert!((0.05..1.0).contains(&facing(0.83, PI / 18.0)));
        let sky = |sky| Levels::Real.outside(None, Some([sky; 3]), 0.0, &usual, UP).sky[0] * PI;
        assert!((13_000.0..17_000.0).contains(&sky(0.5)) && sky(0.02) < 0.1 && sky(0.0) == 0.0);
    }

    #[test]
    fn a_sky_is_as_bright_as_it_is_seen() {
        let usual = Usual::default();
        let noon = sun(0.83, 5.0);
        let sky = |sun, stated: f32, picture| {
            Levels::Real.outside(sun, Some([stated; 3]), picture, &usual, UP).sky[0]
        };
        // A day, whatever it is said to send down, or whether there is a sun
        assert!(sky(Some(&noon), 0.01, 0.5) > 4000.0 && sky(None, 0.0, 0.5) > 4000.0);
        // Stars only: as dark as night without a sun, and still far darker than by day with one
        assert!(sky(None, 0.0, 0.007) < 0.01 && sky(Some(&noon), 0.0, 0.007) < 100.0);
        // It is never made darker than it is said to be
        assert_eq!(sky(Some(&noon), 0.4, 0.1), sky(Some(&noon), 0.4, 0.0));
    }

    #[test]
    fn sunlight_reddens_as_it_sets() {
        let red_for_blue = |height: f32| {
            let [red, _, blue] = sunlight(height);
            red / (blue + 1e-6)
        };
        // High up a little warmer than daylight, which has the blue sky in it; at the horizon deep orange
        let noon = sunlight(0.95);
        assert!(noon.iter().all(|part| (0.7..1.25).contains(part)), "{noon:?}");
        assert!((1.2..1.7).contains(&red_for_blue(0.95)));
        assert!(red_for_blue(0.5) < red_for_blue(0.2) && red_for_blue(0.2) < red_for_blue(0.05));
        assert!(red_for_blue(0.02) > 4.0);
        assert!((brightness(sunlight(0.3)) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn up_is_as_said() {
        let usual = Usual::default();
        let mut high = sun(0.83, 5.0);
        // (the same sun in a world whose up is y)
        high.towards = [high.towards[0], high.towards[2], 0.0];
        let z = Levels::Real.outside(Some(&sun(0.83, 5.0)), None, 0.0, &usual, UP).sun[0];
        let y = Levels::Real.outside(Some(&high), None, 0.0, &usual, [0.0, 1.0, 0.0]).sun[0];
        assert!((z - y).abs() < 1e-3 * z);
    }

    #[test]
    fn up_from_a_camera_that_turns() {
        // A world whose up is y, and a camera looking 30 degrees down while it turns round
        let camera = |yaw: f32| {
            let (s, c) = yaw.sin_cos();
            let (down, level) = (0.5f32, 0.75f32.sqrt());
            let forward = [s * level, -down, c * level];
            let right = [c, 0.0, -s];
            let up = cross(forward, right);
            Camera { position: [0.0; 3], forward, right, up, tangent: [1.0; 2] }
        };
        let mut upright = Upright::default();
        upright.learn(&camera(0.0));
        // (it looks down: its own up leans)
        assert!(upright.up(&camera(0.0))[1] < 0.9);
        for step in 1..20 {
            upright.learn(&camera(step as f32 * 0.3));
        }
        let up = upright.up(&camera(0.0));
        assert!((up[1] - 1.0).abs() < 1e-4, "{up:?}");
    }

    #[test]
    fn colours_stay() {
        let mut low = sun(0.5, 4.0);
        low.strength = [4.0, 2.0, 1.0];
        let [red, green, blue] =
            Levels::Real.outside(Some(&low), None, 0.0, &Usual::default(), UP).sun;
        assert!((red / green - 2.0).abs() < 1e-4 && (green / blue - 2.0).abs() < 1e-4);
    }

    #[test]
    fn a_room_with_a_lamp() {
        let usual = Usual { lamp: 14.0, ..Usual::default() };
        let one = 14.0 * Levels::Real.lamps(&usual);
        // 2.5 m below it a desk gets what a living room has
        assert!((20.0..100.0).contains(&(one / (2.5 * 2.5))));
        assert_eq!(Levels::Game.lamps(&usual), GAME_WHITE);
    }
}
