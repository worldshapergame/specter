//! How the viewer's eye gets used to the light: from how much of the picture is how bright, what is shown as white.

/// How many steps of brightness are told apart.
pub const STEPS: usize = 128;
/// The first one is everything darker than this power of two, in candela per square meter; the last, all that is
/// brighter than the other.
pub const DARKEST: f32 = -22.0;
pub const BRIGHTEST: f32 = 20.0;

/// What an eye used to daylight makes of the usual brightness of what it sees, 1 being white; and how much less of it the
/// darker that is: an eye never gets used to the dark so well that night looks like day.
const KEY: f32 = 0.36;
const DAY: f32 = 5000.0;
const DIMMER: f32 = 0.11;
/// It is never more than this: sunlit stone is to have room above it for what is brighter, and its own grain.
const BRIGHT: f32 = 0.27;
/// Darker than this, an eye gets no more used to it.
const FAINTEST: f32 = 1e-4;

/// Seconds until most of it is used to more light, and to less: what it sees with, and its pupil. (Really it is minutes
/// to all of the dark.)
const NERVES: [f32; 2] = [1.5, 3.0];
const PUPIL: [f32; 2] = [1.0, 3.0];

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

/// How wide the pupil is open where so many candela per square meter fill what one sees: how much light it lets in, as a
/// power of two. The formula is Stanley and Davies' of 1995.
fn pupil(brightness: f32) -> f32 {
    /// Square degrees a screen stands for.
    const SEEN: f32 = 5000.0;
    let closes = (brightness * SEEN / 846.0).powf(0.41);
    2.0 * (7.75 - 5.75 * closes / (closes + 2.0)).log2()
}

/// What the brightness of things is multiplied by to be shown, as powers of two: by what the eye sees with, and by its
/// pupil. A spot of light moves only the pupil, and that has not far to go.
fn wanted(counts: &[u32]) -> [f32; 2] {
    let each = (BRIGHTEST - DARKEST) / (STEPS - 2) as f32;
    let middle = |step: usize| DARKEST + (step as f32 - 0.5) * each;
    let all: f32 = counts.iter().map(|count| *count as f32).sum();
    let darkest = FAINTEST.log2();
    // How bright it is on average from one share of the picture to another, the darkest first
    let between = |from: f32, to: f32| {
        let (mut below, mut sum, mut weight) = (0.0, 0.0, 0.0);
        for (step, count) in counts.iter().enumerate() {
            let above = below + *count as f32;
            let within = (above.min(to * all) - below.max(from * all)).max(0.0);
            sum += within * middle(step).max(darkest);
            weight += within;
            below = above;
        }
        if weight > 0.0 { sum / weight } else { darkest }
    };
    let level = between(0.4, 0.8);
    let key = (KEY.log2() + DIMMER * (level - DAY.log2())).min(BRIGHT.log2());
    let light = counts.iter().enumerate().skip(1);
    let mean =
        light.map(|(step, count)| *count as f32 * middle(step).exp2()).sum::<f32>() / all.max(1.0);
    [key - level - pupil(level.exp2()), pupil(mean.max(FAINTEST))]
}

/// As bright a share of white as what is of the usual brightness is shown, to an eye that multiplies light by this.
pub fn grey(exposure: f32) -> f32 {
    // (`wanted`, the other way round)
    let day = KEY.log2() - DIMMER * DAY.log2();
    let level = (day - exposure.log2()) / (1.0 - DIMMER);
    (day + DIMMER * level).exp2().min(BRIGHT)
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

/// How much brighter than to an eye used to the light there the traced picture holds it, at least and at most. The
/// cleaning loses detail in what is darker than that, and what is brighter does not fit in half a float.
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

/// How bright what is usually seen is, in candela per square meter, to an eye that multiplies light by this.
pub fn usual(exposure: f32) -> f32 {
    grey(exposure) / exposure.max(f32::MIN_POSITIVE)
}

/// What looks at the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Viewer {
    #[default]
    Eye,
    /// One that chooses its shutter and sensitivity by the light, as a camera left to itself does.
    Camera,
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
    let brightness = usual(exposure);
    match viewer {
        Viewer::Eye => (sums(brightness) - sums(SCREEN)).max(frame),
        Viewer::Camera => Camera::metered(brightness).shutter,
    }
}

