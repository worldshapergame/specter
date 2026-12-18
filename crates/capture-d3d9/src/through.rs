//! What the way the game draws says of light that goes through a surface, for [`specter_render::Through`]: whether it
//! shows a copy of the picture behind it, bent or blurred; a picture drawn with a mirrored camera beside it; planes it
//! cut those pictures with; a strip read by how it faces the eye; Direct3D 9's own fog. Nothing is by which game it is.

use crate::catch::Textures;
use crate::mean::{self, Means};
use crate::shader::{Code, Meaning, Reading};
use specter_core::scene::Camera;
use specter_render::{Behind, Fog, Ramp, Through};

/// Direct3D 9's render states for its own fog and for planes that cut what is drawn, by number.
const FOG_ON: usize = 28;
const FOG_COLOR: usize = 34;
const FOG_TABLE: usize = 35;
const FOG_START: usize = 36;
const FOG_END: usize = 37;
const FOG_DENSITY: usize = 38;
const FOG_VERTEX: usize = 140;
const CLIP_PLANES_ON: usize = 152;

/// How many planes Direct3D 9 cuts with at most.
pub const CLIP_PLANES: usize = 6;

type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}

/// A plane with its normal one long; `None` where it has none.
fn even(plane: [f32; 4]) -> Option<[f32; 4]> {
    let size = length([plane[0], plane[1], plane[2]]);
    (size.is_finite() && size > 1e-12).then(|| plane.map(|v| v / size))
}

/// The fog of Direct3D 9's own that is on now. Pixel shaders of model 3 do their own, and fog a vertex shader works out
/// is not followed here: both `None`.
// must be made universal: fog that shaders work out (constants, `oFog`) is not read yet
pub fn fog(states: &[u32; 256], pixel_model: Option<u32>) -> Option<Fog> {
    if states[FOG_ON] == 0 || pixel_model.is_some_and(|model| model >= 3) {
        return None;
    }
    // (by the pixel where the game asks for it so, else by the vertex)
    let mode = if states[FOG_TABLE] != 0 { states[FOG_TABLE] } else { states[FOG_VERTEX] };
    if !(1..=3).contains(&mode) {
        return None;
    }
    let color = states[FOG_COLOR];
    let part = |at: u32| mean::light((color >> at & 255) as f32 / 255.0);
    let number = |at: usize| f32::from_bits(states[at]);
    Some(Fog {
        color: [part(16), part(8), part(0)],
        start: number(FOG_START),
        end: number(FOG_END),
        density: number(FOG_DENSITY),
        mode: mode as u8,
    })
}

/// The planes in the world that cut what is drawn now, where `matrix` takes the world to the picture. Planes the game
/// gives are where the picture is when a vertex shader draws (`by_shader`), else in the world already.
pub fn clip_planes(
    states: &[u32; 256],
    planes: &[[f32; 4]; CLIP_PLANES],
    matrix: &[[f32; 4]; 4],
    by_shader: bool,
) -> impl Iterator<Item = [f32; 4]> {
    let on = states[CLIP_PLANES_ON];
    let planes = *planes;
    let matrix = *matrix;
    (0..CLIP_PLANES).filter(move |at| on >> at & 1 != 0).filter_map(move |at| {
        let plane = planes[at];
        if !by_shader {
            return even(plane);
        }
        // A plane where the picture is, `plane · m p`, is one in the world: `(plane m) · p`
        even(std::array::from_fn(|i| (0..4).map(|row| plane[row] * matrix[row][i]).sum()))
    })
}

