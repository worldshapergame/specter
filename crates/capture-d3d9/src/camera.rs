//! The camera of a game nothing is known of, where its vertex shaders take the model's own places straight to the picture
//! with one matrix, and into the world with another for light: the camera is the first with the second undone. That is
//! believed only where many draws of a frame come to the same camera, so that a second matrix that is no world's does not
//! pass for one. Only draws into a picture the size of the one shown are asked, so the camera the most of them agree on is
//! the eye's, not a light's that draws its shadows somewhere else.

use specter_core::say;
use std::collections::HashSet;

type Matrix = [[f32; 4]; 4];

/// So many draws of one frame come to the same camera before it is believed.
const AGREE: u32 = 3;
/// How far apart, at most, the numbers of two cameras are that are the same: those that turn against the largest of
/// them, and those that move against theirs.
const NEAR: f32 = 1e-4;
/// How far from square the axes of a world's matrix may be, as the cosine between two of them.
const SQUARE: f64 = 1e-3;
/// And those of what a camera sees across, up and ahead: the picture may be moved a little each frame.
const EYE_SQUARE: f64 = 1e-2;
/// So many cameras are told apart in a frame at most.
const MOST: usize = 64;

struct Group {
    matrix: Matrix,
    draws: u32,
    /// The vertex shaders of the draws, by their numbers.
    shaders: Vec<u64>,
}

#[derive(Default)]
pub struct Cameras {
    frame: Vec<Group>,
    /// Vertex shaders whose cameras many draws agreed on before: theirs are believed from the first draw of a frame.
    trusted: HashSet<u64>,
    /// The camera of the last frame the most draws agreed on, and how many did.
    eye: Option<(Matrix, u32)>,
    /// Whether one was found, as last said.
    said: bool,
}

impl Cameras {
    /// The camera of a draw by the vertex shader numbered `shader`, from the four constants that take the model's places
    /// to the picture and the three or four that take them into the world, drawn into a surface the size of the picture
    /// shown. None until it is believed.
    pub fn of(&mut self, shader: u64, both: Matrix, world: &[[f32; 4]]) -> Option<Matrix> {
        let camera = undone(both, world)?;
        let at = match self.frame.iter().position(|group| near(&group.matrix, &camera)) {
            Some(at) => at,
            None if self.frame.len() < MOST => {
                self.frame.push(Group { matrix: camera, draws: 0, shaders: Vec::new() });
                self.frame.len() - 1
            }
            None => return None,
        };
        let group = &mut self.frame[at];
        group.draws += 1;
        if !group.shaders.contains(&shader) {
            group.shaders.push(shader);
        }
        (group.draws >= AGREE || self.trusted.contains(&shader)).then_some(group.matrix)
    }

    /// The frame is shown.
    pub fn next(&mut self) {
        for group in self.frame.iter().filter(|group| group.draws >= AGREE) {
            self.trusted.extend(&group.shaders);
        }
        let agreed = self.frame.iter().filter(|group| group.draws >= AGREE);
        let eye = agreed.max_by_key(|group| group.draws);
        self.eye = eye.map(|group| (group.matrix, group.draws));
        if self.eye.is_some() != self.said {
            self.said = self.eye.is_some();
            match self.eye {
                Some((_, draws)) => say!(
                    "the camera is the picture's matrix with the world's undone: {draws} draws agree on it, of {} cameras, {} vertex shaders believed",
                    self.frame.len(),
                    self.trusted.len()
                ),
                None => say!("no camera from undone world matrices any more"),
            }
        }
        self.frame.clear();
    }

    /// The camera of the eye in the last frame, and how many draws agreed on it.
    #[cfg(test)]
    pub fn eye(&self) -> Option<(Matrix, u32)> {
        self.eye
    }
}

fn near(a: &Matrix, b: &Matrix) -> bool {
    // (far from the middle of the world, what moves is many times what turns)
    let part = |columns: std::ops::Range<usize>| {
        let numbers = || {
            let columns = columns.clone();
            (0..4).flat_map(move |row| {
                columns.clone().map(move |column| (a[row][column], b[row][column]))
            })
        };
        let most = numbers().fold(0.0f32, |most, (a, b)| most.max(a.abs()).max(b.abs()));
        numbers().all(|(a, b)| (a - b).abs() <= NEAR * most)
    };
    part(0..3) && part(3..4)
}

