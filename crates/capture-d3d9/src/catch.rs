//! Takes from the game's draws what is not in the still scene: whatever moves, and whatever nobody knew of.

use crate::com::{ADD_REF, Com, Unary};
use crate::shader::{Alpha, Code, Look, Matrices, Meaning, Paint, Share, layer, look};
use crate::{dxvk, trace};
use specter_core::game::{Constants, Drawing};
use specter_core::known::{Corner, Known};
use specter_core::scene::{Blend, Camera, Gloss, Layer, Transform};
use specter_core::view;
use specter_render::{Captured, Drawn, FOLDED, Finish, Shape, Shown};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::ops::Range;

/// Direct3D 9's render states, by number.
mod state {
    pub const Z_TEST: usize = 7;
    pub const Z_WRITE: usize = 14;
    pub const ALPHA_TEST: usize = 15;
    pub const SOURCE_BLEND: usize = 19;
    pub const TARGET_BLEND: usize = 20;
    pub const CULL: usize = 22;
    pub const Z_FUNCTION: usize = 23;
    pub const ALPHA_LEAST: usize = 24;
    pub const ALPHA_FUNCTION: usize = 25;
    pub const ALPHA_BLEND: usize = 27;
    pub const COLOR_WRITE: usize = 168;
    pub const SLOPE_BIAS: usize = 175;
    pub const CURVE_WRITE: usize = 194;
    pub const BIAS: usize = 195;
}

/// One of the game's draws, by the numbers it was asked for with.
#[derive(Debug, Clone, Copy)]
pub struct Call {
    /// `D3DPRIMITIVETYPE`.
    pub kind: u32,
    pub count: u32,
    pub base: i32,
    /// The lowest index, or the first vertex where there are none.
    pub lowest: u32,
    /// How many vertices the indices may name; 0: there are no indices.
    pub vertices: u32,
    pub first_index: u32,
}

impl Call {
    fn shape(&self) -> Option<(Shape, u32)> {
        match self.kind {
            4 => Some((Shape::List, self.count * 3)),
            5 => Some((Shape::Strip, self.count + 2)),
            6 => Some((Shape::Fan, self.count + 2)),
            _ => None,
        }
    }

    /// Makes the draw, past everything that watches the game's.
    ///
    /// # Safety
    /// This is the thread and the moment of the game's own call for it.
    pub unsafe fn make(&self, device: Com) {
        type Plain = unsafe extern "system" fn(*mut c_void, u32, u32, u32) -> i32;
        type Indexed = unsafe extern "system" fn(*mut c_void, u32, i32, u32, u32, u32, u32) -> i32;
        let Call { kind, count, base, lowest, vertices, first_index } = *self;
        // SAFETY: by the caller's word, with the numbers the game gave.
        unsafe {
            if vertices == 0 {
                device.function::<Plain>(81)(device.0, kind, lowest, count);
            } else {
                let draw = device.function::<Indexed>(82);
                draw(device.0, kind, base, lowest, vertices, first_index, count);
            }
        }
    }
}

/// `SpecterCapture` in patches/dxvk.
#[repr(C)]
struct Wanted {
    first_vertex: u32,
    vertices: u32,
    base: i32,
    first_index: u32,
    indices: u32,
    linear: u32,
    place: u32,
    paint: u32,
    paint_alpha: u32,
    textures: [*mut c_void; 2],
}

/// What Specter knows of a draw that DXVK captured.
#[derive(Debug, Clone, Copy)]
pub struct Caught {
    camera: usize,
    /// It is drawn in front of everything, as what the player holds.
    in_front: bool,
    /// It is drawn behind everything, as a sky is.
    behind: bool,
    shape: Shape,
    blend: Blend,
    finish: Finish,
    clockwise: Option<bool>,
    on_top: bool,
    /// As in [`Drawn`].
    glare: bool,
    drawing: Drawing,
    /// As in [`Drawn`].
    names: [u64; 2],
    place: [f32; 3],
}

/// What DXVK captured, as the renderer takes it.
pub struct Seen {
    pub drawn: Vec<Drawn>,
    /// What stays, if that is not the same as before.
    pub lasting: Option<Vec<Drawn>>,
    pub sky: Option<Shown>,
}

