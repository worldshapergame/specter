//! How the game's camera follows the mouse, learnt from the game's own frames: nothing about any game is told.
//!
//! Each of the game's frames brings its camera and the mouse as it was when the frame began. From those, the world's
//! up (the one direction the camera's right never leans along, in a game that turns about it) and how far the camera
//! turns for each count of the mouse, sideways and up and down, are found by least squares, as is how many frames the
//! camera follows late. Only a fit that explains nearly all of the turning is used; until then, nothing is warped.

use specter_core::scene::Camera;
use std::collections::VecDeque;

type V = [f32; 3];

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn scale(a: V, by: f32) -> V {
    [a[0] * by, a[1] * by, a[2] * by]
}

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn length(a: V) -> f32 {
    dot(a, a).sqrt()
}

fn unit(a: V) -> Option<V> {
    let length = length(a);
    (length > 1e-6 && length.is_finite()).then(|| scale(a, 1.0 / length))
}

/// How many frames are kept to learn from.
const KEPT: usize = 96;
/// The fewest frames a fit is made from, and the fewest of them in which the mouse moved.
const FEWEST: usize = 16;
const FEWEST_MOVED: usize = 8;
/// How much of the turning a fit has to explain to be used.
const EXPLAINS: f64 = 0.9;
/// A turn larger than this between two frames is no turn by the mouse (a cut, a new place): it is left out.
const NO_TURN: f32 = 0.5;
/// The most frames the camera may follow the mouse late.
const LATEST: usize = 2;
/// Two rights at least this far apart (the sine of the angle) tell the world's up.
const APART: f32 = 0.17;
/// A camera whose right leans more than this along the world's up is rolled: not turned the way the fit knows.
const ROLLED: f32 = 0.05;

/// One of the game's frames: its camera, and the mouse when it began.
#[derive(Clone, Copy, Debug)]
struct Seen {
    camera: Camera,
    mouse: [f64; 2],
}

/// How the camera follows the mouse: radians per count, sideways (about the world's up) and up and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub per_count: [f64; 2],
    /// How many frames late the camera follows.
    pub late: usize,
}

/// Where a frame's camera was, and the mouse its turning is counted from.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub camera: Camera,
    pub mouse: [f64; 2],
}

#[derive(Debug, Default)]
pub struct Follow {
    seen: VecDeque<Seen>,
    /// The world's up, once two rights far enough apart were seen.
    up: Option<V>,
    /// The right the next one is compared with to find it.
    right: Option<V>,
    fit: Option<Fit>,
}

/// The camera's heading about `up` (as a unit direction along the ground) and how far it looks up, in radians.
fn heading(camera: &Camera, up: V) -> Option<(V, f32)> {
    let forward = unit(camera.forward)?;
    let along = dot(forward, up).clamp(-1.0, 1.0);
    let ground = unit(add(forward, scale(up, -along)))?;
    Some((ground, along.asin()))
}

impl Follow {
    /// Takes one of the game's frames; gives where its turning is counted from, once the fit is known.
    pub fn add(&mut self, camera: Camera, mouse: [f64; 2]) -> Option<Anchor> {
        self.learn_up(&camera);
        self.seen.push_back(Seen { camera, mouse });
        while self.seen.len() > KEPT {
            self.seen.pop_front();
        }
        self.refit();
        let fit = self.fit?;
        let from = self.seen.len().checked_sub(1 + fit.late)?;
        Some(Anchor { camera, mouse: self.seen[from].mouse })
    }

    pub fn fit(&self) -> Option<Fit> {
        self.fit
    }

    pub fn up(&self) -> Option<V> {
        self.up
    }

    fn learn_up(&mut self, camera: &Camera) {
        let Some(right) = unit(camera.right) else { return };
        let Some(before) = self.right else {
            self.right = Some(right);
            return;
        };
        let across = cross(before, right);
        if length(across) < APART {
            return;
        }
        self.right = Some(right);
        let Some(mut found) = unit(across) else { return };
        if dot(found, camera.up) < 0.0 {
            found = scale(found, -1.0);
        }
        self.up = match self.up {
            // (the same up again: it is known better)
            Some(up) if dot(up, found) > 0.99 => unit(add(scale(up, 3.0), found)),
            // (another: the camera rolls, or this is another game's way; what was learnt goes)
            Some(_) => {
                self.fit = None;
                Some(found)
            }
            None => Some(found),
        };
    }

