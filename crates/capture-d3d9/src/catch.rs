//! Takes from the game's draws what is not in the still scene: whatever moves, and whatever nobody knew of.

use crate::camera::Cameras;
use crate::com::{ADD_REF, Com, Unary};
use crate::mean::{Means, Part};
use crate::rest::{Rest, Resting, Rows};
use crate::shader::{
    Alpha, Code, Fade, Look, Made, Matrices, Meaning, Paint, Reading, Share, Traits, alike,
    bends_by, fades, layer, look, scales, vertex_alpha, vertex_dye,
};
use crate::spent::{self, On};
use crate::sun::{self, Suns};
use crate::through::{self, CLIP_PLANES, Painting};
use crate::{dxvk, trace};
use specter_core::clues::{Clue, Clues, Shine};
use specter_core::game::{Constants, Drawing};
use specter_core::known::{Corner, Known};
use specter_core::say;
use specter_core::scene::{Blend, Camera, Gloss, Layer, Leans, Says, Transform};
use specter_core::view;
use specter_render::{
    BASES, Behind, Captured, Drawn, FOLDED, Finish, Kept, Shape, Shown, TEXTURES, Through, Told,
};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::ops::Range;

/// Direct3D 9's render states, by number.
mod state {
    pub const Z_TEST: usize = 7;
    pub const FILL: usize = 8;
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
    textures: [*mut c_void; TEXTURES],
}

/// One texture and no other.
fn only(texture: *mut c_void) -> [*mut c_void; TEXTURES] {
    let mut all = [std::ptr::null_mut(); TEXTURES];
    all[0] = texture;
    all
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
    biased: bool,
    same_surface: bool,
    /// As in [`Drawn`].
    glare: bool,
    drawing: Drawing,
    /// As in [`Drawn`].
    names: [u64; 2],
    place: [f32; 3],
    /// What it is kept under from now on; 0: it is not.
    keep: u32,
}

/// What DXVK captured, as the renderer takes it.
pub struct Seen {
    pub drawn: Vec<Drawn>,
    /// What is kept from now on, each with its number.
    pub keep: Vec<(u32, Drawn)>,
    /// What is seen of that which is kept.
    pub kept: Vec<Kept>,
    /// What stays, if that is not the same as before.
    pub lasting: Option<Vec<Drawn>>,
    pub sky: Option<Shown>,
}

impl Seen {
    pub fn nothing() -> Self {
        let (drawn, keep, kept) = (Vec::new(), Vec::new(), Vec::new());
        Seen { drawn, keep, kept, lasting: Some(Vec::new()), sky: None }
    }
}

/// All that was caught for one picture, in the order DXVK has it.
#[derive(Default)]
pub struct Haul {
    /// Each with whether what it saw was given as the eye sees it already.
    cameras: Vec<(Camera, bool)>,
    caught: Vec<Caught>,
    /// What is seen of that which is kept already, each with its camera.
    kept: Vec<(u32, usize)>,
    /// What is not kept any more.
    pub gone: Vec<u32>,
    /// One more texture comes after them all: the sky.
    sky: bool,
    folded_normals: bool,
    /// What stays was drawn anew.
    renewed: bool,
    /// The way to the sun, where the game's shadows tell it.
    pub sun: Option<[f32; 3]>,
}

impl Haul {
    pub fn len(&self) -> usize {
        self.caught.len()
    }

    /// How many things it has besides those, which are kept.
    pub fn resting(&self) -> usize {
        self.kept.len()
    }

    /// Puts what DXVK captured together with what was known of it. `None`: they do not belong together.
    pub fn drawn(&self, world: &Camera, captured: &[Captured]) -> Option<Seen> {
        // The surroundings have a camera of their own, somewhere else
        let same = |camera: &Camera| {
            camera.position.iter().zip(world.position).all(|(a, b)| (a - b).abs() < 0.5)
        };
        (captured.len() == self.caught.len() + usize::from(self.sky)).then(|| {
            let (mut now, mut keep, mut lasting) = (Vec::new(), Vec::new(), Vec::new());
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
                    biased: caught.biased,
                    same_surface: caught.same_surface,
                    glare: caught.glare,
                    solid: None,
                };
                match caught.drawing {
                    Drawing::Lasting => lasting.push(drawn),
                    _ if caught.keep != 0 => keep.push((caught.keep, drawn)),
                    _ => now.push(drawn),
                }
            }
            let kept = self.kept.iter().map(|&(number, camera)| {
                let camera = cameras[camera];
                let layer = if same(&camera) { Layer::World } else { Layer::Far };
                Kept { number, camera, layer }
            });
            let sky = captured.last().filter(|_| self.sky);
            Seen {
                drawn: now,
                kept: keep
                    .iter()
                    .map(|(number, drawn)| Kept::of(*number, drawn))
                    .chain(kept)
                    .collect(),
                keep,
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
    /// How it drew into them in this frame, as far as light through a surface goes.
    paintings: HashMap<usize, Painting>,
    /// Which of those bound now are copies of this frame's picture, a bit for each: set right before a draw is caught.
    pub copied: u32,
    /// Dimensions of the game framebuffer for distinguishing a feedback
    /// texture from a separately rendered, UV-mapped camera.
    pub frame_size: (u32, u32),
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
        self.paintings.clear();
    }

    /// Whether a texture holds what `camera` sees in a mirror.
    fn mirror(&self, texture: usize, camera: &Camera) -> bool {
        self.mirrored(texture, camera).is_some()
    }

    /// The camera a texture was drawn with that sees what `camera` sees in a mirror.
    pub fn mirrored(&self, texture: usize, camera: &Camera) -> Option<Camera> {
        let views = self.views.get(&texture)?;
        views.iter().map(|(_, other)| *other).find(|other| view::mirrored(camera, other))
    }

    /// Whether the world was drawn into a texture in this frame with `camera` itself: it holds what that sees.
    pub fn drawn_by(&self, texture: usize, camera: &Camera) -> bool {
        let solid = self.paintings.get(&texture).is_some_and(|painting| painting.solid > 0);
        let views = self.views.get(&texture).map_or(&[][..], |views| views);
        solid && views.iter().any(|(_, other)| through::same_camera(camera, other))
    }

    /// How the game drew into a texture in this frame.
    pub fn painting(&self, texture: usize) -> Option<&Painting> {
        self.paintings.get(&texture)
    }

    /// The game draws into a texture, cut by these planes in the world and with this fog; `solid`: what it draws
    /// hides what is behind and keeps how far it is.
    pub fn painted(
        &mut self,
        texture: usize,
        planes: impl Iterator<Item = [f32; 4]>,
        fog: Option<specter_render::Fog>,
        solid: bool,
    ) {
        self.paintings.entry(texture).or_default().drawn(planes, fog, solid);
    }
}

/// How many constants a vertex shader of Direct3D 9 has, and a pixel shader.
pub const CONSTANTS: usize = 256;
pub const PIXEL_CONSTANTS: usize = 224;

/// The place on a texture is the first of its kind, and so is the colour: what `D3DDECLUSAGE` calls them.
const PLACE: Meaning = (5, 0);
const NORMAL: Meaning = (3, 0);
const PAINT: Meaning = (10, 0);
/// So many see-through draws that are not as much so all over are said in the log, by their shaders.
const UNEVEN_TOLD: usize = 32;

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
    /// No two have the same, and no one after another at the same address.
    number: u64,
    code: Code,
    /// Which of a vertex shader's outputs are the colours of its vertices.
    paints: Vec<Paint>,
    /// And where its matrices are.
    matrices: Option<Matrices>,
    /// What it moves bends, as far as that can be told.
    bends: Option<bool>,
    /// Where a pixel shader reads its flat textures.
    readings: Vec<Reading>,
    /// What a vertex shader gives that is a constant less something made of the vertex, with that constant.
    apart: Vec<(Meaning, u16)>,
}

/// What another pass over a draw has in common with it: vertices, indices, camera, the rest of the call, and its place.
type Same = (usize, usize, usize, [u32; 4], u64, [u32; 12]);

/// What was drawn in this frame, to tell what is drawn over it again.
#[derive(Default)]
struct Passes(HashMap<Same, [Option<Range<usize>>; 3]>);

impl Passes {
    /// The place for triangles seen from both sides, or from where their corners go round one way or the other.
    fn side(clockwise: Option<bool>) -> usize {
        clockwise.map_or(0, |clockwise| 1 + usize::from(clockwise))
    }

    /// What was caught of the same triangles, seen from the same side. From the other side they are another surface: the
    /// inside of a body, or the far side of a glass, which games draw first.
    fn before(&self, key: &Same, clockwise: Option<bool>) -> Option<Range<usize>> {
        let sides = self.0.get(key)?;
        let side = Self::side(clockwise);
        let mut of =
            sides.iter().enumerate().filter(|(at, _)| side == 0 || *at == 0 || *at == side);
        of.find_map(|(_, caught)| caught.clone())
    }

    fn keep(&mut self, key: Same, clockwise: Option<bool>, caught: Range<usize>) {
        self.0.entry(key).or_default()[Self::side(clockwise)] = Some(caught);
    }
}

/// The parts of pixel shader constants that make the whole picture brighter or darker, by number and part: what the game's
/// own exposure is in, which says nothing of the things in the picture.
#[derive(Default)]
struct Levels {
    found: Vec<(usize, usize)>,
    /// The numbers of the shaders looked at for them.
    asked: HashSet<u64>,
    /// How many of those show a texture, and in how many each part does that.
    textured: usize,
    seen: HashMap<(usize, usize), usize>,
}

impl Levels {
    /// One more shader, and what makes all it shows brighter. Gives those that turn out to be the game's exposure.
    fn ask(&mut self, shader: u64, scales: Option<Vec<(usize, usize)>>) -> Vec<(usize, usize)> {
        // Something about one kind of thing is not in half of all shaders
        const SHADERS: usize = 8;
        // But games have the same exposure in another form for what is drawn otherwise, beside the first
        const BESIDE: usize = 3;
        let Some(scales) = scales.filter(|_| self.asked.insert(shader)) else { return Vec::new() };
        self.textured += 1;
        for part in scales {
            *self.seen.entry(part).or_default() += 1;
        }
        let most = |count: usize| self.textured >= SHADERS && count * 2 >= self.textured;
        let fresh = self.seen.iter().filter(|(part, _)| !self.found.contains(part));
        let mut found: Vec<_> = fresh
            .filter(|((number, _), count)| {
                let mut beside = self.found.iter().map(|(number, _)| number);
                most(**count) || **count >= BESIDE && beside.any(|one| one == number)
            })
            .map(|(part, _)| *part)
            .collect();
        found.sort_unstable();
        self.found.extend(&found);
        found
    }
}

/// What two shaders make of a surface, and of a second texture over the first, where there is one; and what the second
/// does with others.
type Looks = (Option<Look>, Option<Look>, Traits);
/// The steps a vertex shader makes a colour of its vertices with, and the constants they read.
type Slice = (Code, Vec<usize>);
/// What a colour comes out as where it is nothing, and where its red, green or blue is full.
type Corners = [[f32; 3]; 4];

/// Whether what is made of each pixel shader is written down, for finding out why something looks as it does.
fn looks_told() -> bool {
    static TOLD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TOLD.get_or_init(|| std::env::var_os("SPECTER_LOOKS").is_some())
}

/// Whether what shows a copy of the game's picture as what lies behind it, as clear matter does, is caught: unless
/// `SPECTER_CLEAR=0`, to compare.
fn clear_wanted() -> bool {
    static WANTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WANTED.get_or_init(|| specter_settings::var("SPECTER_CLEAR").as_deref() != Some("0"))
}

