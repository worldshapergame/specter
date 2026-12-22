//! How the viewer's eye gets used to the light: from how brightly what it sees is lit, what is white, and of what colour.

use crate::appearance;

/// How many steps of brightness are told apart.
pub const STEPS: usize = 128;
/// The first one is everything darker than this power of two, in candela per square meter; the last, all that is
/// brighter than the other.
pub const DARKEST: f32 = -22.0;
pub const BRIGHTEST: f32 = 20.0;
/// What the meter counts (shaders/eye.slang): how much of the picture is how bright; how much of it is lit how brightly
/// (as bright as a white surface would be there); and for each of the latter, of red, green and blue, the sums of the
/// light that came back (over the step's own brightness) and of what of white light would have come back there, in
/// `SHADES`.
pub const METERED: usize = 8 * STEPS;
pub const SHADES: f32 = 256.0;

/// Darker than this, an eye gets no more used to it.
const FAINTEST: f32 = 1e-4;
/// Of the light falling on what is seen, an eye takes as white what falls on the brighter part: what lies between these
/// shares of it, from the darkest. What is lit by the sun is white, what lies in the shade of it is not (and what glows
/// itself, and the few brightest places, do not count).
const WHITE_FROM: f32 = 0.6;
const WHITE_TO: f32 = 0.9;
/// Where nothing that is lit is seen, as the sky alone, the usual brightness is taken as this share of white.
const USUAL: f32 = 0.2;
/// The eye used to the day, before it has seen anything.
const DAY: f32 = 25000.0;

/// Seconds until most of it is used to more light, and to less: what it sees with, and its pupil. (Really it is minutes
/// to all of the dark.)
const NERVES: [f32; 2] = [1.5, 3.0];
const PUPIL: [f32; 2] = [1.0, 3.0];
/// How it gets used to the colour of light: most of it in seconds, the rest within a minute or so (90 % after one,
/// Fairchild and Reniff, 1995). The share of the first, and seconds for each.
const QUICK: f32 = 0.6;
const COLOUR: [f32; 2] = [2.0, 43.0];

/// Those, as they may be chosen: seconds to more light and to less.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speeds {
    pub nerves: [f32; 2],
    pub pupil: [f32; 2],
}

impl Default for Speeds {
    fn default() -> Self {
        Speeds { nerves: NERVES, pupil: PUPIL }
    }
}
/// It leaves things as they are up to this many powers of two away, and stops this close.
const ENOUGH: f32 = 0.2;
const THERE: f32 = 0.02;

/// How wide the pupil is open, in millimeters, where so many candela per square meter fill what one sees. The formula is
/// Stanley and Davies' of 1995.
fn pupil_wide(brightness: f32) -> f32 {
    /// Square degrees a screen stands for.
    const SEEN: f32 = 5000.0;
    let closes = (brightness.max(0.0) * SEEN / 846.0).powf(0.41);
    7.75 - 5.75 * closes / (closes + 2.0)
}

/// How much light the pupil lets in, as a power of two.
fn pupil(brightness: f32) -> f32 {
    2.0 * pupil_wide(brightness).log2()
}

/// How large it is then, in square millimeters: candela per square meter times this are trolands.
pub fn pupil_area(brightness: f32) -> f32 {
    std::f32::consts::PI / 4.0 * pupil_wide(brightness).powi(2)
}

/// The middle of each step, as a power of two.
fn middle(step: usize) -> f32 {
    let each = (BRIGHTEST - DARKEST) / (STEPS - 2) as f32;
    DARKEST + (step as f32 - 0.5) * each
}

/// For each step, how much of `counts` lies between the shares `from` and `to` of all, from the darkest.
fn between(counts: &[u32], from: f32, to: f32) -> impl Iterator<Item = (usize, f32)> + '_ {
    let all: f32 = counts.iter().map(|count| *count as f32).sum();
    counts.iter().enumerate().scan(0.0, move |below, (step, count)| {
        let above = *below + *count as f32;
        let within = (above.min(to * all) - below.max(from * all)).max(0.0);
        *below = above;
        Some((step, within))
    })
}

