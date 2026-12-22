//! What every frame shares: the lists of textures and materials, and the scenes that stand still. Loading fills it on a
//! thread of its own while frames are drawn.

use crate::geometry::{self, Geometry, PartMaterial, Placed};
use crate::gpu::{self, Buffer, Gpu, Held, Image, Work};
use crate::grain::Grains;
use crate::learned::{self, Fine, Net, Thought};
use crate::light::{self, Lights};
use crate::matter::{self, Kept, Matter, Named, Sources, Want, Worn};
use crate::moving::{BASES, Drawn};
use crate::shelf::{self, Shelf};
use crate::through::Through;
use crate::{Error, Result, textures};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::clues::{Clue, Clues, Shape};
use specter_core::levels::Levels;
use specter_core::say;
use specter_core::scene::{
    Blend, Gloss, Glow, Layer, Leans, Material, Mesh, Part, Polish, Says, Scene, Texture,
};
use specter_core::spectral::Bands;
use specter_core::{glass, optics, solid};
use std::collections::{HashMap, VecDeque};
use std::mem::offset_of;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuMaterial {
    tint: [f32; 3],
    alpha: f32,
    glow: [f32; 3],
    cutout: f32,
    base: i32,
    base2: i32,
    flags: u32,
    /// In what begins at this surface: how much more it takes of light over each unit of length than pure water does, of
    /// every wavelength alike (`optics::dissolved`). (Of a clear solid, see [`GpuMaterial::solid`])
    more: f32,
    /// What the two above have more where the texture's alpha is full. Of a medium, which has neither: the way into it, one
    /// long, where one way is it for all its triangles (a draw the capture found to be the face of one); else nothing,
    /// and its triangles' sides and `flag::LEAVING` say it.
    tint_by_alpha: [f32; 3],
    /// How it mirrors, a byte each: how rough, how much it reflects, how much of it is metal.
    gloss: u32,
    glow_by_alpha: [f32; 3],
    /// What is known of each place on it, and on its second texture.
    maps: Maps,
    /// How bright its own light is where that is white.
    pub(crate) bright: f32,
    maps2: Maps,
    /// The texture that says where the second begins, or -1.
    mixed: i32,
    /// What was known of both until `since`.
    maps_before: Maps,
    maps2_before: Maps,
    since: f32,
    /// What lies over its textures, or -1; how often for each time that they do, and how much of it counts.
    detail: i32,
    often: f32,
    detailed: f32,
    /// A clear solid's index, exactly (a byte of `gloss` says it in steps of 0.03); 0: as that says.
    eta: f32,
}

/// The numbers of the pictures of a surface in the list of textures: which way it leans and what it is like, in one; how
/// high it is and what its grain is, in another; and its colours drawn finer, with how much finer, as shaders/scene.slang
/// says.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct Maps {
    both: u32,
    heights: u32,
    fine: u32,
}

impl Maps {
    /// The last number in the list is never one of a map.
    const NO_MAP: u32 = 0xffff;
    pub const NONE: Maps = Maps { both: u32::MAX, heights: u32::MAX, fine: u32::MAX };

    fn new([bumps, stuff, heights, grain]: [Option<u32>; 4], fine: Option<(u32, Fine)>) -> Self {
        let number = |one: Option<u32>| one.unwrap_or(Self::NO_MAP) & 0xffff;
        let two = |low, high| number(low) | number(high) << 16;
        let fine = fine.map_or(u32::MAX, |(image, fine)| {
            let twice = if fine.half { 1 } else { 2 };
            number(Some(image)) | u32::from(fine.heights) << 16 | twice << 17
        });
        Maps { both: two(bumps, stuff), heights: two(heights, grain), fine }
    }

    pub(crate) fn has(self, number: u32) -> bool {
        let all = [self.both, self.heights].map(|both| [both & 0xffff, both >> 16]);
        let all = all.as_flattened().iter().copied().chain([self.fine & 0xffff]);
        number != Self::NO_MAP && all.into_iter().any(|one| one == number)
    }

    pub fn drawn_finer(self) -> bool {
        self.fine & 0xffff != Self::NO_MAP
    }

    /// The same, but for which way it leans: nothing of what it is like, how high it is or its colours drawn finer.
    fn leaning_only(self) -> Maps {
        Maps { both: self.both & 0xffff | Self::NO_MAP << 16, ..Self::NONE }
    }

    /// The same, with its colours drawn finer by another picture, as finely: this number in the list.
    pub(crate) fn finer_by(self, number: u32) -> Option<Maps> {
        let fine = (self.fine & !0xffff) | (number & 0xffff);
        self.drawn_finer().then_some(Maps { fine, ..self })
    }
}

/// A texture of the game's, and the layout it is in.
pub type Shown = (vk::ImageView, vk::ImageLayout);

/// What a surface does with its texture, as far as the game's own shader says.
#[derive(Debug, Clone, Copy)]
pub struct Finish {
    /// Explicit physical material, independent of the game's fallback blending.
    pub crystal: Option<glass::Crystal>,
    /// Mean linear base colour of a uniform transparent coating, only used for volume absorption.
    pub glass_base: Option<[f32; 3]>,
    /// Its share of the light that falls on it, over the texture's colour; all of these as light, not on a curve.
    pub tint: [f32; 3],
    /// The light it gives itself, over the texture's colour.
    pub glow: [f32; 3],
    /// How much more of both there is where the texture's alpha is full; less than nothing: how much less.
    pub tint_by_alpha: [f32; 3],
    pub glow_by_alpha: [f32; 3],
    pub alpha: f32,
    /// The texture's alpha does not say how solid it is.
    pub even: bool,
    /// Its colours say nothing: it is all white.
    pub shape: bool,
    /// Raster fill mode requests just the triangle edges.
    pub wire: bool,
    /// Display the completed frame on a surface with ordinary model UVs.
    pub feedback: bool,
    /// An emissive display with a glass cover, including independent cameras.
    pub display: bool,
    /// Matching scene material for the inferred surface maps only.
    pub coating: Option<u32>,
    /// Its second texture shows as much over the first as one part of its vertices' alpha says: this one.
    pub second: Option<u8>,
    /// Across and down, the texture's edge goes on for ever instead of the texture starting again.
    pub clamped: [bool; 2],
    /// The colours of its vertices are light, not on the screen's curve.
    pub linear_paint: bool,
    /// It shows what it reflects, and the game has drawn a picture of that.
    pub mirror: bool,
    pub gloss: Gloss,
    pub told: Told,
    /// What it says of light that goes through it.
    pub through: Through,
    /// Its vertices' red, green and blue say how much of each of three dyes it has, not how bright it is: its colour
    /// where they are nothing, then where each of them is full, as shares of `tint` (which is the most of those).
    pub dye: Option<[[f32; 3]; 4]>,
}

/// What other textures than that with its colours say of a surface.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Told {
    /// The first of them: which way it leans.
    pub leans: Option<Leans>,
    /// The second: where it is polished.
    pub mask: Option<Says>,
    /// The red of the third: to which power highlights are taken there, from where it is nothing to where it is full.
    pub powers: Option<[f32; 2]>,
    /// How rough it is where it is polished, if that does not say so.
    pub polished: f32,
    /// Its colours stay as they are, so that it is worth looking at them closely.
    pub lasts: bool,
    /// What the way it is drawn tells of what it is made of.
    pub clues: Clues,
}

impl Told {
    fn numbers(&self) -> impl Iterator<Item = u32> + use<> {
        let Told { leans, mask, powers, polished, lasts, clues } = *self;
        let kinds = [leans.map(|kind| kind as u32), mask.map(|says| says as u32)];
        let kinds = kinds
            .into_iter()
            .fold(u32::from(lasts), |all, one| all << 8 | one.map_or(0, |one| one + 1));
        let [least, most] = powers.unwrap_or_default().map(f32::to_bits);
        [kinds, least, most, polished.to_bits()].into_iter().chain(clues.numbers())
    }
}

impl Finish {
    /// Light that falls on it comes back.
    pub fn lit(&self) -> bool {
        (0..3).any(|i| self.tint[i].max(self.tint[i] + self.tint_by_alpha[i]) > 0.0)
    }

    /// It has light of its own.
    pub fn glows(&self) -> bool {
        (0..3).any(|i| self.glow[i].max(self.glow[i] + self.glow_by_alpha[i]) > 0.0)
    }

