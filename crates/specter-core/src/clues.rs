//! What there is to tell by what a surface is made of, besides its picture: how the game draws it and how it is used,
//! never what it is called. How much each clue counts is learned by tools/matter/weigh.py, which knows them in this order.

use crate::scene::Blend;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Clue {
    /// What is behind it shows through.
    Through,
    /// Parts of it are cut out.
    Cut,
    /// The game has a picture of which way it leans.
    Bumps,
    /// It shows what is around it, by as much as a picture says.
    MirrorsByPicture,
    /// The same all over.
    MirrorsAllOver,
    /// Lamps make highlights on it.
    Highlights,
    /// How sharp those are.
    SharpHighlights,
    /// It has light of its own.
    Glows,
    BothSides,
    /// It lies on something else.
    LiesOn,
    /// It is a thing of its own, and no part of a building or of the ground.
    StandsAlone,
    /// How much of it faces up, how much down and how much aside, where it does not stand alone.
    FacesUp,
    FacesDown,
    FacesAside,
    /// The picture lies wider on it than a meter and a half, or less wide.
    Coarse,
    Fine,
    /// The picture is longer than it is wide, or the other way round.
    Long,
    Small,
    Large,
    /// It bends as a body does.
    Bends,
    /// How round it is, how much of it faces straight along the axes, and how large: where it stands alone.
    Round,
    Boxy,
    Big,
    Little,
}

pub const CLUES: usize = ALL.len();

/// All of them in their order.
pub const ALL: [Clue; 24] = [
    Clue::Through,
    Clue::Cut,
    Clue::Bumps,
    Clue::MirrorsByPicture,
    Clue::MirrorsAllOver,
    Clue::Highlights,
    Clue::SharpHighlights,
    Clue::Glows,
    Clue::BothSides,
    Clue::LiesOn,
    Clue::StandsAlone,
    Clue::FacesUp,
    Clue::FacesDown,
    Clue::FacesAside,
    Clue::Coarse,
    Clue::Fine,
    Clue::Long,
    Clue::Small,
    Clue::Large,
    Clue::Bends,
    Clue::Round,
    Clue::Boxy,
    Clue::Big,
    Clue::Little,
];

/// Each in hundredths, so that what is nearly the same is the same. What is below 0 is not known, and says nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Clues([i8; CLUES]);

impl Default for Clues {
    fn default() -> Self {
        Clues([-1; CLUES])
    }
}

/// How a game lights something.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Shine {
    /// How much of what is around it shows in it, from 0 to 1.
    pub mirrored: f32,
    /// A picture says where.
    pub by_picture: bool,
    /// The power of the highlights that lamps make on it.
    pub power: Option<f32>,
}

impl Clues {
    /// Those that follow from how it is drawn.
    pub fn drawn(blend: Blend, shine: Shine) -> Self {
        let Shine { mirrored, by_picture, power } = shine;
        let mirrors = mirrored > 0.0;
        let mut clues = Clues::default();
        clues.is(Clue::Through, !matches!(blend, Blend::None | Blend::Cutout(_)));
        clues.is(Clue::Cut, matches!(blend, Blend::Cutout(_)));
        clues.is(Clue::MirrorsByPicture, mirrors && by_picture);
        clues.is(Clue::MirrorsAllOver, mirrors && !by_picture);
        clues.is(Clue::Highlights, power.is_some());
        let sharp = power.map_or(0.0, |power| (power.max(0.0) + 1.0).log2() / 8.0);
        clues.set(Clue::SharpHighlights, sharp);
        clues
    }

    pub fn set(&mut self, clue: Clue, value: f32) {
        if !value.is_nan() {
            self.0[clue as usize] = (value.clamp(0.0, 1.0) * 100.0).round() as i8;
        }
    }

    pub fn get(&self, clue: Clue) -> Option<f32> {
        Self::read(self.0[clue as usize])
    }

    fn read(one: i8) -> Option<f32> {
        (one >= 0).then(|| f32::from(one) / 100.0)
    }

