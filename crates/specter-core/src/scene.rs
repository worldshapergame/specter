//! What Specter draws, in words no game owns. Adapters fill this in; the renderer reads it. Lengths are in the game's
//! own unit, which [`Scene::units_per_meter`] makes physical.

use crate::clues::Clues;
use crate::levels::Usual;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pixels {
    Bc1,
    Bc2,
    Bc3,
    Rgba8,
    Rgba16F,
}

#[derive(Debug, Clone)]
pub struct Texture {
    /// For logs only; nothing is decided by it.
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    /// Colour to be seen (true) or numbers such as a normal map's (false).
    pub color: bool,
    /// The levels, the largest first.
    pub mips: Arc<Vec<Vec<u8>>>,
}

/// How a surface is laid over what is behind it, as the game draws it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Blend {
    #[default]
    None,
    /// Texels with less alpha than this are holes.
    Cutout(f32),
    /// What is behind shows by as much as alpha lacks.
    Alpha,
    /// The same, with a colour that already is as weak as alpha says.
    Premultiplied,
    /// The colour is added to what is behind, by as much as alpha says.
    AddByAlpha,
    /// The colour is added to what is behind.
    Add,
    /// What is behind is multiplied by the colour, and by this.
    Multiply(f32),
}

/// Water and the like, behind its surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Medium {
    /// What is seen where nothing gets through any more, on the same curve as a texture's values.
    pub color: [f32; 3],
    /// Half of what is this far behind the surface still gets through.
    pub half: f32,
    /// The surface is the one seen from within, where it ends.
    pub leaving: bool,
}

/// The light a surface sends out by itself, as the game draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Glow {
    #[default]
    None,
    /// All of its colour, and no light that falls on it comes back.
    Whole,
    /// As much of its colour as the texture's alpha says; light that falls on it gets the rest.
    ByAlpha,
    /// A picture painted lit, far away (as a game's sky room has its town): lit as any surface by the light there, and
    /// glowing too, as a screen does, for what it shows lit where there is none.
    Backdrop,
}

/// What a surface gives back as from a mirror, besides what it gives back evenly to all sides.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Gloss {
    /// How much of the light that falls straight on it; from the side there is more. 0: none from nowhere.
    pub reflects: f32,
    /// From 0, as smooth as a mirror, to 1.
    pub rough: f32,
    /// How much of it is bare metal, from 0 to 1. That gives back light as from a mirror only, by its colour.
    pub metal: f32,
}

/// Where a surface is smoother than the rest of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Polish {
    /// The place in [`Scene::textures`] of the one that says where; none: it is everywhere.
    pub mask: Option<(u32, Says)>,
    /// So rough it is there,
    pub rough: f32,
    /// or as the red of this one has it: the power of the highlights that the game draws, where that is nothing and
    /// where it is full.
    pub powers: Option<(u32, [f32; 2])>,
}

/// What of a texture says how much of something there is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Says {
    Alpha,
    /// What its alpha lacks to 1.
    AlphaLess,
    Color,
    /// Its alpha, of something that can be seen through: nothing is there where that is nothing, and where it is full
    /// nothing shows through, so it is as dull as most things are. All between is glass.
    Through,
}

impl Gloss {
    /// What nearly everything that is no metal gives back of light falling straight on it, glass too.
    const PLAIN: f32 = 0.04;

    /// Until surfaces are looked at more closely: something solid, in which the game shows mirrored things by as much as
    /// `shown` says, from 0 to 1.
    pub fn solid(shown: f32) -> Self {
        // Dim environment maps can still have sharp reflections. Narrow the
        // broad lobe without turning weak reflections into perfect mirrors.
        let weight = shown.clamp(0.0, 1.0);
        let dull = 1.0 - weight;
        let rough = (0.85 * dull * dull).min(0.115 + 0.735 * (-10.0 * weight).exp());
        // The strength of a captured environment lookup is a coating cue,
        // not a metalness value. Bound the normal-incidence return and let
        // the BSDF remove the reflected share from the diffuse response.
        let reflects = Self::PLAIN + 0.12 * weight;
        Gloss { reflects, rough: rough.max(0.02), ..Self::MATT }
    }

    /// What a game shows of surroundings and of lamps in something solid is one thing here, and the smoother of the two
    /// counts. `shown` is how much of surroundings there is, by a picture that says where if they are `masked`; `power`
    /// that of the highlights. Gives how it is all over, and how rough where a picture says that it is polished.
    pub fn seen(shown: f32, masked: bool, power: Option<f32>) -> (Self, f32) {
        let mut gloss = Self::solid(shown);
        let polished = gloss.rough.min(power.map_or(1.0, Self::rough_of));
        if masked {
            gloss.rough = Self::solid(0.0).rough;
        }
        (gloss, polished)
    }

