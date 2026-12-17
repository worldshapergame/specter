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
    /// Over what lies behind it, it shows a colour of its own by how deep that lies there, as its shader works that out
    /// from the game's picture of how far things are: what fills it beyond its face (as water does), as light where
    /// nothing gets through, and how deep half of what is behind is still seen, in the world's units.
    pub fades: Option<([f32; 3], f32)>,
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

/// What fills one side of a surface and dims light that goes through it, as water does, as far as the way the game
/// draws the surface says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Medium {
    /// The way into it from the surface, one long, in the world.
    pub inward: [f32; 3],
    /// What is seen where nothing gets through any more, as light.
    pub color: [f32; 3],
    /// Half of what is this far behind the surface in it still gets through, in the world's units.
    pub half: f32,
}

/// How much further the fog on one side must reach before it has half hidden what is behind than that on the other, for
/// the other to be where the medium is: in air, light gets many times as far as in water.
const THINNER: f32 = 2.0;

impl Fog {
    /// How far into it half of what is behind is still seen; `None` where it hides nothing.
    pub fn half(&self) -> Option<f32> {
        let half = match self.mode {
            // (`e^-(density d)`, and its square)
            1 => std::f32::consts::LN_2 / self.density,
            2 => std::f32::consts::LN_2.sqrt() / self.density,
            // (from all at start to none at end, evenly)
            3 if self.end > self.start => (self.start + self.end) / 2.0,
            _ => return None,
        };
        (half.is_finite() && half > 0.0).then_some(half)
    }
}

impl Through {
    /// The medium the surface is the face of: one that shows a copy of what lies behind it, beside a picture drawn with
    /// a mirrored camera in its plane, and has the copy cut where it is; where fog is on one side only, or on one far
    /// more thickly than on the other. The medium is on that side, and its fog is what is dissolved in it: beyond the
    /// surface where the copy was drawn with it, before it where the surface itself was (the eye is in it).
    ///
    /// Or one that fades what is behind it by how deep that lies ([`Through::fades`]) where nothing else says which
    /// side it is on: on the far side of the face the game draws, as from outside it. (Where the eye is in the medium,
    /// a game draws that face otherwise)
    pub fn medium(&self) -> Option<Medium> {
        self.behind?;
        self.mirrored_medium().or_else(|| {
            let (color, half) = self.fades?;
            // (no way into it: its triangles' sides say it)
            (half.is_finite() && half > 0.0).then_some(Medium { inward: [0.0; 3], color, half })
        })
    }

    /// As [`Through::medium`] says, by the picture the game drew with a mirrored camera.
    fn mirrored_medium(&self) -> Option<Medium> {
        let (_, face, kept) = (self.behind?, self.face?, self.kept_copy?);
        let [x, y, z, _] = kept;
        let size = (x * x + y * y + z * z).sqrt();
        let beyond = [x, y, z].map(|v| v / size);
        // (the copy is of what is beyond the surface from the eye, and the face's normal is towards the eye)
        let towards_eye = beyond[0] * face[0] + beyond[1] * face[1] + beyond[2] * face[2];
        if !(size.is_finite() && size > 1e-12 && towards_eye < 0.0) {
            return None;
        }
        let half = |fog: Option<Fog>| fog.and_then(|fog| Some((fog.color, fog.half()?)));
        let (copy, eye) = (half(self.fog_copy), half(self.fog_eye));
        let thicker = |one: Option<([f32; 3], f32)>, other: Option<([f32; 3], f32)>| {
            one.filter(|(_, half)| other.is_none_or(|(_, other)| half * THINNER <= other))
        };
        let ((color, half), side) = match (thicker(copy, eye), thicker(eye, copy)) {
            (Some(copy), _) => (copy, 1.0),
            (_, Some(eye)) => (eye, -1.0),
            _ => return None,
        };
        Some(Medium { inward: beyond.map(|v| v * side), color, half })
    }