/// Whether the face of a medium the game draws so is caught (`SPECTER_THROUGH=1`): until such faces are told from those
/// a game's adapter sends, the same water would be there twice.
fn through_wanted() -> bool {
    static WANTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WANTED.get_or_init(|| specter_settings::var("SPECTER_THROUGH").as_deref() == Some("1"))
}

/// Puts together what two shaders make of a surface with these constants. `traits` are kept by pixel shader and by what
/// its constants are [alike](alike) in.
fn looks(
    (code, shader): (&Code, usize),
    constants: &[[f32; 4]],
    paints: &[Paint],
    means: &[Option<[f32; 4]>],
    traits: &mut HashMap<(usize, u64), Traits>,
) -> Looks {
    const MOST: usize = 1 << 14;
    if traits.len() >= MOST {
        traits.clear();
    }
    let rows = code.reads().iter().map(|at| constants.get(*at));
    let alikes = rows.flat_map(|row| row.copied().unwrap_or_default()).map(alike);
    let traits =
        traits.entry((shader, hash(alikes))).or_insert_with(|| Traits::of(code, constants));
    let found = look(code, constants, paints, means, traits);
    let over = found.as_ref().and_then(|under| layer(code, constants, paints, means, under));
    (found, over, traits.clone())
}

/// What is known of each part of the constants a pixel shader reads, for what it makes of a surface.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Piece {
    /// Not yet let go of: it is taken as it is. So many tries changed nothing so far, the last in that second.
    Tried(u8, u32),
    /// Changed alone, it changed nothing in [`PASSES`] tries in other states of the rest, so it is taken only for what
    /// it is [alike](alike) in. That may turn out to be wrong in yet other states, and then it is kept after all.
    LetGo,
    /// It changes what is made of the surface.
    Kept,
}

/// So many tries, each at least a second after the one before, change nothing before a part is let go of: one alone
/// cannot see parts that matter only together with others, or only in another state of them.
const PASSES: u8 = 3;

/// What is learned of the constants that two shaders are drawn with.
struct Learned {
    /// For each part of each constant the pixel shader reads, in the order it reads them.
    parts: Vec<Piece>,
    /// Those parts, and what the textures bound had on the whole, the last time a look was worked out; and that look.
    last: (Vec<u32>, Vec<u32>, Looks),
}

/// How many parts of constants may be tried alone in a frame: each try is a look worked out once more.
const TRIES: u32 = 64;

/// How many looks found again may be worked out anew in a frame, to check them: each takes about as long as a whole
/// frame of looks found again.
const CHECKS: u32 = 2;

/// What is counted where some of the looks that are found again are worked out anew as well, to see that the constants
/// let go of change nothing: one in so many, and no more than [`CHECKS`] in a frame.
struct Check {
    every: u64,
    /// How many may still be worked out anew in this frame.
    left: u32,
    /// The parts of constants each look was worked out with.
    parts: HashMap<(usize, usize, u64), Vec<u32>>,
    found: u64,
    again: u64,
    /// Those that came out otherwise, by pixel shader.
    otherwise: HashMap<u64, u64>,
    frames: u32,
}

impl Check {
    /// One in 32 found again is worked out anew; with `SPECTER_LOOK_CHECK=1`, every one.
    fn new() -> Self {
        let all = std::env::var_os("SPECTER_LOOK_CHECK").is_some_and(|it| it == "1");
        Check {
            every: if all { 1 } else { 32 },
            left: if all { u32::MAX } else { CHECKS },
            parts: HashMap::new(),
            found: 0,
            again: 0,
            otherwise: HashMap::new(),
            frames: 0,
        }
    }
}

/// What two looks of a surface differ in, in short.
fn unlike(then: &Looks, now: &Looks) -> String {
    let short = |look: &Option<Look>| {
        look.as_ref().map(|look| (look.texture, look.tint.plain, look.glow.plain, look.alpha))
    };
    if short(&then.0) != short(&now.0) {
        format!("{:?} then, {:?} now", short(&then.0), short(&now.0))
    } else if then.0 != now.0 {
        format!("{:?} then, {:?} now", then.0, now.0)
    } else if then.1 != now.1 {
        format!("the one laid over: {:?} then, {:?} now", short(&then.1), short(&now.1))
    } else {
        format!("traits {:?} then, {:?} now", then.2, now.2)
    }
}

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
    /// What the two make of a texture, with the constants the second one reads as they are now: those let go of only by
    /// what they are alike in.
    looks: HashMap<(usize, usize, u64), Looks>,
    /// What is learned of the constants of each two, and how many more may be tried in this frame.
    learned: HashMap<(usize, usize), Learned>,
    tries: u32,
    /// What is counted of looks found again and worked out anew.
    check: Check,
    /// Pixel shaders found to make clear surfaces, told once each.
    composed: HashSet<usize>,
    /// Pixel shaders whose draws show a copy of the picture and were left out, said in the log once each.
    copies_left: HashSet<usize>,
    /// What lies behind draws that show copies of the picture ([`through::behind`]), and what bends it
    /// ([`bends_by`]): by pixel shader, the constants it reads and the copies, worked out once for each.
    behinds: HashMap<(u64, u64), Option<Behind>>,
    /// Reflected targets may be reused without drawing their camera every frame.
    reflections: HashSet<(u64, usize)>,
    bends: HashMap<(u64, u64, u32), Option<(usize, bool)>>,
    /// Pixel shaders found to be dyed by their vertices' colours, told once each.
    dyed: HashSet<usize>,
    /// And those found to show their textures' colours crossed.
    crossed: HashSet<usize>,
    /// Of each vertex shader and what it gives out as the colours of its vertices: the steps that is made from, and the
    /// constants they read, where it can be worked out again for each draw (see [`Code::slice_to`]).
    slices: HashMap<(usize, Meaning), Option<Slice>>,
    /// What those make of the colours they are given, by those constants (see [`vertex_dye`]).
    vertex_dyes: HashMap<(usize, Meaning, u64), Option<Corners>>,
    /// And the alpha they give all vertices alike, by those constants (see [`vertex_alpha`]).
    vertex_alphas: HashMap<(usize, Meaning, u64), Option<f32>>,
    /// The pixel and vertex shaders of see-through draws said in the log not to be as much so all over.
    uneven: HashSet<(usize, usize, bool)>,
    /// Vertex shaders found to make the colours of their vertices over into others, told once each.
    vertex_dyed: HashSet<usize>,
    /// How clear surfaces fade what is behind them by how deep it lies, by pixel shader and its constants (see
    /// [`fades`]).
    fades: HashMap<(usize, u64), Option<Fade>>,
    /// Pixel shaders found to do that, told once each.
    faded: HashSet<usize>,
    /// Whole seconds since the start.
    clock: (std::time::Instant, u32),
    /// What is told of the light about once a second: since when, and of the draws caught since, how many and how many
    /// glow, and the most any does.
    light: (std::time::Instant, u32, u32, f32),
    /// What a pixel shader does with textures that are not seen, for constants that are alike.
    traits: HashMap<(usize, u64), Traits>,
    /// What the textures bound have on the whole.
    means: Means,
    levels: Levels,
    /// The pixel shaders whose looks were written down (with `SPECTER_LOOKS` set), by whether they mirror only, how
    /// much, and whether what their texture has on the whole is known.
    told: HashSet<(usize, bool, u32, bool)>,
    /// Whether a shader's colours are made of those of the texture at a stage.
    shown: HashMap<(usize, usize), bool>,
    /// The first of the four constants that take the world to the picture.
    picture_at: usize,
    /// And of the three that take a model to the world.
    model_at: Option<usize>,
    /// Where the bound vertex shader takes the model's own places straight to the picture: the first of the four that do,
    /// and of the three or four that take them into the world beside it, with how many.
    combined: Option<(usize, (usize, usize))>,
    /// The cameras those come to, and the one of the draw now, once it is believed.
    cameras: Cameras,
    solved: Option<[[f32; 4]; 4]>,
    /// The ways the game's shadows are drawn from, and the sun they come to.
    suns: Suns,
    states: [u32; 256],
    /// The planes Direct3D 9 is asked to cut what is drawn by, where the render states turn them on.
    clip_planes: [[f32; 4]; CLIP_PLANES],
    /// The first stream of vertices: buffer, offset, stride.
    vertices: (usize, u32, u32),
    indices: usize,
    haul: Haul,
    /// The matrix the last camera was made from.
    matrix: [[f32; 4]; 4],
    /// What was drawn for this picture, to know another pass over it.
    seen: Passes,
    /// The textures of what stays, each with a reference: the game may let go of them while they are shown.
    lasting: Vec<Com>,
    /// Those of what stayed before, and for how many frames more the card may be using them.
    leaving: Vec<(u32, Vec<Com>)>,
    /// What the renderer still shows of what stays is of no use any more.
    stale: bool,
    resting: Resting,
    /// What says where a vertex shader puts its vertices and what it gives them, for what is asked of it.
    needs: HashMap<(usize, Outputs), Vec<Needs>>,
    /// Those constants for the draw that is looked at.
    parts: Vec<(Range<usize>, bool)>,
    /// So many vertices may still be read in this frame.
    to_read: u32,
    made: u64,
}

/// Matches `SpecterAsked` in DXVK.
#[repr(C)]
struct Asked {
    inputs: *const u16,
    budget: *mut u32,
    input_count: u32,
    first_vertex: u32,
    vertices: u32,
    usage: u32,
    index: u32,
    reach: u32,
}

/// Matches `SpecterNamed` in DXVK.
#[repr(C)]
#[derive(Default)]
struct Named {
    number: u64,
    lowest: u32,
    highest: u32,
}

/// What some of a vertex shader's outputs are made from.
struct Needs {
    /// For as long as these components of constants are 0, or are not.
    none: Vec<(usize, usize, bool)>,
    /// `None`: there is no telling.
    needed: Option<Needed>,
}

struct Needed {
    /// Constants, and whether the last of each four is a way in the world.
    parts: Vec<(Range<usize>, bool)>,
    /// Those that begin a row, one of which is picked for each vertex.
    picked: Vec<Range<usize>>,
    /// What picks them, and how many constants further on each time.
    reach: Option<(Meaning, usize)>,
    /// What of a vertex goes into it.
    inputs: Vec<u16>,
    /// The first of four that take places of the model's own straight to the picture.
    combined: Option<usize>,
}

/// What of a vertex shader's outputs is looked at, each with its parts: the place on the texture, the colour, and how
/// much of it is there.
type Outputs = [(u32, Range<usize>); 3];

