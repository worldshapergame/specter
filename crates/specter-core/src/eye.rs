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