/// How bright it is on average there, as a power of two; or nothing, where nothing is.
fn level(counts: &[u32], from: f32, to: f32) -> Option<f32> {
    let darkest = FAINTEST.log2();
    let (sum, weight) = between(counts, from, to)
        .fold((0.0, 0.0), |(sum, weight), (step, within)| {
            (sum + within * middle(step).max(darkest), weight + within)
        });
    (weight > 0.0).then(|| sum / weight)
}

/// What the eye wants: what brightness is multiplied by so that white is 1, as powers of two, by what it sees with and by
/// its pupil; and the colour of the light it takes as white, as powers of two of red and blue to its brightness. A spot
/// of light moves only the pupil, and that has not far to go.
fn wanted(counts: &[u32]) -> ([f32; 2], [f32; 2]) {
    let bright = &counts[..STEPS];
    let lit = counts.get(STEPS..2 * STEPS).unwrap_or(&[]);
    let all: f32 = bright.iter().map(|count| *count as f32).sum();
    let seen: f32 = lit.iter().map(|count| *count as f32).sum();
    // (the light falling on what is seen, as long as enough of that is seen; else what is usual)
    let white = match level(lit, WHITE_FROM, WHITE_TO) {
        Some(white) if seen >= 0.01 * all => white,
        _ => level(bright, 0.4, 0.8).map_or(FAINTEST.log2(), |level| level) - USUAL.log2(),
    }
    .max((FAINTEST / USUAL).log2());
    let mut colour = [0.0; 2];
    if seen >= 0.01 * all {
        // (of each of red, green and blue, all that came back over all that white light would have: a ratio of sums, the
        // former as bright as it came, so that it is the same in whichever step each part of it was counted)
        let (mut came, mut back) = ([0.0_f32; 3], [0.0_f32; 3]);
        let sum = |at: usize, step: usize| {
            counts.get(at * STEPS + step).map_or(0.0, |shades| *shades as f32)
        };
        for (step, within) in between(lit, WHITE_FROM, WHITE_TO) {
            let count = lit[step] as f32;
            if within > 0.0 && count > 0.0 {
                for i in 0..3 {
                    came[i] += within / count * sum(2 + i, step) * middle(step).exp2();
                    back[i] += within / count * sum(5 + i, step);
                }
            }
        }
        let light: [f32; 3] =
            std::array::from_fn(|i| if back[i] > 0.0 { came[i] / back[i] } else { 0.0 });
        let bright: f32 = (0..3).map(|i| appearance::LUMINANCE[i] * light[i]).sum();
        if bright > 0.0 {
            colour = [light[0], light[2]].map(|of| (of / bright).clamp(1.0 / 16.0, 16.0).log2());
        }
    }
    let usual = white + USUAL.log2();
    let mean = bright
        .iter()
        .enumerate()
        .skip(1)
        .map(|(step, count)| *count as f32 * middle(step).exp2())
        .sum::<f32>()
        / all.max(1.0);
    ([-white - pupil(usual.exp2()), pupil(mean.max(FAINTEST))], colour)
}

/// What brightness is multiplied by so that the white the eye is used to is 1, for one that multiplies it by `exposure` for
/// the screen (as `Eye::exposure`).
fn to_white(exposure: f32) -> f32 {
    // (`exposure` is that times `appearance::shown` of the light it is used to, which grows as a power of that below
    // where it is 1)
    let at = |times: f32| times * appearance::shown(USUAL / times);
    let (mut low, mut high) = (exposure.ln() - 1.0, exposure.ln() + 40.0);
    if at(low.exp()) > exposure {
        return exposure;
    }
    for _ in 0..60 {
        let half = (low + high) / 2.0;
        if at(half.exp()) > exposure {
            high = half;
        } else {
            low = half;
        }
    }
    ((low + high) / 2.0).exp()
}

/// How bright the white an eye that multiplies brightness by `exposure` for the screen is used to is, in candela per
/// square meter: as bright as a white surface in the light that falls on most of what it sees.
pub fn white(exposure: f32) -> f32 {
    1.0 / to_white(exposure)
}