impl Seen {
    pub fn nothing() -> Self {
        Seen { drawn: Vec::new(), lasting: Some(Vec::new()), sky: None }
    }
}

/// All that was caught for one picture, in the order DXVK has it.
#[derive(Default)]
pub struct Haul {
    /// Each with whether what it saw was given as the eye sees it already.
    cameras: Vec<(Camera, bool)>,
    caught: Vec<Caught>,
    /// One more texture comes after them all: the sky.
    sky: bool,
    folded_normals: bool,
    /// What stays was drawn anew.
    renewed: bool,
}

impl Haul {
    pub fn len(&self) -> usize {
        self.caught.len()
    }

    /// Puts what DXVK captured together with what was known of it. `None`: they do not belong together.
    pub fn drawn(&self, world: &Camera, captured: &[Captured]) -> Option<Seen> {
        // The surroundings have a camera of their own, somewhere else
        let same = |camera: &Camera| {
            camera.position.iter().zip(world.position).all(|(a, b)| (a - b).abs() < 0.5)
        };
        (captured.len() == self.caught.len() + usize::from(self.sky)).then(|| {
            let (mut now, mut lasting) = (Vec::new(), Vec::new());
            let mut last = *world;
            // What is in the eye's own space is seen from wherever the eye was just before
            let cameras: Vec<Camera> = self
                .cameras
                .iter()
                .map(|(camera, in_eye)| {
                    if !in_eye {
                        last = *camera;
                    }
                    last
                })
                .collect();
            for (caught, captured) in self.caught.iter().zip(captured) {
                const FOUR_BYTES: u32 = 5;
                let camera = cameras[caught.camera];
                let mut captured = *captured;
                if self.folded_normals && captured.normal_type == FOUR_BYTES {
                    captured.normal_type = FOLDED;
                }
                let drawn = Drawn {
                    captured,
                    names: caught.names,
                    place: caught.place,
                    camera,
                    layer: match caught {
                        Caught { drawing: Drawing::Own, .. } => Layer::Own,
                        Caught { in_front: true, .. } => Layer::Held,
                        Caught { behind: true, .. } => Layer::Far,
                        _ if same(&camera) => Layer::World,
                        _ => Layer::Far,
                    },
                    shape: caught.shape,
                    blend: caught.blend,
                    finish: caught.finish,
                    clockwise: caught.clockwise,
                    on_top: caught.on_top,
                    glare: caught.glare,
                };
                match caught.drawing {
                    Drawing::Lasting => lasting.push(drawn),
                    _ => now.push(drawn),
                }
            }
            let sky = captured.last().filter(|_| self.sky);
            Seen {
                drawn: now,
                lasting: self.renewed.then_some(lasting),
                sky: sky.map(|sky| (sky.textures[0], sky.layouts[0])),
            }
        })
    }
}

/// A camera, and the matrix it was made from.
type View = ([[f32; 4]; 4], Camera);

/// The textures of the game's, as far as they say what a draw shows.
#[derive(Default)]
pub struct Textures {
    /// By number, as the game's shaders have them.
    pub bound: [usize; 16],
    /// What lies beyond the edges of each, across and down: `D3DTEXTUREADDRESS`.
    pub addresses: [[u32; 2]; 16],
    /// Those the game has drawn into.
    pub painted: HashSet<usize>,
    /// The cameras it has drawn the world into them with, in this frame.
    views: HashMap<usize, Vec<View>>,
}

impl Textures {
    /// The game draws into one of them, with this matrix.
    pub fn seen(&mut self, texture: usize, matrix: &[[f32; 4]; 4]) {
        if matrix[3][..3] == [0.0; 3] {
            return;
        }
        let views = self.views.entry(texture).or_default();
        if views.last().is_none_or(|(last, _)| last != matrix)
            && let Some(camera) = view::camera(matrix)
        {
            views.push((*matrix, camera));
        }
    }

    /// A new frame begins.
    pub fn next(&mut self) {
        self.views.clear();
    }

    /// Whether a texture holds what `camera` sees in a mirror.
    fn mirror(&self, texture: usize, camera: &Camera) -> bool {
        let views = self.views.get(&texture).map_or(&[][..], |views| views);
        views.iter().any(|(_, other)| view::mirrored(camera, other))
    }
}

