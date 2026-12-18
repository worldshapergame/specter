//! The sun as a game draws it into its sky. Where that is seen to move, or to be just where the scene says its sun is,
//! it is the sun: and where it goes, the sun goes, and where it is gone, there is none. So a game whose day goes round
//! has its sun and its night, without anything being told of it; one whose sun stands still keeps the one it is told
//! of.
//!
//! shaders/sky_sun.slang finds the brightest of the picture of the sky in each frame it runs in.

/// As in shaders/sky_sun.slang.
const WAY_BITS: u32 = 9;
const LEVELS: f32 = 256.0;
/// How much brighter than the mean of the sky its brightest is where it is a sun's.
const OVER: f32 = 4.0;
/// And how bright it is at least, where white in a game's picture is 1: a sun is as bright as anything a game shows, or
/// more. (Under a sky that is nearly black at night, a few stars together are many times brighter than its mean)
const LEAST: f32 = 0.75;
/// And how much less bright than the brightest the sun was seen at it may be: it dims as it sets, a moon or a star is
/// far less bright.
const DIMMER: f32 = 1.0 / 16.0;
/// Two ways within this of each other are the same, as the cosine between them: 3 degrees.
const SAME: f32 = 0.998_63;
/// How far it may have gone from where it was a look before, as the cosine: 15 degrees. (What is further is not it.)
const NEAR: f32 = 0.965_93;
/// So many looks in a row see it in the same place, or as it moves on, before it counts.
const STEADY: u32 = 8;
/// So many looks in a row see none before there is no sun.
const GONE: u32 = 30;
/// Over so many seconds of looks the way it goes is followed: the sky's picture shows it in squares of a third of a
/// degree, which a sun going round in a day of minutes crosses in a second or two. The line that runs nearest to where
/// it was seen in those says where it is now, so it moves on in every frame and not in steps.
const FOLLOWED: f64 = 4.0;
/// And no further on that line than so many seconds after it was seen last.
const AHEAD: f64 = 1.0;
/// How far it must have gone round in one course, in radians (two degrees), for the course to say how fast it goes and
/// round what.
const ROUND: f64 = 0.035;
/// Of the course, a place at least so many seconds after the one kept before is kept, and no more than so many places.
const APART: f64 = 0.5;
const PLACES: usize = 256;
/// And how far on round it is followed once it is gone: past the night to the next morning and no further.
const NIGHT_ROUND: f32 = 4.0;
/// A sun is seen above the horizon, by more than this sine of its height (a degree): what is brightest lower down is the
/// glow of one that has set, which a sky's dusk keeps where it went down while the sun goes on under.
const RISEN: f32 = 0.017_45;
/// How far from the brightest the middle of what is about as bright may be, to be taken for that sun's: the cosine of
/// 30 degrees, as far as shaders/sky_sun.slang looks.
const MIDDLE_NEAR: f32 = 0.866;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot64(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn cross64(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The way and the brightness that shaders/sky_sun.slang keeps in one number; none in 0.
pub fn unfold(key: u32) -> Option<([f32; 3], f32)> {
    let level = key >> (2 * WAY_BITS + 1);
    if level == 0 {
        return None;
    }
    let side = ((1 << WAY_BITS) - 1) as f32;
    let at = |bits: u32| (bits & ((1 << WAY_BITS) - 1)) as f32 / side * 2.0 - 1.0;
    let (mut x, mut y) = (at(key), at(key >> WAY_BITS));
    let z = 1.0 - x.abs() - y.abs();
    if z < 0.0 {
        (x, y) = ((1.0 - y.abs()) * x.signum(), (1.0 - x.abs()) * y.signum());
    }
    let long = (x * x + y * y + z * z).sqrt();
    let light = (level as f32 / LEVELS - 16.0).exp2();
    Some(([x / long, y / long, z / long], light))
}

#[derive(Default)]
pub struct SkySun {
    /// Where it was last seen, and in how many looks in a row it was where it was the look before.
    last: Option<([f32; 3], u32)>,
    /// Where it first stood still, once it did.
    first: Option<[f32; 3]>,
    /// In how many looks in a row it was where the scene's sun is.
    agreed: u32,
    /// Whether it is the sun.
    believed: bool,
    /// The brightest it was seen at, since.
    brightest: f32,
    /// Looks in a row that saw none.
    missing: u32,
    /// When it was seen where, as it went on from where it was the look before, for as long as [`FOLLOWED`] says.
    seen: std::collections::VecDeque<(f64, [f32; 3])>,
    /// When it was where, on the course it is on: since it went on from where it was the look before each time.
    path: Vec<(f64, [f32; 3])>,
    /// The course it was last seen on, where that went far enough round to say how fast it goes.
    course: Option<Course>,
    /// Which way is up, where that is known.
    up: Option<[f32; 3]>,
}

/// A sun going round the sky: last seen `way` at `when`, turning about `axis` by `rate` radians a second.
#[derive(Clone, Copy)]
struct Course {
    when: f64,
    way: [f32; 3],
    axis: [f32; 3],
    rate: f32,
}

impl SkySun {
    /// Another place, with another sky.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// A look at the picture of the sky found `key` (shaders/sky_sun.slang) brightest, and the `middle` of all near it
    /// that is about as bright, where that was looked for; the mean of the sky is `mean`, so many `seconds` after some
    /// moment; the scene says its sun is `told`. (Where the sun is painted as a wide disc, as bright all over, its
    /// brightest is anywhere on it from one look to the next: its middle is where it is)
    pub fn saw(
        &mut self,
        key: u32,
        middle: Option<[f32; 3]>,
        mean: f32,
        told: Option<[f32; 3]>,
        seconds: f64,
    ) {
        let Some((brightest, light)) = unfold(key) else { return };
        let way =
            middle.filter(|middle| dot(*middle, brightest) >= MIDDLE_NEAR).unwrap_or(brightest);
        let risen = self.up.is_none_or(|up| dot(way, up) > RISEN);
        let bright = risen
            && mean > 0.0
            && light > OVER * mean
            && light >= LEAST
            && light >= DIMMER * self.brightest;
        let went_on = self.last.is_none_or(|(last, _)| dot(last, way) >= NEAR);
        // (what jumps across the sky is not the sun, but where none was seen for long, it is anywhere)
        if !bright || (!went_on && self.missing < GONE) {
            self.missing = self.missing.saturating_add(1);
            if self.missing >= GONE {
                self.last = None;
            }
            return;
        }
        self.missing = 0;
        // (where it went somewhere else, it is followed from there)
        if !went_on || self.last.is_none() {
            self.seen.clear();
            self.path.clear();
        }
        self.seen.push_back((seconds, way));
        self.follow(seconds, way);
        while self.seen.front().is_some_and(|(when, _)| *when < seconds - FOLLOWED) {
            self.seen.pop_front();
        }
        let steady = match self.last {
            Some((last, count)) if dot(last, way) >= SAME => count.saturating_add(1),
            Some((_, count)) if went_on => count.saturating_add(1),
            _ => 1,
        };
        self.last = Some((way, steady));
        if steady < STEADY {
            return;
        }
        let first = *self.first.get_or_insert(way);
        let agrees = told.is_some_and(|told| dot(told, way) >= SAME);
        self.agreed = if agrees { self.agreed.saturating_add(1) } else { 0 };
        if !self.believed && (self.agreed >= STEADY || dot(first, way) < SAME) {
            self.believed = true;
            specter_core::say!("the sun is where the sky shows it: towards {way:.3?}");
        }
        if self.believed {
            self.brightest = self.brightest.max(light);
        }
    }

    /// Which way is up in the picture of the sky, as it is learned.
    pub fn upright(&mut self, up: [f32; 3]) {
        self.up = Some(up);
    }

    /// Where the sun is, so many `seconds` after the moment [`SkySun::saw`] counts from: `None` while the sky says nothing
    /// of it; `Some(None)` while it shows there is none.
    pub fn sun(&self, seconds: f64) -> Option<Option<[f32; 3]>> {
        let seen = self.last.filter(|(_, steady)| *steady >= STEADY).map(|(way, _)| way);
        self.believed.then(|| seen.map(|way| self.followed(seconds).unwrap_or(way)))
    }

    /// How the sky turns, where the sun was seen going round: the axis it goes round by the right hand, and how fast, in
    /// radians a second.
    pub fn turning(&self) -> Option<([f32; 3], f32)> {
        self.course.map(|course| (course.axis, course.rate))
    }

    /// Where a sun the sky showed going round is now, so many `seconds` after the moment [`SkySun::saw`] counts from, while
    /// the sky shows none: on round as it went, as the sun goes under the horizon and on through the night; with where it
    /// was seen last. (A game whose sun jumps leaves where it went for the caller to judge)
    pub fn went(&self, seconds: f64) -> Option<([f32; 3], [f32; 3])> {
        if self.sun(seconds) != Some(None) {
            return None;
        }
        let course = self.course?;
        let angle = course.rate * (seconds - course.when).max(0.0) as f32;
        if angle > NIGHT_ROUND {
            return None;
        }
        let (k, v) = (course.axis, course.way);
        let (sin, cos) = angle.sin_cos();
        let (kv, kxv) = (dot(k, v), cross(k, v));
        Some((std::array::from_fn(|i| v[i] * cos + kxv[i] * sin + k[i] * kv * (1.0 - cos)), v))
    }

    /// Keeps where it is on its course, and how it goes round, where it went far enough: about the axis across the way
    /// from the first place to the middle one and on to the last, which a sun going round a pole on a small circle turns
    /// about as one on a great one does.
    fn follow(&mut self, seconds: f64, way: [f32; 3]) {
        if self.path.last().is_some_and(|(when, _)| seconds - when < APART) {
            return;
        }
        if self.path.len() >= PLACES {
            let mut every_other = 0;
            self.path.retain(|_| {
                every_other += 1;
                every_other % 2 == 1
            });
        }
        self.path.push((seconds, way));
        let wide = |way: [f32; 3]| way.map(f64::from);
        let (first, middle, last) = match self.path.as_slice() {
            [first, .., last] if self.path.len() >= 3 => {
                (*first, self.path[self.path.len() / 2], *last)
            }
            _ => return,
        };
        let [a, b, c] = [first.1, middle.1, last.1].map(wide);
        let across =
            cross64(std::array::from_fn(|i| b[i] - a[i]), std::array::from_fn(|i| c[i] - b[i]));
        let long = dot64(across, across).sqrt();
        if long <= 1e-12 {
            return;
        }
        let k = across.map(|part| part / long);
        // (how far round it went, in the plane across the axis)
        let flat = |v: [f64; 3]| {
            let along = dot64(k, v);
            std::array::from_fn::<f64, 3, _>(|i| v[i] - k[i] * along)
        };
        let (from, to) = (flat(a), flat(c));
        let round = dot64(k, cross64(from, to)).atan2(dot64(from, to));
        if round < ROUND || last.0 <= first.0 {
            return;
        }
        let rate = (round / (last.0 - first.0)) as f32;
        self.course =
            Some(Course { when: last.0, way: last.1, axis: k.map(|part| part as f32), rate });
    }

    /// Where the line that runs nearest to where it was seen of late is, then.
    fn followed(&self, seconds: f64) -> Option<[f32; 3]> {
        let count = self.seen.len() as f64;
        let (first, last) = (self.seen.front()?.0, self.seen.back()?.0);
        if self.seen.len() < 2 || last - first <= 0.0 {
            return None;
        }
        let mean_when = self.seen.iter().map(|(when, _)| when).sum::<f64>() / count;
        let spread: f64 = self.seen.iter().map(|(when, _)| (when - mean_when).powi(2)).sum();
        let at = seconds.min(last + AHEAD) - mean_when;
        let way: [f32; 3] = std::array::from_fn(|i| {
            let mean = self.seen.iter().map(|(_, way)| f64::from(way[i])).sum::<f64>() / count;
            let rate = self
                .seen
                .iter()
                .map(|(when, way)| (when - mean_when) * (f64::from(way[i]) - mean))
                .sum::<f64>()
                / spread;
            (mean + rate * at) as f32
        });
        let long = dot(way, way).sqrt();
        (long > 0.5).then(|| way.map(|part| part / long))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What shaders/sky_sun.slang keeps for `way` at `light`.
    fn key(way: [f32; 3], light: f32) -> u32 {
        let sum = way[0].abs() + way[1].abs() + way[2].abs();
        let p = way.map(|part| part / sum);
        let (mut x, mut y) = (p[0], p[1]);
        if p[2] < 0.0 {
            let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
            (x, y) = ((1.0 - p[1].abs()) * sign(p[0]), (1.0 - p[0].abs()) * sign(p[1]));
        }
        let side = ((1 << WAY_BITS) - 1) as f32;
        let bits = |v: f32| ((v * 0.5 + 0.5).clamp(0.0, 1.0) * side + 0.5) as u32;
        let level = ((light.log2() + 16.0) * LEVELS).clamp(1.0, 8191.0) as u32;
        (level << (2 * WAY_BITS + 1)) | (bits(y) << WAY_BITS) | bits(x)
    }

    fn normal(v: [f32; 3]) -> [f32; 3] {
        let long = dot(v, v).sqrt();
        v.map(|part| part / long)
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        dot(a, b) > 0.9995
    }

    /// The angle between two ways, in degrees, as finely as a 64-bit number says it.
    fn apart(a: [f32; 3], b: [f32; 3]) -> f64 {
        let [a, b] = [a, b].map(|v| v.map(f64::from));
        let cross =
            [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let along: f64 = (0..3).map(|i| a[i] * b[i]).sum();
        cross.iter().map(|part| part * part).sum::<f64>().sqrt().atan2(along).to_degrees()
    }

    /// A look in every fourth frame of 60 in a second.
    #[derive(Default)]
    struct Clock {
        now: f64,
    }

    impl Clock {
        fn tick(&mut self) -> f64 {
            self.now += 4.0 / 60.0;
            self.now
        }
    }

    #[test]
    fn a_way_and_a_brightness_come_back_from_their_number() {
        for way in [[0.3, -0.5, 0.8], [0.0, 0.0, 1.0], [-0.7, 0.2, -0.6], [0.1, 0.9, -0.05]] {
            let way = normal(way);
            let (back, light) = unfold(key(way, 3.5)).unwrap();
            assert!(near(back, way), "{way:?} {back:?}");
            assert!((light / 3.5 - 1.0).abs() < 0.01);
        }
        assert!(unfold(0).is_none());
    }

    #[test]
    fn a_sun_that_stands_still_where_the_scene_has_it_is_that_sun() {
        let told = normal([0.4, 0.2, 0.8]);
        let mut sky = SkySun::default();
        let mut clock = Clock::default();
        for _ in 0..2 * STEADY {
            sky.saw(key(told, 10.0), None, 0.5, Some(told), clock.tick());
        }
        assert!(near(sky.sun(clock.now).unwrap().unwrap(), told));
    }

    #[test]
    fn a_sun_that_stands_still_elsewhere_says_nothing() {
        let mut sky = SkySun::default();
        let mut clock = Clock::default();
        for _ in 0..100 {
            sky.saw(
                key(normal([-0.4, 0.2, 0.8]), 10.0),
                None,
                0.5,
                Some(normal([0.4, 0.2, 0.8])),
                clock.tick(),
            );
        }
        assert_eq!(sky.sun(clock.now), None);
    }

    #[test]
    fn a_sun_that_moves_is_followed_down_and_gone_at_night() {
        let mut sky = SkySun::default();
        let mut clock = Clock::default();
        let at = |t: f32| normal([t.cos(), 0.3, t.sin()]);
        // From high up to under the horizon, a tenth of a degree a look
        let mut t = 1.2_f32;
        while t > -0.1 {
            let light = if t > 0.0 { 10.0 } else { 0.01 };
            sky.saw(key(at(t), light), None, 0.5, None, clock.tick());
            t -= 0.1_f32.to_radians();
        }
        assert_eq!(sky.sun(clock.now), Some(None), "set");
        // and is followed on round under the horizon, as fast as it went, on its small circle: here now, and a minute on
        let (way, _) = sky.went(clock.now).expect("followed");
        assert!(apart(way, at(t)) < 0.5, "{way:?} {:?}", at(t));
        let later = t - (60.0 / (4.0 / 60.0) * 0.1_f32).to_radians();
        let (way, _) = sky.went(clock.now + 60.0).expect("followed on");
        assert!(apart(way, at(later)) < 2.0, "{way:?} {:?}", at(later));
        // A star at night is no sun
        for _ in 0..100 {
            sky.saw(key(normal([0.0, -0.6, 0.8]), 0.2), None, 0.01, None, clock.tick());
        }
        assert_eq!(sky.sun(clock.now), Some(None), "star");
        // It rises on the other side
        for _ in 0..2 * STEADY {
            sky.saw(key(normal([-1.0, 0.3, 0.05]), 8.0), None, 0.3, None, clock.tick());
        }
        assert!(near(sky.sun(clock.now).unwrap().unwrap(), normal([-1.0, 0.3, 0.05])), "rose");
    }

    #[test]
    fn the_glow_where_a_sun_set_is_no_sun() {
        let mut sky = SkySun::default();
        sky.upright([0.0, 0.0, 1.0]);
        let mut clock = Clock::default();
        let at = |t: f32| normal([t.cos(), 0.3, t.sin()]);
        let mut t = 0.4_f32;
        // (a dusk as bright as a fifth of the sun was, brightest where it went down: on the horizon below where it was)
        let glow = normal([1.0, 0.3, 0.0]);
        while t > -0.2 {
            let (way, light) = if t > 0.0 { (at(t), 10.0) } else { (glow, 2.0) };
            sky.saw(key(way, light), None, 0.3, None, clock.tick());
            t -= 0.1_f32.to_radians();
        }
        assert_eq!(sky.sun(clock.now), Some(None), "set");
        let (way, _) = sky.went(clock.now).expect("followed");
        assert!(apart(way, at(t)) < 0.5 && way[2] < -0.1, "{way:?} {:?}", at(t));
    }

    #[test]
    fn a_wide_painted_sun_stands_where_its_middle_is() {
        let mut sky = SkySun::default();
        sky.upright([0.0, 0.0, 1.0]);
        let mut clock = Clock::default();
        let middle = normal([0.5, 0.2, 0.85]);
        // (its brightest anywhere on a disc 13 degrees wide around it, from one look to the next)
        let aside = |n: u32| {
            let a = n as f32 * 2.4;
            let r = 0.22 * ((n * 7919) % 101) as f32 / 101.0;
            normal([
                middle[0] + r * a.cos(),
                middle[1] + r * a.sin(),
                middle[2] - r * 0.3 * a.cos(),
            ])
        };
        for n in 0..400 {
            sky.saw(key(aside(n), 10.0), Some(middle), 0.5, Some(middle), clock.tick());
        }
        assert!(near(sky.sun(clock.now).unwrap().unwrap(), middle));
    }

    #[test]
    fn stars_going_round_a_night_sky_are_no_sun() {
        let mut sky = SkySun::default();
        let mut clock = Clock::default();
        let mut t = 0.3_f32;
        for _ in 0..200 {
            sky.saw(key(normal([t.cos(), t.sin(), 0.6]), 0.05), None, 0.004, None, clock.tick());
            t += 0.5_f32.to_radians();
        }
        assert_eq!(sky.sun(clock.now), None);
    }

    #[test]
    fn a_sun_followed_down_is_where_it_is_now() {
        let mut sky = SkySun::default();
        let mut clock = Clock::default();
        let at = |t: f32| normal([t.cos(), 0.0, t.sin()]);
        let mut t = 1.0_f32;
        while t > 0.5 {
            sky.saw(key(at(t), 10.0), None, 0.5, None, clock.tick());
            t -= 0.2_f32.to_radians();
        }
        assert!(near(sky.sun(clock.now).unwrap().unwrap(), at(t + 0.2_f32.to_radians())));
    }

    #[test]
    fn a_sun_seen_in_steps_goes_on_smoothly() {
        // A day of 24 minutes: a quarter of a degree a second, seen where the sky's picture has it, in squares of a third
        // of a degree
        let mut sky = SkySun::default();
        let mut clock = Clock::default();
        let square = 0.35_f64.to_radians();
        let at = |t: f64| normal([t.cos() as f32, 0.2, t.sin() as f32]);
        let true_at = |seconds: f64| 0.9 - (0.25 * seconds).to_radians();
        // (long enough for it to be seen to move: three degrees)
        for _ in 0..400 {
            let now = clock.tick();
            let shown = (true_at(now) / square).round() * square;
            sky.saw(key(at(shown), 10.0), None, 0.5, None, now);
        }
        // Then, in each frame, it goes on by about as much as the sun does (a 240th of a degree); where a look sees it in
        // the next square, on or back by less than a twentieth of a degree (a step of the square's third of one,
        // in the shadow of a thing 2 m tall, is a centimetre); and it is where the sun is, within what the way kept in one
        // number can say
        let mut before = sky.sun(clock.now).unwrap().unwrap();
        let mut seconds = clock.now;
        for frame in 1..=240 {
            seconds += 1.0 / 60.0;
            if frame % 4 == 0 {
                let shown = (true_at(seconds) / square).round() * square;
                sky.saw(key(at(shown), 10.0), None, 0.5, None, seconds);
            }
            let way = sky.sun(seconds).unwrap().unwrap();
            let step = apart(way, before);
            assert!(step < 0.05 && way[2] <= before[2] + 1e-3, "frame {frame}: {step}");
            let off = apart(way, at(true_at(seconds)));
            assert!(off < 0.5, "{off}");
            before = way;
        }
    }
}
