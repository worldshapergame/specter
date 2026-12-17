//! The sun of a game nothing is known of, from the shadows it draws for it. What the sun lights, a game draws once more
//! from the sun's side, into a picture of how far each place is from it, and with a matrix that does not make far things
//! smaller: the way that picture's depth grows is the way the sunlight goes. Most draw it in a few parts, one for near
//! and others for ever farther places, all from the same side. A lamp's shadows are drawn with a perspective, and are no
//! sun's.
//!
//! Many have that matrix only as one with each thing's place in the world. The same thing is drawn for the picture too,
//! from the same buffers, with its world beside: from there it is known.

use specter_core::say;
use std::collections::HashMap;

type Matrix = [[f32; 4]; 4];

/// What a thing is drawn from: the buffer of its vertices and where in it they start, that of its indices, and the
/// draw's kind, base, lowest index, vertices, first index and count.
pub type Thing = (usize, u32, usize, u32, i32, u32, u32, u32, u32);

/// So many draws of a frame come to one way before it counts.
const AGREE: u32 = 3;
/// And so many times as many as to any other.
const FEWER: u32 = 4;
/// How near two ways are that are the same: within a degree, as the cosine between them.
const SAME: f32 = 0.999_847_7;
/// So many frames in a row come to the same way before it is the sun's.
const FRAMES: u32 = 8;
/// So many ways are told apart in a frame at most.
const MOST: usize = 16;
/// How far from square the axes of the sun's picture may be, as the cosine between two of them.
const SQUARE: f32 = 1e-2;
/// So many things' places are kept at most.
const THINGS: usize = 1 << 15;

#[derive(Default)]
pub struct Suns {
    /// The ways of this frame's shadows, each with how many draws came to it.
    frame: Vec<([f32; 3], u32)>,
    /// The way the frames before came to, and how many in a row did.
    agreed: Option<([f32; 3], u32)>,
    /// The way to the sun, once believed.
    sun: Option<[f32; 3]>,
    /// Where things were last seen in the world: the rows that take each there, in which frame, and whether it was
    /// seen in two places in one, as one drawn many times over from the same buffers is.
    worlds: HashMap<Thing, ([[f32; 4]; 3], u64, bool)>,
    /// Frames so far.
    frames: u64,
    /// How many ways the last frame's shadows came to.
    last: usize,
}

impl Suns {
    /// `thing` was drawn with `world` taking it into the world.
    pub fn seen(&mut self, thing: Thing, world: &[[f32; 4]]) {
        let Some(rows) = world.get(..3).and_then(|rows| <[[f32; 4]; 3]>::try_from(rows).ok())
        else {
            return;
        };
        if world.get(3).is_some_and(|last| *last != [0.0, 0.0, 0.0, 1.0]) {
            return;
        }
        if self.worlds.len() >= THINGS && !self.worlds.contains_key(&thing) {
            self.worlds.clear();
        }
        let now = self.frames;
        let (before, frame, twice) = self.worlds.entry(thing).or_insert((rows, now, false));
        *twice |= *frame == now && *before != rows;
        (*before, *frame) = (rows, now);
    }

    /// The rows `thing` was last seen taken into the world with, where it is only ever in one place at a time.
    pub fn world(&self, thing: &Thing) -> Option<[[f32; 4]; 3]> {
        self.worlds.get(thing).filter(|(_, _, twice)| !twice).map(|(rows, _, _)| *rows)
    }

    /// A draw of depths only, into a picture that is not the one shown, with `matrix` taking the world there; `reversed`
    /// where the nearer is the more.
    pub fn draw(&mut self, matrix: &Matrix, reversed: bool) {
        let Some(way) = way(matrix, reversed) else { return };
        if let Some((_, draws)) = self.frame.iter_mut().find(|(other, _)| dot(*other, way) >= SAME)
        {
            *draws += 1;
        } else if self.frame.len() < MOST {
            self.frame.push((way, 1));
        }
    }

    /// The frame is over.
    pub fn next(&mut self) {
        self.frames += 1;
        // Its parts all come to one way; where shadows without perspective come to two, one is something else, and
        // which cannot be told. (A few things drawn many times over may be taken as where another of them was.)
        let mut ways = std::mem::take(&mut self.frame);
        self.last = ways.len();
        ways.sort_by_key(|(_, draws)| std::cmp::Reverse(*draws));
        let this = match ways[..] {
            // Nothing drawn from any sun's side tells nothing: many draw their shadows anew only every so often, or
            // draw them some frames in a way not seen as shadows
            [] => return,
            [(way, most), ..]
                if most >= AGREE && ways[1..].iter().all(|(_, draws)| draws * FEWER <= most) =>
            {
                Some(way)
            }
            _ => None,
        };
        self.agreed = match (this, self.agreed) {
            (Some(way), Some((before, frames))) if dot(way, before) >= SAME => {
                Some((way, frames + 1))
            }
            (Some(way), _) => Some((way, 1)),
            (None, _) => None,
        };
        if let Some((way, frames)) = self.agreed
            && frames >= FRAMES
        {
            if self.sun.is_none_or(|sun| dot(sun, way) < SAME) {
                let [x, y, z] = way;
                say!(
                    "the sun is where the game draws its shadows from: towards {x:.3} {y:.3} {z:.3}"
                );
            }
            self.sun = Some(way);
        }
    }