/// How many constants a vertex shader of Direct3D 9 has, and a pixel shader.
const CONSTANTS: usize = 256;
const PIXEL_CONSTANTS: usize = 224;

/// The place on a texture is the first of its kind, and so is the colour: what `D3DDECLUSAGE` calls them.
const PLACE: Meaning = (5, 0);
const PAINT: Meaning = (10, 0);

/// FNV-1a, over whole numbers.
fn hash(numbers: impl IntoIterator<Item = u64>) -> u64 {
    let start = 0xcbf2_9ce4_8422_2325;
    numbers.into_iter().fold(start, |hash, v| (hash ^ v).wrapping_mul(0x100_0000_01b3))
}

fn number((usage, index): Meaning) -> u32 {
    u32::from(usage) << 8 | u32::from(index)
}

/// One of the game's shaders.
struct Shader {
    code: Code,
    /// Which of a vertex shader's outputs are the colours of its vertices.
    paints: Vec<Paint>,
    /// And where its matrices are.
    matrices: Option<Matrices>,
}

/// What another pass over a draw has in common with it: vertices, indices, camera, the rest of the call, and its place.
type Same = (usize, usize, usize, [u32; 5], [u32; 12]);

/// What two shaders make of a surface, and of a second texture over the first, where there is one.
type Looks = (Option<Look>, Option<Look>);

/// What the game has set on its device, as far as it says what a draw is.
pub struct Catcher {
    device: Com,
    /// What is known of the game's constants, if anything.
    game: Option<Constants>,
    constants: Box<[[f32; 4]; CONSTANTS]>,
    pixel_constants: Box<[[f32; 4]; PIXEL_CONSTANTS]>,
    /// By their addresses, as are the two bound now.
    shaders: HashMap<usize, Shader>,
    vertex_shader: usize,
    pixel_shader: usize,
    /// What the two make of a texture, with the constants the second one reads as they are now.
    looks: HashMap<(usize, usize, u64), Looks>,
    /// Whether a shader's colours are made of those of the texture at a stage.
    shown: HashMap<(usize, usize), bool>,
    /// The first of the four constants that take the world to the picture.
    picture_at: usize,
    /// And of the three that take a model to the world.
    model_at: Option<usize>,
    states: [u32; 256],
    /// The first stream of vertices: buffer, offset, stride.
    vertices: (usize, u32, u32),
    indices: usize,
    haul: Haul,
    /// The matrix the last camera was made from.
    matrix: [[f32; 4]; 4],
    /// What was drawn for this picture, to know another pass over it.
    seen: HashMap<Same, Range<usize>>,
    /// The textures of what stays, each with a reference: the game may let go of them while they are shown.
    lasting: Vec<Com>,
    /// Those of what stayed before, and for how many frames more the card may be using them.
    leaving: Vec<(u32, Vec<Com>)>,
    /// What the renderer still shows of what stays is of no use any more.
    stale: bool,
}
/// The place everything has that is not moved.
const UNMOVED: Transform = specter_core::scene::IN_PLACE;

impl Catcher {
    pub fn new(device: Com, game: Option<Constants>) -> Self {
        let mut catcher = Catcher {
            device,
            constants: Box::new([[0.0; 4]; CONSTANTS]),
            pixel_constants: Box::new([[0.0; 4]; PIXEL_CONSTANTS]),
            shaders: HashMap::new(),
            vertex_shader: 0,
            pixel_shader: 0,
            looks: HashMap::new(),
            shown: HashMap::new(),
            picture_at: game.map_or(0, |game| game.picture),
            model_at: game.map(|game| game.model),
            game,
            states: [0; 256],
            vertices: (0, 0, 0),
            indices: 0,
            haul: Haul::default(),
            matrix: [[0.0; 4]; 4],
            seen: HashMap::new(),
            lasting: Vec::new(),
            leaving: Vec::new(),
            stale: false,
        };
        catcher.reset();
        catcher
    }