    /// All of it in plain numbers, to tell whether two are the same.
    pub fn numbers(&self) -> impl Iterator<Item = u32> + use<> {
        let Through { behind, face, kept_mirrored, kept_copy, ramp, fog_copy, fog_eye, fades } =
            *self;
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
        let fades = fades.map_or(vec![0], |(color, half)| {
            [1].into_iter().chain(color.into_iter().chain([half]).map(f32::to_bits)).collect()
        });
        let fogs = fog(fog_copy).into_iter().chain(fog(fog_eye));
        behind.into_iter().chain(planes).chain(ramp).chain(fogs).chain(fades)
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
            Through { fades: Some(([0.1; 3], 2.0)), ..Through::default() },
        ];
        let all: Vec<_> = some.iter().map(|through| numbers(*through)).collect();
        for (i, a) in all.iter().enumerate() {
            assert_ne!(*a, none, "{i}");
            for b in &all[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn fog_hides_half_where_its_own_rule_says() {
        let linear = Fog { mode: 3, start: 100.0, end: 300.0, ..Fog::default() };
        assert_eq!(linear.half(), Some(200.0));
        let by_e = Fog { mode: 1, density: 0.01, ..Fog::default() };
        assert!((by_e.half().unwrap() - 69.31472).abs() < 1e-3);
        let squared = Fog { mode: 2, density: 0.01, ..Fog::default() };
        assert!((squared.half().unwrap() - 83.25546).abs() < 1e-3);
        // (fog that hides nothing, or that the game left without a rule)
        for none in [
            Fog { end: 100.0, start: 100.0, ..linear },
            Fog { density: 0.0, ..by_e },
            Fog { mode: 0, ..linear },
        ] {
            assert_eq!(none.half(), None, "{none:?}");
        }
    }

    #[test]
    fn water_is_on_the_side_its_fog_is() {
        // A surface at z = 0 seen from above: the mirrored picture's plane faces up, the copy keeps what is under it
        let water =
            Fog { color: [0.1, 0.2, 0.3], mode: 3, start: 0.0, end: 400.0, ..Fog::default() };
        let air = Fog { color: [0.8; 3], mode: 3, start: 1000.0, end: 9000.0, ..Fog::default() };
        let from_above = Through {
            behind: Some(Behind::default()),
            face: Some([0.0, 0.0, 1.0, 0.0]),
            kept_copy: Some([0.0, 0.0, -2.0, 0.0]),
            fog_copy: Some(water),
            ..Through::default()
        };
        let under = Medium { inward: [0.0, 0.0, -1.0], color: water.color, half: 200.0 };
        assert_eq!(from_above.medium(), Some(under));
        // (in a world with fog of its own in the air)
        assert_eq!(Through { fog_eye: Some(air), ..from_above }.medium(), Some(under));
        // Seen from within: the copy is of the air above, and the surface itself is drawn in the water's fog
        let from_below = Through {
            face: Some([0.0, 0.0, -1.0, 0.0]),
            kept_copy: Some([0.0, 0.0, 1.0, 0.0]),
            fog_copy: None,
            fog_eye: Some(water),
            ..from_above
        };
        assert_eq!(from_below.medium(), Some(under));
        assert_eq!(Through { fog_copy: Some(air), ..from_below }.medium(), Some(under));
        // Not where both sides are fogged alike, neither is, or something that says it is a face of one is missing
        for not in [
            Through { fog_eye: Some(water), ..from_above },
            Through { fog_eye: Some(Fog { end: 600.0, ..water }), ..from_above },
            Through { fog_copy: None, ..from_above },
            Through { behind: None, ..from_above },
            Through { face: None, ..from_above },
            Through { kept_copy: None, ..from_above },
            // (a copy of what is on the eye's own side: no face between two media)
            Through { kept_copy: Some([0.0, 0.0, 1.0, 0.0]), ..from_above },
            Through { kept_copy: Some([0.0; 4]), ..from_above },
        ] {
            assert_eq!(not.medium(), None, "{not:?}");
        }
    }

    #[test]
    fn water_that_fades_by_depth_lies_behind_its_drawn_face() {
        let fades = Through {
            behind: Some(Behind::default()),
            fades: Some(([0.05, 0.06, 0.05], 0.9)),
            ..Through::default()
        };
        let medium = Medium { inward: [0.0; 3], color: [0.05, 0.06, 0.05], half: 0.9 };
        assert_eq!(fades.medium(), Some(medium));
        // (what the mirrored picture says comes first; nothing without what is behind, nor without a depth)
        let mirrored = Through {
            face: Some([0.0, 0.0, 1.0, 0.0]),
            kept_copy: Some([0.0, 0.0, -2.0, 0.0]),
            ..fades
        };
        let fog = Fog { color: [0.1, 0.2, 0.3], mode: 3, start: 0.0, end: 400.0, ..Fog::default() };
        let under = Medium { inward: [0.0, 0.0, -1.0], color: fog.color, half: 200.0 };
        assert_eq!(Through { fog_copy: Some(fog), ..mirrored }.medium(), Some(under));
        assert_eq!(Through { behind: None, ..fades }.medium(), None);
        assert_eq!(Through { fades: Some(([0.1; 3], 0.0)), ..fades }.medium(), None);
    }
}
