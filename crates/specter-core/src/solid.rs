//! Whether triangles close around something, so light that gets in must also get out, and how thick that is. Corners in
//! one place are taken as one, as games draw a corner once for each texture seam or hard edge. Only the shape is asked;
//! what a thing is called says nothing here.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Closed, its faces turned out: light that gets in goes through it.
    Solid,
    /// Closed, its faces turned in: inside out, as the hollow of a room is.
    Hollow,
    /// Two sheets in one place facing away: a pane with nothing between its faces.
    Pane,
    /// Open somewhere.
    Sheet,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    pub shape: Shape,
    /// What it holds, by its faces' turn: below 0 inside out.
    pub volume: f32,
    pub area: f32,
    /// How many edges have a face on one side only, once corners in one place are one.
    pub open_edges: u32,
}

impl Found {
    /// How far a straight line crossing it goes inside, on average over every line that does (Cauchy): for a pane,
    /// twice its thickness; for a ball, two thirds of across.
    pub fn chord(&self) -> f32 {
        if self.area > 0.0 { 4.0 * self.volume.abs() / self.area } else { 0.0 }
    }

    /// Low-volume closed plates and the same sheets without their hidden
    /// edge caps have the same surface coating. Do not spread an alpha
    /// coating through a volume just because the model has all its caps.
    /// 4V/A is approximately twice the thickness of a broad plate.
    pub fn thin_sheet(&self) -> bool {
        self.chord().powi(2) < 0.005 * self.area
    }
}

/// What the triangles `indices` (three to each, counter-clockwise seen from outside) between `positions` are. Only the
/// corners they use count, however many more there are (as a mesh holds the corners of all its parts): so how near is one
/// place goes by the size of these triangles alone, and the time taken by their number.
pub fn of(positions: &[[f32; 3]], indices: &[u32]) -> Found {
    let mut used: Vec<u32> =
        indices.iter().copied().filter(|&index| (index as usize) < positions.len()).collect();
    used.sort_unstable();
    used.dedup();
    let (low, high) = used.iter().map(|&index| positions[index as usize]).fold(
        ([f64::MAX; 3], [f64::MIN; 3]),
        |(low, high), at| {
            (
                std::array::from_fn(|i| low[i].min(at[i] as f64)),
                std::array::from_fn(|i| high[i].max(at[i] as f64)),
            )
        },
    );
    let across = (0..3).map(|i| (high[i] - low[i]).max(0.0).powi(2)).sum::<f64>().sqrt();
    let middle: [f64; 3] = std::array::from_fn(|i| 0.5 * (low[i] + high[i]));
    let near = (across * 1e-4).max(1e-9);
    let welded = weld(positions, &used, near);
    let one = |index: u32| used.binary_search(&index).map_or(index, |at| welded[at]);
    let at = |index: u32| -> [f64; 3] {
        let p = positions[index as usize];
        std::array::from_fn(|i| p[i] as f64 - middle[i])
    };
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    let (mut volume, mut area) = (0.0f64, 0.0f64);
    for triangle in indices.chunks_exact(3) {
        if triangle.iter().any(|&index| index as usize >= positions.len()) {
            continue;
        }
        let corners = [one(triangle[0]), one(triangle[1]), one(triangle[2])];
        if corners[0] == corners[1] || corners[1] == corners[2] || corners[2] == corners[0] {
            continue;
        }
        for (from, to) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (corners[from], corners[to]);
            *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
        }
        let [a, b, c] = [at(triangle[0]), at(triangle[1]), at(triangle[2])];
        let side = cross(sub(b, a), sub(c, a));
        area += 0.5 * dot(side, side).sqrt();
        volume += dot(a, cross(b, c)) / 6.0;
    }
    let open_edges = edges.values().map(|&count| count.unsigned_abs()).sum::<u32>();
    let shape = if open_edges > 0 || area == 0.0 {
        Shape::Sheet
    } else if volume.abs() <= 1e-5 * area * across {
        Shape::Pane
    } else if volume > 0.0 {
        Shape::Solid
    } else {
        Shape::Hollow
    };
    Found { shape, volume: volume as f32, area: area as f32, open_edges }
}