/// The near plane in the world, where the matrix tilts it away from the camera's own, as games do to cut what is
/// drawn into a picture of a mirror or of what is under water without a plane of Direct3D's.
// must be made universal: depth turned around (1 near, 0 far) is not told apart yet
pub fn tilted_near(matrix: &[[f32; 4]; 4]) -> Option<[f32; 4]> {
    let axis = |row: usize| [matrix[row][0], matrix[row][1], matrix[row][2]];
    let (z, w) = (axis(2), axis(3));
    let (z_length, w_length) = (length(z), length(w));
    if !(z_length > 1e-12 && w_length > 1e-12) {
        return None;
    }
    let same_way = (dot(z, w) / (z_length * w_length)).abs();
    (same_way < 0.9999).then(|| even(matrix[2])).flatten()
}

/// How the game drew into one of its pictures in this frame, as far as light through a surface goes.
#[derive(Debug, Default, Clone)]
pub struct Painting {
    /// The planes in the world its draws were cut by, each with how many draws were.
    planes: Vec<([f32; 4], u32)>,
    /// Its fog, with how many draws had it.
    fogs: Vec<(Fog, u32)>,
    /// How many of its draws hid what was behind them and kept how far they are: the world, not light or smoke.
    pub solid: u32,
}

/// Planes this close in all four numbers count as one.
const SAME_PLANE: f32 = 1e-3;

/// One more of what `same` finds among `counted`, or a new one where it finds none and there is room.
fn count<T>(counted: &mut Vec<(T, u32)>, same: impl Fn(&(T, u32)) -> bool, new: T) {
    match counted.iter().position(same) {
        Some(at) => counted[at].1 += 1,
        None if counted.len() < 16 => counted.push((new, 1)),
        None => {}
    }
}

impl Painting {
    /// A draw into it, cut by these planes and with this fog.
    pub fn drawn(&mut self, planes: impl Iterator<Item = [f32; 4]>, fog: Option<Fog>, solid: bool) {
        self.solid += u32::from(solid);
        for plane in planes {
            let scale = 1.0 + plane[3].abs();
            let near = |(kept, _): &([f32; 4], u32)| {
                (0..3).all(|i| (kept[i] - plane[i]).abs() < SAME_PLANE)
                    && (kept[3] - plane[3]).abs() < SAME_PLANE * scale
            };
            count(&mut self.planes, near, plane);
        }
        if let Some(fog) = fog {
            count(&mut self.fogs, |(kept, _)| *kept == fog, fog);
        }
    }

    /// The plane most of its draws were cut by.
    pub fn kept(&self) -> Option<[f32; 4]> {
        self.planes.iter().max_by_key(|(_, count)| *count).map(|(plane, _)| *plane)
    }

    /// The fog most of its draws had.
    pub fn fog(&self) -> Option<Fog> {
        self.fogs.iter().max_by_key(|(_, count)| *count).map(|(fog, _)| *fog)
    }
}

/// Whether two cameras are the same, however near and far they draw.
pub fn same_camera(a: &Camera, b: &Camera) -> bool {
    let apart = std::array::from_fn(|i| a.position[i] - b.position[i]);
    let scale = 1.0 + length(a.position);
    length(apart) <= 1e-4 * scale && dot(a.forward, b.forward) > 0.9999 && dot(a.up, b.up) > 0.9999
}

/// The plane a mirror stands in, between a camera and the one that sees what it sees in the mirror; its normal towards
/// the camera.
pub fn face(eye: &Camera, mirrored: &Camera) -> Option<[f32; 4]> {
    let normal: V3 = std::array::from_fn(|i| eye.position[i] - mirrored.position[i]);
    let middle: V3 = std::array::from_fn(|i| (eye.position[i] + mirrored.position[i]) / 2.0);
    even([normal[0], normal[1], normal[2], 0.0])
        .map(|[x, y, z, _]| [x, y, z, -dot([x, y, z], middle)])
}

/// Of a vertex shader: the values it gives that are a constant less something made of the vertex, with that constant
/// ([`Code::apart_outputs`]), and its constants as they are now.
pub type Vertex<'a> = (&'a [(Meaning, u16)], &'a [[f32; 4]]);