/// An eye, from frame to frame.
#[derive(Debug, Clone, Copy)]
pub struct Eye {
    nerves: Slow,
    pupil: Slow,
    /// What it is going to multiply brightness by, as a power of two.
    wants: f32,
    /// It has not seen anything yet of what it looks at now.
    opens: bool,
    pub speeds: Speeds,
}

impl Default for Eye {
    fn default() -> Self {
        let pupil = Slow { at: pupil(DAY), ..Slow::default() };
        let nerves = Slow { at: (BRIGHT / DAY).log2() - pupil.at, ..Slow::default() };
        Eye { nerves, pupil, wants: nerves.at + pupil.at, opens: true, speeds: Speeds::default() }
    }
}

impl Eye {
    /// What it sees from now on has nothing to do with what it saw before: it is used to it as soon as it has seen it.
    pub fn open(&mut self) {
        self.opens = true;
    }

    /// It sees so much of each brightness, for so many seconds.
    pub fn see(&mut self, counts: &[u32], seconds: f32) {
        let [nerves, pupil] = wanted(counts);
        self.wants = nerves + pupil;
        if std::mem::take(&mut self.opens) {
            self.nerves = Slow { at: nerves, ..Slow::default() };
            self.pupil = Slow { at: pupil, ..Slow::default() };
        }
        self.nerves.go(nerves, seconds, self.speeds.nerves);
        self.pupil.go(pupil, seconds, self.speeds.pupil);
    }

    /// What brightness is multiplied by for the screen, where 1 is white.
    pub fn exposure(&self) -> f32 {
        (self.nerves.at + self.pupil.at).exp2()
    }

    /// The same once it is used to the light there is.
    pub fn used(&self) -> f32 {
        self.wants.exp2()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with so many parts of each brightness.
    fn picture(parts: &[(f32, u32)]) -> [u32; STEPS] {
        let mut counts = [0; STEPS];
        for (brightness, count) in parts {
            let each = (BRIGHTEST - DARKEST) / (STEPS - 2) as f32;
            let step = ((brightness.log2() - DARKEST) / each + 1.0).clamp(0.0, 127.0);
            counts[step as usize] += count;
        }
        counts
    }

    fn opened(parts: &[(f32, u32)]) -> f32 {
        let mut eye = Eye::default();
        eye.see(&picture(parts), 0.0);
        eye.exposure()
    }

    #[test]
    fn night_stays_darker_than_day() {
        let shown = [0.001, 1.0, 100.0, 5000.0].map(|level| level * opened(&[(level, 100)]));
        assert!(shown.is_sorted() && shown[0] > 0.02 && (0.2..0.3).contains(&shown[3]));
        // Where there is nothing at all, the eye opens as far as it can, and no further
        let blind = opened(&[(0.0, 100)]);
        assert!(blind.is_finite() && (blind / opened(&[(1e-5, 100)]) - 1.0).abs() < 0.01);
    }

    #[test]
    fn the_usual_brightness_is_known_by_what_light_is_multiplied_by() {
        for level in [0.01_f32, 1.0, 100.0, 5000.0] {
            let exposure = opened(&[(level, 100)]);
            assert!((grey(exposure) / (level * exposure) - 1.0).abs() < 0.2, "{level}");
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
            assert_eq!(eye.used(), opened(&[(10.0, 100)]));
            assert!(eye.exposure() >= last);
            last = eye.exposure();
        }
        assert!((last / opened(&[(10.0, 100)]) - 1.0).abs() < 0.03);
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
        let at = |level: f32| gathers(Viewer::Eye, opened(&[(level, 100)]), frame);
        let [night, dusk, room, day] = [1e-3, 0.1, 10.0, 5000.0].map(at);
        assert!(night > dusk && dusk > room && room >= day);
        // In daylight the eye at the screen does it all, but for a frame
        assert_eq!(day, frame);
        assert!((0.06..0.075).contains(&night), "{night}");
        assert_eq!(gathers(Viewer::Eye, opened(&[(5000.0, 100)]), 0.05), 0.05);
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
        assert_eq!(gathers(Viewer::Camera, 1.0, 0.01), Camera::metered(usual(1.0)).shutter);
    }

    #[test]
    fn the_scale_stays_from_sun_to_dim_rooms() {
        let used = |level| opened(&[(level, 100)]);
        let [sun, room, dim, night] = [12000.0, 100.0, 0.2, 1e-4].map(used);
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
