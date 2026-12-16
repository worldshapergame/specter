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

fn as_bright(color: [f32; 3], to: f32) -> [f32; 3] {
    let now = brightness(color);
    if now > 0.0 { color.map(|part| part / now * to) } else { [0.0; 3] }
}

impl Levels {
    /// The light from outside, by everything that tells of it: the sun, what the sky is said to send down, and how bright
    /// its `picture` is on average, white being 1. Makers state the second as it suits a place, and often next to nothing
    /// under a blue sky; but what one sees there is what lights the place. The brightest of the three says what time of
    /// day it is, and beside it the others are as the game has them.
    pub fn outside(
        self,
        sun: Option<&Sun>,
        sky: Option<[f32; 3]>,
        picture: f32,
        usual: &Usual,
    ) -> Outside {
        let strength = sun.map_or([0.0; 3], |sun| sun.strength);
        let stated = sky.map_or(0.0, brightness);
        let color = sky.filter(|_| stated > 0.0).unwrap_or([1.0; 3]);
        match self {
            Levels::Real => {
                // MUST BE MADE UNIVERSAL: z is taken as up. A game whose up is another axis (a sun found from its
                // shadows, in a game nothing is known of) gets the sun's height wrong; up is to come from the camera or
                // the game, not from towards[2].
                let height = sun.map_or(HEIGHT, |sun| sun.towards[2]);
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

    fn sun(height: f32, strength: f32) -> Sun {
        let towards = [(1.0 - height * height).sqrt(), 0.0, height];
        Sun { towards, strength: [strength; 3], radius: SUN_RADIUS, style: 0 }
    }

    #[test]
    fn a_day_and_a_night() {
        let usual = Usual::default();
        let facing = |height, strength| {
            Levels::Real.outside(Some(&sun(height, strength)), None, 0.0, &usual).sun[0]
        };
        assert!((95_000.0..105_000.0).contains(&facing(0.83, 5.0)));
        assert!(facing(0.1, 5.0) < 0.2 * facing(0.83, 5.0) && facing(-0.1, 5.0) == 0.0);
        // Moonlight
        assert!((0.05..1.0).contains(&facing(0.83, PI / 18.0)));
        let sky = |sky| Levels::Real.outside(None, Some([sky; 3]), 0.0, &usual).sky[0] * PI;
        assert!((13_000.0..17_000.0).contains(&sky(0.5)) && sky(0.02) < 0.1 && sky(0.0) == 0.0);
    }

    #[test]
    fn a_sky_is_as_bright_as_it_is_seen() {
        let usual = Usual::default();
        let noon = sun(0.83, 5.0);
        let sky = |sun, stated: f32, picture| {
            Levels::Real.outside(sun, Some([stated; 3]), picture, &usual).sky[0]
        };
        // A day, whatever it is said to send down, or whether there is a sun
        assert!(sky(Some(&noon), 0.01, 0.5) > 4000.0 && sky(None, 0.0, 0.5) > 4000.0);
        // Stars only: as dark as night without a sun, and still far darker than by day with one
        assert!(sky(None, 0.0, 0.007) < 0.01 && sky(Some(&noon), 0.0, 0.007) < 100.0);
        // It is never made darker than it is said to be
        assert_eq!(sky(Some(&noon), 0.4, 0.1), sky(Some(&noon), 0.4, 0.0));
    }

    #[test]
    fn colours_stay() {
        let mut low = sun(0.5, 4.0);
        low.strength = [4.0, 2.0, 1.0];
        let [red, green, blue] = Levels::Real.outside(Some(&low), None, 0.0, &Usual::default()).sun;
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