/// What the way a surface is drawn now says of light through it: `code` and its `readings` are its pixel shader's,
/// `constants` the pixel shader's as they are now, `camera` the one it is drawn with; `behind_of` is [`behind`] of them
/// for the copies of the picture it reads (which may be kept from before for the same). The fog of the air is not told
/// here.
#[allow(clippy::too_many_arguments)]
pub fn through(
    code: &Code,
    readings: &[Reading],
    constants: &[[f32; 4]],
    vertex: Vertex<'_>,
    camera: &Camera,
    textures: &Textures,
    means: &mut Means,
    behind_of: &mut dyn FnMut(&[Copied]) -> Option<Behind>,
) -> Through {
    let mut found = Through::default();
    if readings.is_empty() {
        return found;
    }
    let bound = |sampler: usize| textures.bound.get(sampler).copied().filter(|at| *at != 0);
    // Copies of the picture behind: made of this frame's picture, or the world drawn with this very camera
    let mut copies: Vec<Copied> = Vec::new();
    let mut drawn = None;
    // (of flat textures only: what is all around, or deep, is no picture of the screen and no strip)
    let flat = |reading: &&Reading| code.textures().contains(&reading.sampler);
    for reading in readings.iter().filter(flat).filter(|reading| reading.on_screen) {
        let sampler = reading.sampler;
        let Some(texture) = bound(sampler) else { continue };
        if copies.iter().any(|(at, _)| *at == sampler) {
            continue;
        }
        let copied = textures.copied >> (sampler & 31) & 1 != 0;
        let by_eye = !copied && textures.drawn_by(texture, camera);
        // SAFETY: bound now, for the draw the game asks for now: live.
        if (copied || by_eye)
            && let Some(size) = unsafe { mean::size(texture) }
        {
            copies.push((sampler, size));
            if by_eye {
                drawn.get_or_insert(texture);
            }
        }
    }
    found.behind = behind_of(&copies);
    let painting = |texture: Option<usize>| texture.and_then(|texture| textures.painting(texture));
    if found.behind.is_some() {
        found.kept_copy = painting(drawn).and_then(Painting::kept);
        found.fog_copy = painting(drawn).and_then(Painting::fog);
    }
    let mut shown = code.textures().iter().filter_map(|at| bound(*at));
    if let Some((texture, other)) =
        shown.find_map(|at| textures.mirrored(at, camera).map(|other| (at, other)))
    {
        found.kept_mirrored = painting(Some(texture)).and_then(Painting::kept);
        if found.behind.is_some() {
            found.face = face(camera, &other);
        }
    }
    // A strip read by how the surface faces the eye, whose colours show
    let ramp = readings
        .iter()
        .filter(flat)
        .filter(|reading| reading.facing && !reading.on_screen)
        .find_map(|reading| {
            let texture = bound(reading.sampler)?;
            // SAFETY: as above.
            let strip = unsafe { mean::size(texture) }.is_some_and(mean::is_strip);
            (strip && code.shows(reading.sampler, false)).then_some((texture, reading))
        });
    if let Some((texture, reading)) = ramp {
        // The way to the eye: a constant at the camera's place, less where the surface is
        let at_eye = |constant: Option<&[f32; 4]>| {
            constant.is_some_and(|[x, y, z, _]| {
                let apart = std::array::from_fn(|i| [x, y, z][i] - camera.position[i]);
                length(apart) <= 0.01 + 1e-3 * length(camera.position)
            })
        };
        let (ways, vertex_constants) = vertex;
        let in_pixel = reading.apart.is_some_and(|at| at_eye(constants.get(usize::from(at))));
        let from_vertex = code.meanings(reading.inputs).into_iter().any(|meaning| {
            let mut ways = ways.iter().filter(|(made, _)| *made == meaning);
            ways.any(|(_, at)| at_eye(vertex_constants.get(usize::from(*at))))
        });
        // SAFETY: as above.
        let colors = unsafe { means.strip(texture) };
        found.ramp = Some(Ramp { colors, eye: in_pixel || from_vertex });
    }
    found
}