    fn refit(&mut self) {
        let Some(up) = self.up else { return };
        if self.seen.len() < FEWEST + LATEST {
            return;
        }
        // The turns from frame to frame, sideways and up and down, and the mouse's moves
        let mut turns = Vec::with_capacity(self.seen.len());
        let mut moves = Vec::with_capacity(self.seen.len());
        for pair in self.seen.iter().collect::<Vec<_>>().windows(2) {
            let (before, now) = (pair[0], pair[1]);
            moves.push([now.mouse[0] - before.mouse[0], now.mouse[1] - before.mouse[1]]);
            let turn = match (heading(&before.camera, up), heading(&now.camera, up)) {
                (Some((was, pitch_was)), Some((is, pitch))) => {
                    let yaw = dot(cross(was, is), up).atan2(dot(was, is));
                    let rolled = unit(now.camera.right).is_none_or(|r| dot(r, up).abs() > ROLLED);
                    (!rolled && yaw.abs() < NO_TURN && (pitch - pitch_was).abs() < NO_TURN)
                        .then_some([yaw, pitch - pitch_was])
                }
                _ => None,
            };
            turns.push(turn);
        }
        let mut best: Option<(f64, Fit)> = None;
        for late in 0..=LATEST {
            let mut per_count = [0.0; 2];
            let mut worst = f64::INFINITY;
            let mut known = [true; 2];
            for axis in 0..2 {
                // Turn = per_count * move, through nought: the move `late` frames before the turn
                let (mut xy, mut xx, mut yy, mut count, mut moved) = (0.0, 0.0, 0.0, 0, 0);
                for (at, turn) in turns.iter().enumerate().skip(late) {
                    let Some(turn) = turn else { continue };
                    let x = moves[at - late][axis];
                    let y = f64::from(turn[axis]);
                    xy += x * y;
                    xx += x * x;
                    yy += y * y;
                    count += 1;
                    moved += usize::from(x != 0.0);
                }
                if count < FEWEST || moved < FEWEST_MOVED || xx == 0.0 || yy == 0.0 {
                    known[axis] = false;
                    continue;
                }
                let gain = xy / xx;
                // How much of the turning is explained: 1 - what is left over / all of it
                let explained = 1.0 - (yy - gain * xy) / yy;
                per_count[axis] = gain;
                worst = worst.min(explained);
            }
            // The sideways turn has to be known; up and down, where the player kept still, is kept from before
            if !known[0] {
                continue;
            }
            if !known[1] {
                match self.fit {
                    Some(fit) if fit.late == late => per_count[1] = fit.per_count[1],
                    _ => continue,
                }
            }
            if best.is_none_or(|(explained, _)| worst > explained) {
                best = Some((worst, Fit { per_count, late }));
            }
        }
        match best {
            Some((explained, fit)) if explained >= EXPLAINS => self.fit = Some(fit),
            // (moved enough to tell, and the camera does not follow: it is not the mouse that turns it now)
            Some(_) => self.fit = None,
            // (nothing to tell by: what was learnt stays)
            None => {}
        }
    }
}

/// How far to turn from the anchor's camera with the mouse now: radians sideways and up and down.
pub fn turn(fit: &Fit, anchor: &Anchor, mouse: [f64; 2]) -> [f32; 2] {
    let moved = [mouse[0] - anchor.mouse[0], mouse[1] - anchor.mouse[1]];
    [(fit.per_count[0] * moved[0]) as f32, (fit.per_count[1] * moved[1]) as f32]
}