    /// All of it in plain numbers, to tell whether two are the same.
    pub fn numbers(&self) -> impl Iterator<Item = u32> + use<> {
        let Finish { tint, glow, tint_by_alpha, glow_by_alpha, alpha, gloss, .. } = *self;
        let dye = self.dye.unwrap_or_default();
        let colors = [tint, glow, tint_by_alpha, glow_by_alpha].into_iter().chain(dye).flatten();
        let [u, v] = self.clamped;
        let yes = [self.even, self.shape, u, v, self.linear_paint, self.mirror, self.dye.is_some()];
        let yes = yes.into_iter().fold(0, |all, one| all << 1 | u32::from(one));
        let yes = yes | self.second.map_or(0, |part| 1 + u32::from(part)) << 8
            | u32::from(self.wire) << 18 | u32::from(self.feedback) << 19 | u32::from(self.display) << 20;
        let rest = [alpha, gloss.reflects, gloss.rough, gloss.metal];
        let optical = self.crystal.map(|c| [u32::from(c.ior), c.dispersion.to_bits(), c.saturation.to_bits(),
            c.depth.to_bits(), c.roughness.to_bits(), c.tint[0].to_bits(), c.tint[1].to_bits(), c.tint[2].to_bits()]);
        let numbers = colors.chain(rest).map(f32::to_bits).chain([yes]).chain(optical.into_iter().flatten());
        numbers.chain(self.glass_base.into_iter().flatten().map(f32::to_bits))
            .chain([self.coating.unwrap_or(u32::MAX)]).chain(self.told.numbers()).chain(self.through.numbers())
    }
}

impl Default for Finish {
    fn default() -> Self {
        Finish {
            crystal: None,
            glass_base: None,
            tint: [1.0; 3],
            glow: [0.0; 3],
            tint_by_alpha: [0.0; 3],
            glow_by_alpha: [0.0; 3],
            alpha: 1.0,
            even: false,
            shape: false,
            wire: false,
            feedback: false,
            display: false,
            coating: None,
            second: None,
            clamped: [false; 2],
            linear_paint: false,
            mirror: false,
            gloss: Gloss::default(),
            told: Told::default(),
            through: Through::default(),
            dye: None,
        }
    }
}

mod flag {
    pub const OPENING: u32 = 1;
    pub const CUTOUT: u32 = 2;
    pub const ALPHA: u32 = 4;
    pub const ADD: u32 = 8;
    pub const MULTIPLY: u32 = 32;
    pub const EVEN: u32 = 128;
    pub const PREMULTIPLIED: u32 = 256;
    pub const CLAMPED_U: u32 = 512;
    pub const CLAMPED_V: u32 = 1024;
    pub const MIRROR: u32 = 2048;
    pub const MEDIUM: u32 = 4096;
    pub const LEAVING: u32 = 8192;
    /// And it is a clear solid, which holds what it takes of light elsewhere ([`GpuMaterial::solid`]).
    pub const SOLID: u32 = 64;
    /// A pane of clear matter: it shows nothing of its own, and its colours are what gets through it.
    pub const CLEAR: u32 = 16;
    pub const FOUND: u32 = 16384;
    pub const DRIFTS: u32 = 32768;
    pub const SHAPE: u32 = 65536;
    pub const WIRE: u32 = 131072;
    pub const FEEDBACK: u32 = 262144;
    pub const DISPLAY: u32 = 524288;
}

/// A colour from the screen's curve to light.
fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn blend_flags(blend: Blend) -> u32 {
    match blend {
        Blend::None => 0,
        Blend::Cutout(_) => flag::CUTOUT,
        Blend::Alpha => flag::ALPHA,
        Blend::Premultiplied => flag::ALPHA | flag::PREMULTIPLIED,
        Blend::AddByAlpha => flag::ADD | flag::ALPHA,
        Blend::Add => flag::ADD,
        Blend::Multiply(_) => flag::MULTIPLY,
    }
}

/// `gloss` of a material.
fn pack_gloss(gloss: &Gloss) -> u32 {
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    u32::from_le_bytes([byte(gloss.rough), byte(gloss.reflects), byte(gloss.metal), 0])
}

/// How wide at most, as an angle, shaders/scene.slang's `frostOf` takes the top byte of a material's gloss for.
const FROST_MOST: f32 = 0.5;

/// How wide, as an angle, the game blurs what is seen through clear matter, as frosted glass does: in that top byte.
/// (About: from how far apart it reads its copy of what is behind, in shares of the picture's width where w is 1, as
/// seen from the middle of the picture)
fn frost(draw: &Drawn) -> u32 {
    let blurs = draw.finish.through.behind.filter(|behind| behind.taps > 1);
    let Some(behind) = blurs else { return 0 };
    let angle = behind.spread * 2.0 * draw.camera.tangent[0];
    (angle / FROST_MOST * 255.0).round().clamp(0.0, 255.0) as u32
}

/// The number that goes with a way to blend.
fn strength(blend: Blend) -> f32 {
    match blend {
        Blend::Cutout(least) => least,
        // Compressed half-grey in a double-modulate decal can decode
        // slightly below neutral. Normalize once at material upload so
        // the clear border cannot darken every path crossing the quad.
        Blend::Multiply(by) if by >= 2.0 => by / 0.935,
        Blend::Multiply(by) => by,
        _ => 0.0,
    }
}

impl GpuMaterial {
    /// Of something the game draws, with a texture of its own, in a world of so many units to a metre.
    pub fn moving(
        [texture, second]: [Option<u32>; BASES],
        worn: &Worn,
        draw: &Drawn,
        levels: Levels,
        units_per_meter: f32,
    ) -> Self {
        let Drawn { finish, blend, .. } = draw;
        let medium = draw.medium();
        let clear = draw.clear();
        let mut flags = blend_flags(*blend);
        for (on, bit) in [
            (finish.even, flag::EVEN),
            (finish.shape, flag::SHAPE),
            (finish.wire, flag::WIRE),
            (finish.feedback, flag::FEEDBACK),
            (finish.display, flag::DISPLAY),
            (finish.clamped[0], flag::CLAMPED_U),
            (finish.clamped[1], flag::CLAMPED_V),
            // (the face of a medium mirrors as such a face does)
            (finish.mirror && medium.is_none(), flag::MIRROR),
            (medium.is_some(), flag::MEDIUM),
            // (clear matter is a pane that hides nothing, however the game blends it)
            (clear, flag::ALPHA | flag::EVEN | flag::CLEAR),
            // (the surroundings are too far away, and too small, to bother)
            (draw.shines() && draw.layer != Layer::Far, flag::FOUND),
            (draw.shines() && *blend == Blend::Alpha, flag::DRIFTS),
        ] {
            if on {
                flags |= bit;
            }
        }
        // A medium is clear itself, its glow the colour of what is dissolved in it, as in the still scene
        let none = [0.0; 3];
        let (tint, glow, tint_by_alpha, glow_by_alpha) = match medium {
            Some(medium) => (none, medium.color, medium.inward, none),
            // (clear matter has no light of its own)
            None if clear || finish.mirror => (finish.tint, none, finish.tint_by_alpha, none),
            // In a filtered self-illumination mask the low tail bleeds into
            // unlit metal. Remove that pedestal only for opaque masked paint.
            // Keep the fully lit endpoint and leave lamps, glass and decals alone.
            None if draw.layer == Layer::Held && *blend == Blend::None
                && finish.tint.iter().any(|&v| v > 0.0)
                && finish.glow == none && finish.glow_by_alpha.iter().any(|&v| v > 0.0) =>
            {
                const FLOOR: f32 = 0.125;
                let slope = finish.glow_by_alpha.map(|v| v / (1.0 - FLOOR));
                (finish.tint, slope.map(|v| -FLOOR * v), finish.tint_by_alpha, slope)
            }
            None => (finish.tint, finish.glow, finish.tint_by_alpha, finish.glow_by_alpha),
        };
        // What it is made of is what the game says: the recogniser's maps would take the colours of what gets through
        // for those of what it is made of. But which way its face leans, where the game has a picture of that (as where it
        // bends what is behind by it), is kept: the way through it bends by that (shaders/optics.slang's `wedged`)
        let (maps, maps_before) = match (clear, finish.told.leans) {
            (false, _) => (worn.maps, worn.before),
            (true, Some(_)) => (worn.maps.leaning_only(), worn.before.leaning_only()),
            (true, None) => (Maps::NONE, Maps::NONE),
        };
        let made = GpuMaterial {
            tint,
            alpha: if clear { 0.0 } else { finish.alpha },
            // The feedback panel samples this frame only after its lighting is complete.
            // Trace the physical cover everywhere, with no emission inside its own source.
            glow: if finish.feedback { [0.0; 3] } else { glow },
            cutout: strength(*blend),
            base: texture.map_or(-1, |number| number as i32),
            base2: second.filter(|_| finish.second.is_some()).map_or(-1, |number| number as i32),
            flags,
            tint_by_alpha,
            glow_by_alpha,
            // Flat alpha overlays lie on another surface. Its own gloss
            // already supplies the reflection, including in the clear border.
            gloss: if (draw.biased || draw.same_surface) && *blend == Blend::Alpha && finish.even
                && !clear && medium.is_none() && !finish.mirror && finish.gloss.metal == 0.0
                && finish.gloss.reflects <= 0.04
            {
                pack_gloss(&Gloss { reflects: 0.0, ..finish.gloss })
            } else {
                pack_gloss(&finish.gloss) | if clear { frost(draw) << 24 } else { 0 }
            },
            maps,
            // (what is in the eye is as bright as the game has it on the screen)
            bright: if draw.glare { 0.0 } else { levels.glow(*blend) },
            maps2: Maps::NONE,
            mixed: -1,
            maps_before,
            maps2_before: Maps::NONE,
            since: worn.since,
            more: medium.map_or(0.0, |medium| optics::dissolved(medium.half, units_per_meter)),
            detail: -1,
            often: 0.0,
            detailed: 0.0,
            eta: 0.0,
        };
        // Where it closes round a solid, what the game shows through it is what is left over the mean chord, as for the
        // still scene's solids (`clear_all_over`)
        let Some(chord) = draw.solid else { return made };
        if let Some(c) = finish.crystal {
            told_solid(chord, 0.0, c.tint, c.transmission());
            return made.crystal(c, units_per_meter);
        }
        let through = std::array::from_fn(|i| match clear {
            true => finish.tint[i].clamp(0.0, 1.0),
            false => {
                let base = finish.glass_base.map_or(1.0, |rgb| rgb[i]);
                (1.0 - finish.alpha + finish.alpha * finish.tint[i] * base).clamp(0.0, 1.0)
            }
        });
        told_solid(chord, finish.alpha, finish.tint, through);
        made.solid(optics::solid_takes(through, chord, units_per_meter), finish.gloss.reflects)
    }
}

