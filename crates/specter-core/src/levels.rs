//! How bright things really are. Games state their lights against each other, so that all of them fit on a screen at
//! once; here they become what is measured in the world: lux, and candela per square meter.

use crate::scene::{Blend, Sun};
use crate::spectral::brightness;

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

/// What a light stated as `stated` has of its usual strength.
fn left(stated: f32, usual: f32) -> f32 {
    (stated / usual.max(1e-6)).clamp(0.0, 1.0).powf(STEEP)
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

fn as_bright(color: [f32; 3], to: f32) -> [f32; 3] {
    let now = brightness(color);
    if now > 0.0 { color.map(|part| part / now * to) } else { [0.0; 3] }
}

impl Levels {
    /// What falls on a surface facing the sun, in lux.
    pub fn sun(self, sun: &Sun, usual: &Usual) -> [f32; 3] {
        match self {
            Levels::Real => {
                let stated = brightness(sun.strength);
                as_bright(sun.strength, sun_at(sun.towards[2]) * left(stated, usual.sun))
            }
            Levels::Game => sun.strength.map(|part| part * GAME_WHITE),
        }
    }

    /// What the sky sends down on average, in candela per square meter.
    pub fn sky(self, sky: [f32; 3], sun: Option<&Sun>, usual: &Usual) -> [f32; 3] {
        match self {
            Levels::Real => {
                let height = sun.map_or(HEIGHT, |sun| sun.towards[2]);
                as_bright(sky, sky_at(height) / PI * left(brightness(sky), usual.sky))
            }
            Levels::Game => sky.map(|part| part * GAME_WHITE),
        }
    }

    /// And by how much its picture is made brighter where nothing says how bright the sky is.
    pub fn sky_picture(self, usual: &Usual) -> f32 {
        match self {
            Levels::Real => sky_at(HEIGHT) / PI / usual.sky.max(1e-6),
            Levels::Game => GAME_WHITE,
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

    fn sun(height: f32, strength: f32) -> Sun {
        let towards = [(1.0 - height * height).sqrt(), 0.0, height];
        Sun { towards, strength: [strength; 3], radius: SUN_RADIUS, style: 0 }
    }

    #[test]
    fn a_day_and_a_night() {
        let usual = Usual::default();
        let facing = |height, strength| Levels::Real.sun(&sun(height, strength), &usual)[0];
        assert!((95_000.0..105_000.0).contains(&facing(0.83, 5.0)));
        assert!(facing(0.1, 5.0) < 0.2 * facing(0.83, 5.0) && facing(-0.1, 5.0) == 0.0);
        // Moonlight
        assert!((0.05..1.0).contains(&facing(0.83, PI / 18.0)));
        let sky = |sky| Levels::Real.sky([sky; 3], Some(&sun(0.83, 5.0)), &usual)[0] * PI;
        assert!((13_000.0..17_000.0).contains(&sky(0.5)) && sky(0.02) < 0.1 && sky(0.0) == 0.0);
    }

    #[test]
    fn colours_stay() {
        let mut low = sun(0.5, 4.0);
        low.strength = [4.0, 2.0, 1.0];
        let [red, green, blue] = Levels::Real.sun(&low, &Usual::default());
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