    /// The device is as new.
    pub fn reset(&mut self) {
        self.states = [0; 256];
        for (at, value) in [
            (state::Z_TEST, 1),
            (state::Z_WRITE, 1),
            (state::SOURCE_BLEND, 2),
            (state::TARGET_BLEND, 1),
            (state::CULL, 3),
            (state::Z_FUNCTION, 4),
            (state::ALPHA_FUNCTION, 8),
            (state::COLOR_WRITE, 15),
        ] {
            self.states[at] = value;
        }
        self.vertices = (0, 0, 0);
        self.indices = 0;
        (self.vertex_shader, self.pixel_shader) = (0, 0);
        self.forget();
    }

    /// # Safety
    /// `values` is the address of `count` times four numbers.
    pub unsafe fn constants(&mut self, first: u32, values: *const [f32; 4], count: u32) {
        let first = (first as usize).min(CONSTANTS);
        let count = (count as usize).min(CONSTANTS - first);
        // SAFETY: no more than the caller says there are.
        let values = unsafe { std::slice::from_raw_parts(values, count) };
        self.constants[first..first + count].copy_from_slice(values);
    }

    /// # Safety
    /// `values` is the address of `count` times four numbers.
    pub unsafe fn pixel_constants(&mut self, first: u32, values: *const [f32; 4], count: u32) {
        let first = (first as usize).min(PIXEL_CONSTANTS);
        let count = (count as usize).min(PIXEL_CONSTANTS - first);
        // SAFETY: no more than the caller says there are.
        let values = unsafe { std::slice::from_raw_parts(values, count) };
        self.pixel_constants[first..first + count].copy_from_slice(values);
        // These say nothing of the things drawn
        for (number, part) in self.game.map_or(&[][..], |game| game.levels) {
            self.pixel_constants[*number][*part] = 1.0;
        }
    }

    /// # Safety
    /// `code` is the address of a whole shader.
    pub unsafe fn made_shader(&mut self, shader: usize, code: *const u32) {
        const END: u32 = 0xffff;
        const COMMENT: u32 = 0xfffe;
        const MOST: usize = 1 << 18;
        // An address may be given out again
        self.looks.retain(|(vertex, pixel, _), _| *vertex != shader && *pixel != shader);
        self.shown.retain(|(pixel, _), _| *pixel != shader);
        let mut length = 1;
        // SAFETY: a shader goes on until its end mark; a comment, which may hold anything, says how long it is.
        let tokens = unsafe {
            while length < MOST && *code.add(length) != END {
                let token = *code.add(length);
                let skipped = if token & 0xffff == COMMENT { token >> 16 & 0x7fff } else { 0 };
                length += 1 + skipped as usize;
            }
            std::slice::from_raw_parts(code, length + 1)
        };
        match Code::read(tokens) {
            Some(code) => {
                let (paints, matrices) = (code.paints(), code.matrices());
                self.shaders.insert(shader, Shader { code, paints, matrices });
            }
            None => drop(self.shaders.remove(&shader)),
        }
    }

    pub fn vertex_shader(&mut self, shader: usize) {
        self.vertex_shader = shader;
        if self.game.is_none()
            && let Some(shader) = self.shaders.get(&shader)
            && let Some(matrices) = shader.matrices
        {
            self.model_at = matrices.model;
            if matrices.from_world {
                self.picture_at = matrices.picture;
            }
        }
    }

    pub fn pixel_shader(&mut self, shader: usize) {
        self.pixel_shader = shader;
    }

    pub fn state(&mut self, state: u32, value: u32) {
        if let Some(kept) = self.states.get_mut(state as usize) {
            *kept = value;
        }
    }

    pub fn stream(&mut self, number: u32, buffer: *mut c_void, offset: u32, stride: u32) {
        if number == 0 {
            self.vertices = (buffer as usize, offset, stride);
        }
    }

    pub fn indices(&mut self, buffer: *mut c_void) {
        self.indices = buffer as usize;
    }

    /// Whether what is drawn now has colours.
    pub fn colors(&self) -> bool {
        self.states[state::COLOR_WRITE] & 7 != 0
    }

    /// Whether what is drawn now has its colours from the texture at `stage`.
    pub fn shows(&mut self, stage: usize) -> bool {
        let Some(pixel) = self.shaders.get(&self.pixel_shader) else { return true };
        let shown = self.shown.entry((self.pixel_shader, stage));
        *shown.or_insert_with(|| pixel.code.shows(stage, true))
    }