/// Says in the log what a solid of clear matter lets through, once for each size and look, of the first few.
fn told_solid(chord: f32, alpha: f32, tint: [f32; 3], through: [f32; 3]) {
    static TOLD: std::sync::Mutex<Vec<[u32; 4]>> = std::sync::Mutex::new(Vec::new());
    const MOST: usize = 24;
    let Ok(mut told) = TOLD.lock() else { return };
    let this = [chord, alpha, tint[0], tint[2]].map(f32::to_bits);
    if told.len() >= MOST || told.contains(&this) {
        return;
    }
    told.push(this);
    say!(
        "a solid of clear matter {chord:.1} units through, its alpha {alpha:.3} and tint {tint:?}, lets through \
         {through:?} over that"
    );
}

impl GpuMaterial {
    fn crystal(self, c: glass::Crystal, units_per_meter: f32) -> Self {
        let takes = optics::solid_takes(c.transmission(), c.depth, units_per_meter);
        let mut volume = self.solid(takes, c.gloss().reflects);
        volume.eta = c.index();
        volume.alpha = c.dispersion;
        volume.gloss = pack_gloss(&c.gloss());
        volume
    }

    /// The same, as the medium inside a solid of glass a part of a mesh closes round, which takes so much of light of each
    /// wavelength over each unit of length (`optics::solid_takes`). Such a medium has no tint, cutout or light of its own
    /// by alpha, nor more than pure water: those hold what it takes instead, the first four wavelengths in `tint` and
    /// `cutout` and the last four in `glow_by_alpha` and `more` (shaders/rays.slang's mediumTakes).
    /// Its index is as its faces give back `reflects` of light that falls straight on them.
    fn solid(self, takes: Bands, reflects: f32) -> Self {
        GpuMaterial {
            flags: self.flags & !(flag::ALPHA | flag::CLEAR) | flag::MEDIUM | flag::SOLID,
            // Coverage has no meaning in a closed dielectric. Store the spectral spread here.
            alpha: 1.0,
            tint: [takes[0], takes[1], takes[2]],
            cutout: takes[3],
            glow: [0.0; 3],
            tint_by_alpha: [0.0; 3],
            glow_by_alpha: [takes[4], takes[5], takes[6]],
            more: takes[7],
            eta: optics::index_of(reflects),
            ..self
        }
    }
}

/// Of a scene's material, glass that is the same all over: what gets through it, as light, as far as a line goes inside
/// a thing of it on the whole. It is blended over what is behind it, gives back light as glass does (shows the same all
/// over, `glass::all_over`) and gives none. What the game shows of it, it takes to be what is left of what is behind.
fn clear_all_over(scene: &Scene, material: &Material) -> Option<[f32; 3]> {
    let Material { blend, gloss, glow, .. } = *material;
    let lets =
        blend == Blend::Alpha && gloss.reflects > 0.0 && gloss.metal == 0.0 && glow == Glow::None;
    if !lets || material.medium.is_some() || material.opening || material.mirror {
        return None;
    }
    let texture = match material.base {
        Some(number) => Some(scene.textures.get(number as usize)?),
        None => None,
    };
    let seen = glass::all_over(texture, material.alpha)?;
    let curve = texture.is_none_or(|texture| texture.color);
    Some(std::array::from_fn(|i| {
        let color = if curve { linear(seen.color[i]) } else { seen.color[i] };
        1.0 - seen.alpha + seen.alpha * linear(material.tint[i]) * color
    }))
}

fn flags(material: &Material) -> u32 {
    let mut flags = blend_flags(material.blend);
    for (on, bit) in [
        (material.opening, flag::OPENING),
        (material.mirror && material.medium.is_none(), flag::MIRROR),
        (material.medium.is_some(), flag::MEDIUM),
        (material.medium.is_some_and(|medium| medium.leaving), flag::LEAVING),
    ] {
        if on {
            flags |= bit;
        }
    }
    flags
}

/// Numbers given out and taken back.
struct Numbers {
    next: u32,
    most: u32,
    free: Vec<u32>,
}

impl Numbers {
    fn new(most: u32) -> Self {
        Numbers { next: 0, most, free: Vec::new() }
    }

    fn take(&mut self) -> Option<u32> {
        self.free.pop().or_else(|| {
            let number = self.next;
            (number < self.most).then(|| {
                self.next += 1;
                number
            })
        })
    }
}

/// What `Store::deeps` has for each.
const DEEP: u64 = 4;

/// How many materials there is room for.
const MATERIALS: u32 = 131_072;

/// How many of those, and of the textures, are kept for what moves in each frame on its way to the screen.
pub const MOVING_MATERIALS: u32 = 4096;
pub const MOVING_TEXTURES: u32 = 2048;
/// The last ones are the sky's and those of what maps are made of.
pub const MOVING_FREE: u32 = MOVING_TEXTURES - 1 - matter::KEPT_FREE;
/// So many parts like that: one for each frame on its way, then those that take turns with what stays.
const PARTS: u32 = crate::renderer::SLOTS as u32 + crate::renderer::TURNS;
/// The first of them.
const STILL_MATERIALS: u32 = MATERIALS - PARTS * MOVING_MATERIALS;
const STILL_TEXTURES: u32 = textures::MOST - PARTS * MOVING_TEXTURES;

struct Lists {
    textures: Numbers,
    materials: Numbers,
    /// Written by the CPU, read by the card: an entry is written before the first frame that names it.
    material_buffer: Buffer,
}

pub struct Store {
    pub gpu: Gpu,
    pub(crate) levels: Levels,
    pub(crate) sampler: vk::Sampler,
    /// One that stays inside, and the table of what surfaces of each colour give back.
    pub(crate) within: vk::Sampler,
    pub(crate) surfaces: [Image; 2],
    /// And that of how much of it comes back as from a mirror, then what metals of each colour do with that.
    pub(crate) gloss: Image,
    pub(crate) metals: [Image; 2],
    pub(crate) matter: Matter,
    /// What tells from its colours what a surface is made of; none: only what a game says of it counts.
    pub(crate) net: Option<Net>,
    /// What each kind of material is like from very near.
    pub(crate) grains: Option<Grains>,
    /// What it made earlier; none: nothing is kept.
    pub(crate) shelf: Option<Shelf>,
    pub(crate) texture_layout: vk::DescriptorSetLayout,
    pub(crate) texture_set: vk::DescriptorSet,
    pub(crate) materials_address: u64,
    /// For each number in the list of textures, if that is a picture of heights, how deep it is.
    pub(crate) deeps: Buffer,
    pool: vk::DescriptorPool,
    lists: Mutex<Lists>,
    /// What lamps throw, each with its number in the list of textures; none: it cannot be used.
    pictures: Mutex<HashMap<String, Option<(u32, Image)>>>,
}