impl Needs {
    fn of(
        shader: &Shader,
        outputs: Outputs,
        picture_at: usize,
        stranger: bool,
        none: impl Fn(usize, usize) -> bool,
    ) -> Needs {
        let outputs = outputs.into_iter().filter(|(output, _)| *output != u32::MAX);
        let outputs: Vec<(Meaning, Range<usize>)> =
            outputs.map(|(output, part)| (((output >> 8) as u8, output as u8), part)).collect();
        let mut asked = Vec::new();
        let made = shader.code.made(&outputs, |row, component| {
            let none = none(row, component);
            asked.push((row, component, none));
            none
        });
        let needed = made.and_then(|Made { by, onwards, inputs }| {
            let picture = |at: usize| at..at + 4;
            let combined = shader.matrices.filter(|matrices| !matrices.from_world);
            // (where the world's matrix is beside it, the picture's is the camera's with the world's undone)
            let world = combined.and_then(|matrices| matrices.world).filter(|_| stranger);
            let world = world.map(|(first, _)| first);
            let combined = combined.map(|matrices| matrices.picture);
            // Where things have nothing but that, nothing says which of it is the thing and which is the eye
            if combined == Some(picture_at) && world.is_none() {
                return None;
            }
            let model = shader.matrices.and_then(|matrices| matrices.model.or(world));
            let runs = |rows: &mut dyn Iterator<Item = usize>| {
                let mut runs: Vec<(Range<usize>, bool)> = Vec::new();
                for row in rows {
                    let ways = model.is_some_and(|model| (model..model + 3).contains(&row));
                    match runs.last_mut().filter(|(run, of)| run.end == row && *of == ways) {
                        Some((run, _)) => run.end += 1,
                        None => runs.push((row..row + 1, ways)),
                    }
                }
                runs
            };
            // (the world's rows may go into the light only, but they are what says where the thing is)
            let world_rows = world.map_or(0..0, |world| world..world + 3);
            let plain = by.iter().copied().filter(|row| {
                let seen = combined.is_some_and(|at| picture(at).contains(row));
                let beside = world_rows.contains(row);
                !onwards.contains(row) && !picture(picture_at).contains(row) && !seen && !beside
            });
            let beside = world_rows.clone().filter(|row| !onwards.contains(row));
            let mut plain: Vec<usize> = plain.chain(beside).collect();
            plain.sort_unstable();
            let picked = runs(&mut onwards.iter().copied());
            Some(Needed {
                parts: runs(&mut plain.into_iter()),
                picked: picked.into_iter().map(|(rows, _)| rows).collect(),
                reach: shader.code.stride().filter(|_| !onwards.is_empty()),
                // (the renderer takes the way a surface faces from the vertices too)
                inputs: inputs.into_iter().chain([NORMAL]).map(|one| number(one) as u16).collect(),
                combined: combined.filter(|_| world.is_none()),
            })
        });
        Needs { none: asked, needed }
    }
}

/// Where a model stands, from what takes its own places to the picture, `both`, and what takes those of the world there.
fn standing(both: [[f32; 4]; 4], picture: [[f32; 4]; 4]) -> Option<[[f32; 4]; 3]> {
    // How far away something is in numbers for the depth says nearly the same as its last row does
    let rows = [0, 1, 3];
    let seen: [[f64; 3]; 3] = rows.map(|row| std::array::from_fn(|i| picture[row][i].into()));
    let cross = |a: [f64; 3], b: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
    };
    let across = [cross(seen[1], seen[2]), cross(seen[2], seen[0]), cross(seen[0], seen[1])];
    let size: f64 = (0..3).map(|i| seen[0][i] * across[0][i]).sum();
    let given: [[f64; 4]; 3] = rows.map(|row| {
        std::array::from_fn(|i| {
            let all = f64::from(both[row][i]);
            if i == 3 { all - f64::from(picture[row][3]) } else { all }
        })
    });
    let place: [[f32; 4]; 3] = std::array::from_fn(|row| {
        std::array::from_fn(|i| {
            let sum: f64 = (0..3).map(|k| across[k][row] * given[k][i]).sum();
            (sum / size) as f32
        })
    });
    place.iter().flatten().all(|number| number.is_finite()).then_some(place)
}

/// For so many frames the card may go on using what is of no more use.
const FRAMES_ON_THEIR_WAY: u32 = 8;