    /// The matrix that takes the world to the picture.
    pub fn matrix(&self) -> [[f32; 4]; 4] {
        std::array::from_fn(|row| {
            self.constants.get(self.picture_at + row).copied().unwrap_or_default()
        })
    }

    pub fn vertex_constants(&self) -> &[[f32; 4]] {
        &self.constants[..]
    }

    /// Whether what is drawn now has everything else drawn over it, as a sky has.
    pub fn behind(&self) -> bool {
        self.blend() == Blend::None && self.states[state::Z_WRITE] == 0
    }

    /// What the bound shaders make of a surface, if that can be told.
    fn look(&mut self) -> Looks {
        let Some(pixel) = self.shaders.get(&self.pixel_shader) else { return (None, None) };
        let rows = pixel.code.reads().iter().map(|at| self.pixel_constants.get(*at));
        let numbers = rows.flat_map(|row| row.copied().unwrap_or_default());
        let hash = hash(numbers.map(|number| number.to_bits().into()));
        let key = (self.vertex_shader, self.pixel_shader, hash);
        if let Some(look) = self.looks.get(&key) {
            return look.clone();
        }
        const MOST: usize = 1 << 14;
        if self.looks.len() >= MOST {
            self.looks.clear();
        }
        let paints = self.shaders.get(&self.vertex_shader).map_or(&[][..], |it| &it.paints);
        let constants = &self.pixel_constants[..];
        let found = look(&pixel.code, constants, paints);
        let over = found.as_ref().and_then(|under| layer(&pixel.code, constants, paints, under));
        let found = (found, over);
        self.looks.insert(key, found.clone());
        found
    }

    fn blend(&self) -> Blend {
        let states = &self.states;
        if states[state::ALPHA_BLEND] != 0 {
            // ZERO 1, ONE 2, SRCCOLOR 3, INVSRCCOLOR 4, SRCALPHA 5, INVSRCALPHA 6, DESTCOLOR 9
            match (states[state::SOURCE_BLEND], states[state::TARGET_BLEND]) {
                (2, 1) => {}
                (2, 6) => return Blend::Premultiplied,
                (5, 2) => return Blend::AddByAlpha,
                (_, 2 | 4) => return Blend::Add,
                // Once as light, or on the screen's curve, where doubling a value is more than doubling the light
                (9, 3) if states[state::CURVE_WRITE] != 0 => return Blend::Multiply(2.0),
                (9, 3) => return Blend::Multiply(2.0_f32.powf(2.2)),
                (9, 1) | (1, 3) => return Blend::Multiply(1.0),
                _ => return Blend::Alpha,
            }
        }
        // GREATER 5, GREATEREQUAL 7
        if states[state::ALPHA_TEST] != 0 && matches!(states[state::ALPHA_FUNCTION], 5 | 7) {
            return Blend::Cutout((states[state::ALPHA_LEAST] & 255).max(1) as f32 / 255.0);
        }
        Blend::None
    }

    /// Whether the draw is all part of the still scene.
    fn known(&self, known: &Known, place: &Transform, wanted: &Wanted) -> bool {
        type Sample =
            unsafe extern "system" fn(*mut c_void, *const Wanted, u32, *mut Corner) -> u32;
        const ENOUGH: usize = 4;
        if known.place(place) {
            return true;
        }
        if *place != UNMOVED {
            return false;
        }
        let Some(sample) = dxvk::function("specter_sample\0") else { return false };
        let mut corners = [Corner { position: [0.0; 3], uv: [0.0; 2] }; ENOUGH];
        // SAFETY: the device is live in its own calls, the function has this signature, and there is room for that many.
        let found = unsafe {
            let sample = std::mem::transmute::<*const c_void, Sample>(sample);
            sample(self.device.0, wanted, ENOUGH as u32, corners.as_mut_ptr())
        };
        found as usize == ENOUGH && corners.iter().all(|corner| known.corner(corner))
    }