    /// All in their order.
    pub fn all(&self) -> [Option<f32>; CLUES] {
        self.0.map(Self::read)
    }

    /// Four at a time, in plain numbers.
    pub fn numbers(&self) -> impl Iterator<Item = u32> + use<> {
        let all = self.0;
        (0..CLUES / 4).map(move |i| {
            u32::from_le_bytes(std::array::from_fn(|j| all[4 * i + j].cast_unsigned()))
        })
    }

    /// What is known of something that is used in several ways: of each clue, the mean of those ways that know it.
    pub fn mean<'a>(ways: impl Iterator<Item = &'a Clues>) -> Self {
        let mut sums = [(0.0, 0.0); CLUES];
        for way in ways {
            for (sum, one) in sums.iter_mut().zip(way.all()) {
                if let Some(one) = one {
                    *sum = (sum.0 + one, sum.1 + 1.0);
                }
            }
        }
        Clues(sums.map(|(sum, count): (f32, f32)| match count {
            0.0 => -1,
            _ => (sum / count * 100.0).round() as i8,
        }))
    }

    pub fn is(&mut self, clue: Clue, true_: bool) {
        self.set(clue, f32::from(u8::from(true_)));
    }

    /// How large its picture is.
    pub fn size(&mut self, [width, height]: [u32; 2]) {
        let (long, short) = (width.max(height), width.min(height).max(1));
        self.set(Clue::Long, (long as f32 / short as f32).log2() / 2.0);
        self.is(Clue::Small, long <= 128);
        self.is(Clue::Large, long >= 1024);
    }

    /// What its triangles tell. `thing`: it stands alone.
    pub fn shape(&mut self, shape: &Shape, thing: bool) {
        if shape.area <= 0.0 {
            return;
        }
        self.is(Clue::StandsAlone, thing);
        let share = |part: f32| part / shape.area;
        if thing {
            // (what bends is not told by how it lies there)
            self.set(Clue::Round, 5.0 * share(shape.round));
            self.set(Clue::Boxy, share(shape.boxy));
            // (as long from corner to corner as a tall man and a half, or longer, or shorter)
            let size = (shape.across.max(1e-3) / 2.3).log2() / 3.0;
            self.set(Clue::Big, size);
            self.set(Clue::Little, -size);
        } else {
            self.set(Clue::FacesUp, share(shape.up));
            self.set(Clue::FacesDown, share(shape.down));
            self.set(Clue::FacesAside, 1.0 - share(shape.up) - share(shape.down));
        }
        if shape.repeats > 0.0 {
            let wide = (shape.area / shape.repeats).sqrt();
            let wide = (wide.max(1e-3) / 1.6256).log2() / 3.0;
            self.set(Clue::Coarse, wide);
            self.set(Clue::Fine, -wide);
        }
    }
}

/// What triangles add up to. Lengths are in meters.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Shape {
    pub area: f32,
    /// How often the picture lies on all of it.
    pub repeats: f32,
    /// Of the area, what faces up, and what faces down.
    pub up: f32,
    pub down: f32,
    /// How far the corners of each triangle face apart, and what lies along an axis: of the area too.
    pub round: f32,
    pub boxy: f32,
    /// From corner to corner of the box it is in.
    pub across: f32,
}

impl Shape {
    /// A triangle is added: its corners in meters, how they face, and where they lie on the picture.
    pub fn add(&mut self, places: [[f32; 3]; 3], faces: [[f32; 3]; 3], on: [[f32; 2]; 3]) {
        let [b, c] = [1, 2].map(|i| std::array::from_fn(|j| places[i][j] - places[0][j]));
        let over = cross(b, c);
        let twice = long(over);
        if !(twice.is_finite() && twice > 0.0) {
            return;
        }
        let area = twice / 2.0;
        self.area += area;
        let [u, v] = [1, 2].map(|i| [on[i][0] - on[0][0], on[i][1] - on[0][1]]);
        let turns = (u[0] * v[1] - u[1] * v[0]).abs() / 2.0;
        self.repeats += if turns.is_finite() { turns } else { 0.0 };
        let mean: [f32; 3] = std::array::from_fn(|i| faces.iter().map(|face| face[i]).sum());
        let mean = long(mean) / 3.0;
        // (faces that are none say nothing)
        self.round += if mean > 0.0 { area * (1.0 - mean.min(1.0)) } else { 0.0 };
        self.boxy += if over.iter().any(|way| way.abs() > 0.985 * twice) { area } else { 0.0 };
        let up = over[2] / twice;
        self.up += if up > 0.7 { area } else { 0.0 };
        self.down += if up < -0.7 { area } else { 0.0 };
    }