/// Whether what a camera sees across, up and ahead are at right angles, as an eye's are. That of a light's space with
/// unequal scales undone is skewed.
fn square_eye(camera: &Matrix) -> bool {
    let axis = |row: usize| -> [f64; 3] { std::array::from_fn(|i| camera[row][i].into()) };
    let axes = [axis(0), axis(1), axis(3)];
    square(axes, EYE_SQUARE)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

/// Whether three axes are at right angles to one another, as far as `cosine`, and none of them is nothing.
fn square(axes: [[f64; 3]; 3], cosine: f64) -> bool {
    let lengths = axes.map(|axis| dot(axis, axis).sqrt());
    let pairs = [(0, 1), (1, 2), (2, 0)];
    lengths.iter().all(|length| *length > 1e-12)
        && pairs
            .iter()
            .all(|&(a, b)| dot(axes[a], axes[b]).abs() <= cosine * lengths[a] * lengths[b])
}

/// What takes a model's own places to the picture of `camera`, where `world` takes them into the world (without its last
/// row where that is a world's, as shaders leave it out).
pub fn with_world(camera: &Matrix, world: &[[f32; 4]]) -> Matrix {
    let row = |at: usize| match world.get(at) {
        Some(row) => row.map(f64::from),
        None if at == 3 => [0.0, 0.0, 0.0, 1.0],
        None => [0.0; 4],
    };
    std::array::from_fn(|i| {
        std::array::from_fn(|k| {
            (0..4).map(|j| f64::from(camera[i][j]) * row(j)[k]).sum::<f64>() as f32
        })
    })
}

/// `both` with `world` undone: the matrix that takes places in the world to the picture. Only where `world` is a plain
/// world's, that turns, scales and moves and does nothing else.
fn undone(both: Matrix, world: &[[f32; 4]]) -> Option<Matrix> {
    let row = |at: usize| -> [f64; 4] { world[at].map(f64::from) };
    if world.len() < 3 {
        return None;
    }
    // (a world's matrix does not change how far away things are seen)
    if let Some(last) = world.get(3)
        && last
            .iter()
            .zip([0.0, 0.0, 0.0, 1.0])
            .any(|(number, plain)| (number - plain).abs() > 1e-6)
    {
        return None;
    }
    let turn: [[f64; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|k| row(i)[k]));
    let moved: [f64; 3] = std::array::from_fn(|i| row(i)[3]);
    let column = |k: usize| -> [f64; 3] { std::array::from_fn(|i| turn[i][k]) };
    // Scaled along its own axes or along the world's
    if !square(turn, SQUARE) && !square([0, 1, 2].map(column), SQUARE) {
        return None;
    }
    let cross = |a: [f64; 3], b: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
    };
    let size = dot(turn[0], cross(turn[1], turn[2]));
    if !size.is_finite() || size.abs() < 1e-12 {
        return None;
    }
    // The inverse of the turn has the crosses of its rows as columns
    let across = [cross(turn[1], turn[2]), cross(turn[2], turn[0]), cross(turn[0], turn[1])];
    let back: [[f64; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|k| across[k][i] / size));
    let back_moved: [f64; 3] = std::array::from_fn(|i| -dot(back[i], moved));
    let undo: [[f64; 4]; 4] = std::array::from_fn(|i| match i {
        3 => [0.0, 0.0, 0.0, 1.0],
        _ => [back[i][0], back[i][1], back[i][2], back_moved[i]],
    });
    let camera: Matrix = std::array::from_fn(|i| {
        std::array::from_fn(|k| {
            (0..4).map(|j| f64::from(both[i][j]) * undo[j][k]).sum::<f64>() as f32
        })
    });
    let finite = camera.iter().flatten().all(|number| number.is_finite());
    (finite && square_eye(&camera)).then_some(camera)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(a: &Matrix, b: &Matrix) -> Matrix {
        std::array::from_fn(|i| std::array::from_fn(|k| (0..4).map(|j| a[i][j] * b[j][k]).sum()))
    }

    /// A camera at a slant with a perspective, as games have.
    const EYE: Matrix = [
        [1.3174915, 0.0, 0.0, 180.67206],
        [0.0, 0.47569647, 2.292808, -259.05463],
        [0.0, 0.9791843, -0.20315462, -419.62524],
        [0.0, 0.97914815, -0.20314711, -419.50974],
    ];

    fn world(turn: f32, scale: f32, at: [f32; 3]) -> Matrix {
        let (sin, cos) = turn.sin_cos();
        [
            [cos * scale, -sin * scale, 0.0, at[0]],
            [sin * scale, cos * scale, 0.0, at[1]],
            [0.0, 0.0, scale, at[2]],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    #[test]
    fn the_camera_from_combined_matrices() {
        let mut cameras = Cameras::default();
        let worlds = [
            world(0.3, 1.0, [-135.0, 447.0, 21.0]),
            world(2.0, 0.5, [-134.8, 433.2, 22.0]),
            world(-1.0, 2.0, [3.0, 4.0, 5.0]),
        ];
        let found: Vec<_> =
            worlds.iter().map(|world| cameras.of(1, times(&EYE, world), &world[..3])).collect();
        // Believed from the third on, and the same each time
        assert!(found[0].is_none() && found[1].is_none());
        let camera = found[2].expect("a camera");
        assert!(near(&camera, &EYE));
        cameras.next();
        assert!(cameras.eye().is_some_and(|(eye, draws)| eye == camera && draws == 3));
        // What another camera takes the same draws' places to, as a sky's are drawn once more
        for world in &worlds {
            assert!(near(&with_world(&camera, &world[..3]), &times(&EYE, world)));
            assert!(near(&with_world(&camera, world), &times(&EYE, world)));
        }
        // Next frame the shader is believed from its first draw on
        let world = world(1.0, 1.0, [0.0; 3]);
        assert!(cameras.of(1, times(&EYE, &world), &world).is_some_and(|it| near(&it, &EYE)));
    }

    #[test]
    fn no_camera_from_what_is_no_world() {
        let mut cameras = Cameras::default();
        // A light's picture of its shadows as the second matrix: it has a perspective, and its axes are not square
        let light: Matrix = [
            [0.9, 0.3, 0.0, 1.0],
            [0.1, 0.8, 0.2, 2.0],
            [0.0, 0.0, 1.0, 3.0],
            [0.0, 0.1, 0.0, 1.0],
        ];
        for _ in 0..4 {
            assert!(cameras.of(2, times(&EYE, &light), &light).is_none());
            assert!(cameras.of(2, times(&EYE, &light), &light[..3]).is_none());
        }
        // Too few draws agree
        let world = world(0.1, 1.0, [1.0; 3]);
        cameras.of(4, times(&EYE, &world), &world);
        cameras.next();
        assert!(cameras.eye().is_none());
    }

    #[test]
    fn the_eye_is_the_camera_most_draws_agree_on() {
        let mut cameras = Cameras::default();
        let other = times(&EYE, &world(0.5, 1.0, [10.0, 20.0, 30.0]));
        for (camera, draws) in [(other, 3), (EYE, 5), (EYE, 1)] {
            for at in 0..draws {
                let world = world(at as f32, 1.0, [at as f32; 3]);
                cameras.of(3, times(&camera, &world), &world);
            }
        }
        cameras.next();
        assert!(cameras.eye().is_some_and(|(eye, draws)| near(&eye, &EYE) && draws == 6));
    }

    /// Where a light's view and projection times the world is the second matrix, undoing it leaves the eye's matrix
    /// with the light's undone, which is the same for every draw: it must not pass for a camera.
    #[test]
    fn no_camera_from_a_lights_matrix() {
        let tilt = |angle: f32| -> Matrix {
            let (sin, cos) = angle.sin_cos();
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, cos, -sin, 0.0],
                [0.0, sin, cos, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ]
        };
        // The light looks down at a slant from somewhere above
        let view = times(&tilt(-1.1), &world(0.6, 1.0, [-40.0, 25.0, -300.0]));
        let sun: Matrix = [
            [0.01, 0.0, 0.0, 0.0],
            [0.0, 0.02, 0.0, 0.0],
            [0.0, 0.0, 0.001, 0.5],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let lamp: Matrix = [
            [1.5, 0.0, 0.0, 0.0],
            [0.0, 2.0, 0.0, 0.0],
            [0.0, 0.0, 1.001, -0.1],
            [0.0, 0.0, 1.0, 0.0],
        ];
        for light in [sun, lamp].map(|projection| times(&projection, &view)) {
            let mut cameras = Cameras::default();
            for at in 0..5 {
                let world = world(at as f32, 1.0 + at as f32, [at as f32 * 7.0, -3.0, 2.0]);
                let both = times(&EYE, &world);
                let second = times(&light, &world);
                assert!(cameras.of(5, both, &second).is_none());
                assert!(cameras.of(6, both, &second[..3]).is_none());
            }
        }
    }

    #[test]
    fn far_cameras_are_told_apart_by_how_they_turn() {
        // At 10,000 units the moves are 10,000 times the turns
        let far = times(&EYE, &world(0.0, 1.0, [10_000.0, -10_000.0, 500.0]));
        let turned = times(&EYE, &world(0.0005, 1.0, [10_000.0, -10_000.0, 500.0]));
        assert!(!near(&far, &turned));
        assert!(near(&far, &far));
    }
}