    /// What stays is drawn anew from here on.
    pub fn renew(&mut self) {
        const FRAMES_ON_THEIR_WAY: u32 = 8;
        if !std::mem::replace(&mut self.haul.renewed, true) {
            self.leaving.push((FRAMES_ON_THEIR_WAY, std::mem::take(&mut self.lasting)));
        }
    }

    /// A frame is over.
    pub fn next(&mut self) {
        self.forget();
        self.leaving.retain_mut(|(frames, textures)| {
            *frames -= 1;
            if *frames == 0 {
                for texture in textures {
                    // SAFETY: each has a reference that was taken when it was caught.
                    unsafe { texture.release() };
                }
            }
            *frames > 0
        });
    }

    /// Lets go of the textures of what stays. The card must be done with every frame.
    pub fn release(&mut self) {
        let leaving = self.leaving.drain(..).flat_map(|(_, textures)| textures);
        for texture in leaving.chain(self.lasting.drain(..)) {
            // SAFETY: each has a reference that was taken when it was caught.
            unsafe { texture.release() };
        }
        self.stale = true;
    }

    /// How many textures are kept alive here: each of them keeps the device alive in turn.
    pub fn references(&self) -> u32 {
        let leaving = self.leaving.iter().flat_map(|(_, textures)| textures);
        leaving.chain(&self.lasting).map(|texture| texture.0).collect::<HashSet<_>>().len() as u32
    }