    /// The same shape `count` times, each so many times larger.
    pub fn times(&self, count: f32, larger: f32) -> Self {
        let by = count * larger * larger;
        let Shape { area, repeats, up, down, round, boxy, across } = *self;
        let [area, up, down, round, boxy] = [area, up, down, round, boxy].map(|part| part * by);
        Shape { area, repeats: repeats * count, up, down, round, boxy, across: across * larger }
    }

    pub fn and(&mut self, other: &Shape) {
        // (a size is a mean, by how much there is to see of each)
        let all = self.area + other.area;
        if all > 0.0 {
            self.across = (self.across * self.area + other.across * other.area) / all;
        }
        self.area = all;
        self.repeats += other.repeats;
        self.up += other.up;
        self.down += other.down;
        self.round += other.round;
        self.boxy += other.boxy;
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn long(way: [f32; 3]) -> f32 {
    way.iter().map(|part| part * part).sum::<f32>().sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: [f32; 3] = [0.0, 0.0, 1.0];

    fn floor() -> Shape {
        let mut shape = Shape { across: 4.6, ..Shape::default() };
        let corners = [[0.0; 3], [3.2512, 0.0, 0.0], [3.2512, 3.2512, 0.0]];
        shape.add(corners, [UP; 3], [[0.0; 2], [1.0, 0.0], [1.0, 1.0]]);
        shape
    }

    #[test]
    fn a_floor_is_told_by_its_triangles() {
        let mut clues = Clues::default();
        clues.shape(&floor(), false);
        let of = |clue: Clue| clues.get(clue);
        let faces = [Clue::FacesUp, Clue::FacesDown, Clue::FacesAside].map(of);
        assert_eq!(faces, [Some(1.0), Some(0.0), Some(0.0)]);
        // The picture lies twice as wide on it as usual: one step of three
        assert_eq!((of(Clue::Coarse), of(Clue::Fine)), (Some(0.33), Some(0.0)));
        assert_eq!((of(Clue::Round), of(Clue::Bends)), (None, None));
    }

    #[test]
    fn a_thing_is_told_by_its_size() {
        let mut clues = Clues::default();
        let shape = floor();
        clues.shape(&shape.times(3.0, 2.0), true);
        let of = |clue: Clue| clues.get(clue);
        let thing = [Clue::StandsAlone, Clue::Boxy, Clue::Round].map(of);
        assert_eq!(thing, [Some(1.0), Some(1.0), Some(0.0)]);
        assert_eq!((of(Clue::Big), of(Clue::Little)), (Some(0.67), Some(0.0)));
        assert_eq!(of(Clue::FacesUp), None);
        // Twice as large, the picture lies twice as wide again
        assert_eq!(of(Clue::Coarse), Some(0.67));
        // What only one of two ways knows counts as that has it
        let mut other = Clues::default();
        other.is(Clue::StandsAlone, false);
        let mean = Clues::mean([clues, other].iter());
        assert_eq!(mean.get(Clue::StandsAlone), Some(0.5));
        assert_eq!(mean.get(Clue::Boxy), Some(1.0));
        let mut both = shape;
        both.and(&shape.times(1.0, 1.0));
        assert!((both.area - 2.0 * shape.area).abs() < 1e-4 && both.across == shape.across);
    }
}