    /// The way to the sun, once many frames agree on it; the last one they did after that.
    pub fn sun(&self) -> Option<[f32; 3]> {
        self.sun
    }

    /// How many ways the last frame's shadows came to, and for how many frames in a row one way was agreed on.
    pub fn told(&self) -> (usize, u32) {
        (self.last, self.agreed.map_or(0, |(_, frames)| frames))
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The way to the sun whose picture `matrix` takes the world to, where it is one.
pub fn way(matrix: &Matrix, reversed: bool) -> Option<[f32; 3]> {
    let row = |at: usize| [matrix[at][0], matrix[at][1], matrix[at][2]];
    let lengths = [0, 1, 2].map(|at| dot(row(at), row(at)).sqrt());
    let most = lengths.iter().copied().fold(0.0_f32, f32::max);
    if !most.is_finite() || most <= 0.0 || lengths.iter().any(|length| *length <= most * 1e-6) {
        return None;
    }
    // Far things are not made smaller: the last row has nothing of the place in it
    let last = matrix[3][3];
    if dot(row(3), row(3)).sqrt() > most * 1e-6 || !last.is_finite() || last == 0.0 {
        return None;
    }
    // What it sees across, up and ahead are at right angles
    let square = [(0, 1), (1, 2), (2, 0)]
        .iter()
        .all(|&(a, b)| dot(row(a), row(b)).abs() <= SQUARE * lengths[a] * lengths[b]);
    if !square {
        return None;
    }
    // Depth grows away from the sun, unless the nearer is the more
    let away = if reversed == (last > 0.0) { -1.0 } else { 1.0 };
    Some(row(2).map(|n| -n * away / lengths[2]))
}

/// `both` with `world` undone: what takes the world itself to the picture, where `world` turns, scales and moves.
pub fn world_undone(both: &Matrix, world: &[[f32; 4]]) -> Option<Matrix> {
    if world.len() < 3 || world.get(3).is_some_and(|last| *last != [0.0, 0.0, 0.0, 1.0]) {
        return None;
    }
    let turn = |at: usize| [world[at][0], world[at][1], world[at][2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    };
    let size = dot(turn(0), cross(turn(1), turn(2)));
    if !size.is_finite() || size.abs() < 1e-12 {
        return None;
    }
    // The inverse of the turn has the crosses of its rows as columns
    let across = [cross(turn(1), turn(2)), cross(turn(2), turn(0)), cross(turn(0), turn(1))];
    let back: [[f32; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|k| across[k][i] / size));
    let moved = [world[0][3], world[1][3], world[2][3]];
    let undo: Matrix = std::array::from_fn(|i| match i {
        3 => [0.0, 0.0, 0.0, 1.0],
        _ => [back[i][0], back[i][1], back[i][2], -dot(back[i], moved)],
    });
    let undone: Matrix = std::array::from_fn(|i| {
        std::array::from_fn(|k| (0..4).map(|j| both[i][j] * undo[j][k]).sum())
    });
    undone.iter().flatten().all(|n| n.is_finite()).then_some(undone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal(v: [f32; 3]) -> [f32; 3] {
        let length = dot(v, v).sqrt();
        v.map(|n| n / length)
    }

    fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    }

    /// The sun's picture of a part of the world around `middle`, `wide` across, lit from `towards`.
    fn shadows(towards: [f32; 3], middle: [f32; 3], wide: f32) -> Matrix {
        let ahead = normal(towards.map(|n| -n));
        let right = normal(cross(ahead, [0.0, 0.0, 1.0]));
        let up = cross(right, ahead);
        let row = |axis: [f32; 3], scale: f32, plus: f32| {
            let [x, y, z] = axis.map(|n| n * scale);
            [x, y, z, -dot(axis, middle) * scale + plus]
        };
        [
            row(right, 2.0 / wide, 0.0),
            row(up, 2.0 / wide, 0.0),
            row(ahead, 1.0 / 1000.0, 0.5),
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    /// A lamp's: with a perspective, from `at` towards `ahead`.
    fn lamp(at: [f32; 3], ahead: [f32; 3]) -> Matrix {
        let ahead = normal(ahead);
        let right = normal(cross(ahead, [0.0, 0.0, 1.0]));
        let up = cross(right, ahead);
        let row = |axis: [f32; 3], plus: f32| {
            let [x, y, z] = axis;
            [x, y, z, -dot(axis, at) + plus]
        };
        [row(right, 0.0), row(up, 0.0), row(ahead, -0.1), row(ahead, 0.0)]
    }

    fn frames(suns: &mut Suns, count: u32, draws: &[Matrix]) {
        for _ in 0..count {
            for matrix in draws {
                for _ in 0..AGREE {
                    suns.draw(matrix, false);
                }
            }
            suns.next();
        }
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        dot(a, normal(b)) >= SAME
    }

    #[test]
    fn the_sun_is_where_its_shadows_are_drawn_from() {
        let towards = [0.3, -0.2, 0.9];
        let cascades =
            [10.0, 40.0, 160.0, 640.0].map(|wide| shadows(towards, [100.0, -50.0, 3.0], wide));
        let mut suns = Suns::default();
        frames(&mut suns, FRAMES - 1, &cascades);
        assert_eq!(suns.sun(), None, "not before several frames agree");
        frames(&mut suns, 1, &cascades);
        assert!(suns.sun().is_some_and(|sun| near(sun, towards)), "{:?}", suns.sun());
        // Where the nearer is the more, the depth grows towards the sun
        let mut reversed = Suns::default();
        for _ in 0..FRAMES {
            let mut flipped = cascades[0];
            flipped[2] = flipped[2].map(|n| -n);
            for _ in 0..AGREE {
                reversed.draw(&flipped, true);
            }
            reversed.next();
        }
        assert!(reversed.sun().is_some_and(|sun| near(sun, towards)), "{:?}", reversed.sun());
    }

    #[test]
    fn frames_without_shadows_tell_nothing() {
        let towards = [0.3, -0.2, 0.9];
        let sun = [shadows(towards, [0.0; 3], 50.0)];
        let mut suns = Suns::default();
        for _ in 0..FRAMES {
            frames(&mut suns, 1, &sun);
            frames(&mut suns, 2, &[]);
        }
        assert!(suns.sun().is_some_and(|found| near(found, towards)), "{:?}", suns.sun());
        // While shadows from elsewhere still do
        let mut suns = Suns::default();
        for _ in 0..FRAMES {
            frames(&mut suns, 1, &sun);
            frames(&mut suns, 1, &[shadows([0.6, 0.0, 0.8], [0.0; 3], 50.0)]);
        }
        assert_eq!(suns.sun(), None);
    }

    #[test]
    fn a_lamp_s_shadows_are_no_sun_s() {
        let mut suns = Suns::default();
        frames(&mut suns, 4 * FRAMES, &[lamp([0.0, 0.0, 300.0], [0.1, 0.0, -1.0])]);
        assert_eq!(suns.sun(), None);
        // And with a sun's beside them, the sun's are still found
        let sun = shadows([0.0, 0.6, 0.8], [0.0; 3], 50.0);
        frames(&mut suns, FRAMES, &[lamp([0.0, 0.0, 300.0], [0.1, 0.0, -1.0]), sun]);
        assert!(suns.sun().is_some_and(|found| near(found, [0.0, 0.6, 0.8])), "{:?}", suns.sun());
    }

    #[test]
    fn shadows_from_two_sides_are_no_one_sun_s() {
        let mut suns = Suns::default();
        let both =
            [shadows([0.0, 0.6, 0.8], [0.0; 3], 50.0), shadows([0.6, 0.0, 0.8], [0.0; 3], 50.0)];
        frames(&mut suns, 4 * FRAMES, &both);
        assert_eq!(suns.sun(), None);
    }

    #[test]
    fn the_world_of_a_combined_matrix_is_undone() {
        let sun = shadows([0.3, -0.2, 0.9], [10.0, 0.0, 0.0], 50.0);
        let world = [[0.0, -2.0, 0.0, 5.0], [2.0, 0.0, 0.0, -3.0], [0.0, 0.0, 2.0, 1.0]];
        let both: Matrix = std::array::from_fn(|i| {
            std::array::from_fn(|k| {
                let row = |j: usize| if j < 3 { world[j] } else { [0.0, 0.0, 0.0, 1.0] };
                (0..4).map(|j| sun[i][j] * row(j)[k]).sum()
            })
        });
        let undone = world_undone(&both, &world).expect("a world");
        assert!(
            undone.iter().flatten().zip(sun.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-4)
        );
    }
}