    /// The game draws `call` next, into its picture of the world: takes it along if it is something new. `in_front`
    /// is whether it is drawn before everything else. True if it was taken.
    pub fn catch(
        &mut self,
        call: &Call,
        known: Option<&Known>,
        textures: &Textures,
        in_front: bool,
        drawing: Drawing,
    ) -> Result<bool, String> {
        const MOST: usize = 4096;
        const MOST_VERTICES: u32 = 1 << 18;
        let Some((shape, corners)) = call.shape() else { return Ok(false) };
        let indexed = call.vertices > 0;
        let vertices = if indexed { call.vertices } else { corners };
        if self.haul.len() >= MOST || vertices > MOST_VERTICES {
            return Ok(false);
        }
        let writes_depth = self.states[state::Z_WRITE] != 0;
        let blend = self.blend();
        let on_top = self.states[state::BIAS] != 0
            || self.states[state::SLOPE_BIAS] != 0
            || (blend != Blend::None && !writes_depth);
        // What was left on the map comes along with all of the map, which is many times as much
        if drawing == Drawing::Lasting && !on_top {
            return Ok(false);
        }
        let mut wanted = Wanted {
            first_vertex: call.lowest,
            vertices,
            base: call.base,
            first_index: call.first_index,
            indices: if indexed { corners } else { 0 },
            linear: 1,
            place: number(PLACE),
            paint: u32::MAX,
            paint_alpha: u32::MAX,
            textures: [std::ptr::null_mut(); 2],
        };
        let place: Transform = match self.model_at {
            Some(at) => std::array::from_fn(|row| self.constants[(at + row) % CONSTANTS]),
            None => UNMOVED,
        };
        if known.is_some_and(|known| self.known(known, &place, &wanted)) {
            return Ok(false);
        }
        let (look, over) = self.look();
        let stage = look.as_ref().map_or(Some(0), |look| look.texture);
        let bound = |stage: Option<usize>| {
            stage.and_then(|at| textures.bound.get(at)).copied().unwrap_or(0)
        };
        let texture = bound(stage);
        wanted.textures[0] = texture as *mut c_void;
        wanted.place = number(look.as_ref().and_then(|look| look.place).unwrap_or(PLACE));
        let (paint, paint_alpha) = match &look {
            Some(look) => (look.paint, look.paint_alpha),
            None => {
                let paints = self.shaders.get(&self.vertex_shader).map_or(&[][..], |it| &it.paints);
                let first = paints.iter().find(|paint| paint.meaning == PAINT && paint.color);
                let first = first.map(|paint| paint.meaning);
                (first, first)
            }
        };
        wanted.paint = paint.map_or(u32::MAX, number);
        wanted.paint_alpha = paint_alpha.map_or(u32::MAX, number);
        // Shadows a game paints itself: the light here casts its own
        if textures.painted.contains(&texture) && matches!(blend, Blend::Multiply(_)) {
            return Ok(false);
        }
        let matrix = self.matrix();
        if self.matrix != matrix || self.haul.cameras.is_empty() {
            let Some(camera) = view::camera(&matrix) else { return Ok(false) };
            self.haul.cameras.push((camera, view::in_eye(&matrix)));
            self.matrix = matrix;
        }
        // Once more over the same triangles is the game's way of adding light
        let key = (
            self.vertices.0,
            self.indices,
            self.haul.cameras.len(),
            [self.vertices.1, call.base as u32, call.lowest, call.first_index, corners],
            std::array::from_fn(|i| place[i / 4][i % 4].to_bits()),
        );
        if let Some(before) = self.seen.get(&key) {
            // The player's own body after all, seen from outside
            if drawing == Drawing::Usual {
                let before = self.haul.caught.get_mut(before.clone()).into_iter().flatten();
                before.for_each(|caught| caught.drawing = drawing);
            }
            return Ok(false);
        }
        let first = self.haul.len();
        self.capture(&wanted)?;
        self.keep(texture, drawing);
        let clamped = |stage: Option<usize>| {
            const CLAMP: u32 = 3;
            const BORDER: u32 = 4;
            let addresses = stage.and_then(|at| textures.addresses.get(at));
            addresses.copied().unwrap_or_default().map(|address| matches!(address, CLAMP | BORDER))
        };
        let mut finish = self.finish(look.as_ref());
        finish.clamped = clamped(stage);
        let shines = look.as_ref().map_or(0.0, |look| look.mirrored);
        finish.gloss = match blend {
            Blend::None | Blend::Cutout(_) if finish.lit() => Gloss::solid(shines),
            Blend::Alpha | Blend::Premultiplied if shines > 0.0 => Gloss::GLASS,
            _ => Gloss::default(),
        };
        if let Some(shader) = self.shaders.get(&self.pixel_shader)
            && let Some((camera, _)) = self.haul.cameras.last()
        {
            let mut shown = shader.code.textures().iter().filter_map(|at| textures.bound.get(*at));
            finish.mirror = shown.any(|texture| textures.mirror(*texture, camera));
        }
        const ALWAYS: u32 = 8;
        let tested = self.states[state::Z_TEST] != 0 && self.states[state::Z_FUNCTION] != ALWAYS;
        let caught = Caught {
            camera: self.haul.cameras.len() - 1,
            in_front,
            behind: blend == Blend::None && !writes_depth,
            shape,
            blend,
            finish,
            clockwise: match self.states[state::CULL] {
                1 => None,
                2 => Some(false),
                _ => Some(true),
            },
            on_top,
            glare: !tested && matches!(blend, Blend::Add | Blend::AddByAlpha),
            drawing,
            names: self.names(call, corners, texture),
            place: std::array::from_fn(|row| place[row][3]),
        };
        trace::note(|| format!("as {blend:?}, {finish:?}, painted by {paint:?}, {paint_alpha:?}"));
        self.haul.caught.push(caught);
        if let Some(over) = over.filter(|over| bound(over.texture) != 0) {
            wanted.textures[0] = bound(over.texture) as *mut c_void;
            wanted.place = number(over.place.unwrap_or(PLACE));
            self.capture(&wanted)?;
            self.keep(bound(over.texture), drawing);
            let finish = Finish { clamped: clamped(over.texture), ..self.finish(Some(&over)) };
            let names = self.names(call, corners, bound(over.texture));
            let second = Caught { blend: Blend::Alpha, on_top: true, finish, names, ..caught };
            self.haul.caught.push(second);
        }
        self.seen.insert(key, first..self.haul.len());
        Ok(true)
    }

    /// What a draw is known by in the next frame. Vertices the game makes anew for each frame are somewhere else then, so
    /// there is a second name without their place.
    fn names(&self, call: &Call, corners: u32, texture: usize) -> [u64; 2] {
        let (buffer, offset, stride) = self.vertices;
        let what = [texture as u64, self.vertex_shader as u64, u64::from(corners)];
        let lies =
            [buffer as u64, self.indices as u64, u64::from(offset) << 32 | u64::from(stride)];
        let begins =
            [u64::from(call.base as u32) << 32 | u64::from(call.lowest), call.first_index.into()];
        let loose = hash(what);
        [hash(lies.into_iter().chain(begins).chain([loose])), loose]
    }