/// The triangles `indices` between `positions` (as in [`of`]), in pieces that hang together: those that share a corner,
/// once corners in one place are one, are of one piece. For each triangle, the number of its piece; and what each piece
/// is. (A game may draw one thing in many parts, and several things in one: each piece is a thing)
pub fn pieces(positions: &[[f32; 3]], indices: &[u32]) -> (Vec<usize>, Vec<Found>) {
    let mut used: Vec<u32> =
        indices.iter().copied().filter(|&index| (index as usize) < positions.len()).collect();
    used.sort_unstable();
    used.dedup();
    // (corners as near as the smallest of the triangles' sizes says are one: no larger than `of` takes them to be one)
    let near = indices
        .chunks_exact(3)
        .filter(|triangle| triangle.iter().all(|&index| (index as usize) < positions.len()))
        .map(|triangle| {
            let [a, b, c] = [0, 1, 2].map(|i| positions[triangle[i] as usize]);
            let far = |p: [f32; 3], q: [f32; 3]| {
                (0..3).map(|i| (p[i] as f64 - q[i] as f64).powi(2)).sum::<f64>().sqrt()
            };
            far(a, b).max(far(b, c)).max(far(c, a))
        })
        .fold(f64::MAX, f64::min);
    let near = if near == f64::MAX { 1e-9 } else { (near * 1e-4).max(1e-9) };
    let welded = weld(positions, &used, near);
    let one = |index: u32| used.binary_search(&index).map_or(index, |at| welded[at]);
    let mut parent: HashMap<u32, u32> = HashMap::new();
    fn root(parent: &mut HashMap<u32, u32>, mut at: u32) -> u32 {
        while let Some(&up) = parent.get(&at).filter(|&&up| up != at) {
            let above = parent.get(&up).copied().unwrap_or(up);
            parent.insert(at, above);
            at = up;
        }
        at
    }
    let whole = |triangle: &[u32]| triangle.iter().all(|&index| (index as usize) < positions.len());
    for triangle in indices.chunks_exact(3).filter(|triangle| whole(triangle)) {
        let [a, b, c] = [0, 1, 2].map(|i| one(triangle[i]));
        for corner in [a, b, c] {
            parent.entry(corner).or_insert(corner);
        }
        let ra = root(&mut parent, a);
        for other in [b, c] {
            let ro = root(&mut parent, other);
            if ro != ra {
                parent.insert(ro, ra);
            }
        }
    }
    let mut numbers: HashMap<u32, usize> = HashMap::new();
    let mut of_piece: Vec<Vec<u32>> = Vec::new();
    let mut piece_of = Vec::with_capacity(indices.len() / 3);
    for triangle in indices.chunks_exact(3) {
        let number = if whole(triangle) {
            let top = root(&mut parent, one(triangle[0]));
            let next = numbers.len();
            let number = *numbers.entry(top).or_insert(next);
            if number == of_piece.len() {
                of_piece.push(Vec::new());
            }
            of_piece[number].extend_from_slice(triangle);
            number
        } else {
            usize::MAX
        };
        piece_of.push(number);
    }
    (piece_of, of_piece.iter().map(|own| of(positions, own)).collect())
}

