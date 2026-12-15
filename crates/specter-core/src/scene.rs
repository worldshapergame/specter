//! What Specter draws, in words no game owns. Adapters fill this in; the renderer reads it. Lengths are in the game's
//! own unit, which [`Scene::units_per_meter`] makes physical.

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
    Alpha,
    Add,
}

#[derive(Debug, Clone, Default)]
pub struct Material {
    /// For logs only; nothing is decided by it.
    pub name: String,
    /// Places in [`Scene::textures`].
    pub base: Option<u32>,
    /// Shown by as much as a vertex's `second` says.
    pub base2: Option<u32>,
    pub blend: Blend,
    pub two_sided: bool,
    /// Multiplies the texture, in the same curve as the texture's own values.
    pub tint: [f32; 3],
    pub alpha: f32,
    /// The world ends here: rays go on in the far surroundings, then in the sky.
    pub opening: bool,
    /// The game draws it at its own brightness, lit or not.
    pub unlit: bool,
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
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
}

/// Three rows: the turned and scaled axes, and the place in the last column.
pub type Transform = [[f32; 4]; 3];

pub const IN_PLACE: Transform = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    World,
    /// Surroundings only seen through the world's openings.
    Far,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instance {
    pub mesh: u32,
    pub transform: Transform,
    pub layer: Layer,
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub units_per_meter: f32,
    pub textures: Vec<Texture>,
    pub materials: Vec<Material>,
    pub meshes: Vec<Mesh>,
    pub instances: Vec<Instance>,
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