    /// Clear matter that the game shows `shown` of its surroundings in, where looked at straight. Where that is as much as
    /// a smooth face of any clear thing gives back (from ice to beyond rutile), it is what this one gives back: and so
    /// how much it bends light (shaders/optics.slang's `indexOf`). Else, as glass: the game's own choice says nothing.
    pub fn clear(shown: f32) -> Gloss {
        // (ice, of index 1.30; and of index 3, beyond rutile's 2.9)
        const LEAST: f32 = 0.017;
        const MOST: f32 = 0.25;
        let reflects = if (LEAST..=MOST).contains(&shown) { shown } else { Self::PLAIN };
        Gloss { reflects, ..Self::GLASS }
    }

    /// Something that mirrors nothing.
    pub const MATT: Gloss = Gloss { reflects: 0.0, rough: 0.0, metal: 0.0 };
    pub const GLASS: Gloss = Gloss { reflects: Self::PLAIN, rough: 0.02, ..Self::MATT };
    pub const WATER: Gloss = Gloss { reflects: 0.02, rough: 0.02, ..Self::MATT };

    /// How rough a surface is whose highlights a game draws as a cosine to the power of this.
    pub fn rough_of(power: f32) -> f32 {
        // A Phong lobe is measured about the reflected direction.
        // The microfacet half-angle is half as large near the peak.
        (2.0 / (4.0 * power.max(0.0) + 2.0)).powf(0.25)
    }
}

/// A picture of which way a surface leans in each place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bumps {
    /// The place in [`Scene::textures`].
    pub texture: u32,
    pub kind: Leans,
}

/// How such a picture says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Leans {
    /// Red to the right, green downwards and blue outwards, as DirectX has it.
    #[default]
    Down,
    /// With green upwards, as OpenGL does.
    Up,
    /// How much light comes from each of three sides, as Source has it: right, left and down, left and up.
    Sides,
    /// As DirectX has it, but with its red kept in its alpha, and blue left to be worked out from red and green: so many
    /// games keep it sharper in a texture made smaller.
    RedInAlpha,
    /// The same, with its red times its alpha for its red: one of the two may be full and the other say it, as a shader
    /// takes it that reads either kind.
    RedByAlpha,
}

/// A picture of how high a surface is in each place. All of it lies under the triangles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heights {
    /// The place in [`Scene::textures`]: its red is nothing where it is deepest, and full where the triangles are.
    pub texture: u32,
    /// How deep that is, as a share of how wide the texture lies there.
    pub deep: f32,
}

/// A picture that lies over a surface's textures, so that they look less blurred from near or less alike from afar: where
/// it is half as bright as white it changes nothing, where it is white they are twice as bright.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Detail {
    /// The place in [`Scene::textures`]. Its values are numbers, and on no curve.
    pub texture: u32,
    /// It lies there so often in each direction for each time that the surface's own texture does.
    pub often: f32,
    /// So much of what it changes counts.
    pub share: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Material {
    /// A planar optical reflector, including fixed surfaces outside a captured view.
    pub mirror: bool,
    /// For logs only; nothing is decided by it.
    pub name: String,
    /// Places in [`Scene::textures`].
    pub base: Option<u32>,
    /// Shown by as much as a vertex's `second` says.
    pub base2: Option<u32>,
    /// Which way each of the two leans.
    pub bumps: [Option<Bumps>; 2],
    /// How high each of them is, if the game knows that itself.
    pub heights: [Option<Heights>; 2],
    /// Says where the second begins sooner or later than that: as much later as its green is, over a range as wide as
    /// twice its red.
    pub mixed: Option<u32>,
    pub detail: Option<Detail>,
    /// Where each of the two is smoother than `gloss` has it.
    pub polish: [Option<Polish>; 2],
    pub blend: Blend,
    pub two_sided: bool,
    /// Multiplies the texture, in the same curve as the texture's own values.
    pub tint: [f32; 3],
    pub alpha: f32,
    /// The world ends here: rays go on in the far surroundings, then in the sky.
    pub opening: bool,
    pub glow: Glow,
    /// The surface itself is clear, and this begins or ends there.
    pub medium: Option<Medium>,
    pub gloss: Gloss,
    /// What the way the game draws it tells of what it is made of. Its shape is asked for what that tells.
    pub clues: Clues,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// How much of the second texture shows.
    pub second: f32,
}

/// Triangles with one material, counter-clockwise seen from outside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub material: u32,
    pub first_index: u32,
    pub indices: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub name: String,
    /// It is a thing of its own, and no part of a building or of the ground.
    pub thing: bool,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
}

/// Three rows: the turned and scaled axes, and the place in the last column.
pub type Transform = [[f32; 4]; 3];