/// For each of the corners `used`, the first of them no further than `near` from it.
fn weld(positions: &[[f32; 3]], used: &[u32], near: f64) -> Vec<u32> {
    let cell =
        |p: [f32; 3]| -> [i64; 3] { std::array::from_fn(|i| (p[i] as f64 / near).floor() as i64) };
    let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    let mut one = Vec::with_capacity(used.len());
    for &index in used {
        let p = positions[index as usize];
        let home = cell(p);
        let mut found = None;
        'look: for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    for &other in
                        cells.get(&[home[0] + x, home[1] + y, home[2] + z]).into_iter().flatten()
                    {
                        let q = positions[other as usize];
                        if (0..3).map(|i| (p[i] as f64 - q[i] as f64).powi(2)).sum::<f64>()
                            <= near * near
                        {
                            found = Some(other);
                            break 'look;
                        }
                    }
                }
            }
        }
        one.push(found.unwrap_or_else(|| {
            cells.entry(home).or_default().push(index);
            index
        }));
    }
    one
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from `low` to `high`, its six sides counter-clockwise seen from outside; with `seams`, each side has corners of
    /// its own, as where a texture's edges run.
    fn cuboid(low: [f32; 3], high: [f32; 3], seams: bool) -> (Vec<[f32; 3]>, Vec<u32>) {
        let corner = |i: u32| -> [f32; 3] {
            std::array::from_fn(|axis| if i >> axis & 1 == 1 { high[axis] } else { low[axis] })
        };
        let sides =
            [[0, 2, 6, 4], [1, 5, 7, 3], [0, 4, 5, 1], [2, 3, 7, 6], [0, 1, 3, 2], [4, 6, 7, 5]];
        let (mut positions, mut indices) = (Vec::new(), Vec::new());
        if !seams {
            positions = (0..8).map(corner).collect();
        }
        for side in sides {
            let at: [u32; 4] = if seams {
                let first = positions.len() as u32;
                positions.extend(side.map(corner));
                [first, first + 1, first + 2, first + 3]
            } else {
                side
            };
            indices.extend([at[0], at[2], at[1], at[0], at[3], at[2]]);
        }
        (positions, indices)
    }

    fn flip(indices: &[u32]) -> Vec<u32> {
        indices.chunks_exact(3).flat_map(|t| [t[0], t[2], t[1]]).collect()
    }

    #[test]
    fn a_cube_is_solid() {
        for seams in [false, true] {
            let (positions, indices) = cuboid([0.0; 3], [1.0; 3], seams);
            let found = of(&positions, &indices);
            assert_eq!(found.shape, Shape::Solid, "seams {seams}");
            assert!((found.volume - 1.0).abs() < 1e-5 && (found.area - 6.0).abs() < 1e-5);
            assert!((found.chord() - 4.0 / 6.0).abs() < 1e-5);
            assert_eq!(found.open_edges, 0);
        }
    }

    #[test]
    fn small_and_far_cubes_are_solid() {
        for (low, size) in [([0.0; 3], 1e-3), ([5000.0, -3000.0, 200.0], 2.0)] {
            let (positions, indices) = cuboid(low, low.map(|x| x + size), true);
            let found = of(&positions, &indices);
            assert_eq!(found.shape, Shape::Solid);
            assert!((found.volume / size.powi(3) - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn a_small_part_of_a_large_mesh_is_measured_alone() {
        // a floor 20000 across holds a box 1 across: corners of the box are not one with each other
        let mut positions =
            vec![[-1e4, -1e4, 0.0], [1e4, -1e4, 0.0], [1e4, 1e4, 0.0], [-1e4, 1e4, 0.0]];
        let (corners, indices) = cuboid([30.0, 40.0, 1.0], [31.0, 41.0, 2.0], true);
        positions.extend(corners);
        let indices: Vec<u32> = indices.iter().map(|index| index + 4).collect();
        let found = of(&positions, &indices);
        assert_eq!(found.shape, Shape::Solid);
        assert!((found.volume - 1.0).abs() < 1e-4 && (found.area - 6.0).abs() < 1e-4);
    }

    #[test]
    fn inside_out_is_hollow() {
        let (positions, indices) = cuboid([0.0; 3], [1.0; 3], false);
        let found = of(&positions, &flip(&indices));
        assert_eq!(found.shape, Shape::Hollow);
        assert!((found.volume + 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_box_without_a_lid_is_open() {
        let (positions, indices) = cuboid([0.0; 3], [1.0; 3], true);
        let found = of(&positions, &indices[..indices.len() - 6]);
        assert_eq!(found.shape, Shape::Sheet);
        assert_eq!(found.open_edges, 4);
    }

    #[test]
    fn sheets_and_panes() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        let one = [0, 1, 2, 0, 2, 3];
        assert_eq!(of(&positions, &one).shape, Shape::Sheet);
        // the same sheet again, facing away, with corners of its own
        let mut both = positions.to_vec();
        both.extend(positions);
        let mut indices = one.to_vec();
        indices.extend(flip(&one).iter().map(|i| i + 4));
        let found = of(&both, &indices);
        assert_eq!(found.shape, Shape::Pane);
        assert!((found.area - 2.0).abs() < 1e-5 && found.chord() < 1e-5);
    }

    #[test]
    fn a_thin_window_is_solid_and_as_thick_as_it_is() {
        let (positions, indices) = cuboid([0.0; 3], [1.0, 1.0, 0.004], false);
        let found = of(&positions, &indices);
        assert_eq!(found.shape, Shape::Solid);
        let chord = 4.0 * 0.004 / (2.0 + 4.0 * 0.004);
        assert!((found.chord() - chord).abs() < 1e-6, "{}", found.chord());
    }

    #[test]
    fn pieces_hang_together_by_their_corners() {
        // A cube drawn in six parts, side by side with a box without a lid
        let (mut positions, mut indices) = cuboid([0.0; 3], [1.0; 3], true);
        let (open, mut lidless) = cuboid([3.0, 0.0, 0.0], [4.0, 1.0, 1.0], false);
        lidless.truncate(lidless.len() - 6);
        let first = positions.len() as u32;
        positions.extend(open);
        indices.extend(lidless.iter().map(|index| index + first));
        let (piece_of, found) = pieces(&positions, &indices);
        assert_eq!(found.len(), 2);
        assert!(piece_of[..12].iter().all(|piece| *piece == piece_of[0]));
        assert!(piece_of[12..].iter().all(|piece| *piece == piece_of[12]));
        assert_eq!(found[piece_of[0]].shape, Shape::Solid);
        assert!((found[piece_of[0]].chord() - 2.0 / 3.0).abs() < 1e-4);
        assert_eq!(found[piece_of[12]].shape, Shape::Sheet);
    }

    #[test]
    fn broken_triangles_are_passed_over() {
        let (mut positions, mut indices) = cuboid([0.0; 3], [1.0; 3], false);
        positions.push([0.5, 0.5, 0.5]);
        indices.extend([8, 8, 0, 0, 1, 99]);
        assert_eq!(of(&positions, &indices).shape, Shape::Solid);
        assert_eq!(of(&[], &[]).shape, Shape::Sheet);
    }
}
