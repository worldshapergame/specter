//! What the way a game draws a surface says of light that goes through it: that it bends there, that the surface is
//! the flat face of water or glass, which side of it is inside, that what is behind it is seen blurred, that it is a
//! thin film. All of it found from how the game draws, never from which game it is.

/// What the way it is drawn says of light that goes through a surface. All `None`, false and 0: nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Through {
    /// It shows a copy of this frame's own picture of what lies behind it.
    pub behind: Option<Behind>,
    /// It shows both that and a picture the game drew with a mirrored camera: it is the flat face between two media,
    /// this plane in the world, `n·p + d = 0`, `n` towards the eye's side.
    pub face: Option<[f32; 4]>,
    /// The game drew the mirrored picture with only what lies on one side of this plane in the world: where
    /// `n·p + d >= 0`.
    pub kept_mirrored: Option<[f32; 4]>,
    /// And the copy: what lies beyond the surface, in the medium.
    pub kept_copy: Option<[f32; 4]>,
    /// A strip it reads by how it faces the eye: a thin film.
    pub ramp: Option<Ramp>,
    /// Fog the game drew the copy with: the medium's.
    pub fog_copy: Option<Fog>,
    /// And the surface itself: the air's.
    pub fog_eye: Option<Fog>,
}

/// How a surface shows what lies behind it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Behind {
    /// Where the copy is read is moved by what another texture says (as a map of which way the surface leans): light
    /// bends here.
    pub bent: bool,
    /// How far at most it is moved, in shares of the picture's width and height, where the shader's own numbers say.
    /// Worked out where the place's w is 1: a shader that divides the move by w, as by how far away the surface is,
    /// moves it less in the distance.
    pub bend: Option<f32>,
    /// How many times it is read at once, at different places moved by the same textures: what is behind is seen
    /// blurred, as through frosted glass. (A read where it is not moved beside one where it is, as water reads to
    /// see whether the moved place is under it, is no blur.)
    pub taps: u8,
    /// How far apart those places are at most, in shares of the picture's width (as `bend`, and where the place's w
    /// is 1).
    pub spread: f32,
}

/// A strip of colours read by how the surface faces something.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Ramp {
    /// Its colours as light at 0, 1/3, 2/3 and 1 of the way along its long side. `None`: it cannot be read here.
    pub colors: Option<[[f32; 3]; 4]>,
    /// It is read by how the surface faces the eye: the way there is a constant at the camera's place less where the
    /// surface is, as for a thin film. False: by something else, as the way to a light, or it cannot be told.
    pub eye: bool,
}

/// The fog of Direct3D 9's own that was on while something was drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Fog {
    /// As light.
    pub color: [f32; 3],
    pub start: f32,
    pub end: f32,
    pub density: f32,
    /// `D3DFOGMODE`: 1 by the power of e, 2 by that squared, 3 straight between start and end.
    pub mode: u8,
}

impl Through {
    /// All of it in plain numbers, to tell whether two are the same.
    pub fn numbers(&self) -> impl Iterator<Item = u32> + use<> {
        let Through { behind, face, kept_mirrored, kept_copy, ramp, fog_copy, fog_eye } = *self;
        let behind = behind.map_or([0; 4], |Behind { bent, bend, taps, spread }| {
            let bend = bend.map_or(u32::MAX, f32::to_bits);
            [1 | u32::from(bent) << 1 | u32::from(taps) << 8, bend, spread.to_bits(), 0]
        });
        let plane =
            |plane: Option<[f32; 4]>| plane.map_or([u32::MAX; 4], |it| it.map(f32::to_bits));
        let colors = ramp.and_then(|ramp| ramp.colors).unwrap_or_default();
        let ramp = [ramp.map_or(0, |ramp| 1 | u32::from(ramp.eye) << 1)]
            .into_iter()
            .chain(colors.into_iter().flatten().map(f32::to_bits));
        let fog = |fog: Option<Fog>| match fog {
            Some(Fog { color, start, end, density, mode }) => {
                let numbers = color.into_iter().chain([start, end, density]).map(f32::to_bits);
                [1 + u32::from(mode)].into_iter().chain(numbers).collect::<Vec<_>>()
            }
            None => vec![0],
        };
        let planes = [face, kept_mirrored, kept_copy].into_iter().flat_map(plane);
        behind.into_iter().chain(planes).chain(ramp).chain(fog(fog_copy)).chain(fog(fog_eye))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_differs_anywhere_in_it_tells_two_apart() {
        let numbers = |through: Through| through.numbers().collect::<Vec<_>>();
        let none = numbers(Through::default());
        let behind = Behind { bent: true, bend: Some(0.02), taps: 1, spread: 0.0 };
        let some = [
            Through { behind: Some(behind), ..Through::default() },
            Through {
                behind: Some(Behind { taps: 5, spread: 8.0, ..behind }),
                ..Through::default()
            },
            Through { face: Some([0.0, 0.0, 1.0, -2.0]), ..Through::default() },
            Through { kept_copy: Some([0.0, 0.0, -1.0, 2.0]), ..Through::default() },
            Through { ramp: Some(Ramp { colors: None, eye: false }), ..Through::default() },
            Through { ramp: Some(Ramp { colors: None, eye: true }), ..Through::default() },
            Through {
                fog_copy: Some(Fog { mode: 3, end: 100.0, ..Fog::default() }),
                ..Through::default()
            },
            Through {
                fog_eye: Some(Fog { mode: 3, end: 100.0, ..Fog::default() }),
                ..Through::default()
            },
        ];
        let all: Vec<_> = some.iter().map(|through| numbers(*through)).collect();
        for (i, a) in all.iter().enumerate() {
            assert_ne!(*a, none, "{i}");
            for b in &all[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }
}
