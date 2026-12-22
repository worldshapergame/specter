//! Which of the lamps that move are in the viewer's own hand, and where that is. Games draw a flashlight back along its
//! own way when a wall is near, to behind the viewer, whose body then stands in its light; in truth they hold it in front
//! of them. No game says which lamps those are, but it shows: whoever turns their head takes their own flashlight with
//! them, and no other.

use crate::scene::{Beam, Camera, Lamp};

/// How far beside the eye a lamp's way may pass that is taken to be carried until it shows, in meters as all here.
const BESIDE: f32 = 1.2;
/// As far ahead of the eye as a hand holds a lamp.
const ARM: f32 = 0.6;
/// The eye has gone, or turned (as the sine of the angle), far enough to tell.
const GONE: f32 = 0.012;
const TURNED: f32 = 0.004;
/// This often in a row it has to look otherwise than was thought.
const SURE: u32 = 3;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn less(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn long(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// What of `a` goes across `along`, which is 1 long.
fn across(a: [f32; 3], along: [f32; 3]) -> [f32; 3] {
    let on = dot(a, along);
    std::array::from_fn(|i| a[i] - along[i] * on)
}

/// Where a lamp is and shines to.
#[derive(Debug, Clone, Copy)]
struct Pose {
    place: [f32; 3],
    along: [f32; 3],
}

impl Pose {
    fn of(lamp: &Lamp) -> Option<Self> {
        match lamp.beam {
            Beam::AllRound => None,
            Beam::Cone { along, .. } | Beam::Picture { along, .. } => {
                let there = lamp.strength.iter().any(|part| *part > 0.0);
                there.then_some(Pose { place: lamp.position, along })
            }
        }
    }

    /// Where it would be now, had it gone with the eye.
    fn taken(self, before: &Camera, now: &Camera) -> Self {
        let turn = |way: [f32; 3]| -> [f32; 3] {
            let parts = [before.forward, before.right, before.up].map(|axis| dot(way, axis));
            let axes = [now.forward, now.right, now.up];
            std::array::from_fn(|i| parts.iter().zip(axes).map(|(part, axis)| part * axis[i]).sum())
        };
        let from_eye = turn(less(self.place, before.position));
        Pose {
            place: std::array::from_fn(|i| now.position[i] + from_eye[i]),
            along: turn(self.along),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Followed {
    pose: Pose,
    carried: bool,
    /// How often in a row it looked otherwise.
    otherwise: u32,
}

/// What was seen of the lamps so far.
#[derive(Debug, Default)]
pub struct Carried {
    eye: Option<Camera>,
    lamps: Vec<Option<Followed>>,
    // The true first observation of each short point-light pulse, never
    // updated by the fading copy. A reused lamp slot starts a new pulse.
    pulses: Vec<Option<(std::time::Instant, Lamp)>>,
}

impl Carried {
    /// Marks the lamps of one frame that the viewer carries, and puts them where they are held if there is room. Each has
    /// to keep its place in the list while it is there. `meter` is as many of the game's units as make one.
    pub fn mark(&mut self, eye: &Camera, meter: f32, lamps: &mut [Lamp]) {
        // A brief flash often spans one submitted frame, so reconstruction
        // treats it as an outlier. Give nearby pulses a bounded decay in real
        // time. Never hold a projector, a steady light or a light across cuts.
        let now = std::time::Instant::now();
        let limit = 2.0 * meter;
        if self.eye.as_ref().is_none_or(|old| long(less(eye.position, old.position)) > limit) {
            self.pulses.clear();
        }
        self.pulses.resize(lamps.len(), None);
        for (pulse, lamp) in self.pulses.iter_mut().zip(lamps.iter_mut()) {
            if !matches!(lamp.beam, Beam::AllRound) {
                *pulse = None;
            } else if lamp.strength.iter().any(|&v| v > 0.0) {
                if long(less(lamp.position, eye.position)) > limit {
                    *pulse = None;
                    continue;
                }
                let fresh = pulse.as_ref().is_none_or(|(_, old)| long(less(old.position, lamp.position)) > 0.3 * meter);
                if fresh {
                    *pulse = Some((now, lamp.clone()));
                }
            } else if let Some((started, original)) = pulse {
                let fade = 1.0 - now.duration_since(*started).as_secs_f32() / 0.065;
                if fade <= 0.0 {
                    *pulse = None;
                } else {
                    *lamp = original.clone();
                    lamp.strength = original.strength.map(|v| v * fade);
                }
            }
        }
        self.lamps.resize(lamps.len(), None);
        for (lamp, followed) in lamps.iter_mut().zip(&mut self.lamps) {
            let Some(pose) = Pose::of(lamp) else {
                *followed = None;
                continue;
            };
            let now = match (*followed, &self.eye) {
                (Some(before), Some(eye_before)) => before.next(pose, eye_before, eye, meter),
                _ => Followed { pose, carried: seems(pose, eye, meter), otherwise: 0 },
            };
            lamp.carried = now.carried;
            if now.carried {
                let ahead = dot(less(pose.place, eye.position), pose.along);
                let on = (ARM * meter - ahead).max(0.0);
                lamp.position = std::array::from_fn(|i| pose.place[i] + pose.along[i] * on);
            }
            *followed = Some(now);
        }
        self.eye = Some(*eye);
    }
}

/// Whether it looks like one the viewer carries, as long as nothing has moved.
fn seems(pose: Pose, eye: &Camera, meter: f32) -> bool {
    let to_eye = less(eye.position, pose.place);
    dot(pose.along, eye.forward) > 0.7
        && long(across(to_eye, pose.along)) < BESIDE * meter
        && dot(to_eye, pose.along) > -BESIDE * meter
}

impl Followed {
    fn next(self, pose: Pose, eye_before: &Camera, eye: &Camera, meter: f32) -> Self {
        // (how the eye has turned shows in what stands on the lamp's way, not in what turns around it)
        let taken = self.pose.taken(eye_before, eye);
        let turned = long(less(taken.along, self.pose.along));
        let went = long(across(less(taken.place, self.pose.place), self.pose.along));
        let mut shown = None;
        if turned > TURNED {
            shown = Some(long(less(pose.along, taken.along)) < 0.5 * turned);
        }
        // (how far along its way it was drawn back says nothing)
        if went > GONE * meter && shown != Some(false) {
            let off = long(across(less(pose.place, taken.place), taken.along));
            shown = Some(off < 0.5 * went);
        }
        let otherwise = match shown {
            None => self.otherwise,
            Some(shown) if shown == self.carried => 0,
            Some(_) => self.otherwise + 1,
        };
        let changes = otherwise >= SURE;
        Followed {
            pose,
            carried: self.carried != changes,
            otherwise: if changes { 0 } else { otherwise },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const METER: f32 = 40.0;

    fn eye(place: [f32; 3], yaw: f32) -> Camera {
        let (sin, cos) = yaw.to_radians().sin_cos();
        Camera {
            position: place,
            forward: [cos, sin, 0.0],
            right: [sin, -cos, 0.0],
            up: [0.0, 0.0, 1.0],
            tangent: [1.0; 2],
        }
    }

    fn lamp(position: [f32; 3], yaw: f32) -> Lamp {
        let (sin, cos) = yaw.to_radians().sin_cos();
        let beam = Beam::Cone { along: [cos, sin, 0.0], inner: 0.9, outer: 0.8, power: 1.0 };
        Lamp { position, strength: [1.0; 3], beam, ..Lamp::DARK }
    }

    /// What is thought of the last of some lamps and eyes, each with the place and the turn.
    fn last(steps: impl Iterator<Item = [([f32; 3], f32); 2]>) -> bool {
        let mut carried = Carried::default();
        let mut last = false;
        for [(at, yaw), (from, towards)] in steps {
            let mut lamps = [lamp(from, towards)];
            carried.mark(&eye(at, yaw), METER, &mut lamps);
            last = lamps[0].carried;
            if !last {
                assert_eq!(lamps[0].position, from);
            }
        }
        last
    }

    #[test]
    fn held_in_front() {
        // Whatever the game measures in
        for meter in [1.0, METER, 100.0] {
            let mut carried = Carried::default();
            // Drawn back, level with the eye, and further ahead than any hand
            for (from, ahead) in [(-2.0, 0.6), (0.0, 0.6), (0.75, 0.75)] {
                let at = |ahead: f32| [ahead, -0.25, 1.1].map(|part| part * meter);
                let mut lamps = [lamp(at(from), 0.0)];
                carried.mark(&eye([0.0, 0.0, 1.6 * meter], 0.0), meter, &mut lamps);
                assert!(long(less(lamps[0].position, at(ahead))) < 1e-4 * meter);
            }
        }
    }

    #[test]
    fn a_flashlight_drawn_back_at_a_wall() {
        // It turns with the eye, and is drawn back up to 100 units
        let drawn_back = |step: u32| {
            let yaw = step as f32 * 2.0;
            let (sin, cos) = yaw.to_radians().sin_cos();
            let back = 20.0 * (step % 6) as f32;
            [([0.0; 3], yaw), ([-cos * back, -sin * back, -4.0], yaw)]
        };
        assert!(last((0..20).map(drawn_back)));
        assert!(last((0..1).map(drawn_back)));
    }

    #[test]
    fn a_lamp_that_stands_behind() {
        let stands = |yaw: f32| [([0.0; 3], yaw), ([-60.0, 0.0, 0.0], 0.0)];
        // Nothing has shown yet
        assert!(last((0..5).map(|_| stands(0.0))));
        assert!(!last((0..8).map(|step| stands(step as f32))));
        // Nor does it go along when the viewer does
        let goes = |step: u32| [([0.0, step as f32, 0.0], 0.0), ([-60.0, 0.0, 0.0], 0.0)];
        assert!(!last((0..8).map(goes)));
    }

    #[test]
    fn a_car_the_viewer_sits_in() {
        // Its lamps go where they go, but do not turn with their head
        let rides = |step: u32| {
            let on = step as f32 * 10.0;
            [([on, 0.0, 0.0], step as f32), ([on + 50.0, 0.0, -20.0], 0.0)]
        };
        assert!(!last((0..10).map(rides)));
    }
}