/// A sampler a surface reads a copy of the picture behind it from, with how large that copy is.
pub type Copied = (usize, (u32, u32));

/// How a surface whose pixel shader reads so shows what is behind it, where it reads a copy from one of `copies` at
/// its own place in the picture, and shows the copy's colours. `constants`: the pixel shader's, as they are now.
pub fn behind(
    code: &Code,
    readings: &[Reading],
    constants: &[[f32; 4]],
    copies: &[Copied],
) -> Option<Behind> {
    let copy_of =
        |sampler: usize| copies.iter().find(|(at, _)| *at == sampler).map(|(_, size)| *size);
    let copy_bits = copies.iter().fold(0_u32, |bits, (at, _)| bits | 1 << (at & 31));
    let reads = |reading: &Reading| {
        reading.on_screen
            && copy_of(reading.sampler).is_some()
            && code.shows(reading.sampler, false)
    };
    let behind: Vec<usize> = (0..readings.len()).filter(|at| reads(&readings[*at])).collect();
    if behind.is_empty() {
        return None;
    }
    let movers = behind.iter().fold(0, |bits, at| bits | readings[*at].moved_by) & !copy_bits;
    // Where each is read with what moves them halfway, at none and at the most
    let between = [0.5, 0.5, 0.5, 1.0];
    let pixel = [64.0, 64.0];
    let places = |by: f32| {
        let texel =
            |sampler: usize| if movers >> (sampler & 31) & 1 != 0 { [by; 4] } else { [0.5; 4] };
        code.places(constants, between, pixel, texel)
            .filter(|places| places.len() == readings.len())
    };
    let middle = places(0.5);
    let bend = match (movers != 0, &middle, places(0.0), places(1.0)) {
        (false, ..) => None,
        (true, Some(middle), Some(low), Some(high)) => {
            let moved = |at: usize, by: &[[f32; 2]]| {
                (0..2).map(|i| (by[at][i] - middle[at][i]).abs()).fold(0.0, f32::max)
            };
            let most =
                behind.iter().map(|at| moved(*at, &low).max(moved(*at, &high))).fold(0.0, f32::max);
            most.is_finite().then_some(most)
        }
        _ => None,
    };
    // The most a copy is read at once at places moved alike, and how far apart those places are
    let mut alike: Vec<((usize, u32), Vec<usize>)> = Vec::new();
    for at in &behind {
        let key = (readings[*at].sampler, readings[*at].moved_by);
        match alike.iter_mut().find(|(other, _)| *other == key) {
            Some((_, of)) => of.push(*at),
            None => alike.push((key, vec![*at])),
        }
    }
    let (mut taps, mut spread) = (0_u8, 0.0_f32);
    for ((sampler, _), of) in &alike {
        let Some((width, height)) = copy_of(*sampler) else { continue };
        if of.len() <= usize::from(taps) {
            continue;
        }
        taps = of.len().min(255) as u8;
        spread = 0.0;
        if let Some(middle) = &middle {
            for (i, a) in of.iter().enumerate() {
                for b in &of[i + 1..] {
                    // (in shares of the width: down, as many as across)
                    let x = middle[*a][0] - middle[*b][0];
                    let y = (middle[*a][1] - middle[*b][1]) * height as f32 / width.max(1) as f32;
                    spread = spread.max((x * x + y * y).sqrt());
                }
            }
        }
    }
    Some(Behind {
        bent: movers != 0,
        bend,
        taps,
        spread: if spread.is_finite() { spread } else { 0.0 },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use specter_core::view;

    #[test]
    fn a_plane_given_where_the_picture_is_comes_to_the_world() {
        // A camera at the start looking along x; the plane `z' >= 0.25 w'` where the picture is
        let eye = Camera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            right: [0.0, -1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            tangent: [1.0, 1.0],
        };
        let matrix = view::matrix(&eye, 1.0, 100.0);
        let mut states = [0_u32; 256];
        states[CLIP_PLANES_ON] = 0b10;
        let mut planes = [[0.0; 4]; CLIP_PLANES];
        planes[1] = [0.0, 1.0, 0.0, -0.25];
        let found: Vec<_> = clip_planes(&states, &planes, &matrix, true).collect();
        assert_eq!(found.len(), 1);
        // y' = z in the world, w' = x: kept where z >= x / 4
        let expected = even([-0.25, 0.0, 1.0, 0.0]).expect("a plane");
        assert!(found[0].iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-5), "{found:?}");
        // (given in the world already where nothing is drawn by a shader; off where the game turned it off)
        assert_eq!(
            clip_planes(&states, &planes, &matrix, false).next(),
            Some([0.0, 1.0, 0.0, -0.25])
        );
        states[CLIP_PLANES_ON] = 0b01;
        assert_eq!(clip_planes(&states, &planes, &matrix, true).count(), 0);
        // A camera's own near plane is no tilted one; one put in its place is
        assert_eq!(tilted_near(&matrix), None);
        let mut tilted = matrix;
        tilted[2] = [0.0, 0.0, 1.0, -2.0];
        assert_eq!(tilted_near(&tilted), Some([0.0, 0.0, 1.0, -2.0]));
    }

    #[test]
    fn a_mirror_stands_halfway_between_the_camera_and_its_mirrored_one() {
        let eye = Camera {
            position: [3.0, 4.0, 10.0],
            forward: [0.0, 0.6, -0.8],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 0.8, 0.6],
            tangent: [1.0, 0.75],
        };
        // Water at z = 2: the mirrored camera under it, looking up
        let under = Camera {
            position: [3.0, 4.0, -6.0],
            forward: [0.0, 0.6, 0.8],
            up: [0.0, -0.8, 0.6],
            ..eye
        };
        assert!(view::mirrored(&eye, &under));
        assert_eq!(face(&eye, &under), Some([0.0, 0.0, 1.0, -2.0]));
        assert!(same_camera(&eye, &Camera { tangent: [2.0, 1.5], ..eye }));
        assert!(!same_camera(&eye, &under));
    }

    #[test]
    fn fog_of_its_own_is_read_where_the_shaders_leave_it_to_direct3d() {
        let mut states = [0_u32; 256];
        states[FOG_ON] = 1;
        states[FOG_COLOR] = 0x00ff_8000;
        states[FOG_VERTEX] = 3;
        states[FOG_START] = 10.0_f32.to_bits();
        states[FOG_END] = 500.0_f32.to_bits();
        let found = fog(&states, Some(2)).expect("fog");
        assert_eq!((found.mode, found.start, found.end), (3, 10.0, 500.0));
        assert_eq!(found.color, [1.0, mean::light(128.0 / 255.0), 0.0]);
        // (the one by the pixel goes first)
        states[FOG_TABLE] = 1;
        assert_eq!(fog(&states, None).map(|fog| fog.mode), Some(1));
        assert_eq!(fog(&states, Some(3)), None);
        states[FOG_ON] = 0;
        assert_eq!(fog(&states, None), None);
    }

    #[test]
    fn what_most_draws_were_cut_by_is_what_was_kept() {
        let mut painting = Painting::default();
        let water = [0.0, 0.0, 1.0, -2.0];
        painting.drawn([water].into_iter(), None, true);
        painting.drawn([[0.0, 0.0, 1.0, -2.0000005]].into_iter(), None, false);
        painting.drawn([[1.0, 0.0, 0.0, 0.0]].into_iter(), None, true);
        painting.drawn(std::iter::empty(), None, false);
        assert_eq!(painting.kept(), Some(water));
        assert_eq!((painting.fog(), painting.solid), (None, 2));
        assert_eq!(Painting::default().kept(), None);
    }
}
