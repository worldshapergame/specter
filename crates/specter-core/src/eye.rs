//! How the viewer's eye gets used to the light: from how much of the picture is how bright, what is shown as white.

/// How many steps of brightness are told apart.
pub const STEPS: usize = 128;
/// The first one is everything darker than this power of two, in candela per square meter; the last, all that is
/// brighter than the other.
pub const DARKEST: f32 = -22.0;
pub const BRIGHTEST: f32 = 20.0;

/// What an eye used to daylight makes of the usual brightness in the brighter half of what it sees, 1 being white; and how
/// much less of it the darker that is: an eye never gets used to the dark so well that night looks like day.
const KEY: f32 = 0.36;
const DAY: f32 = 5000.0;
const DIMMER: f32 = 0.11;
/// Where nearly all that is darker is a spot of light, that is not to be more than so much over white.
const HIGHEST: f32 = 4.0;
/// Darker than this, an eye gets no more used to it.
const FAINTEST: f32 = 1e-4;

/// Seconds it takes for most of it to get used to more and to less light. (Really it is minutes to all of the latter.)
const TO_BRIGHT: f32 = 0.25;
const TO_DARK: f32 = 0.8;
/// It leaves things as they are up to this many powers of two away, and stops this close.
const ENOUGH: f32 = 0.2;
const THERE: f32 = 0.02;

/// What the brightness of things is multiplied by to be shown, as a power of two.
fn wanted(counts: &[u32]) -> f32 {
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
    let level = between(0.5, 0.95);
    let key = KEY.log2() + DIMMER * (level - DAY.log2());
    (key - level).min(HIGHEST.log2() - between(0.97, 0.99))
}

/// An eye, from frame to frame.
#[derive(Debug, Clone, Copy)]
pub struct Eye {
    used_to: f32,
    moves: bool,
    /// It has not seen anything yet of what it looks at now.
    opens: bool,
}

impl Default for Eye {
    fn default() -> Self {
        Eye { used_to: (KEY / DAY).log2(), moves: false, opens: true }
    }
}

impl Eye {
    /// What it sees from now on has nothing to do with what it saw before: it is used to it as soon as it has seen it.
    pub fn open(&mut self) {
        self.opens = true;
    }

    /// It sees so much of each brightness, for so many seconds. True if that is all new to it.
    pub fn see(&mut self, counts: &[u32], seconds: f32) -> bool {
        let wanted = wanted(counts);
        if std::mem::take(&mut self.opens) {
            let far = (wanted - self.used_to).abs() > 0.5;
            (self.used_to, self.moves) = (wanted, false);
            return far;
        }
        let way = wanted - self.used_to;
        self.moves = way.abs() > if self.moves { THERE } else { ENOUGH };
        if self.moves {
            let takes = if way < 0.0 { TO_BRIGHT } else { TO_DARK };
            self.used_to += way * (1.0 - (-seconds.max(0.0) / takes).exp());
        }
        false
    }

    /// What brightness is multiplied by for the screen, where 1 is white.
    pub fn exposure(&self) -> f32 {
        self.used_to.exp2()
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
        assert!(shown.is_sorted() && shown[0] > 0.02 && (0.3..0.4).contains(&shown[3]));
        // Where there is nothing at all, the eye opens as far as it can, and no further
        let blind = opened(&[(0.0, 100)]);
        assert!(blind.is_finite() && (blind / opened(&[(1e-5, 100)]) - 1.0).abs() < 0.01);
    }

    #[test]
    fn a_spot_of_light_is_not_lost_in_white() {
        assert!(200.0 * opened(&[(0.01, 90), (200.0, 10)]) < 4.5);
    }

    #[test]
    fn it_gets_used_to_things_once() {
        let (day, room) = (picture(&[(5000.0, 100)]), picture(&[(10.0, 100)]));
        let mut eye = Eye::default();
        assert!(!eye.see(&day, 0.0));
        let start = eye.exposure();
        let mut last = start;
        for _ in 0..1200 {
            assert!(!eye.see(&room, 1.0 / 150.0));
            assert!(eye.exposure() >= last);
            last = eye.exposure();
        }
        assert!((last / opened(&[(10.0, 100)]) - 1.0).abs() < 0.03);
        // Little changes leave it as it is
        eye.see(&picture(&[(10.0, 97), (30.0, 3)]), 1.0);
        assert_eq!(eye.exposure(), last);
        eye.open();
        assert!(eye.see(&day, 0.0) && (eye.exposure() / start - 1.0).abs() < 1e-3);
    }
}