pub const IN_PLACE: Transform = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layer {
    World,
    /// Surroundings only seen through the world's openings.
    Far,
    /// What the player holds, seen before everything else.
    Held,
    /// The player's own body: the eye is in it and does not see it, but mirrors do, and it throws a shadow.
    Own,
    /// Where the world ends in sky.
    Opening,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instance {
    pub mesh: u32,
    pub transform: Transform,
    pub layer: Layer,
}

/// A lamp small enough to be a ball. Strengths are light as sRGB's red, green and blue, with no curve; as strong as 1 is
/// the light a white surface has to send out in all directions to be shown as plain white.
#[derive(Debug, Clone)]
pub struct Lamp {
    pub position: [f32; 3],
    /// What falls on a surface facing it from one unit away; from further, less by the square of that.
    pub strength: [f32; 3],
    /// Half as wide as it is.
    pub radius: f32,
    /// Nothing this near stops its light: a lamp stands in what holds it.
    pub holder: f32,
    /// Which of the game's [flickers](crate::game::Game::flickers) it follows.
    pub style: u32,
    pub beam: Beam,
    /// It lights the far surroundings, and nothing else.
    pub far: bool,
    /// The viewer holds it out in front of them, there or as far towards there as there is room.
    pub carried: bool,
}

impl Lamp {
    /// None: a place in a list where there is no lamp now.
    pub const DARK: Lamp = Lamp {
        position: [0.0; 3],
        strength: [0.0; 3],
        radius: 1.0,
        holder: HOLDER,
        style: 0,
        beam: Beam::AllRound,
        far: false,
        carried: false,
    };
}

/// As far as the things go that lamps usually stand in.
pub const HOLDER: f32 = 6.0;

/// Where a lamp shines to.
#[derive(Debug, Clone, Default)]
pub enum Beam {
    #[default]
    AllRound,
    /// Fully within the inner cone, not at all outside the outer one.
    Cone {
        along: [f32; 3],
        /// Cosines of the two cones' angles. Within both, light still gets less away from the middle, as it does from
        /// anything flat that shines.
        inner: f32,
        outer: f32,
        /// The power that the way from the one to the other goes by.
        power: f32,
    },
    /// What a projector throws: a picture, upright and as wide as it is at a distance of 1.
    Picture {
        along: [f32; 3],
        /// Half of it, to the right and up.
        right: [f32; 3],
        up: [f32; 3],
        /// None: it is not there yet, and the lamp stays dark.
        picture: Option<Arc<Texture>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sun {
    /// The way to it. (In a scene, up is along z)
    pub towards: [f32; 3],
    /// What falls on a surface that faces it.
    pub strength: [f32; 3],
    /// Half as wide as it is in the sky, as a tangent.
    pub radius: f32,
    pub style: u32,
}

/// The sun as wide as it is from the earth.
pub const SUN_RADIUS: f32 = 0.00465;

/// How a scene's far surroundings are laid out: the game keeps them small, around a middle of their own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Far {
    /// They are this much larger in the scene.
    pub scale: f32,
    /// Where the game has what stands at the scene's origin.
    pub middle: [f32; 3],
}

impl Default for Far {
    fn default() -> Self {
        Far { scale: 1.0, middle: [0.0; 3] }
    }
}

/// A baked environment at a world-space point. The texture uses the same
/// three-by-two face layout and one-texel gutters as the renderer's sky.
#[derive(Debug, Clone, Copy)]
pub struct ReflectionProbe {
    pub position: [f32; 3],
    pub texture: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub units_per_meter: f32,
    /// How strong the lights below are in this game if they are nothing special.
    pub usual: Usual,
    pub far: Far,
    pub textures: Vec<Texture>,
    pub reflection_probes: Vec<ReflectionProbe>,
    pub materials: Vec<Material>,
    /// Optional authored optical volumes by material slot, independent of coverage.
    pub crystals: std::collections::BTreeMap<u32, crate::glass::Crystal>,
    /// Optional physical surface properties by material index, independent of the optical model.
    pub acoustic_properties: std::collections::BTreeMap<u32, String>,
    pub meshes: Vec<Mesh>,
    pub instances: Vec<Instance>,
    pub lamps: Vec<Lamp>,
    pub sun: Option<Sun>,
    /// What the sky sends down from everywhere, on average over what a surface facing up sees of it.
    pub sky: Option<[f32; 3]>,
}

/// Where the picture is taken from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    /// Tangents of half the picture's width and height.
    pub tangent: [f32; 2],
}

#[cfg(test)]
mod tests {
    use super::Gloss;
    use crate::optics::index_of;

    #[test]
    fn clear_matter_bends_light_as_much_as_it_mirrors_says() {
        for n in [1.3098_f32, 1.5168, 1.7847, 2.4175, 3.0] {
            let straight = ((n - 1.0) / (n + 1.0)).powi(2);
            let gloss = Gloss::clear(straight);
            assert!((index_of(gloss.reflects) - n).abs() < 1e-3, "{n}");
            assert_eq!(gloss.metal, 0.0);
        }
        // (what no clear thing gives back says nothing)
        assert_eq!(Gloss::clear(0.4).reflects, Gloss::GLASS.reflects);
        assert_eq!(Gloss::clear(0.001).reflects, Gloss::GLASS.reflects);
    }
}