    /// Keeps a texture alive that is shown for longer than this frame.
    fn keep(&mut self, texture: usize, drawing: Drawing) {
        let kept = Com(texture as *mut c_void);
        if drawing == Drawing::Lasting
            && texture != 0
            && self.lasting.iter().all(|one| one.0 != kept.0)
        {
            // SAFETY: the game has it bound now, so it is live.
            unsafe { kept.function::<Unary<u32>>(ADD_REF)(kept.0) };
            self.lasting.push(kept);
        }
    }

    fn capture(&self, wanted: &Wanted) -> Result<(), String> {
        type Capture = unsafe extern "system" fn(*mut c_void, *const Wanted) -> i32;
        let capture = dxvk::function("specter_capture\0").ok_or("not Specter's DXVK")?;
        // SAFETY: the device is live in its own calls, and the function has this signature.
        let result = unsafe {
            std::mem::transmute::<*const c_void, Capture>(capture)(self.device.0, wanted)
        };
        if result < 0 {
            return Err(format!("a draw cannot be captured: {result:#010x}"));
        }
        Ok(())
    }

    /// What a surface does with light, from what its shader does.
    fn finish(&self, look: Option<&Look>) -> Finish {
        // What a shader gives out is put on the screen's curve afterwards, or is on it already
        let linear = self.states[state::CURVE_WRITE] != 0;
        let light = |color: [f32; 3]| if linear { color } else { color.map(|v| v.powf(2.2)) };
        let Some(look) = look else { return Finish { linear_paint: linear, ..Finish::default() } };
        let (alpha, even) = match look.alpha {
            Alpha::Texture(by) => (by, false),
            Alpha::Even(alpha) => (alpha, true),
        };
        // As light where the texture's alpha is nothing, and what that lacks where it is full
        let both = |Share { plain, by_alpha }: Share| {
            let full = light(std::array::from_fn(|i| (plain[i] + by_alpha[i]).max(0.0)));
            let plain = light(plain.map(|n| n.max(0.0)));
            (plain, std::array::from_fn(|i| full[i] - plain[i]))
        };
        let (tint, tint_by_alpha) = both(look.tint);
        let (glow, glow_by_alpha) = both(look.glow);
        Finish {
            tint,
            glow,
            tint_by_alpha,
            glow_by_alpha,
            alpha,
            even,
            shape: look.shape,
            linear_paint: linear,
            ..Finish::default()
        }
    }

    /// Takes along the pictures of the sky, after everything else.
    pub fn catch_sky(&mut self, texture: Com) -> Result<(), String> {
        self.capture(&Wanted {
            first_vertex: 0,
            vertices: 0,
            base: 0,
            first_index: 0,
            indices: 0,
            linear: 0,
            place: 0,
            paint: u32::MAX,
            paint_alpha: u32::MAX,
            textures: [texture.0, std::ptr::null_mut()],
        })?;
        self.haul.sky = true;
        Ok(())
    }

    /// Hands over what was caught since the last time; DXVK's own list has to go the same way.
    pub fn haul(&mut self) -> Haul {
        self.seen.clear();
        self.haul.folded_normals = self.game.is_some_and(|game| game.folded_normals);
        self.haul.renewed |= std::mem::take(&mut self.stale);
        std::mem::take(&mut self.haul)
    }

    /// Lets go of what was caught, here and in DXVK.
    pub fn forget(&mut self) {
        type Capture = unsafe extern "system" fn(*mut c_void, *const Wanted) -> i32;
        let haul = self.haul();
        // What was to be shown from now on never came to the renderer
        self.stale = haul.renewed;
        if haul.len() == 0 && !haul.sky {
            return;
        }
        if let Some(capture) = dxvk::function("specter_capture\0") {
            // SAFETY: the device is live in its own calls, and the function has this signature and takes null.
            unsafe {
                std::mem::transmute::<*const c_void, Capture>(capture)(
                    self.device.0,
                    std::ptr::null(),
                );
            }
        }
    }
}