/// And how bright it is usually around what it looks at: the light it is used to (CAM16's L_A).
pub fn adapting(exposure: f32) -> f32 {
    USUAL * white(exposure)
}

/// Something that goes where it has to be: slowly at first, then fast, then slowly again.
#[derive(Debug, Clone, Copy, Default)]
struct Slow {
    at: f32,
    speed: f32,
    moves: bool,
}

impl Slow {
    fn go(&mut self, to: f32, seconds: f32, takes: [f32; 2]) {
        let way = self.at - to;
        self.moves = way.abs() > if self.moves { THERE } else { ENOUGH };
        if !self.moves {
            self.speed = 0.0;
            return;
        }
        // As a weight on a spring that does not swing: 63% of the way is done after 2.15 of this
        let pace = 2.15 / takes[usize::from(way < 0.0)];
        let passed = pace * seconds.max(0.0);
        let left = (-passed).exp();
        let push = (self.speed + pace * way) * seconds.max(0.0);
        self.speed = (self.speed - pace * push) * left;
        self.at = to + (way + push) * left;
    }
}

/// How brightly lit the traced picture holds things, of how brightly lit an eye used to the light there would show them,
/// at least and at most. The cleaning loses detail in what is darker than that, and what is brighter does not fit in half
/// a float.
const LEAST: f32 = 1.0 / 128.0;
const MOST: f32 = 256.0;

/// What light is multiplied by in the traced picture: from midday sun down to a dim room.
pub const EVERYDAY: f32 = 1.0 / 192.0;

/// The same in the next picture, for light an eye used to it would multiply by `light`. The cleaning has to start anew
/// where this changes, which shows, so it goes far enough to stay there.
pub fn scale(mut now: f32, light: f32) -> f32 {
    const STEP: f32 = 1024.0;
    while now > light * MOST {
        now /= STEP;
    }
    while now < light * LEAST {
        now *= STEP;
    }
    now
}

/// What looks at the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Viewer {
    #[default]
    Eye,
    /// One that chooses its shutter and sensitivity by the light, as a camera left to itself does.
    Camera,
    Both,
}

/// For how long an eye adds up the light it gets before it sees it, in seconds, where so many candela per square meter
/// fill what it sees: its critical duration, within which only the sum of the light counts (Bloch's law). About a tenth
/// of a second in the dark (Barlow 1958) and a quarter of that in daylight (Graham and Margaria 1935), and in between
/// evenly on the logarithm of both.
fn sums(brightness: f32) -> f32 {
    const DARK: (f32, f32) = (0.01, 0.1);
    const LIT: (f32, f32) = (100.0, 0.025);
    let way = (brightness.max(1e-9).log10() - DARK.0.log10()) / (LIT.0.log10() - DARK.0.log10());
    let way = way.clamp(0.0, 1.0);
    let way = way * way * (3.0 - 2.0 * way);
    (DARK.1.ln() + (LIT.1.ln() - DARK.1.ln()) * way).exp()
}

/// How bright a screen in a room is on average where it shows the usual brightness, in candela per square meter: the eye
/// of who looks at it adds up so much of what it shows by itself.
const SCREEN: f32 = 50.0;

/// A camera, as it chooses for itself where what it sees is mostly so many candela per square meter: the aperture stays
/// open as far as it goes, the sensitivity is the least until the shutter would have to stay open longer than one can
/// hold a camera still, then more up to the most it has, then the shutter stays open longer up to as long as it can be.
/// By the exposure equation N²/t = L·S/K, with K = 12.5 as cameras meter (ISO 2720).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// The aperture, as the focal length over its width.
    pub f_number: f32,
    /// The sensitivity, ISO.
    pub iso: f32,
    /// Seconds the shutter is open.
    pub shutter: f32,
}

impl Camera {
    const F_NUMBER: f32 = 2.8;
    const METERED: f32 = 12.5;
    const LEAST_ISO: f32 = 100.0;
    const MOST_ISO: f32 = 6400.0;
    const HELD: f32 = 1.0 / 60.0;
    const LONGEST: f32 = 1.0 / 15.0;