/// Light under this share counts as black: a surface that gives back no more of it shows nothing of its own.
const BLACK: f32 = 1e-4;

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
            learned: HashMap::new(),
            tries: TRIES,
            light: (std::time::Instant::now(), 0, 0, 0.0),
            check: Check::new(),
            composed: HashSet::new(),
            copies_left: HashSet::new(),
            behinds: HashMap::new(),
            reflections: HashSet::new(),
            bends: HashMap::new(),
            dyed: HashSet::new(),
            crossed: HashSet::new(),
            slices: HashMap::new(),
            vertex_dyes: HashMap::new(),
            vertex_alphas: HashMap::new(),
            uneven: HashSet::new(),
            vertex_dyed: HashSet::new(),
            fades: HashMap::new(),
            faded: HashSet::new(),
            clock: (std::time::Instant::now(), 0),
            levels: Levels {
                found: game.map_or(Vec::new(), |game| game.levels.to_vec()),
                ..Levels::default()
            },
            shown: HashMap::new(),
            told: HashSet::new(),
            traits: HashMap::new(),
            means: Means::default(),
            picture_at: game.map_or(0, |game| game.picture),
            model_at: game.map(|game| game.model),
            combined: None,
            cameras: Cameras::default(),
            solved: None,
            suns: Suns::default(),
            game,
            states: [0; 256],
            clip_planes: [[0.0; 4]; CLIP_PLANES],
            vertices: (0, 0, 0),
            indices: 0,
            haul: Haul::default(),
            matrix: [[0.0; 4]; 4],
            seen: Passes::default(),
            lasting: Vec::new(),
            leaving: Vec::new(),
            stale: false,
            resting: Resting::default(),
            needs: HashMap::new(),
            parts: Vec::new(),
            to_read: 0,
            made: 0,
        };
        catcher.reset();
        catcher
    }

    /// The device is as new.
    pub fn reset(&mut self) {
        self.reflections.clear();
        self.states = [0; 256];
        self.clip_planes = [[0.0; 4]; CLIP_PLANES];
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
        for (number, part) in &self.levels.found {
            self.pixel_constants[*number][*part] = 1.0;
        }
    }

    /// The game hands a texture's pictures over to the card, or with `part` one of them, to a surface.
    ///
    /// # Safety
    /// Both are 0 or live textures, or with `part` surfaces, of Direct3D 9's, as the game hands them over.
    pub unsafe fn handed(&mut self, from: usize, to: usize, part: Option<Part>) {
        // SAFETY: by the caller's word.
        unsafe {
            match part {
                None => self.means.handed(from, to),
                Some(part) => self.means.handed_level(from, to, part),
            }
        }
    }

    /// What is taken as 1 among the pixel shader's constants, for it is nothing but the game's exposure.
    pub fn levels(&self) -> &[(usize, usize)] {
        &self.levels.found
    }

    /// # Safety
    /// `code` is the address of a whole shader.
    pub unsafe fn made_shader(&mut self, shader: usize, code: *const u32) {
        const END: u32 = 0xffff;
        const COMMENT: u32 = 0xfffe;
        const MOST: usize = 1 << 18;
        // An address may be given out again
        self.looks.retain(|(vertex, pixel, _), _| *vertex != shader && *pixel != shader);
        self.learned.retain(|(vertex, pixel), _| *vertex != shader && *pixel != shader);
        self.check.parts.retain(|(vertex, pixel, _), _| *vertex != shader && *pixel != shader);
        self.shown.retain(|(pixel, _), _| *pixel != shader);
        self.traits.retain(|(pixel, _), _| *pixel != shader);
        self.needs.retain(|(vertex, _), _| *vertex != shader);
        self.made += 1;
        let number = self.made;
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
                let (paints, matrices, bends) = (code.paints(), code.matrices(), code.bends());
                let (readings, apart) = (code.readings(), code.apart_outputs());
                let shader_now = Shader { number, code, paints, matrices, bends, readings, apart };
                self.shaders.insert(shader, shader_now);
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
            self.model_at = matrices.model.or(matrices.world.map(|(first, _)| first));
            if matrices.from_world {
                self.picture_at = matrices.picture;
            }
        }
        self.combined = self.combined_matrices(shader);
    }

    fn combined_matrices(&self, shader: usize) -> Option<(usize, (usize, usize))> {
        if self.game.is_some() {
            return None;
        }
        let matrices = self.shaders.get(&shader)?.matrices?;
        matrices.world.filter(|_| !matrices.from_world).map(|world| (matrices.picture, world))
    }

    /// The game is about to draw with what is bound, into a surface the size of the picture shown where `full` (into
    /// something else nothing is looked for): where its matrix takes the model's places straight to the picture, the
    /// camera is that with the world's undone.
    pub fn solve(&mut self, full: bool) {
        self.solved = None;
        let Some((picture, world)) = self.combined.filter(|_| full) else { return };
        let Some(shader) = self.shaders.get(&self.vertex_shader) else { return };
        let rows = |at: usize, count: usize| self.constants.get(at..at + count);
        let both = rows(picture, 4).and_then(|both| <[[f32; 4]; 4]>::try_from(both).ok());
        let (Some(both), Some(world)) = (both, rows(world.0, world.1)) else { return };
        self.solved = self.cameras.of(shader.number, both, world);
    }

    /// What `call` draws, as the sun's shadows know it again.
    fn thing(&self, call: &Call) -> sun::Thing {
        let (vertices, offset, _) = self.vertices;
        let Call { kind, count, base, lowest, vertices: named, first_index } = *call;
        (vertices, offset, self.indices, kind, base, lowest, named, first_index, count)
    }

    /// The game draws what `call` names with what is bound: where the world it is taken into is known, it is
    /// remembered. Of a game nothing is known of.
    pub fn placed(&mut self, call: &Call) {
        if self.game.is_some() {
            return;
        }
        let Some(matrices) =
            self.shaders.get(&self.vertex_shader).and_then(|shader| shader.matrices)
        else {
            return;
        };
        let at = match matrices.world {
            Some((first, count)) if !matrices.from_world => Some((first, count)),
            _ => matrices.model.filter(|_| matrices.from_world).map(|first| (first, 3)),
        };
        let thing = self.thing(call);
        let Some(world) = at.and_then(|(first, count)| self.constants.get(first..first + count))
        else {
            return;
        };
        self.suns.seen(thing, world);
    }

    /// The game draws how far things are only, into something that is not the picture shown: where it is from the sun's
    /// side, the way to it. Of a game nothing is known of.
    pub fn depths(&mut self, call: Option<&Call>) {
        const GREATER: u32 = 5;
        const GREATER_EQUAL: u32 = 7;
        if self.game.is_some() {
            return;
        }
        let Some(matrices) =
            self.shaders.get(&self.vertex_shader).and_then(|shader| shader.matrices)
        else {
            trace::note(|| "depths, by a vertex shader with no matrix known".into());
            return;
        };
        let rows = |at: usize, count: usize| self.constants.get(at..at + count);
        let both = rows(matrices.picture, 4).and_then(|both| <[[f32; 4]; 4]>::try_from(both).ok());
        let Some(both) = both else { return };
        // (many give the shadows' matrix only as one with the thing's world: as it was where the thing was drawn before)
        let seen = || call.and_then(|call| self.suns.world(&self.thing(call)));
        let matrix = match matrices.world {
            _ if matrices.from_world => Some(both),
            Some((first, count)) => {
                rows(first, count).and_then(|world| sun::world_undone(&both, world))
            }
            None => seen().and_then(|world| sun::world_undone(&both, &world)),
        };
        // (where the nearer is the more, the depth grows towards the sun)
        let reversed = matches!(self.states[state::Z_FUNCTION], GREATER | GREATER_EQUAL);
        match matrix {
            Some(matrix) => {
                trace::note(|| format!("depths towards {:?}", sun::way(&matrix, reversed)));
                self.suns.draw(&matrix, reversed);
            }
            None => trace::note(|| "depths, of a thing whose world is not known".into()),
        }
    }

    /// Where the vertex shader bound has the picture's matrix only as one with the thing's place in the world: that
    /// matrix's place among its constants, and the rows of the world's.
    pub fn combined_world(&self) -> Option<(usize, &[[f32; 4]])> {
        let (picture, (first, count)) = self.combined?;
        Some((picture, self.constants.get(first..first + count)?))
    }

    /// Whether what is drawn now is seen with a perspective, as far as the bound vertex shader tells.
    pub fn perspective(&self) -> bool {
        let shader = self.shaders.get(&self.vertex_shader);
        let known = shader.and_then(|shader| shader.matrices);
        let known = known.is_some_and(|matrices| matrices.from_world || self.combined.is_some());
        known && self.matrix()[3][..3] != [0.0; 3]
    }

    pub fn pixel_shader(&mut self, shader: usize) {
        self.pixel_shader = shader;
    }

    /// The game sets one of the planes Direct3D 9 cuts what is drawn by.
    pub fn clip_plane(&mut self, index: u32, plane: [f32; 4]) {
        if let Some(kept) = self.clip_planes.get_mut(index as usize) {
            *kept = plane;
        }
    }

    /// What is drawn now goes into `texture`, one of the game's own pictures: what it is cut by, and its fog.
    pub fn painted(&self, textures: &mut Textures, texture: usize) {
        let matrix = self.matrix();
        if matrix[3][..3] == [0.0; 3] {
            return;
        }
        let model = self.shaders.get(&self.pixel_shader).map(|shader| shader.code.model());
        let by_shader = self.vertex_shader != 0;
        let planes = through::clip_planes(&self.states, &self.clip_planes, &matrix, by_shader);
        let planes = planes.chain(through::tilted_near(&matrix));
        let solid = self.blend() == Blend::None && self.states[state::Z_WRITE] != 0;
        textures.painted(texture, planes, through::fog(&self.states, model), solid);
    }

    /// The game sets a render state; whether it is another than it was.
    pub fn state(&mut self, state: u32, value: u32) -> bool {
        let Some(kept) = self.states.get_mut(state as usize) else { return false };
        std::mem::replace(kept, value) != value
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

    /// Whether what is drawn now keeps how far it is, nearer things hiding farther ones: as what is drawn for shadows
    /// is, into how far each place is from the light, as colours (many keep that in a colour picture) or not.
    pub fn keeps_depth(&self) -> bool {
        self.states[state::Z_TEST] != 0 && self.states[state::Z_WRITE] != 0
    }

    /// Whether what is drawn now only adds light to what is there.
    pub fn adds(&self) -> bool {
        matches!(self.blend(), Blend::Add | Blend::AddByAlpha)
    }

    /// Whether what is drawn now has its colours from the texture at `stage`.
    pub fn shows(&mut self, stage: usize) -> bool {
        let Some(pixel) = self.shaders.get(&self.pixel_shader) else { return true };
        let shown = self.shown.entry((self.pixel_shader, stage));
        *shown.or_insert_with(|| pixel.code.shows(stage, true))
    }

    /// The matrix that takes the world to the picture.
    pub fn matrix(&self) -> [[f32; 4]; 4] {
        // (where the picture's matrix is the thing's too, the camera is none until it is believed)
        if self.combined.is_some() {
            return self.solved.unwrap_or_default();
        }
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
    fn look(&mut self, textures: &Textures) -> Looks {
        const MOST: usize = 1 << 14;
        let Some(pixel) = self.shaders.get(&self.pixel_shader) else {
            return Looks::default();
        };
        let mut means = [None; 16];
        for at in pixel.code.textures().iter().copied() {
            if let (Some(mean), Some(texture)) = (means.get_mut(at), textures.bound.get(at)) {
                // SAFETY: what the game has bound is live while it is bound.
                *mean = unsafe { self.means.of(*texture) };
            }
        }
        let rows = pixel.code.reads().iter().map(|at| self.pixel_constants.get(*at));
        let now: Vec<u32> =
            rows.flat_map(|row| row.copied().unwrap_or_default()).map(f32::to_bits).collect();
        let mean = |at: &usize| means.get(*at).copied().flatten();
        let known = pixel.code.textures().iter().map(mean);
        let known: Vec<u32> = known
            .flat_map(|mean| mean.map_or([u32::MAX; 4], |mean| mean.map(f32::to_bits)))
            .collect();
        let pair = (self.vertex_shader, self.pixel_shader);
        let key = |learned: Option<&Learned>| {
            let parts = learned.map_or(&[][..], |learned| &learned.parts[..]);
            // (a part let go of counts only by what it is alike in, apart from every whole number)
            let part = |(at, bits): (usize, &u32)| match parts.get(at) {
                Some(Piece::LetGo) => 1 << 32 | alike(f32::from_bits(*bits)),
                _ => u64::from(*bits),
            };
            let numbers = now.iter().enumerate().map(part);
            (pair.0, pair.1, hash(numbers.chain(known.iter().copied().map(u64::from))))
        };
        let first = key(self.learned.get(&pair));
        let paints = self.shaders.get(&self.vertex_shader).map_or(&[][..], |it| &it.paints);
        let shader = (&pixel.code, self.pixel_shader);
        // Some of the looks found again are worked out anew, to see that what was let go of changes nothing
        let check = &mut self.check;
        if let Some(found) = self.looks.get(&first) {
            check.found += 1;
            if !check.found.is_multiple_of(check.every) || check.left == 0 {
                return found.clone();
            }
            check.left -= 1;
            check.again += 1;
            let constants = &self.pixel_constants[..];
            let again = spent::timed(On::LooksAnew, || {
                looks(shader, constants, paints, &means, &mut self.traits)
            });
            if again == *found {
                return again;
            }
            // What was let go of and is not as it was when the look was worked out matters after all
            let otherwise = check.otherwise.entry(pixel.number).or_default();
            *otherwise += 1;
            let then = check.parts.get(&first);
            let differs = |at: &usize| then.and_then(|then| then.get(*at)) != now.get(*at);
            let mut back = Vec::new();
            if let Some(learned) = self.learned.get_mut(&pair) {
                let let_go = |at: &usize| learned.parts[*at] == Piece::LetGo;
                back = (0..now.len()).filter(let_go).filter(differs).collect();
                for at in back.iter().copied() {
                    learned.parts[at] = Piece::Kept;
                }
            }
            if *otherwise <= 3 {
                say!(
                    "look check: pixel shader {} came out otherwise: {}; parts kept again: {back:?}",
                    pixel.number,
                    unlike(found, &again)
                );
            }
            // and so may every other look of the two made with it
            self.looks.retain(|(vertex, pixel, _), _| (*vertex, *pixel) != pair);
            check.parts.retain(|(vertex, pixel, _), _| (*vertex, *pixel) != pair);
            return again;
        }
        if self.looks.len() >= MOST {
            self.looks.clear();
            check.parts.clear();
        }
        let constants = &self.pixel_constants[..];
        if self.game.is_none() && !self.levels.asked.contains(&pixel.number) {
            let found =
                self.levels.ask(pixel.number, scales(&pixel.code, constants, paints, &means));
            if !found.is_empty() {
                for (number, part) in found {
                    say!(
                        "the game's own exposure is in part {part} of pixel shader constant {number}"
                    );
                    self.pixel_constants[number][part] = 1.0;
                }
                self.looks.clear();
                self.learned.clear();
                check.parts.clear();
                return self.look(textures);
            }
        }
        let found = spent::timed(On::LooksAnew, || {
            looks(shader, constants, paints, &means, &mut self.traits)
        });
        // Of the parts that are not as they were the last time, each not let go of nor kept yet is tried alone, as it
        // was then, at most once a second: what that changes nothing of in so many tries is let go of
        if self.learned.len() >= MOST {
            self.learned.clear();
        }
        let learned = self.learned.entry(pair).or_insert_with(|| Learned {
            parts: vec![Piece::Tried(0, 0); now.len()],
            last: (now.clone(), known.clone(), found.clone()),
        });
        let (last, last_known, last_found) = &learned.last;
        let changed: Vec<usize> =
            (0..now.len()).filter(|at| last.get(*at) != now.get(*at)).collect();
        // Only parts let go of are not as they were, and what the textures have is: what comes out otherwise needs them,
        // and every other look of the two made with them may be wrong
        let let_go = |at: &usize| learned.parts.get(*at) == Some(&Piece::LetGo);
        if *last_known == known
            && found != *last_found
            && !changed.is_empty()
            && changed.iter().all(let_go)
        {
            for at in &changed {
                learned.parts[*at] = Piece::Kept;
            }
            self.looks.retain(|(vertex, pixel, _), _| (*vertex, *pixel) != pair);
            check.parts.retain(|(vertex, pixel, _), _| (*vertex, *pixel) != pair);
        }
        let mut probe = None;
        let reads = pixel.code.reads();
        let second = self.clock.1;
        for at in changed {
            let passes = match learned.parts.get(at) {
                Some(Piece::Tried(passes, when)) if *passes == 0 || *when < second => *passes,
                _ => continue,
            };
            if self.tries == 0 {
                break;
            }
            self.tries -= 1;
            let probe = probe.get_or_insert_with(|| self.pixel_constants.clone());
            let Some(row) = reads.get(at / 4).and_then(|row| probe.get_mut(*row)) else { continue };
            row[at % 4] = f32::from_bits(last[at]);
            let other = spent::timed(On::LooksAnew, || {
                looks(shader, &probe[..], paints, &means, &mut self.traits)
            });
            probe[reads[at / 4]][at % 4] = f32::from_bits(now[at]);
            learned.parts[at] = match other == found {
                true if passes + 1 >= PASSES => Piece::LetGo,
                true => Piece::Tried(passes + 1, second),
                false => Piece::Kept,
            };
        }
        learned.last = (now.clone(), known.clone(), found.clone());
        let key = key(Some(&*learned));
        check.parts.insert(key, now);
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
                // Once as light, or on the screen's curve: there the middle value lets all through, which as light is less
                // than a half
                (9, 3) if states[state::CURVE_WRITE] != 0 => return Blend::Multiply(2.0),
                (9, 3) => return Blend::Multiply(((0.5_f32 + 0.055) / 1.055).powf(-2.4)),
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

    /// Which way the corners of what is shown go round; `None`: both are.
    fn clockwise(&self) -> Option<bool> {
        match self.states[state::CULL] {
            1 => None,
            2 => Some(false),
            _ => Some(true),
        }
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
        if !std::mem::replace(&mut self.haul.renewed, true) {
            self.leaving.push((FRAMES_ON_THEIR_WAY, std::mem::take(&mut self.lasting)));
        }
    }

    /// A frame is over.
    pub fn next(&mut self) {
        self.forget();
        self.means.next();
        self.cameras.next();
        self.suns.next();
        self.clock.1 = self.clock.0.elapsed().as_secs() as u32;
        // What lights the picture, to tell why it changes where it does
        if self.light.0.elapsed().as_secs_f32() >= 1.0 {
            let (_, draws, glowing, most) = self.light;
            let (ways, agreed) = self.suns.told();
            let sun = self.suns.sun().map(|[x, y, z]| format!("towards {x:.3} {y:.3} {z:.3}"));
            say!(
                "light: sun {}; last frame's shadows from {ways} ways, one agreed on for {agreed} frames; \
                 {glowing} of {draws} draws caught glow, at most {most:.3}",
                sun.as_deref().unwrap_or("not known")
            );
            self.light = (std::time::Instant::now(), 0, 0, 0.0);
        }
        self.to_read = 1 << 16;
        let left = self.resting.next();
        if !left.is_empty() {
            self.leaving.push((FRAMES_ON_THEIR_WAY, left));
        }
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

    /// Nothing is kept from frame to frame any more: the game is somewhere else, or the renderer lost it.
    pub fn start_over(&mut self) {
        self.resting.clear();
    }

    /// Lets go of the textures of what stays. The card must be done with every frame.
    pub fn release(&mut self) {
        self.reflections.clear();
        self.resting.clear();
        let resting = self.resting.next();
        self.leaving.push((1, resting));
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
        let textures = leaving.chain(&self.lasting).map(|texture| texture.0 as usize);
        textures.chain(self.resting.textures()).collect::<HashSet<_>>().len() as u32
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
        crystal: Option<specter_core::glass::Crystal>,
    ) -> Result<bool, String> {
        const MOST: usize = 4096;
        const MOST_VERTICES: u32 = 1 << 18;
        let Some((shape, corners)) = call.shape() else { return Ok(false) };
        // Keep triangle topology for D3DFILL_WIREFRAME. The ray test
        // rejects the open interior, including for shadows and mirrors.
        let wire = self.states[state::FILL] == 2;
        if self.states[state::FILL] == 1 {
            return Ok(false);
        }
        let indexed = call.vertices > 0;
        let vertices = if indexed { call.vertices } else { corners };
        if self.haul.len() >= MOST || vertices > MOST_VERTICES {
            return Ok(false);
        }
        let writes_depth = self.states[state::Z_WRITE] != 0;
        let blend = if wire { Blend::Cutout(0.5) } else { self.blend() };
        let on_top = self.states[state::BIAS] != 0
            || self.states[state::SLOPE_BIAS] != 0
            || (blend != Blend::None && !writes_depth);
        // What was left on the map comes along with all of the map, which is many times as much
        if drawing == Drawing::Lasting && !on_top && !wire {
            return Ok(false);
        }
        let mut wanted = Wanted {
            first_vertex: call.lowest,
            vertices,
            base: call.base,
            first_index: call.first_index,
            indices: if indexed { corners } else { 0 },
            linear: 0b11,
            place: number(PLACE),
            paint: u32::MAX,
            paint_alpha: u32::MAX,
            textures: [std::ptr::null_mut(); TEXTURES],
        };
        let place: Transform = match self.model_at {
            Some(at) => std::array::from_fn(|row| self.constants[(at + row) % CONSTANTS]),
            None => UNMOVED,
        };
        if !wire && known.is_some_and(|known| spent::timed(On::Known, || self.known(known, &place, &wanted)))
        {
            return Ok(false);
        }
        // Games name many more vertices than a draw has corners, and write the same indices somewhere else each time
        let mut indices = call.first_index.into();
        let mut named_all = !indexed;
        if let Some(named) = spent::timed(On::Indices, || self.named(&wanted)) {
            let last = wanted.first_vertex + wanted.vertices;
            if named.lowest >= wanted.first_vertex && named.highest < last {
                wanted.first_vertex = named.lowest;
                wanted.vertices = named.highest - named.lowest + 1;
            }
            indices = named.number;
            named_all = true;
        }
        let (look, over, traits) = spent::timed(On::Looks, || self.look(textures));
        let look = look.map(|look| self.dyed_by_vertices(look));
        let bound = |stage: Option<usize>| {
            stage.and_then(|at| textures.bound.get(at)).copied().unwrap_or(0)
        };
        // Where that cannot be told, the first bound texture that the shader lays on the surface where the vertices
        // say, and that is no picture of which way it leans. Others stay bound for draws that never read them, or are
        // read where the pixel is in the picture: a noise, or the depth there. With no shader of its own, the first.
        // What it shows of a copy of the picture is what lies behind it, seen through it, never a colour of its own:
        // the colour it shows that with is what gets through ([`Through::behind`]), and the texture it is laid with.
        // (nor one that only says where a copy is read: which way it leans, as glass that bends what is behind it is told)
        let copy = |stage: Option<usize>| stage.is_some_and(|at| textures.copied >> at & 1 != 0);
        let pixel = self.shaders.get(&self.pixel_shader);
        let laid = pixel.map(|it| it.code.laid());
        let readings = pixel.map_or(&[][..], |it| &it.readings[..]);
        let copy_movers = readings
            .iter()
            .filter(|reading| copy(Some(reading.sampler)))
            .fold(0_u32, |bits, reading| bits | reading.moved_by);
        let colours = laid.clone().unwrap_or_else(|| (0..textures.bound.len()).collect());
        let mut colours = colours.into_iter().filter(|at| {
            Some(*at) != traits.bumps && !copy(Some(*at)) && copy_movers >> (at & 31) & 1 == 0
        });
        let colour = colours.find(|at| bound(Some(*at)) != 0);
        // A see-through draw like that which lays no texture shows what the game works out from what is there already,
        // as a shade by the depth: as a surface it would come out as something else
        let solid = matches!(blend, Blend::None | Blend::Cutout(_));
        if look.is_none() && laid.is_some() && colour.is_none() && !solid {
            return Ok(false);
        }
        // A display uses the object's own UVs. Water, depth fades and
        // projected reflection passes sample in screen/projector space.
        let display = look.as_ref().filter(|look| {
            solid && !wire && !on_top && !in_front && drawing == Drawing::Usual
                && look.place == Some(PLACE) && look.texture.is_some()
        }).and_then(|look| {
            let at = bound(look.texture);
            // SAFETY: this is a texture bound for this draw on the game thread.
            let (3, [format, usage, _, w, h]) = (unsafe { crate::mean::about(at) })? else { return None };
            if usage & 1 == 0 || !matches!(format, 21 | 22 | 32 | 33) {
                return None;
            }
            if textures.views.contains_key(&at) {
                Some(false)
            } else if copy(look.texture) || (w, h) == textures.frame_size {
                Some(true)
            } else {
                None
            }
        });
        let own = look.as_ref().filter(|look| display.is_some() || !copy(look.texture));
        let stage = own.map_or(colour, |look| look.texture);
        let texture = bound(stage);
        wanted.textures[0] = texture as *mut c_void;
        wanted.place = number(own.and_then(|look| look.place).unwrap_or(PLACE));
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
        // The second of two textures that go over into each other, if its share has room where the alpha would be
        let shader = self.shaders.get(&self.pixel_shader).filter(|_| look.is_some());
        let mix = shader
            .and_then(|shader| shader.code.mix())
            .filter(|mix| bound(Some(mix.texture)) != 0 && (solid || paint_alpha.is_none()));
        if let Some(mix) = mix {
            wanted.textures[1] = bound(Some(mix.texture)) as *mut c_void;
            wanted.paint_alpha = number(mix.by);
        }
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
        // What shows a copy of the picture is caught only where that is what lies behind it, seen through it: anything
        // else would show Specter's own picture, which is not in the copy. Of that, clear matter is caught unless
        // `SPECTER_CLEAR=0`, and the face of a medium only with `SPECTER_THROUGH=1`. (Many only ask a copy how far away
        // things are there, to end softly before them: they show none of it)
        let (mirror, mut through, bent_by) =
            spent::timed(On::Through, || self.light_through(textures));
        let shows_copy = (0..textures.bound.len())
            .any(|stage| textures.copied >> stage & 1 != 0 && self.shows(stage));
        let wanted_through = match (through.behind, through.medium()) {
            (None, _) => false,
            (Some(_), None) => clear_wanted(),
            (Some(_), Some(_)) => through_wanted(),
        };
        let display = display.filter(|_| !mirror && through.medium().is_none());
        if shows_copy && !wanted_through && display.is_none() {
            if self.copies_left.insert(self.pixel_shader) {
                say!(
                    "pixel shader {:x} shows a copy of the picture and is left out: behind {:?}, medium {:?}",
                    self.pixel_shader,
                    through.behind,
                    through.medium().is_some()
                );
            }
            return Ok(false);
        }
        // Once more over the same triangles is the game's way of adding light
        let key = (
            self.vertices.0,
            self.indices,
            self.haul.cameras.len(),
            [self.vertices.1, call.base as u32, call.lowest, corners],
            indices,
            std::array::from_fn(|i| place[i / 4][i % 4].to_bits()),
        );
        let clockwise = self.clockwise();
        if let Some(before) = self.seen.before(&key, clockwise) {
            // The player's own body after all, seen from outside
            if drawing == Drawing::Usual {
                let before = self.haul.caught.get_mut(before).into_iter().flatten();
                before.for_each(|caught| caught.drawing = drawing);
            }
            return Ok(false);
        }
        let first = self.haul.len();
        let clamped = |stage: Option<usize>| {
            const CLAMP: u32 = 3;
            const BORDER: u32 = 4;
            let addresses = stage.and_then(|at| textures.addresses.get(at));
            addresses.copied().unwrap_or_default().map(|address| matches!(address, CLAMP | BORDER))
        };
        let mut finish = self.finish(look.as_ref());
        // Clear matter shows nothing of its own, only what gets through it. Where the game shows the copy of what lies
        // behind it as light of its own (it lights none of it), that light is what gets through: the copy is the light
        if through.behind.is_some()
            && through.medium().is_none()
            && look.as_ref().is_some_and(|look| copy(look.texture))
            && !finish.lit()
            && finish.glows()
        {
            let most = (0..3)
                .map(|i| finish.glow[i].max(finish.glow[i] + finish.glow_by_alpha[i]))
                .fold(1.0, f32::max);
            finish.tint = finish.glow.map(|n| n / most);
            finish.tint_by_alpha = finish.glow_by_alpha.map(|n| n / most);
            (finish.glow, finish.glow_by_alpha) = ([0.0; 3], [0.0; 3]);
        }
        // How solid it is by its texture's alpha, where that alpha is the same all over, is as much all over: a thing that
        // is see-through by as much everywhere, as glass is. So where the vertices' alpha also goes into it, if the
        // vertex shader gives all of them the same, as a material's own see-through handed to it is (that alpha still
        // comes with each vertex, as before)
        let painted = look.as_ref().and_then(|look| look.paint_alpha);
        let painted_evenly = painted.is_none_or(|meaning| self.even_paint_alpha(meaning).is_some());
        if let Some(Alpha::Texture(by)) = look.as_ref().filter(|_| !finish.even).map(|look| look.alpha)
            && painted_evenly
            // SAFETY: what the game has bound is live while it is bound.
            && let Some(alpha) = unsafe { self.means.even_alpha(texture) }
        {
            (finish.alpha, finish.even) = (by * alpha, true);
        }
        if matches!(blend, Blend::Alpha) && !finish.even && self.uneven.len() < UNEVEN_TOLD {
            let alpha = look.as_ref().map(|look| look.alpha);
            // SAFETY: as above.
            let texture_even = unsafe { self.means.even_alpha(texture) };
            if self.uneven.insert((self.pixel_shader, self.vertex_shader, painted_evenly)) {
                say!(
                    "a see-through draw by pixel shader {:x} and vertex shader {:x} is not as much all over: alpha {:?}, \
                     its texture's {:?}, by its vertices' {:?} (the same for all: {})",
                    self.pixel_shader,
                    self.vertex_shader,
                    alpha,
                    texture_even,
                    painted,
                    painted_evenly
                );
            }
        }
        if let Some(dye) = finish.dye
            && self.dyed.insert(self.pixel_shader)
        {
            say!(
                "pixel shader {:x} is dyed by its vertices' colours: {:?} of {:?}",
                self.pixel_shader,
                dye,
                finish.tint
            );
        }
        if let Some(crossed) = look.as_ref().and_then(|look| look.crossed)
            && self.crossed.insert(self.pixel_shader)
        {
            say!(
                "pixel shader {:x} shows its texture's colours crossed, as a mask's: {:?}; so {} {:?}",
                self.pixel_shader,
                crossed,
                if finish.shape { "all of one colour," } else { "grey, by" },
                finish.tint
            );
        }
        self.light.1 += 1;
        if finish.glows() {
            self.light.2 += 1;
            let most = (0..3).map(|i| finish.glow[i].max(finish.glow[i] + finish.glow_by_alpha[i]));
            self.light.3 = most.fold(self.light.3, f32::max);
        }
        finish.clamped = clamped(stage);
        finish.second = mix.map(|mix| mix.part as u8);
        let shines = look.as_ref().map_or(0.0, |look| look.mirrored);
        // Gloss::seen takes the authored coating strength. Shaders may
        // receive a transfer-encoded version of the same coefficient.
        let shines = match self.game {
            Some(game) if shines > 0.0 && shines < 1.0 && game.environment_gamma > 0.0 =>
                shines.powf(1.0 / game.environment_gamma),
            _ => shines,
        };
        // What shows nothing of its own, only what is around it, is a mirror as the game means it: of metal, giving back
        // as much as the game shows of its surroundings (a thing painted with nothing but the game's picture of them)
        // (or only a texture that is black all over, as games bind where a material names none: lit or glowing, that
        // shows nothing either)
        let mean = (solid && shines > 0.0 && texture != 0)
            // SAFETY: what the game has bound is live while it is bound.
            .then(|| unsafe { self.means.of(texture) })
            .flatten();
        let black = mean.is_some_and(|mean| mean[..3].iter().all(|part| *part < 0.01));
        let only_mirrors = solid
            && shines > 0.0
            && (black || (!finish.lit() && !finish.glows()))
            && through.behind.is_none();
        let told = (self.pixel_shader, only_mirrors, shines.to_bits(), mean.is_some());
        if looks_told() && self.told.insert(told) {
            // SAFETY: as above.
            let (about, handed) =
                unsafe { (crate::mean::about(texture), self.means.told(texture)) };
            say!(
                "pixel shader {:x}: {look:?}, {traits:?}; {blend:?}, lit {}, glows {}, mean {mean:?} of {about:?} ({handed}), mirrors only {only_mirrors}",
                self.pixel_shader,
                finish.lit(),
                finish.glows()
            );
        }
        // What shows its surroundings by less than half is no metal but something dark and smooth, as wet ground or
        // polished stone: it gives back what any such surface does, little where looked at straight, nearly all at
        // grazing angles, and the game's mirrored picture says nothing of its own colour
        let metal = shines >= 0.5;
        if only_mirrors {
            finish.tint = if metal { [shines; 3] } else { [0.0; 3] };
            (finish.glow, finish.glow_by_alpha, finish.tint_by_alpha) =
                ([0.0; 3], [0.0; 3], [0.0; 3]);
            wanted.textures[0] = std::ptr::null_mut();
        }
        // A blended surface whose own colour comes out black, but which reads where it is on the screen pictures the
        // game drew in this frame (how far the world behind it is, what a mirrored camera sees), shows what lies behind
        // it as the game blends it over that: it is clear matter, as water and glass are, and its black is none of it.
        // (Where it shows a copy of the picture behind, that is found by what it reads already)
        let composed = through.behind.is_none()
            && matches!(blend, Blend::Alpha | Blend::Premultiplied)
            && (0..3).all(|i| {
                let most = |plain: [f32; 3], by: [f32; 3]| plain[i].max(plain[i] + by[i]);
                most(finish.tint, finish.tint_by_alpha) < BLACK
                    && most(finish.glow, finish.glow_by_alpha) < BLACK
            })
            && self.shaders.get(&self.pixel_shader).is_some_and(|shader| {
                shader.readings.iter().any(|reading| {
                    let texture = bound(Some(reading.sampler));
                    let this_frame = textures.copied >> (reading.sampler & 31) & 1 != 0
                        || textures.painting(texture).is_some();
                    reading.on_screen && texture != 0 && this_frame
                })
            });
        if composed {
            if self.composed.insert(self.pixel_shader) {
                say!(
                    "pixel shader {:x} is clear: blended, black, and made of this frame's pictures",
                    self.pixel_shader
                );
            }
            through.behind = Some(Behind { bent: false, bend: None, taps: 1, spread: 0.0 });
            through.fades = self.fades(textures);
            // (all gets through it but what its face gives back)
            finish.tint = [1.0; 3];
            (finish.glow, finish.glow_by_alpha, finish.tint_by_alpha) =
                ([0.0; 3], [0.0; 3], [0.0; 3]);
            wanted.textures[0] = std::ptr::null_mut();
        }
        finish.gloss = match blend {
            Blend::None | Blend::Cutout(_) if finish.lit() => {
                // What the game paints anew all the time says nothing for long
                let still = |at: usize| {
                    let texture = bound(Some(at));
                    (texture != 0 && !textures.painted.contains(&texture)).then_some(texture)
                };
                let bumps = traits.bumps.and_then(still);
                let by = traits.mirrored_by.filter(|_| shines > 0.0).or(traits.lit_by);
                let mask = by.and_then(|(at, says)| still(at).zip(Some(says)));
                let powers = traits.powers.and_then(|(at, range)| still(at).zip(Some(range)));
                let power = look.as_ref().and_then(|look| look.power);
                let power = power.or(powers.map(|(_, [least, most])| (least * most).sqrt()));
                let shine = Shine { mirrored: shines, by_picture: mask.is_some(), power };
                // (holes count only where the texture says where they are)
                let solid = if finish.even { Blend::None } else { blend };
                let mut clues = Clues::drawn(solid, shine);
                clues.is(Clue::Bumps, bumps.is_some());
                clues.is(Clue::Glows, finish.glows());
                clues.is(Clue::BothSides, clockwise.is_none());
                clues.is(Clue::LiesOn, on_top);
                if self.model_at.is_some() {
                    clues.is(Clue::StandsAlone, place != UNMOVED);
                }
                let bends = self.shaders.get(&self.vertex_shader).and_then(|it| it.bends);
                if let Some(bends) = bends {
                    clues.is(Clue::Bends, bends);
                }
                let (mut gloss, polished) = Gloss::seen(shines, mask.is_some(), power);
                if mask.is_none() {
                    gloss.rough = polished;
                }
                finish.told = Told {
                    leans: bumps.map(|_| traits.leans),
                    mask: mask.map(|(_, says)| says),
                    powers: powers.map(|(_, range)| range),
                    polished,
                    lasts: !textures.painted.contains(&texture),
                    clues,
                };
                let told = [bumps, mask.map(|it| it.0), powers.map(|it| it.0)];
                for (to, texture) in wanted.textures[BASES..].iter_mut().zip(told) {
                    *to = texture.unwrap_or(0) as *mut c_void;
                }
                gloss
            }
            Blend::Alpha | Blend::Premultiplied if shines > 0.0 => Gloss::clear(shines),
            Blend::Alpha if finish.even && (0.03..0.90).contains(&finish.alpha)
                && look.as_ref().and_then(|look| look.power).is_some_and(|p| p >= 16.0)
                && !finish.glows() && !in_front => Gloss::GLASS,
            _ => Gloss::default(),
        };
        if only_mirrors {
            if metal {
                finish.gloss.metal = 1.0;
            } else {
                finish.gloss = Gloss::GLASS;
            }
        }
        // Clear matter gives back light as glass does, whether the game draws that or not
        if through.behind.is_some() && through.medium().is_none() {
            finish.gloss = Gloss::GLASS;
        }
        (finish.mirror, finish.through) = (mirror, through);
        // What bends what is seen through it by a picture of which way it leans has that for its bumps, as a lit surface
        // does: light through it bends by them
        if finish.told.leans.is_none() && through.behind.is_some_and(|behind| behind.bent) {
            let found = bent_by.filter(|(_, by_alpha)| !by_alpha);
            let texture = found.and_then(|(at, _)| textures.bound.get(at).copied());
            if let Some(texture) =
                texture.filter(|texture| *texture != 0 && !textures.painted.contains(texture))
            {
                finish.told.leans = Some(Leans::Down);
                finish.told.clues.is(Clue::Bumps, true);
                wanted.textures[BASES] = texture as *mut c_void;
            }
        }
        // Match normal-alpha coatings only when both inputs really do
        // refer to the same texture. Keep the draw's own per-pixel mask.
        let pane = blend == Blend::Alpha && finish.even;
        let normal_mask = finish.told.mask == Some(Says::Alpha)
            && finish.told.leans.is_some()
            && wanted.textures[BASES] == wanted.textures[BASES + 1];
        if let Some(known) = known
            && drawing == Drawing::Usual && !in_front && !wire && !only_mirrors
            && !mirror && display.is_none() && through.behind.is_none()
            && (shines > 0.0 || pane) && (pane || blend == Blend::None)
            && !finish.glows() && finish.dye.is_none() && finish.second.is_none()
            && finish.told.powers.is_none()
            && (normal_mask || (finish.told.mask.is_none() && finish.told.leans.is_none()))
            && finish.tint_by_alpha == [0.0; 3] && !textures.painted.contains(&texture)
            // SAFETY: the base is still bound. Means uses the cached upload mip.
            && let Some([r, g, b, _]) = unsafe { self.means.of(texture) }
            && let Some(size) = unsafe { crate::mean::size(texture) }
            && let Some((source, coat)) = known.coating(
                size,
                [r, g, b],
                finish.tint,
                if pane { finish.alpha } else { 1.0 },
                pane,
                normal_mask,
            )
        {
            finish.tint = coat.tint.map(crate::mean::light);
            finish.gloss = coat.gloss;
            if let Some(rough) = coat.polished {
                finish.told.polished = rough;
            }
            if pane {
                finish.alpha = coat.alpha;
            } else if !normal_mask {
                // Both use the same inferred detail. A real, independently
                // bound per-pixel mask or normal map remains the draw's own.
                finish.coating = Some(source);
            }
        }
        // As for the still scene, average the *base* in linear light only for
        // continuous dielectric coverage. Do not mix in a camera or a reflection.
        if pane && (0.03..0.90).contains(&finish.alpha)
            && finish.gloss.reflects > 0.0 && finish.gloss.metal == 0.0
            && !mirror && !wire && !in_front && display.is_none()
            && !finish.glows() && through.behind.is_none() && !textures.painted.contains(&texture)
            && finish.dye.is_none() && finish.second.is_none() && finish.tint_by_alpha == [0.0; 3]
            // SAFETY: this is the same bound, live texture as for matching coatings above.
            && let Some([r, g, b, _]) = unsafe { self.means.of(texture) }
        {
            finish.glass_base = Some([r, g, b].map(crate::mean::light));
        }
        if let Some(feedback) = display {
            // Phosphors emit the image. A dielectric cover returns
            // reflections, with no diffuse relighting of the displayed RGB.
            finish = Finish {
                display: true, feedback, tint: [0.0; 3], glow: [1.0; 3], even: true,
                gloss: Gloss::GLASS, clamped: clamped(stage), ..Finish::default()
            };
            if feedback {
                wanted.textures[0] = std::ptr::null_mut();
            }
        }
        if wire {
            let ink = if finish.glows() { finish.glow } else { finish.tint };
            finish = Finish {
                wire: true, even: true, tint: ink, glow: ink,
                gloss: Gloss::MATT, ..Finish::default()
            };
            wanted.textures.fill(std::ptr::null_mut());
        }
        let blend = if let Some(crystal) = crystal.filter(|_| !in_front && !wire && display.is_none()
            && !mirror && through.medium().is_none() && !matches!(blend, Blend::Add | Blend::AddByAlpha))
        {
            finish = Finish {
                crystal: Some(crystal), tint: crystal.transmission(), alpha: 0.0,
                even: true, gloss: crystal.gloss(), ..Finish::default()
            };
            wanted.textures.fill(std::ptr::null_mut());
            Blend::Alpha
        } else {
            blend
        };
        if finish.through != Through::default() {
            trace::note(|| format!("through {:?}", finish.through));
        }
        const ALWAYS: u32 = 8;
        let tested = self.states[state::Z_TEST] != 0 && self.states[state::Z_FUNCTION] != ALWAYS;
        let caught = Caught {
            camera: self.haul.cameras.len() - 1,
            in_front,
            // (what is seen through is not behind it all, however the game keeps how far it is)
            behind: blend == Blend::None && !writes_depth && through.behind.is_none(),
            shape,
            blend,
            finish,
            clockwise,
            on_top,
            biased: self.states[state::BIAS] != 0 || self.states[state::SLOPE_BIAS] != 0,
            same_surface: false,
            // Additive particles on held objects are actual emitters. The
            // overlay glare path is omitted when physical lens glare is on.
            glare: !in_front && !tested && matches!(blend, Blend::Add | Blend::AddByAlpha),
            drawing,
            names: self.names(call, indices, corners, texture),
            place: std::array::from_fn(|row| place[row][3]),
            keep: 0,
        };
        trace::note(|| format!("as {blend:?}, {finish:?}, painted by {paint:?}, {paint_alpha:?}"));
        let mut shown = wanted.textures.iter();
        let may_rest = finish.crystal.is_none() && display.is_none() && over.is_none() && named_all && shown.all(|at| !textures.painted.contains(&(*at as usize)));
        let rest = || self.rest(call, indices, &wanted, &caught);
        match if may_rest { spent::timed(On::Resting, rest) } else { Rest::Moves } {
            Rest::Kept(number) => self.haul.kept.push((number, caught.camera)),
            rest => {
                self.capture(&wanted)?;
                for shown in wanted.textures {
                    self.keep(shown as usize, drawing);
                }
                let keep = if let Rest::Keep(number) = rest { number } else { 0 };
                self.haul.caught.push(Caught { keep, ..caught });
            }
        }
        if let Some(over) = over.filter(|over| bound(over.texture) != 0) {
            wanted.textures = only(bound(over.texture) as *mut c_void);
            wanted.place = number(over.place.unwrap_or(PLACE));
            self.capture(&wanted)?;
            self.keep(bound(over.texture), drawing);
            let finish = Finish { clamped: clamped(over.texture), ..self.finish(Some(&over)) };
            let names = self.names(call, indices, corners, bound(over.texture));
            // This layer comes from the same shader invocation and vertices.
            // Order it as paint without moving it towards the main camera.
            let second = Caught {
                blend: Blend::Alpha, on_top: true, same_surface: true, finish, names, ..caught
            };
            self.haul.caught.push(second);
        }
        self.seen.keep(key, clockwise, first..self.haul.len());
        Ok(true)
    }

    /// Which vertices the indices of a draw name, where it has any.
    fn named(&self, wanted: &Wanted) -> Option<Named> {
        type Indices = unsafe extern "system" fn(*mut c_void, u32, u32, *mut Named) -> i32;
        if wanted.indices == 0 {
            return None;
        }
        let indices = dxvk::function("specter_indices\0")?;
        let mut named = Named::default();
        // SAFETY: the device is live in its own calls, and the function has this signature.
        let read = unsafe {
            let indices = std::mem::transmute::<*const c_void, Indices>(indices);
            indices(self.device.0, wanted.first_index, wanted.indices, &mut named)
        };
        (read != 0).then_some(named)
    }

    /// Whether a draw is the same as it was for some time: that its vertices come out where they did, and look as they did.
    fn rest(&mut self, call: &Call, indices: u64, wanted: &Wanted, caught: &Caught) -> Rest {
        type Sources = unsafe extern "system" fn(*mut c_void, *mut Asked) -> u64;
        let Caught { blend, finish, on_top, glare, behind, in_front, drawing, .. } = caught;
        let in_eye = self.haul.cameras.get(caught.camera).is_none_or(|(_, in_eye)| *in_eye);
        if *on_top || *glare || *behind || *in_front || in_eye || *drawing != Drawing::Usual {
            return Rest::Moves;
        }
        // The game draws into what it shows, or looks for the viewer in it
        if finish.mirror {
            return Rest::Moves;
        }
        let Some(shader) = self.shaders.get(&self.vertex_shader) else { return Rest::Moves };
        let part = finish.second.map_or(3, usize::from);
        let outputs =
            [(wanted.place, 0..2), (wanted.paint, 0..3), (wanted.paint_alpha, part..part + 1)];
        let needs = self.needs.entry((self.vertex_shader, outputs.clone())).or_default();
        let constants = &self.constants[..];
        let none = |row: usize, i: usize| constants.get(row).is_some_and(|row| row[i] == 0.0);
        let fits = |one: &Needs| one.none.iter().all(|(row, i, was)| none(*row, *i) == *was);
        let at = needs.iter().position(fits).unwrap_or_else(|| {
            // (where those that decide change all the time)
            const MOST: usize = 16;
            if needs.len() >= MOST {
                needs.clear();
            }
            needs.push(Needs::of(shader, outputs, self.picture_at, self.game.is_none(), none));
            needs.len() - 1
        });
        let Some(needed) = &needs[at].needed else { return Rest::Moves };
        let place = match needed.combined {
            Some(at) => {
                let four = |at: usize| constants.get(at..at + 4).and_then(|it| it.try_into().ok());
                let found = four(at).zip(four(self.picture_at));
                let Some(place) = found.and_then(|(both, picture)| standing(both, picture)) else {
                    return Rest::Moves;
                };
                Some(place)
            }
            None => None,
        };
        let Some(sources) = dxvk::function("specter_sources\0") else { return Rest::Moves };
        let ((usage, index), stride) = needed.reach.unwrap_or(((u8::MAX, 0), 0));
        let mut asked = Asked {
            inputs: needed.inputs.as_ptr(),
            budget: &mut self.to_read,
            input_count: needed.inputs.len() as u32,
            first_vertex: call.base.wrapping_add_unsigned(wanted.first_vertex) as u32,
            vertices: wanted.vertices,
            usage: usage.into(),
            index: index.into(),
            reach: 0,
        };
        // SAFETY: the device is live in its own calls, the function has this signature, and all that is asked with lives.
        let sources = unsafe {
            let sources = std::mem::transmute::<*const c_void, Sources>(sources);
            sources(self.device.0, &mut asked)
        };
        if sources == 0 {
            return Rest::Moves;
        }
        let reach = match asked.reach {
            _ if needed.reach.is_none() => CONSTANTS,
            u32::MAX => CONSTANTS,
            reach => reach as usize * stride,
        };
        self.parts.clear();
        self.parts.extend_from_slice(&needed.parts);
        let picked = needed.picked.iter().map(|rows| rows.start..(rows.end + reach).min(CONSTANTS));
        self.parts.extend(picked.map(|rows| (rows, true)));
        let (blend, how) = match *blend {
            Blend::None => (0, 0.0),
            Blend::Cutout(least) => (1, least),
            Blend::Alpha => (2, 0.0),
            Blend::Premultiplied => (3, 0.0),
            Blend::AddByAlpha => (4, 0.0),
            Blend::Add => (5, 0.0),
            Blend::Multiply(by) => (6, by),
        };
        let what = [
            sources,
            shader.number,
            u64::from(call.kind) << 32 | u64::from(call.count),
            u64::from(call.base as u32) << 32 | u64::from(wanted.first_vertex),
            indices,
            u64::from(wanted.place) << 32 | u64::from(wanted.paint),
            u64::from(wanted.paint_alpha) << 32 | u64::from(self.states[state::CULL]),
            (blend as u64) << 32 | u64::from(f32::to_bits(how)),
        ];
        let textures = wanted.textures.map(|texture| texture as usize);
        let shown = textures.map(|texture| texture as u64);
        let hash = hash(what.into_iter().chain(shown).chain(finish.numbers().map(u64::from)));
        let rows = Rows { constants, parts: &self.parts, place };
        self.resting.meet(hash, &rows, wanted.vertices, textures)
    }

    /// What a draw is known by in the next frame. Vertices the game makes anew for each frame are somewhere else then, so
    /// there is a second name without their place.
    fn names(&self, call: &Call, indices: u64, corners: u32, texture: usize) -> [u64; 2] {
        let (buffer, offset, stride) = self.vertices;
        let side = Passes::side(self.clockwise()) as u64;
        let what = [texture as u64, self.vertex_shader as u64, side << 32 | u64::from(corners)];
        let lies =
            [buffer as u64, self.indices as u64, u64::from(offset) << 32 | u64::from(stride)];
        let begins = [u64::from(call.base as u32) << 32 | u64::from(call.lowest), indices];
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
        spent::timed(On::Captures, || self.capture_now(wanted))
    }

    fn capture_now(&self, wanted: &Wanted) -> Result<(), String> {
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

    /// What the bound shaders say of light that goes through what is drawn now; whether it shows a picture the game
    /// drew with a mirrored camera; and where it bends what is seen through it, which texture says by how much
    /// (`shader::bends_by`).
    fn light_through(&mut self, textures: &Textures) -> (bool, Through, Option<(usize, bool)>) {
        let (mut mirror, mut found, mut bent_by) = (false, Through::default(), None);
        if let Some(shader) = self.shaders.get(&self.pixel_shader)
            && let Some((camera, _)) = self.haul.cameras.last()
        {
            let mut shown = shader.code.textures().iter().filter_map(|at| textures.bound.get(*at));
            let reflections = &mut self.reflections;
            mirror = shown.any(|&texture| {
                if texture == 0 || !textures.painted.contains(&texture) {
                    return false;
                }
                let key = (shader.number, texture);
                if textures.mirror(texture, camera) {
                    reflections.insert(key);
                    return true;
                }
                // A fresh picture from the main camera replaces the reflection.
                if textures.drawn_by(texture, camera) {
                    reflections.remove(&key);
                    return false;
                }
                reflections.contains(&key)
            });
            const MOST: usize = 1 << 12;
            let constants = &self.pixel_constants[..];
            let (code, readings) = (&shader.code, &shader.readings[..]);
            let ways =
                self.shaders.get(&self.vertex_shader).map_or(&[][..], |vertex| &vertex.apart);
            let vertex = (ways, &self.constants[..]);
            let means = &mut self.means;
            // (what they are worked out of: the constants it reads)
            let rows =
                code.reads().iter().map(|at| constants.get(*at).copied().unwrap_or_default());
            let read = hash(rows.flatten().map(|n| u64::from(n.to_bits())));
            let behinds = &mut self.behinds;
            if behinds.len() >= MOST {
                behinds.clear();
            }
            let mut behind_of = |copies: &[through::Copied]| {
                let shown = copies.iter().flat_map(|(at, (width, height))| {
                    [*at as u64, u64::from(*width), u64::from(*height)]
                });
                let key = (shader.number, hash(std::iter::once(read).chain(shown)));
                *behinds.entry(key).or_insert_with(|| {
                    spent::timed(On::ThroughAnew, || {
                        through::behind(code, readings, constants, copies)
                    })
                })
            };
            found = through::through(
                code,
                readings,
                constants,
                vertex,
                camera,
                textures,
                means,
                &mut behind_of,
            );
            if found.behind.is_some_and(|behind| behind.bent) {
                let on_screen = readings.iter().filter(|reading| reading.on_screen);
                let movers = on_screen.fold(0, |bits, reading| bits | reading.moved_by);
                if self.bends.len() >= MOST {
                    self.bends.clear();
                }
                let key = (shader.number, read, movers);
                bent_by = *self.bends.entry(key).or_insert_with(|| {
                    spent::timed(On::ThroughAnew, || bends_by(code, constants, movers))
                });
            }
        }
        let model = self.shaders.get(&self.pixel_shader).map(|shader| shader.code.model());
        found.fog_eye = through::fog(&self.states, model);
        (mirror, found, bent_by)
    }

    /// The look, dyed where the vertex shader makes the colours its vertices are given over into others, as from a mask
    /// whose red, green and blue say how much of each of three colours there is (then those are no colours to see): as
    /// the pixel shader shows the colours it gives out, so many times them.
    /// The alpha the vertex shader gives every vertex as `meaning`, where it is the same for all of them.
    fn even_paint_alpha(&mut self, meaning: Meaning) -> Option<f32> {
        /// How many of those are kept at most.
        const MOST: usize = 1 << 12;
        let vertex = self.shaders.get(&self.vertex_shader)?;
        let pair = (self.vertex_shader, meaning);
        let slice = self.slices.entry(pair).or_insert_with(|| vertex.code.slice_to(meaning));
        let (code, rows) = slice.as_ref()?;
        let constants = &self.constants[..];
        let row = |at: &usize| constants.get(*at).copied().unwrap_or_default();
        let numbers = rows.iter().flat_map(row).map(|n| u64::from(n.to_bits()));
        if self.vertex_alphas.len() >= MOST {
            self.vertex_alphas.clear();
        }
        let key = (self.vertex_shader, meaning, hash(numbers));
        *self.vertex_alphas.entry(key).or_insert_with(|| vertex_alpha(code, constants, meaning))
    }

    fn dyed_by_vertices(&mut self, mut look: Look) -> Look {
        /// How many of what vertex shaders make of the colours, by their constants, are kept at most.
        const MOST: usize = 1 << 12;
        let painted = look.paint.filter(|_| look.dye.is_none() && look.texture.is_some());
        let (Some(paint), Some(vertex)) = (painted, self.shaders.get(&self.vertex_shader)) else {
            return look;
        };
        let pair = (self.vertex_shader, paint);
        let slice = self.slices.entry(pair).or_insert_with(|| vertex.code.slice_to(paint));
        let Some((code, rows)) = slice else { return look };
        let constants = &self.constants[..];
        let row = |at: &usize| constants.get(*at).copied().unwrap_or_default();
        let numbers = rows.iter().flat_map(row).map(|n| u64::from(n.to_bits()));
        if self.vertex_dyes.len() >= MOST {
            self.vertex_dyes.clear();
        }
        let key = (self.vertex_shader, paint, hash(numbers));
        let made =
            self.vertex_dyes.entry(key).or_insert_with(|| vertex_dye(code, constants, paint));
        let Some(corners) = *made else { return look };
        if self.vertex_dyed.insert(self.vertex_shader) {
            say!(
                "vertex shader {:x} makes its vertices' colours over, as a mask's: {:?}",
                self.vertex_shader,
                corners
            );
        }
        let tint = look.tint.plain;
        look.dye = Some(corners.map(|corner| std::array::from_fn(|i| tint[i] * corner[i])));
        look
    }

    /// How the clear surface drawn now fades what is behind it by how deep that lies, as the face of water does (see
    /// [`fades`]): by a picture of this frame it reads where it is on the screen. Its colour as light.
    fn fades(&mut self, textures: &Textures) -> Option<([f32; 3], f32)> {
        /// How many are kept at most.
        const MOST: usize = 1 << 10;
        let pixel = self.shaders.get(&self.pixel_shader)?;
        let paints = self.shaders.get(&self.vertex_shader).map_or(&[][..], |it| &it.paints[..]);
        let constants = &self.pixel_constants[..];
        let rows =
            pixel.code.reads().iter().map(|at| constants.get(*at).copied().unwrap_or_default());
        let key = (self.pixel_shader, hash(rows.flatten().map(|n| u64::from(n.to_bits()))));
        if self.fades.len() >= MOST {
            self.fades.clear();
        }
        let fade = *self.fades.entry(key).or_insert_with(|| {
            let this_frame = |sampler: usize| {
                let texture = textures.bound.get(sampler).copied().unwrap_or_default();
                let copied = textures.copied >> (sampler & 31) & 1 != 0;
                texture != 0 && (copied || textures.painting(texture).is_some())
            };
            let mut readings =
                pixel.readings.iter().filter(|it| it.on_screen && this_frame(it.sampler));
            readings.find_map(|it| fades(&pixel.code, constants, paints, it.sampler))
        });
        let fade = fade?;
        if self.faded.insert(self.pixel_shader) {
            say!(
                "pixel shader {:x} is the face of what fades what is in it by how deep: {fade:?}",
                self.pixel_shader
            );
        }
        let linear = self.states[state::CURVE_WRITE] != 0;
        let light = |v: f32| if linear { v } else { v.clamp(0.0, 1.0).powf(2.2) };
        Some((fade.color.map(light), fade.half))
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
        let (mut tint, mut tint_by_alpha) = both(look.tint);
        // A dyed one has its colour where its vertices' red, green and blue are nothing, and where each of them is
        // full: as light, each. Its tint is the most of those, and they are shares of that
        let dyes = look.dye.map(|tints| tints.map(|tint| light(tint.map(|n| n.max(0.0)))));
        // (where all of it is nothing, nothing was worked out)
        let dyes = dyes.filter(|dyes| dyes.as_flattened().iter().any(|n| *n > 0.0));
        if let Some(dyes) = dyes {
            tint = std::array::from_fn(|i| dyes.iter().fold(0.0, |most, dye| dye[i].max(most)));
        }
        // No surface gives back more light than it gets. What is beyond that is how the game writes down its light
        let most = (0..3).map(|i| tint[i].max(tint[i] + tint_by_alpha[i])).fold(1.0, f32::max);
        let dye = dyes.map(|dyes| {
            dyes.map(|dye| {
                std::array::from_fn(|i| if tint[i] > 0.0 { dye[i] / tint[i] } else { 0.0 })
            })
        });
        (tint, tint_by_alpha) = (tint.map(|n| n / most), tint_by_alpha.map(|n| n / most));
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
            dye,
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
            textures: only(texture.0),
        })?;
        self.haul.sky = true;
        Ok(())
    }

    /// Hands over what was caught since the last time; DXVK's own list has to go the same way.
    pub fn haul(&mut self) -> Haul {
        self.seen.0.clear();
        self.tries = TRIES;
        {
            let check = &mut self.check;
            check.left = if check.every == 1 { u32::MAX } else { CHECKS };
            check.frames += 1;
            if check.frames.is_multiple_of(1024) {
                let otherwise: u64 = check.otherwise.values().sum();
                let mut most: Vec<(u64, u64)> =
                    check.otherwise.iter().map(|(s, n)| (*n, *s)).collect();
                most.sort_unstable_by(|a, b| b.cmp(a));
                most.truncate(8);
                let parts = self.learned.values().flat_map(|learned| &learned.parts);
                let let_go = parts.filter(|part| **part == Piece::LetGo).count();
                say!(
                    "look check: {} of {} found again worked out anew, {otherwise} of them came out otherwise, in {} \
                     pixel shaders \
                     (times, shader: {most:?}); {let_go} parts of constants let go of",
                    check.again,
                    check.found,
                    check.otherwise.len()
                );
            }
        }
        self.haul.folded_normals = self.game.is_some_and(|game| game.folded_normals);
        self.haul.renewed |= std::mem::take(&mut self.stale);
        self.haul.gone = self.resting.gone();
        self.haul.sun = self.suns.sun();
        std::mem::take(&mut self.haul)
    }

    /// Lets go of these kept things, so that the game's next draws of them are caught anew.
    pub fn again(&mut self, numbers: &[u32]) {
        self.resting.undo(numbers);
    }

    /// Lets go of what was caught, here and in DXVK.
    pub fn forget(&mut self) {
        type Capture = unsafe extern "system" fn(*mut c_void, *const Wanted) -> i32;
        let haul = self.haul();
        // What was to be shown from now on never came to the renderer
        self.stale = haul.renewed;
        let keep = haul.caught.iter().map(|caught| caught.keep).filter(|number| *number != 0);
        self.resting.undo(&keep.collect::<Vec<_>>());
        self.resting.not_told(haul.gone.clone());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_a_model_stands() {
        let times = |a: [[f32; 4]; 4], b: [[f32; 4]; 4]| -> [[f32; 4]; 4] {
            std::array::from_fn(|row| {
                std::array::from_fn(|i| (0..4).map(|k| a[row][k] * b[k][i]).sum::<f32>())
            })
        };
        // (as a game had it)
        let picture = [
            [-0.314_543_55, -0.544_724_9, 0.0, 2451.2],
            [-0.201_391_61, 0.116_290_67, 1.094_362_7, 2145.1],
            [0.847_167_85, -0.489_184_98, 0.207_883_7, -1966.4],
            [0.847_078_26, -0.489_133_27, 0.207_861_72, -1963.2],
        ];
        let model = [
            [0.6, -0.8, 0.0, 2926.0],
            [0.8, 0.6, 0.0, -795.0],
            [0.0, 0.0, 1.0, -1338.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let found = standing(times(picture, model), picture).expect("a plain place");
        for (row, (found, model)) in found.iter().zip(model).enumerate() {
            for i in 0..4 {
                let most = if i == 3 { 0.01 } else { 2e-6 };
                assert!((found[i] - model[i]).abs() < most, "{row} {i}: {} {}", found[i], model[i]);
            }
        }
        assert_eq!(standing([[0.0; 4]; 4], [[0.0; 4]; 4]), None);
    }

    #[test]
    fn what_is_moved_with_a_world_beside_is_not_kept() {
        let code = crate::shader::tests::lit();
        let (paints, matrices, bends) = (code.paints(), code.matrices(), code.bends());
        let shader = Shader {
            number: 1,
            code,
            paints,
            matrices,
            bends,
            readings: Vec::new(),
            apart: Vec::new(),
        };
        let nothing = [(u32::MAX, 0..2), (u32::MAX, 0..3), (u32::MAX, 3..4)];
        let needs = Needs::of(&shader, nothing, 4, true, |_, _| false);
        let needed = needs.needed.expect("plain");
        assert_eq!(needed.combined, None);
        assert_eq!(needed.parts, [(3..4, false), (12..15, true)]);
        let mut resting = Resting::default();
        let mut constants = [[0.0; 4]; CONSTANTS];
        constants[3] = [1.0; 4];
        constants[12..15].copy_from_slice(&[
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]);
        let meet = |resting: &mut Resting, hash: u64, constants: &[[f32; 4]]| {
            let rows = Rows { constants, parts: &needed.parts, place: None };
            resting.meet(hash, &rows, 100, [0; specter_render::TEXTURES])
        };
        let mut kept = false;
        for frame in 0..100 {
            // On its way, and another that stays
            let mut moved = constants;
            moved[12][3] = frame as f32;
            assert_eq!(meet(&mut resting, 1, &moved), Rest::Moves);
            kept |= meet(&mut resting, 2, &constants) != Rest::Moves;
            resting.next();
        }
        assert!(kept);
    }

    #[test]
    fn sides_of_the_same_triangles() {
        let key = |at| (at, 0, 0, [0; 4], 0, [0; 12]);
        let (one, other) = (Some(false), Some(true));
        let mut passes = Passes::default();
        // The inside of something, then its outside, and more light over that
        passes.keep(key(1), one, 0..1);
        assert_eq!(passes.before(&key(1), other), None);
        passes.keep(key(1), other, 1..2);
        assert_eq!(passes.before(&key(1), one), Some(0..1));
        assert_eq!(passes.before(&key(1), other), Some(1..2));
        assert!(passes.before(&key(1), None).is_some());
        // Both sides at once are either of them
        passes.keep(key(2), None, 2..3);
        assert_eq!(
            [one, other, None].map(|side| passes.before(&key(2), side)),
            [2; 3].map(|n| Some(n..n + 1))
        );
        assert_eq!(passes.before(&key(3), None), None);
    }
}