/// A scene that stands still, on the card.
pub struct Still {
    /// World-space centres and resident texture indices, built once per scene.
    pub(crate) probes: Option<(Buffer, u32)>,
    /// Dominant material class by scene material. 255 until the recognizer finishes.
    pub acoustic_kinds: std::sync::Arc<[std::sync::atomic::AtomicU8]>,
    pub(crate) units_per_meter: f32,
    pub(crate) far_scale: f32,
    pub(crate) placed: Vec<Placed>,
    pub(crate) lights: Lights,
    /// No two scenes have the same.
    pub(crate) number: u64,
    textures: Vec<(u32, Image)>,
    materials: Vec<u32>,
    /// Glass of a part that closes round a solid has a material of its own: which material it is of, and its number.
    solids: Vec<(u32, u32)>,
    meshes: Vec<Geometry>,
    /// What each material wears on its two textures.
    maps: Vec<[Maps; 2]>,
    /// Current primary detail and fade, for models using the same finish.
    pub(crate) coatings: Vec<Worn>,
    /// What the network is still to look at, the largest first.
    pub(crate) wants: VecDeque<Want>,
    /// What SPAN drew finer, for DAT to draw finer still.
    pub(crate) finer: Vec<Want>,
    /// What it said of that.
    pub(crate) coming: VecDeque<Answer>,
}

/// What the network made of a texture of the still scene, until it can be worn.
pub(crate) struct Answer {
    /// The frame that makes it.
    pub frame: u32,
    /// Who will wear it: the material, and which of its two textures.
    pub places: Vec<(u32, usize)>,
    pub maps: Maps,
    pub images: Named,
}