/// The camera turned by `by` (radians about the world's `up`, then up and down), never past straight up or down.
pub fn turned(camera: &Camera, up: V, by: [f32; 2]) -> Option<Camera> {
    let (ground, pitch) = heading(camera, up)?;
    let side = cross(up, ground);
    let (sin_yaw, cos_yaw) = by[0].sin_cos();
    let ground = add(scale(ground, cos_yaw), scale(side, sin_yaw));
    let limit = 89f32.to_radians();
    let pitch = (pitch + by[1]).clamp(-limit, limit);
    let (sin_pitch, cos_pitch) = pitch.sin_cos();
    let forward = add(scale(ground, cos_pitch), scale(up, sin_pitch));
    // Right and up keep the hand the camera's had
    let handed = dot(cross(camera.forward, camera.up), camera.right).signum();
    let right =
        unit(scale(cross(forward, up), dot(cross(camera.forward, up), camera.right).signum()))?;
    let up_now = unit(scale(cross(right, forward), handed))?;
    Some(Camera { forward, right, up: up_now, ..*camera })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera in a world with Z up, looking along `yaw` and `pitch`, right-handed as Source's is not (either way
    /// has to do).
    fn camera(yaw: f32, pitch: f32, left_handed: bool) -> Camera {
        let forward = [pitch.cos() * yaw.cos(), pitch.cos() * yaw.sin(), pitch.sin()];
        let mut right = unit(cross(forward, [0.0, 0.0, 1.0])).unwrap();
        if left_handed {
            right = scale(right, -1.0);
        }
        let mut up = cross(right, forward);
        if left_handed {
            up = scale(up, -1.0);
        }
        Camera { position: [0.0; 3], forward, right, up, tangent: [1.0, 0.6] }
    }

    fn close(a: V, b: V) -> bool {
        (0..3).all(|at| (a[at] - b[at]).abs() < 1e-4)
    }

    /// The mouse in counts, turning a camera by `gain` radians per count, `late` frames late.
    fn play(gain: [f64; 2], late: usize, frames: usize) -> (Follow, Vec<Option<Anchor>>) {
        let mut follow = Follow::default();
        let mut mice = Vec::new();
        let mut anchors = Vec::new();
        let mut mouse = [0.0f64; 2];
        for frame in 0..frames {
            // (a mouse that wanders, turning further and further one way, and stops now and then)
            let step = (frame as f64 * 0.7).sin() * 9.0;
            if frame % 7 != 0 {
                mouse[0] += (step + 6.0).round();
                mouse[1] += (step * 0.4 + (frame as f64 * 1.3).cos() * 3.0).round();
            }
            mice.push(mouse);
            let seen = mice[frame.saturating_sub(late)];
            let yaw = (gain[0] * seen[0]) as f32;
            let pitch = (gain[1] * seen[1]) as f32;
            anchors.push(follow.add(camera(yaw, pitch, true), mouse));
        }
        (follow, anchors)
    }

    #[test]
    fn learns_up_and_gain() {
        let (follow, anchors) = play([0.0022, -0.0018], 0, 120);
        let up = follow.up().unwrap();
        assert!(close(up, [0.0, 0.0, 1.0]), "{up:?}");
        let fit = follow.fit().unwrap();
        assert_eq!(fit.late, 0);
        assert!((fit.per_count[0] - 0.0022).abs() < 1e-5, "{fit:?}");
        assert!((fit.per_count[1] + 0.0018).abs() < 1e-5, "{fit:?}");
        assert!(anchors.last().unwrap().is_some());
    }

    #[test]
    fn learns_how_late() {
        let (follow, _) = play([0.002, 0.002], 1, 120);
        assert_eq!(follow.fit().unwrap().late, 1);
    }

    #[test]
    fn no_fit_where_the_mouse_does_not_turn_it() {
        let mut follow = Follow::default();
        for frame in 0..120 {
            // (the camera turns by itself, the mouse moves on its own way)
            let yaw = (frame as f32 * 0.37).sin();
            let mouse = [((frame * 7919) % 31) as f64, ((frame * 104_729) % 17) as f64];
            follow.add(camera(yaw, 0.1, true), mouse);
        }
        assert!(follow.up().is_some());
        assert_eq!(follow.fit(), None);
    }

    #[test]
    fn turns_as_the_game_would() {
        for left_handed in [false, true] {
            let up = [0.0, 0.0, 1.0];
            let from = camera(0.3, 0.2, left_handed);
            let to = turned(&from, up, [0.25, -0.1]).unwrap();
            let want = camera(0.55, 0.1, left_handed);
            assert!(close(to.forward, want.forward), "{to:?} {want:?}");
            assert!(close(to.right, want.right), "{to:?} {want:?}");
            assert!(close(to.up, want.up), "{to:?} {want:?}");
            let same = turned(&from, up, [0.0, 0.0]).unwrap();
            assert!(close(same.forward, from.forward) && close(same.right, from.right));
            assert!(close(same.up, from.up));
        }
        // Never over the top
        let to = turned(&camera(0.0, 1.5, true), [0.0, 0.0, 1.0], [0.0, 0.5]).unwrap();
        assert!(to.forward[2] < 1.0 && to.forward[0] > 0.0);
    }
}