    pub fn metered(brightness: f32) -> Self {
        let brightness = brightness.max(1e-9);
        let n = Self::F_NUMBER;
        // Seconds the shutter is open for a sensitivity, and the sensitivity for so many seconds
        let open = |iso: f32| n * n * Self::METERED / (brightness * iso);
        let iso = |seconds: f32| n * n * Self::METERED / (brightness * seconds);
        let (iso, shutter) = if open(Self::LEAST_ISO) <= Self::HELD {
            (Self::LEAST_ISO, open(Self::LEAST_ISO))
        } else if iso(Self::HELD) <= Self::MOST_ISO {
            (iso(Self::HELD), Self::HELD)
        } else {
            (Self::MOST_ISO, open(Self::MOST_ISO).min(Self::LONGEST))
        };
        Camera { f_number: n, iso, shutter }
    }
}

/// For how long light is gathered into one picture, in seconds, where the usual brightness is shown multiplied by
/// `exposure` and a frame lasts `frame` seconds. An eye adds up longer in the dark; of that, the eye that looks at the
/// screen adds up a part itself, and the rest is to be in the picture. Never less than a frame: what moves would be seen
/// in steps, where an eye sees a trail.
pub fn gathers(viewer: Viewer, exposure: f32, frame: f32) -> f32 {
    let brightness = adapting(exposure);
    match viewer {
        Viewer::Eye => (sums(brightness) - sums(SCREEN)).max(frame),
        Viewer::Camera => Camera::metered(brightness).shutter,
        // Variances of two independent integration windows add.
        Viewer::Both => gathers(Viewer::Eye, exposure, frame).hypot(Camera::metered(brightness).shutter),
    }
}

/// An eye, from frame to frame.
#[derive(Debug, Clone, Copy)]
pub struct Eye {
    nerves: Slow,
    pupil: Slow,
    /// What it is going to multiply brightness by so that white is 1, as a power of two.
    wants: f32,
    /// How red and how blue the light it is used to is, of its brightness, as powers of two: as it gets used to it
    /// quickly, and slowly.
    quick: [f32; 2],
    slow: [f32; 2],
    /// It has not seen anything yet of what it looks at now.
    opens: bool,
    pub speeds: Speeds,
}

impl Default for Eye {
    fn default() -> Self {
        let pupil = Slow { at: pupil(USUAL * DAY), ..Slow::default() };
        let nerves = Slow { at: -DAY.log2() - pupil.at, ..Slow::default() };
        Eye {
            nerves,
            pupil,
            wants: nerves.at + pupil.at,
            quick: [0.0; 2],
            slow: [0.0; 2],
            opens: true,
            speeds: Speeds::default(),
        }
    }
}

impl Eye {
    /// What it sees from now on has nothing to do with what it saw before: it is used to it as soon as it has seen it.
    pub fn open(&mut self) {
        self.opens = true;
    }

    /// It sees so much of each brightness, and of light, for so many seconds (`counts` as `METERED` says).
    pub fn see(&mut self, counts: &[u32], seconds: f32) {
        let ([nerves, pupil], colour) = wanted(counts);
        self.wants = nerves + pupil;
        if std::mem::take(&mut self.opens) {
            self.nerves = Slow { at: nerves, ..Slow::default() };
            self.pupil = Slow { at: pupil, ..Slow::default() };
            (self.quick, self.slow) = (colour, colour);
        }
        self.nerves.go(nerves, seconds, self.speeds.nerves);
        self.pupil.go(pupil, seconds, self.speeds.pupil);
        for (at, takes) in [(&mut self.quick, COLOUR[0]), (&mut self.slow, COLOUR[1])] {
            let gone = 1.0 - (-seconds.max(0.0) / takes).exp();
            for (now, to) in at.iter_mut().zip(colour) {
                *now += (to - *now) * gone;
            }
        }
    }

    /// How wide its pupil is open now, in meters.
    pub fn pupil(&self) -> f32 {
        (self.pupil.at / 2.0).exp2() / 1000.0
    }