impl Store {
    /// `learned`: what the recogniser knows, or nothing.
    pub(crate) fn new(gpu: Gpu, levels: Levels, learned: &[u8]) -> Result<Self> {
        let device = &gpu.device;
        // SAFETY: everything made here is made from the live device and kept until the store is dropped.
        unsafe {
            let sampler = device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    // (only where a shader says both ways through what is seen at once)
                    .anisotropy_enable(true)
                    .max_anisotropy(gpu.slants)
                    .max_lod(vk::LOD_CLAMP_NONE),
                None,
            )?;
            let edge = vk::SamplerAddressMode::CLAMP_TO_EDGE;
            let within = device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .address_mode_u(edge)
                    .address_mode_v(edge)
                    .address_mode_w(edge),
                None,
            )?;
            let surfaces = light::table(&gpu)?;
            let gloss = light::gloss(&gpu)?;
            let metals = light::metals(&gpu)?;
            let bindings = [vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(textures::MOST)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)];
            let list = [vk::DescriptorBindingFlags::PARTIALLY_BOUND
                | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND
                | vk::DescriptorBindingFlags::UPDATE_UNUSED_WHILE_PENDING];
            let mut list =
                vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&list);
            let texture_layout = device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default()
                    .flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
                    .bindings(&bindings)
                    .push_next(&mut list),
                None,
            )?;
            let matter = Matter::new(&gpu, texture_layout)?;
            let (finer, finest) = (learned::finer(), crate::dat::known());
            let net = || Net::new(&gpu, texture_layout, learned, [&finer, &finest]);
            let net = (!learned.is_empty()).then(net);
            let net = net.transpose()?;
            let folder = net.as_ref().and_then(|_| shelf::folder());
            let shelf = folder.and_then(|folder| {
                let ([a, b], net_code) = (matter::CODE, learned::CODE);
                let judges = [learned, &finer, net_code, a, b];
                let made = Shelf::new(&gpu, texture_layout, folder, &judges);
                made.map_err(|error| say!("nothing is kept of what is recognised: {error}")).ok()
            });
            let sizes = [vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLED_IMAGE,
                descriptor_count: textures::MOST,
            }];
            let pool = device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
                    .max_sets(1)
                    .pool_sizes(&sizes),
                None,
            )?;
            let texture_set = device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&[texture_layout]),
            )?[0];
            let material_buffer = gpu.buffer(
                "materials",
                u64::from(MATERIALS) * size_of::<GpuMaterial>() as u64,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryLocation::CpuToGpu,
            )?;
            let materials_address = material_buffer.address;
            let deeps = gpu.buffer(
                "deeps",
                u64::from(textures::MOST) * DEEP,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
                MemoryLocation::GpuOnly,
            )?;
            let lists = Mutex::new(Lists {
                textures: Numbers::new(STILL_TEXTURES),
                materials: Numbers::new(STILL_MATERIALS),
                material_buffer,
            });
            let mut store = Store {
                gpu,
                levels,
                sampler,
                within,
                surfaces,
                gloss,
                metals,
                matter,
                net,
                grains: None,
                shelf,
                texture_layout,
                texture_set,
                materials_address,
                deeps,
                pool,
                lists,
                pictures: Mutex::default(),
            };
            // (nothing but the recogniser says where they belong)
            if store.net.is_some() {
                let grains = Grains::new(&store);
                let none = |error: Error| say!("no surface has a grain: {error}");
                store.grains = grains.map_err(none).ok().flatten();
            }
            Ok(store)
        }
    }

    fn lists(&self) -> Result<MutexGuard<'_, Lists>> {
        self.lists.lock().map_err(|_| Error("the scene's lists broke earlier".into()))
    }

    /// Gives an image its number in the list of textures.
    pub(crate) fn name_texture(&self, image: &Image) -> Result<u32> {
        self.name_view(image.view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
    }

    /// The same for one that belongs to the game.
    pub fn name_view(&self, view: vk::ImageView, layout: vk::ImageLayout) -> Result<u32> {
        let mut lists = self.lists()?;
        let number = lists.textures.take().ok_or_else(|| Error("too many textures".into()))?;
        let infos = [vk::DescriptorImageInfo::default().image_view(view).image_layout(layout)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(self.texture_set)
            .dst_binding(0)
            .dst_array_element(number)
            .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
            .image_info(&infos);
        // SAFETY: no frame uses this number yet, and the lock keeps other writers of the set away.
        unsafe { self.gpu.device.update_descriptor_sets(&[write], &[]) };
        Ok(number)
    }

    /// The number of a picture that a lamp throws, which is put on the card the first time it is asked for, and stays.
    pub fn picture(&self, work: &mut Work, picture: &Arc<Texture>) -> Option<u32> {
        let mut pictures = self.pictures.lock().ok()?;
        if let Some(known) = pictures.get(&picture.name) {
            return known.as_ref().map(|(number, _)| *number);
        }
        let made =
            textures::upload(work, picture).and_then(|image| match self.name_texture(&image) {
                Ok(number) => Ok((number, image)),
                Err(error) => {
                    work.held.images.push(image);
                    Err(error)
                }
            });
        let made = made.map_err(|error| say!("a lamp stays dark: {error}")).ok();
        let number = made.as_ref().map(|(number, _)| *number);
        pictures.insert(picture.name.clone(), made);
        number
    }

    /// Classify each connected component independently. A batch sharing one
    /// material can contain both an open sheet and several closed objects.
    /// Split only mixed batches, in the GPU upload copy, never the game scene.
    fn solids(
        &self,
        scene: &Scene,
        made: &[GpuMaterial],
        split: &mut HashMap<usize, Mesh>,
    ) -> Result<HashMap<(usize, usize), u32>> {
        let started = std::time::Instant::now();
        let declared = |index: usize| scene.crystals.get(&(index as u32)).copied().and_then(glass::Crystal::checked);
        let clear: Vec<_> = scene.materials.iter().enumerate().map(|(i, m)| {
            declared(i).map(glass::Crystal::transmission).or_else(|| clear_all_over(scene, m))
        }).collect();
        let (mut solids, mut asked) = (HashMap::new(), 0);
        for (number, mesh) in scene.meshes.iter().enumerate() {
            let parts: Vec<usize> = (mesh.parts.iter().enumerate())
                .filter(|(_, part)| matches!(clear.get(part.material as usize), Some(Some(_))))
                .map(|(at, _)| at)
                .collect();
            if parts.is_empty() {
                continue;
            }
            let positions: Vec<[f32; 3]> =
                mesh.vertices.iter().map(|vertex| vertex.position).collect();
            // Their triangles one after another, and where each part's begin and end among them
            let (mut indices, mut spans) = (Vec::new(), Vec::new());
            for &at in &parts {
                let part = &mesh.parts[at];
                let range = part.first_index as usize
                    ..part.first_index.saturating_add(part.indices) as usize;
                let Some(own) = mesh.indices.get(range) else { continue };
                let begins = indices.len() / 3;
                indices.extend(own.chunks_exact(3).flatten().copied());
                spans.push((at, begins..indices.len() / 3));
            }
            let (piece_of, found) = solid::pieces(&positions, &indices);
            for (at, span) in spans {
                let part = mesh.parts[at];
                let material = part.material as usize;
                let Some(Some(through)) = clear.get(material) else { continue };
                let mut groups = std::collections::BTreeMap::<usize, Vec<u32>>::new();
                for triangle in span {
                    let piece = piece_of[triangle];
                    // Open components can still share the same sheet material.
                    let key = if found.get(piece).is_some_and(|s| s.shape == solid::Shape::Solid) {
                        piece
                    } else {
                        usize::MAX
                    };
                    groups.entry(key).or_default().extend_from_slice(&indices[3 * triangle..3 * triangle + 3]);
                }
                asked += groups.len();
                let mixed = groups.len() > 1;
                for (i, (piece, triangles)) in groups.into_iter().enumerate() {
                    let mut batch = at;
                    if mixed {
                        let copy = split.entry(number).or_insert_with(|| mesh.clone());
                        let chunk = Part {
                            first_index: copy.indices.len() as u32,
                            indices: triangles.len() as u32,
                            ..part
                        };
                        copy.indices.extend_from_slice(&triangles);
                        if i == 0 {
                            copy.parts[at] = chunk;
                        } else {
                            batch = copy.parts.len();
                            copy.parts.push(chunk);
                        }
                    }
                    if let Some(shape) = found.get(piece).filter(|shape| shape.chord() > 0.0) {
                        let volume = if let Some(c) = declared(material) {
                            made[material].crystal(c, scene.units_per_meter)
                        } else {
                            let takes = optics::solid_takes(*through, shape.chord(), scene.units_per_meter);
                            made[material].solid(takes, scene.materials[material].gloss.reflects)
                        };
                        solids.insert((number, batch), self.name_material(volume)?);
                    }
                }
            }
        }
        if asked > 0 {
            let took = started.elapsed();
            say!("{} of {asked} parts of glass close round a solid ({took:.1?})", solids.len());
        }
        Ok(solids)
    }

    pub fn name_material(&self, material: GpuMaterial) -> Result<u32> {
        let mut lists = self.lists()?;
        let number = lists.materials.take().ok_or_else(|| Error("too many materials".into()))?;
        let at = number as usize * size_of::<GpuMaterial>();
        let bytes = bytemuck::bytes_of(&material);
        match lists.material_buffer.bytes() {
            Some(list) => list[at..at + bytes.len()].copy_from_slice(bytes),
            None => return Err(Error("memory the CPU cannot reach".into())),
        }
        Ok(number)
    }

    /// What is known of each place on the two textures of a material that is in use: what there was before `since` and what
    /// there is from then on.
    pub(crate) fn wear(
        &self,
        material: u32,
        before: [Maps; 2],
        now: [Maps; 2],
        since: f32,
    ) -> Result<()> {
        let mut lists = self.lists()?;
        let Some(list) = lists.material_buffer.bytes() else {
            return Err(Error("memory the CPU cannot reach".into()));
        };
        let first = material as usize * size_of::<GpuMaterial>();
        for (at, value) in [
            (offset_of!(GpuMaterial, maps_before), bytemuck::bytes_of(&before[0])),
            (offset_of!(GpuMaterial, maps2_before), bytemuck::bytes_of(&before[1])),
            (offset_of!(GpuMaterial, since), bytemuck::bytes_of(&since)),
            (offset_of!(GpuMaterial, maps), bytemuck::bytes_of(&now[0])),
            (offset_of!(GpuMaterial, maps2), bytemuck::bytes_of(&now[1])),
        ] {
            list[first + at..][..value.len()].copy_from_slice(value);
        }
        Ok(())
    }

    /// Records the making of maps, and gives them their numbers. `thought`: what the network says of the colours; then
    /// they can be kept on the shelf.
    pub(crate) fn make_one(
        &self,
        work: &mut Work,
        from: &Sources,
        thought: Option<&Thought>,
    ) -> Result<((Maps, Named), Option<Kept>)> {
        let keep = thought.is_some() && self.shelf.is_some();
        let mut made = self.matter.make(work, self.texture_set, from, thought, keep)?;
        let kept = made.kept.take();
        Ok((self.name_maps(work, made)?, kept))
    }

    /// The same out of what was on the shelf. What is drawn finer may take `most` bytes.
    pub(crate) fn restore(&self, work: &mut Work, kept: &[u8], most: u64) -> Result<(Maps, Named)> {
        let made = self.matter.restore(work, kept, most)?;
        self.name_maps(work, made)
    }

    /// Records the making of the picture of a texture drawn finer still, out of what `thought` made, and gives it its
    /// number; and all of it for the shelf, if that is wished.
    pub(crate) fn make_finest(
        &self,
        work: &mut Work,
        thought: &Thought,
        keep: bool,
    ) -> Result<((u32, Image), Option<Kept>)> {
        let ((image, _), kept) = matter::finest(work, thought, keep && self.shelf.is_some())?;
        Ok((self.name_finest(work, image)?, kept))
    }

    /// The same out of what was on the shelf.
    pub(crate) fn restore_finest(&self, work: &mut Work, kept: &[u8]) -> Result<(u32, Image)> {
        let (image, _) = matter::restore_finest(work, kept)?;
        self.name_finest(work, image)
    }

    fn name_finest(&self, work: &mut Work, image: Image) -> Result<(u32, Image)> {
        match self.name_texture(&image) {
            Ok(number) => Ok((number, image)),
            Err(error) => {
                work.held.images.push(image);
                Err(error)
            }
        }
    }

    /// Gives what was made its numbers.
    fn name_maps(&self, work: &mut Work, made: matter::Made) -> Result<(Maps, Named)> {
        let mut images = Vec::new();
        let mut name = |image: Image| match self.name_texture(&image) {
            Ok(number) => {
                images.push((number, image));
                Some(number)
            }
            Err(error) => {
                say!("a surface stays even: {error}");
                work.held.images.push(image);
                None
            }
        };
        let bumps = made.bumps.and_then(&mut name);
        let stuff = name(made.stuff);
        let heights = made.heights.and_then(|(image, deep)| Some((name(image)?, deep)));
        let fine = made.fine.and_then(|(image, fine)| Some((name(image)?, fine)));
        // (without the pieces it is of no use)
        let grain = match &self.grains {
            Some(_) => made.grain.and_then(&mut name),
            None => {
                work.held.images.extend(made.grain);
                None
            }
        };
        if let Some((number, (from, at))) = heights {
            let copy = vk::BufferCopy::default()
                .src_offset(at)
                .dst_offset(u64::from(number) * DEEP)
                .size(DEEP);
            // SAFETY: what is copied was written before the last barrier, and no frame uses this number yet.
            unsafe {
                work.gpu.device.cmd_copy_buffer(work.commands, from, self.deeps.raw, &[copy])
            };
            gpu::full_barrier(&work.gpu.device, work.commands);
        }
        let heights = heights.map(|(number, _)| number);
        Ok((Maps::new([bumps, stuff, heights, grain], fine), images))
    }

    /// The number in the list of textures of one in a frame's own part.
    pub fn moving_texture(slot: u32, number: u32) -> u32 {
        STILL_TEXTURES + slot * MOVING_TEXTURES + number
    }

    /// The number in the list of materials of one in a frame's own part.
    pub fn moving_material(slot: u32, number: u32) -> u32 {
        STILL_MATERIALS + slot * MOVING_MATERIALS + number
    }

    /// Fills a frame's own part of the lists. The card must be done with the last frame that used it.
    pub fn name_moving(
        &self,
        slot: u32,
        materials: &[GpuMaterial],
        textures: &[(vk::ImageView, vk::ImageLayout)],
    ) -> Result<()> {
        let mut lists = self.lists()?;
        let bytes: &[u8] = bytemuck::cast_slice(materials);
        let at = Self::moving_material(slot, 0) as usize * size_of::<GpuMaterial>();
        match lists.material_buffer.bytes() {
            Some(list) => list[at..at + bytes.len()].copy_from_slice(bytes),
            None => return Err(Error("memory the CPU cannot reach".into())),
        }
        let infos: Vec<_> = textures
            .iter()
            .map(|(view, layout)| {
                vk::DescriptorImageInfo::default().image_view(*view).image_layout(*layout)
            })
            .collect();
        if !infos.is_empty() {
            let write = vk::WriteDescriptorSet::default()
                .dst_set(self.texture_set)
                .dst_binding(0)
                .dst_array_element(Self::moving_texture(slot, 0))
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&infos);
            // SAFETY: no frame on its way uses these numbers, and the lock keeps other writers of the set away.
            unsafe { self.gpu.device.update_descriptor_sets(&[write], &[]) };
        }
        Ok(())
    }

    /// Names the picture of the sky for one frame.
    pub fn name_sky(&self, slot: u32, sky: Shown) -> Result<u32> {
        self.name_last(slot, 0, sky)
    }

    /// And one that its maps are made of.
    pub(crate) fn name_own(&self, slot: u32, number: usize, shown: Shown) -> Result<u32> {
        self.name_last(slot, 1 + number as u32, shown)
    }

    /// Names one of the last in a frame's own part, counted from the end.
    fn name_last(&self, slot: u32, number: u32, (view, layout): Shown) -> Result<u32> {
        let number = Self::moving_texture(slot, MOVING_TEXTURES - 1 - number);
        let info = [vk::DescriptorImageInfo::default().image_view(view).image_layout(layout)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(self.texture_set)
            .dst_binding(0)
            .dst_array_element(number)
            .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
            .image_info(&info);
        let _alone = self.lists()?;
        // SAFETY: no frame on its way uses this number, and the lock keeps other writers of the set away.
        unsafe { self.gpu.device.update_descriptor_sets(&[write], &[]) };
        Ok(number)
    }

    /// Puts a scene on the card, beside whatever is there. Slow: for a thread of its own.
    pub fn load(&self, scene: &Scene) -> Result<Still> {
        static NUMBER: AtomicU64 = AtomicU64::new(1);
        let gpu = &self.gpu;
        let mut still = Still {
            probes: None,
            acoustic_kinds: (0..scene.materials.len()).map(|_| std::sync::atomic::AtomicU8::new(255)).collect(),
            units_per_meter: scene.units_per_meter,
            far_scale: scene.far.scale,
            placed: Vec::new(),
            lights: Lights::of(scene, self.levels),
            number: NUMBER.fetch_add(1, Relaxed),
            textures: Vec::new(),
            materials: Vec::new(),
            solids: Vec::new(),
            meshes: Vec::new(),
            maps: Vec::new(),
            coatings: Vec::new(),
            wants: VecDeque::new(),
            finer: Vec::new(),
            coming: VecDeque::new(),
        };
        // A few at a time, so that what is copied from never takes much memory.
        // A texture that cannot be used leaves its surfaces white, and is named in the log.
        const AT_ONCE: usize = 128 << 20;
        let mut places = Vec::with_capacity(scene.textures.len());
        let mut waiting = &scene.textures[..];
        while !waiting.is_empty() {
            let mut bytes = 0;
            let full = waiting.iter().position(|texture| {
                let over = bytes > AT_ONCE;
                bytes += texture.mips.iter().map(Vec::len).sum::<usize>();
                over
            });
            let (now, later) = waiting.split_at(full.unwrap_or(waiting.len()));
            waiting = later;
            let images = gpu.once(|work| {
                Ok(now.iter().map(|texture| textures::upload(work, texture)).collect::<Vec<_>>())
            })?;
            for image in images {
                places.push(match image.and_then(|image| self.give(&mut still, image)) {
                    Ok(number) => number as i32,
                    Err(error) => {
                        say!("a texture is left out: {error}");
                        -1
                    }
                });
            }
        }
        let place = |texture: Option<u32>| {
            texture.and_then(|number| places.get(number as usize)).copied().unwrap_or(-1)
        };
        let probes: Vec<[u32; 4]> = scene.reflection_probes.iter().filter_map(|probe| {
            let texture = u32::try_from(place(Some(probe.texture))).ok()?;
            let [x, y, z] = probe.position.map(f32::to_bits);
            Some([x, y, z, texture])
        }).collect();
        if !probes.is_empty() {
            let upload = gpu.once(|work| {
                let table = work.filled("reflection probes", bytemuck::cast_slice(&probes),
                    vk::BufferUsageFlags::STORAGE_BUFFER)?;
                gpu::full_barrier(&gpu.device, work.commands);
                Ok(table)
            });
            match upload {
                Ok(table) => still.probes = Some((table, probes.len() as u32)),
                Err(error) => say!("cubemap fill unavailable: {error}"),
            }
        }
        let maps = self.make_maps(scene, &places, &mut still)?;
        let mut made = Vec::with_capacity(scene.materials.len());
        for (material, [maps, maps2]) in scene.materials.iter().zip(maps) {
            let (tint, none) = (material.tint.map(linear), [0.0; 3]);
            let (tint, glow, glow_by_alpha) = match (&material.medium, material.glow) {
                (Some(medium), _) => (none, medium.color.map(linear), none),
                (_, Glow::Whole) => (none, tint, none),
                (_, Glow::ByAlpha) => (tint, none, tint),
                (_, Glow::Backdrop) => (tint, tint, none),
                _ => (tint, none, none),
            };
            let more = material
                .medium
                .map_or(0.0, |medium| optics::dissolved(medium.half, scene.units_per_meter));
            let made_one = GpuMaterial {
                tint,
                alpha: material.alpha,
                glow,
                cutout: strength(material.blend),
                base: place(material.base),
                base2: place(material.base2),
                flags: flags(material),
                more,
                // (of a medium, nothing: in the still scene its triangles' sides say which way is into it)
                tint_by_alpha: glow_by_alpha.map(|glow| -glow),
                glow_by_alpha,
                gloss: pack_gloss(&Gloss { rough: polished_all_over(material), ..material.gloss }),
                maps,
                bright: self.levels.glow(material.blend),
                maps2,
                mixed: place(material.mixed),
                maps_before: Maps::NONE,
                maps2_before: Maps::NONE,
                since: -1.0,
                detail: place(material.detail.map(|detail| detail.texture)),
                often: material.detail.map_or(0.0, |detail| detail.often),
                detailed: material.detail.map_or(0.0, |detail| detail.share),
                eta: 0.0,
            };
            made.push(made_one);
            still.materials.push(self.name_material(made_one)?);
            still.maps.push([maps, maps2]);
            still.coatings.push(Worn { maps, ..Worn::BARE });
        }
        let mut split = HashMap::new();
        let solids = self.solids(scene, &made, &mut split)?;
        let uploaded = |mesh: usize| split.get(&mesh).unwrap_or(&scene.meshes[mesh]);
        still.solids = (solids.iter())
            .map(|(&(mesh, part), &number)| (uploaded(mesh).parts[part].material, number))
            .collect();
        // (light goes into a medium and out of it again: its faces are met from both sides, and looked at where met)
        let part_material = |mesh: usize, part: usize| {
            if let Some(&number) = solids.get(&(mesh, part)) {
                return Some(PartMaterial { number, solid: false, two_sided: true });
            }
            let number = uploaded(mesh).parts[part].material;
            let gpu_number = *still.materials.get(number as usize)?;
            let material = &scene.materials[number as usize];
            Some(PartMaterial {
                number: gpu_number,
                solid: material.blend == Blend::None && material.medium.is_none(),
                two_sided: material.two_sided || material.medium.is_some(),
            })
        };
        for (chunk, meshes) in scene.meshes.chunks(256).enumerate() {
            still.meshes.extend(gpu.once(|work| {
                let pending = (meshes.iter().enumerate())
                    .map(|(at, mesh)| {
                        let mesh_number = chunk * 256 + at;
                        let source = split.get(&mesh_number).unwrap_or(mesh);
                        geometry::send(work, source, |part| part_material(mesh_number, part))
                    })
                    .collect::<Result<Vec<_>>>()?;
                geometry::build(work, pending)
            })?);
        }
        still.placed = scene
            .instances
            .iter()
            .filter_map(|at| {
                let mesh = still.meshes.get(at.mesh as usize)?;
                Some(Placed::new(mesh, &at.transform, at.layer))
            })
            .collect();
        Ok(still)
    }

    /// Has the network look at what a scene that is not shown yet is made of, for as long as `on` says so. The frames that
    /// show it go on from there.
    pub fn think(&self, still: &mut Still, mut on: impl FnMut() -> bool) -> Result<()> {
        let (Some(net), false) = (&self.net, still.wants.is_empty()) else { return Ok(()) };
        let room = net.room(&self.gpu, [matter::LOOKED_AT; 2])?;
        while on()
            && let Some(want) = still.wants.pop_front()
        {
            let Some(look) = want.from.look() else { continue };
            let made = self.gpu.once(|work| {
                let mut thought = net.look(&look, &room);
                net.go_on(work.gpu, work.commands, self.texture_set, &mut thought, u64::MAX);
                self.make_one(work, &want.from, Some(&thought))
            });
            let (made, kept) = match made {
                Ok(made) => made,
                Err(error) => {
                    say!("a surface is not recognised: {error}");
                    continue;
                }
            };
            if let Some(mut kept) = kept {
                if let (Some(shelf), Some(name)) = (&self.shelf, want.name)
                    && let Some(bytes) = kept.bytes()
                {
                    matter::classify(&bytes, &still.acoustic_kinds, &want.places);
                    shelf.keep(name, bytes);
                }
                self.gpu.free(kept.buffer());
            }
            still.later(&want, made.0);
            self.put_on(still, &want.places, made)?;
        }
        self.gpu.free(room);
        Ok(())
    }

    /// Puts maps on a scene that is not shown yet.
    fn put_on(
        &self,
        still: &mut Still,
        places: &[(u32, usize)],
        (maps, images): (Maps, Named),
    ) -> Result<()> {
        still.textures.extend(images);
        let old = still.dress(self, places, maps, None)?;
        let (textures, images) = old.into_iter().unzip();
        self.free(&mut Held { textures, images, ..Held::default() });
        Ok(())
    }

    /// Puts on all that is on the shelf of what the network would have to look at in a scene that is not shown yet, and
    /// says how many textures that were.
    pub fn recall(&self, still: &mut Still) -> Result<usize> {
        const AT_ONCE: usize = 64;
        let (Some(shelf), false) = (&self.shelf, still.wants.is_empty()) else { return Ok(0) };
        let mut room = shelf.room(&self.gpu, AT_ONCE)?;
        let (mut open, mut count) = (VecDeque::new(), 0);
        while !still.wants.is_empty() {
            let mut now: Vec<_> = still.wants.drain(..AT_ONCE.min(still.wants.len())).collect();
            let all: Vec<_> = now.iter().map(|want| want.from).collect();
            self.gpu.once(|work| {
                shelf.peek(work, self.texture_set, &all, &room, 0);
                Ok(())
            })?;
            for (at, want) in now.iter_mut().enumerate() {
                want.name = shelf.name(&want.from, &mut room, at);
            }
            let found: Vec<_> =
                now.iter().map(|want| want.name.and_then(|name| shelf.read(name))).collect();
            let made = self.gpu.once(|work| {
                let mut make = |kept: &Option<Vec<u8>>| {
                    let made = self.restore(work, kept.as_ref()?, u64::MAX);
                    made.map_err(|error| say!("a surface is not brought back: {error}")).ok()
                };
                Ok(found.iter().map(&mut make).collect::<Vec<_>>())
            })?;
            for ((want, made), bytes) in now.into_iter().zip(made).zip(found) {
                if let (Some(_), Some(bytes)) = (&made, bytes) {
                    matter::classify(&bytes, &still.acoustic_kinds, &want.places);
                }
                match made {
                    Some(made) => {
                        still.later(&want, made.0);
                        self.put_on(still, &want.places, made)?;
                        count += 1;
                    }
                    None => open.push_back(want),
                }
            }
        }
        still.wants = open;
        room.into_iter().for_each(|buffer| self.gpu.free(buffer));
        Ok(count)
    }

    /// Gives a scene an image for its surfaces, which gets a number in the list.
    fn give(&self, still: &mut Still, image: Image) -> Result<u32> {
        match self.name_texture(&image) {
            Ok(number) => {
                still.textures.push((number, image));
                Ok(number)
            }
            Err(error) => {
                self.gpu.free_image(image);
                Err(error)
            }
        }
    }

    /// Makes what is known of each place on the two textures of each material. `places`: the numbers of the scene's
    /// textures in the list, or -1.
    fn make_maps(
        &self,
        scene: &Scene,
        places: &[i32],
        still: &mut Still,
    ) -> Result<Vec<[Maps; 2]>> {
        let shapes = if self.net.is_some() { shapes(scene) } else { Vec::new() };
        let clues = clues(scene, &shapes);
        let all: Vec<_> = scene
            .materials
            .iter()
            .map(|material| [0, 1].map(|i| sources(scene, places, &clues, material, i)))
            .collect();
        let mut made = HashMap::new();
        let mut waiting: Vec<Sources> = Vec::new();
        for one in all.iter().flatten().flatten() {
            if made.insert(*one, Maps::NONE).is_none() && one.varies() {
                waiting.push(*one);
            }
        }
        if self.net.is_some() {
            still.wants = wants(scene, &shapes, &all);
        }
        // (a few at a time: the card draws the game meanwhile, and what they are made in takes much memory)
        const AT_ONCE: u64 = 96 << 20;
        let mut rest = &waiting[..];
        while !rest.is_empty() {
            let mut bytes = 0;
            let full = rest.iter().position(|one| {
                let over = bytes > AT_ONCE;
                bytes += one.bytes();
                over
            });
            let (now, later) = rest.split_at(full.unwrap_or(rest.len()));
            rest = later;
            let both = self.gpu.once(|work| {
                let make = |one| Ok::<_, Error>(self.make_one(work, one, None)?.0);
                Ok(now.iter().map(make).collect::<Vec<_>>())
            })?;
            for (from, both) in now.iter().zip(both) {
                match both {
                    Ok((maps, images)) => {
                        still.textures.extend(images);
                        made.insert(*from, maps);
                    }
                    Err(error) => say!("a surface stays even: {error}"),
                }
            }
        }
        let maps = |one: Option<Sources>| one.and_then(|one| made.get(&one).copied());
        Ok(all.iter().map(|two| two.map(|one| maps(one).unwrap_or(Maps::NONE))).collect())
    }
}

/// What is known of each place on one of the two textures of a material; none: it is the same everywhere.
fn sources(
    scene: &Scene,
    places: &[i32],
    clues: &HashMap<u32, Clues>,
    material: &Material,
    which: usize,
) -> Option<Sources> {
    let named = |texture: u32| {
        let number = places.get(texture as usize).and_then(|number| u32::try_from(*number).ok())?;
        let texture = &scene.textures[texture as usize];
        Some((number, [texture.width, texture.height]))
    };
    let leans = material.bumps[which]
        .and_then(|bumps| named(bumps.texture).map(|(number, size)| ((number, bumps.kind), size)));
    let polish = material.polish[which];
    let polished = polish.map_or(material.gloss.rough, |polish| polish.rough);
    let powers = polish.and_then(|polish| polish.powers).and_then(|(texture, range)| {
        named(texture).map(|(number, size)| ((number, range.map(f32::to_bits)), size))
    });
    let mask = polish
        .and_then(|polish| polish.mask)
        .filter(|_| powers.is_some() || matter::tells_apart(material.gloss.rough, polished))
        .and_then(|(texture, says)| named(texture).map(|(number, size)| ((number, says), size)));
    let heights = material.heights[which].and_then(|heights| {
        named(heights.texture).map(|(number, size)| ((number, heights.deep.to_bits()), size))
    });
    let sizes = [leans.map(|of| of.1), mask.map(|of| of.1), powers.map(|of| of.1)];
    let sizes = sizes.into_iter().chain([heights.map(|of| of.1)]);
    let from = Sources {
        leans: leans.map(|of| of.0),
        mask: mask.map(|of| of.0),
        powers: powers.map(|of| of.0),
        heights: heights.map(|of| of.0),
        ..Sources::new(sizes.flatten(), &material.gloss, polished)
    };
    let solid = matches!(material.blend, Blend::None | Blend::Cutout(_));
    let lit = material.glow != Glow::Whole && !material.opening && material.medium.is_none();
    let colors = [material.base, material.base2][which].filter(|_| solid && lit);
    // (what has fewer places than this has nothing to say but that there is nothing to say)
    const FLAT: u32 = 4;
    let from = match colors.and_then(|texture| Some((texture, named(texture)?))) {
        Some((texture, (number, size))) if size[0].max(size[1]) > FLAT => {
            let clues = clues.get(&texture).copied().unwrap_or_default();
            from.colored(number, size, scene.textures[texture as usize].color, clues)
        }
        _ => from,
    };
    from.varies().then_some(from)
}

/// What the triangles add up to that wear each material: first those of buildings and the ground, then those of things.
fn shapes(scene: &Scene) -> Vec<[Shape; 2]> {
    let mut shapes = vec![[Shape::default(); 2]; scene.materials.len()];
    let long =
        |sides: &mut dyn Iterator<Item = f32>| sides.map(|side| side * side).sum::<f32>().sqrt();
    // (how large something is in the world, not how much larger its sky room has it)
    let meters = |layer: Layer| {
        let larger = if layer == Layer::Far { scene.far.scale } else { 1.0 };
        1.0 / (scene.units_per_meter * larger).max(1e-6)
    };
    let own = scene.meshes.iter().map(|mesh| {
        let reach = |pick: fn(f32, f32) -> f32, none: f32| {
            let places = mesh.vertices.iter().map(|vertex| vertex.position);
            places.fold([none; 3], |a, b| std::array::from_fn(|i| pick(a[i], b[i])))
        };
        let (low, high) = (reach(f32::min, f32::MAX), reach(f32::max, f32::MIN));
        let across = long(&mut low.iter().zip(high).map(|(low, high)| (high - low).max(0.0)));
        let parts = mesh.parts.iter().map(|part| {
            let indices = part.first_index as usize..(part.first_index + part.indices) as usize;
            let mut shape = Shape { across, ..Shape::default() };
            for corners in mesh.indices[indices].as_chunks::<3>().0 {
                let corners = corners.map(|corner| mesh.vertices[corner as usize]);
                shape.add(
                    corners.map(|it| it.position),
                    corners.map(|it| it.normal),
                    corners.map(|it| it.uv),
                );
            }
            (part.material as usize, shape)
        });
        (usize::from(mesh.thing), parts.collect::<Vec<_>>())
    });
    let own: Vec<_> = own.collect();
    for placed in &scene.instances {
        let Some((thing, parts)) = own.get(placed.mesh as usize) else { continue };
        // (how much larger it stands there is the same each way)
        let larger = long(&mut placed.transform.iter().map(|row| row[0])) * meters(placed.layer);
        for (material, shape) in parts {
            shapes[*material][*thing].and(&shape.times(1.0, larger));
        }
    }
    shapes
}

/// What there is to tell each texture by besides its picture: the mean of all ways in which it is used.
fn clues(scene: &Scene, shapes: &[[Shape; 2]]) -> HashMap<u32, Clues> {
    let mut ways: HashMap<u32, Vec<Clues>> = HashMap::new();
    for (material, both) in scene.materials.iter().zip(shapes) {
        let mut own: Vec<Clues> = [false, true]
            .into_iter()
            .zip(both)
            .filter(|(_, shape)| shape.area > 0.0)
            .map(|(thing, shape)| {
                let mut clues = material.clues;
                clues.shape(shape, thing);
                // (what stands still for good is nothing that bends)
                if thing {
                    clues.is(Clue::Bends, false);
                }
                clues
            })
            .collect();
        if own.is_empty() {
            own.push(material.clues);
        }
        for texture in [material.base, material.base2].into_iter().flatten() {
            ways.entry(texture).or_default().extend(&own);
        }
    }
    ways.into_iter().map(|(texture, ways)| (texture, Clues::mean(ways.iter()))).collect()
}

/// What the network is to look at, that which covers most of the scene first; and what of that is to be drawn finer.
fn wants(scene: &Scene, shapes: &[[Shape; 2]], all: &[[Option<Sources>; 2]]) -> VecDeque<Want> {
    let mut wants: HashMap<Sources, (Shape, Want)> = HashMap::new();
    for (material, both) in all.iter().enumerate() {
        for (which, from) in both.iter().enumerate() {
            let Some(from) = from.filter(|from| from.color.is_some()) else { continue };
            let want = || (Shape::default(), Want { from, places: Vec::new(), name: None });
            let (all, want) = wants.entry(from).or_insert_with(want);
            shapes[material].iter().for_each(|shape| all.and(shape));
            want.places.push((material as u32, which));
        }
    }
    let mut wants: Vec<_> = wants.into_values().collect();
    wants.sort_by(|(a, _), (b, _)| b.area.total_cmp(&a.area));
    // Together they may take so many bytes
    let mut left: u64 = 1536 << 20;
    // (a texture with smaller places, in meters, is fine enough for the nearest that an eye gets)
    const SMALL: f32 = 0.0008;
    let finer = |(all, mut want): (Shape, Want)| {
        let wears =
            |&(material, which): &(u32, usize)| (&scene.materials[material as usize], which);
        let texture = want.places.first().map(wears).and_then(|(material, which)| {
            let number = [material.base, material.base2][which]?;
            scene.textures.get(number as usize)
        });
        let Some(size) = texture.map(|texture| [texture.width, texture.height]) else {
            return want;
        };
        let count = size[0] as f32 * size[1] as f32 * all.repeats;
        let free =
            want.places.iter().map(wears).all(|(material, _)| {
                material.blend == Blend::None && material.glow != Glow::ByAlpha
            });
        let from = want.from.finer(size, free);
        let bytes = from.fine.map_or(0, |fine| fine.bytes());
        if count > 0.0 && (all.area / count).sqrt() > SMALL && bytes <= left {
            left -= bytes;
            want.from = from;
        }
        want
    };
    wants.into_iter().map(finer).collect()
}

/// How rough a material is where no picture says so.
fn polished_all_over(material: &Material) -> f32 {
    match material.polish[0] {
        Some(Polish { mask: None, powers: None, rough }) => rough,
        _ => material.gloss.rough,
    }
}

impl Still {
    /// How many textures the network has not looked at yet.
    pub fn open(&self) -> usize {
        self.wants.len()
    }

    /// What is worn where SPAN drew something finer, which DAT may draw finer still.
    pub(crate) fn later(&mut self, want: &Want, maps: Maps) {
        if maps.drawn_finer() {
            self.finer.push(Want { places: want.places.clone(), ..want.clone() });
        }
    }

    /// What those who wear it wear.
    pub(crate) fn worn(&self, places: &[(u32, usize)]) -> Option<Maps> {
        let &(material, which) = places.first()?;
        Some(self.maps.get(material as usize)?[which])
    }

    /// Puts maps on materials, all that wear the ones there were: at once, or fading in from a time on. Gives those that
    /// nobody wears any more.
    fn dress(
        &mut self,
        store: &Store,
        places: &[(u32, usize)],
        maps: Maps,
        since: Option<f32>,
    ) -> Result<Named> {
        let old = places.first().map(|&(material, which)| self.maps[material as usize][which]);
        for &(material, which) in places {
            let wears = &mut self.maps[material as usize];
            let mut now = *wears;
            now[which] = maps;
            let before = std::mem::replace(wears, now);
            if which == 0 {
                self.coatings[material as usize] = Worn {
                    maps,
                    before: if since.is_some() { before[0] } else { Maps::NONE },
                    since: since.unwrap_or(-1.0),
                };
            }
            let own =
                self.solids.iter().filter(|&&(of, _)| of == material).map(|&(_, number)| number);
            for number in std::iter::once(self.materials[material as usize]).chain(own) {
                match since {
                    Some(since) => store.wear(number, before, now, since)?,
                    None => store.wear(number, now, now, -1.0)?,
                }
            }
        }
        let gone = |(number, _): &mut (u32, Image)| {
            old.is_some_and(|old| old.has(*number)) && !maps.has(*number)
        };
        Ok(self.textures.extract_if(.., gone).collect())
    }

    /// Puts on what was made long enough ago that no frame on its way can come to see what is not there yet for it. Gives
    /// what that takes the place of.
    pub(crate) fn put_on(&mut self, store: &Store, frame: u32, time: f32) -> Result<Named> {
        let there =
            |answer: &mut Answer| frame.wrapping_sub(answer.frame) >= crate::renderer::SLOTS as u32;
        let mut old = Vec::new();
        while let Some(answer) = self.coming.pop_front_if(there) {
            self.textures.extend(answer.images);
            old.extend(self.dress(store, &answer.places, answer.maps, Some(time))?);
        }
        Ok(old)
    }

    /// Hands everything to a frame that holds it until the card is done.
    pub(crate) fn retire(self, held: &mut Held) {
        held.buffers.extend(self.probes.map(|(table, _)| table));
        held.textures.extend(self.textures.iter().map(|(number, _)| number));
        held.materials.extend(self.materials);
        held.materials.extend(self.solids.into_iter().map(|(_, number)| number));
        self.meshes.into_iter().for_each(|mesh| mesh.retire(held));
        held.images.extend(self.textures.into_iter().map(|(_, image)| image));
        for (number, image) in self.coming.into_iter().flat_map(|answer| answer.images) {
            held.textures.push(number);
            held.images.push(image);
        }
    }
}

impl Store {
    /// Frees what the card is done with, and lets its numbers be given out again.
    pub(crate) fn free(&self, held: &mut Held) {
        if let Ok(mut lists) = self.lists() {
            lists.textures.free.append(&mut held.textures);
            lists.materials.free.append(&mut held.materials);
        }
        held.free(&self.gpu);
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let device = &self.gpu.device;
        self.matter.free(&self.gpu);
        if let Some(net) = self.net.take() {
            net.free(&self.gpu);
        }
        if let Some(shelf) = self.shelf.take() {
            shelf.free(&self.gpu);
        }
        // SAFETY: the renderer, the last to use the store, waited for the card.
        unsafe {
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.texture_layout, None);
            device.destroy_sampler(self.sampler, None);
            device.destroy_sampler(self.within, None);
        }
        let surfaces = std::mem::take(&mut self.surfaces);
        let gloss = std::mem::take(&mut self.gloss);
        let tables = surfaces.into_iter().chain([gloss]).chain(std::mem::take(&mut self.metals));
        tables.for_each(|image| self.gpu.free_image(image));
        if let Ok(pictures) = self.pictures.get_mut() {
            let images = pictures.drain().filter_map(|(_, made)| made);
            images.for_each(|(_, image)| self.gpu.free_image(image));
        }
        if let Ok(lists) = self.lists.get_mut() {
            self.gpu.free(std::mem::take(&mut lists.material_buffer));
        }
        self.gpu.free(std::mem::take(&mut self.deeps));
        self.grains.take().into_iter().for_each(|grains| grains.free(&self.gpu));
    }
}