    /// What brightness is multiplied by for the screen, where 1 is its white: white is shown as that, but in the dark.
    pub fn exposure(&self) -> f32 {
        let times = (self.nerves.at + self.pupil.at).exp2();
        times * appearance::shown(USUAL / times)
    }

    /// The same once it is used to the light there is.
    pub fn used(&self) -> f32 {
        let times = self.wants.exp2();
        times * appearance::shown(USUAL / times)
    }

    /// The colour of the light it takes as white, as a screen tells it, as bright as 1.
    pub fn white(&self) -> [f32; 3] {
        let [red, blue] =
            std::array::from_fn(|i| (QUICK * self.quick[i] + (1.0 - QUICK) * self.slow[i]).exp2());
        let [r, g, b] = appearance::LUMINANCE;
        [red, ((1.0 - r * red - b * blue) / g).max(0.0), blue]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(brightness: f32) -> usize {
        let each = (BRIGHTEST - DARKEST) / (STEPS - 2) as f32;
        ((brightness.log2() - DARKEST) / each + 1.0).clamp(0.0, 127.0) as usize
    }

    /// A picture with so many parts of each brightness, and nothing known of how it is lit.
    fn picture(parts: &[(f32, u32)]) -> Vec<u32> {
        let mut counts = vec![0; METERED];
        for (brightness, count) in parts {
            counts[step(*brightness)] += count;
        }
        counts
    }

    /// One of surfaces that send back so much of the light, lit so brightly, of that colour: so many of each.
    fn lit(parts: &[(f32, f32, [f32; 3], u32)]) -> Vec<u32> {
        let parts: Vec<_> = parts
            .iter()
            .map(|(light, back, colour, count)| (*light, [*back; 3], *colour, *count))
            .collect();
        coloured(&parts)
    }

    /// The same, of surfaces that send back so much of red, green and blue, as shaders/eye.slang counts them.
    fn coloured(parts: &[(f32, [f32; 3], [f32; 3], u32)]) -> Vec<u32> {
        let mut counts = vec![0; METERED];
        let luminance =
            |of: [f32; 3]| (0..3).map(|i| appearance::LUMINANCE[i] * of[i]).sum::<f32>();
        for (light, back, colour, count) in parts {
            let tint = luminance(*colour);
            let came: [f32; 3] = std::array::from_fn(|i| light * back[i] * colour[i] / tint);
            let sent = luminance(*back);
            counts[step(luminance(came))] += count;
            let at = step(luminance(came) / sent);
            counts[STEPS + at] += count;
            let level =
                (DARKEST + (at as f32 - 0.5) * (BRIGHTEST - DARKEST) / (STEPS - 2) as f32).exp2();
            // (rounded up or down by pixel: over many, as many shades as there are)
            let shades = |of: f32| (of * SHADES * *count as f32).round() as u32;
            for i in 0..3 {
                counts[(2 + i) * STEPS + at] += shades(came[i] / level);
                counts[(5 + i) * STEPS + at] += shades(back[i]);
            }
        }
        counts
    }

    fn opened(counts: &[u32]) -> Eye {
        let mut eye = Eye::default();
        eye.see(counts, 0.0);
        eye
    }

    #[test]
    fn white_is_what_is_lit_white() {
        // Snow and coal in the same sun: the same white
        let snow = opened(&lit(&[(30000.0, 0.9, [1.0; 3], 100)]));
        let coal = opened(&lit(&[(30000.0, 0.05, [1.0; 3], 100)]));
        assert!((white(snow.exposure()) / 30000.0 - 1.0).abs() < 0.1, "{}", white(snow.exposure()));
        // (but for the pupil, which snow closes more)
        assert!((snow.exposure() / coal.exposure()).log2().abs() < 0.3);
        // A sunlit street with a fifth of it in shade: white is what the sun lights
        let street = opened(&lit(&[(30000.0, 0.3, [1.0; 3], 80), (3000.0, 0.3, [1.0; 3], 20)]));
        assert!((white(street.exposure()) / 30000.0 - 1.0).abs() < 0.15);
        // And the colour of that light
        let lamp = opened(&lit(&[(100.0, 0.5, [1.3, 0.95, 0.4], 100)]));
        let colour = lamp.white();
        assert!(
            (colour[0] / 1.3 * 0.95 - colour[1]).abs() < 0.05 && colour[2] < 0.5 * colour[0],
            "{colour:?}"
        );
    }

    #[test]
    fn white_is_the_lamp_over_coloured_things() {
        // Yellow, blue, red and grey things under one lamp, each lit as brightly: the light's own colour, though each
        // sends back little of some of it
        let lamp = [1.3, 0.95, 0.4];
        let chart =
            [[0.7, 0.55, 0.05], [0.08, 0.15, 0.5], [0.5, 0.07, 0.05], [0.4; 3], [0.2, 0.45, 0.1]];
        let parts: Vec<_> = chart.iter().map(|back| (100.0, *back, lamp, 50)).collect();
        let colour = opened(&coloured(&parts)).white();
        let bright: f32 = (0..3).map(|i| appearance::LUMINANCE[i] * lamp[i]).sum();
        for i in 0..3 {
            assert!((colour[i] / (lamp[i] / bright) - 1.0).abs() < 0.03, "{colour:?}");
        }
    }

    #[test]
    fn night_stays_darker_than_day() {
        let shown = [0.001, 1.0, 100.0, 5000.0]
            .map(|level| level * opened(&picture(&[(level, 100)])).exposure());
        assert!(
            shown.is_sorted() && shown[0] > 0.02 && (0.15..0.25).contains(&shown[3]),
            "{shown:?}"
        );
        // Where there is nothing at all, the eye opens as far as it can, and no further
        let blind = opened(&picture(&[(0.0, 100)])).exposure();
        assert!(
            blind.is_finite()
                && (blind / opened(&picture(&[(1e-5, 100)])).exposure() - 1.0).abs() < 0.01
        );
    }

    #[test]
    fn white_is_known_by_what_light_is_multiplied_by() {
        for level in [0.001_f32, 0.01, 1.0, 100.0, 5000.0] {
            let exposure = opened(&picture(&[(level, 100)])).exposure();
            assert!(
                (adapting(exposure) / level - 1.0).abs() < 0.2,
                "{level} {}",
                adapting(exposure)
            );
        }
    }

    #[test]
    fn a_flame_leaves_the_room_as_it_is() {
        let room = picture(&[(10.0, 100)]);
        let flame = picture(&[(10.0, 96), (10000.0, 4)]);
        let close = picture(&[(10.0, 60), (10000.0, 40)]);
        let mut eye = Eye::default();
        eye.see(&room, 0.0);
        let before = eye.exposure();
        // As long as one looks at it the pupil gets smaller, and not at once
        let mut after = |counts: &[u32], seconds: f32| {
            (0..(seconds * 150.0) as u32).for_each(|_| eye.see(counts, 1.0 / 150.0));
            (eye.exposure() / before).log2()
        };
        assert!(after(&flame, 0.1) > -0.05);
        assert!((-1.6..-0.4).contains(&after(&flame, 10.0)));
        assert!(after(&room, 20.0).abs() < 0.25);
        // A glance at one that is close
        assert!(after(&close, 0.2) > -0.6);
    }

    #[test]
    fn it_gets_used_to_things_once() {
        let (day, room) = (picture(&[(5000.0, 100)]), picture(&[(10.0, 100)]));
        let mut eye = Eye::default();
        eye.see(&day, 0.0);
        let start = eye.exposure();
        let mut last = start;
        for _ in 0..3000 {
            eye.see(&room, 1.0 / 150.0);
            assert_eq!(eye.used(), opened(&room).exposure());
            assert!(eye.exposure() >= last);
            last = eye.exposure();
        }
        assert!((last / opened(&room).exposure() - 1.0).abs() < 0.03);
        // Little changes leave it as it is
        eye.see(&picture(&[(10.0, 97), (30.0, 3)]), 1.0);
        assert_eq!(eye.exposure(), last);
        eye.open();
        eye.see(&day, 0.0);
        assert!((eye.exposure() / start - 1.0).abs() < 1e-3);
    }

    #[test]
    fn an_eye_gathers_longer_in_the_dark() {
        assert!((sums(1e-4) - 0.1).abs() < 1e-4 && (sums(5000.0) - 0.025).abs() < 1e-4);
        assert!((0.024..0.028).contains(&sums(SCREEN)));
        let frame = 1.0 / 150.0;
        let at =
            |level: f32| gathers(Viewer::Eye, opened(&picture(&[(level, 100)])).exposure(), frame);
        let [night, dusk, room, day] = [1e-3, 0.1, 10.0, 5000.0].map(at);
        assert!(night > dusk && dusk > room && room >= day);
        // In daylight the eye at the screen does it all, but for a frame
        assert_eq!(day, frame);
        assert!((0.06..0.075).contains(&night), "{night}");
        assert_eq!(gathers(Viewer::Eye, opened(&picture(&[(5000.0, 100)])).exposure(), 0.05), 0.05);
    }

    #[test]
    fn a_camera_chooses_as_the_exposure_equation_says() {
        let lit = |camera: Camera, brightness: f32| {
            camera.f_number.powi(2) / camera.shutter * Camera::METERED / (brightness * camera.iso)
        };
        // Sun, room, dim, night: the least sensitivity, then the shutter held, then all of it
        let sun = Camera::metered(5000.0);
        assert!(sun.iso == 100.0 && (sun.shutter - 0.98 / 5000.0).abs() < 1e-6);
        let room = Camera::metered(10.0);
        assert!(room.shutter == 1.0 / 60.0 && (room.iso - 588.0).abs() < 0.5);
        let dim = Camera::metered(0.5);
        assert!(dim.iso == 6400.0 && (dim.shutter - 0.0153 / 0.5).abs() < 1e-4);
        for (camera, brightness) in [(sun, 5000.0), (room, 10.0), (dim, 0.5)] {
            assert!((lit(camera, brightness) - 1.0).abs() < 1e-3);
        }
        // Darker than it can be made out, the shutter stays as long as it goes
        let night = Camera::metered(0.01);
        assert!(night.iso == 6400.0 && night.shutter == 1.0 / 15.0);
        assert_eq!(gathers(Viewer::Camera, 1.0, 0.01), Camera::metered(adapting(1.0)).shutter);
    }

    #[test]
    fn colour_comes_in_seconds_and_the_rest_in_a_minute() {
        let daylight = lit(&[(1000.0, 0.5, [1.0; 3], 100)]);
        let lamp = lit(&[(1000.0, 0.5, [1.4, 0.92, 0.35], 100)]);
        let mut eye = opened(&daylight);
        let red = |eye: &Eye| eye.white()[0].log2();
        let all = red(&opened(&lamp));
        let mut after = |seconds: f32| {
            (0..(seconds * 60.0) as u32).for_each(|_| eye.see(&lamp, 1.0 / 60.0));
            red(&eye) / all
        };
        let [first, minute] = [after(5.0), after(55.0)];
        assert!((0.5..0.75).contains(&first) && (0.85..0.97).contains(&minute), "{first} {minute}");
    }

    #[test]
    fn the_white_eye_and_the_screen_agree() {
        for times in [1e-5_f32, 1e-3, 0.1, 10.0, 1000.0] {
            let exposure = times * appearance::shown(USUAL / times);
            assert!((to_white(exposure) / times - 1.0).abs() < 1e-3, "{times}");
        }
    }

    #[test]
    fn the_scale_stays_from_sun_to_dim_rooms() {
        let used = |level| opened(&picture(&[(level, 100)])).used();
        let [sun, room, dim, night] = [8000.0, 100.0, 0.2, 1e-4].map(used);
        for light in [sun, room, dim] {
            assert_eq!(scale(EVERYDAY, light), EVERYDAY);
        }
        // In the dark it changes once, and once when the light is back
        let dark = scale(EVERYDAY, night);
        assert!(dark != EVERYDAY && scale(dark, used(1.0)) == dark);
        let lit = scale(dark, room);
        assert_eq!(lit, EVERYDAY);
    }
}
