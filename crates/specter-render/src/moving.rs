//! What is not in the still scene: the game's draws of one frame, taken as its own vertex shaders placed them. They are
//! turned back from the picture into the world, and made into one structure for each layer, anew for each frame.

use crate::closed::Closed;
use crate::geometry::{GLARE, GpuPart, GpuVertex, NOT_SEEN, Placed, Sizes, Structure, mask};
use crate::glow::Shiner;
use crate::gpu::{Buffer, Held, Work, full_barrier};
use crate::matter::{Cache, Wish, Worn};
use crate::renderer::SLOTS;
use crate::store::{Finish, GpuMaterial, MOVING_FREE, MOVING_MATERIALS, Store};
use crate::through::Medium;
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::scene::{Blend, Camera, IN_PLACE, Layer};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What DXVK says of a captured draw: `SpecterDraw` in patches/dxvk.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Captured {
    /// 32 bytes to a vertex: its place in the picture, its place on the texture, two colours.
    pub outputs: u64,
    /// The game's own indices; 0: the vertices are drawn in order.
    pub indices: u64,
    /// The game's own numbers for the first captured vertex; 0: there are none.
    pub positions: u64,
    pub normals: u64,
    pub vertices: u32,
    pub index_count: u32,
    pub index_size: u32,
    /// The index of the first captured vertex.
    pub lowest: u32,
    pub position_stride: u32,
    pub position_type: u32,
    pub normal_stride: u32,
    pub normal_type: u32,
    /// The game gives each vertex a colour: 1, and an alpha: 2.
    pub painted: u32,
    pub spare: u32,
    /// Its own and the one that goes over into it, then what else says something of it: [`crate::store::Told`].
    pub textures: [vk::ImageView; TEXTURES],
    /// No two images have the same number.
    pub images: [u64; TEXTURES],
    pub sizes: [vk::Extent2D; TEXTURES],
    pub layouts: [vk::ImageLayout; TEXTURES],
}

pub const TEXTURES: usize = 5;
/// The first of them have its colours.
pub const BASES: usize = 2;

/// How corners make triangles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    List,
    Strip,
    Fan,
}

impl Shape {
    fn triangles(self, corners: u32) -> u32 {
        match self {
            Shape::List => corners / 3,
            Shape::Strip | Shape::Fan => corners.saturating_sub(2),
        }
    }
}

/// One of the game's draws, for one frame.
#[derive(Debug, Clone, Copy)]
pub struct Drawn {
    pub captured: Captured,
    /// What tells it from others in the next frame, the surest first: numbers that stay the same for the same thing.
    pub names: [u64; 2],
    /// Where about it stands, to tell those of one name apart.
    pub place: [f32; 3],
    /// The camera the game drew it with.
    pub camera: Camera,
    pub layer: Layer,
    pub shape: Shape,
    pub blend: Blend,
    pub finish: Finish,
    /// Which way round its triangles are, seen in the picture from outside; `None`: they have no outside.
    pub clockwise: Option<bool>,
    /// It lies on something else, and is meant to be seen over it.
    pub on_top: bool,
    pub biased: bool,
    /// A texture layer over the identical vertices. Plane ordering works from any viewpoint.
    pub same_surface: bool,
    /// It is seen through everything: light that is strewn in the eye, and no thing in the world.
    pub glare: bool,
    /// The mean length of a line through the solid of clear matter it closes round, in the world's units, where that is
    /// known ([`crate::closed::Closed`]). The capture leaves it `None`.
    pub solid: Option<f32>,
}

impl Drawn {
    /// Whether it has light of its own. (The face of a medium has none: what is dissolved in it is lit; nor has clear
    /// matter)
    pub fn shines(&self) -> bool {
        let Finish { glow, glow_by_alpha, .. } = &self.finish;
        let some = glow.iter().zip(glow_by_alpha).any(|(a, b)| *a > 0.0 || a + b > 0.0);
        // The game can draw a reflected camera as an unlit texture.
        // Its radiance is already supplied by tracing the reflected ray.
        // An edge has no luminous triangle area.
        some && !self.finish.mirror && !self.finish.wire
            && !matches!(self.blend, Blend::Multiply(_))
            && self.medium().is_none()
            && !self.clear()
    }

    /// Whether it is clear matter, as glass is: the game draws what lies behind it there ([`crate::Behind`]), and it is
    /// no face of a medium. It shows nothing of its own, and its colours are what gets through it.
    pub(crate) fn clear(&self) -> bool {
        (self.finish.crystal.is_some() || self.finish.through.behind.is_some()) && self.medium().is_none()
    }

    /// The medium it is the face of, as the way it is drawn says ([`crate::Through::medium`]): only in the world.
    // must be made universal: water in the surroundings far away is no medium yet, for its fog is in their own units
    pub(crate) fn medium(&self) -> Option<Medium> {
        (self.layer == Layer::World).then(|| self.finish.through.medium()).flatten()
    }

    /// Only explicit crystal paint gives a measured open surface a back interface.
    fn sheet(&self) -> bool {
        self.finish.crystal.is_some() && self.solid == Some(0.0)
    }

    fn output_vertices(&self) -> u32 {
        self.captured.vertices * if self.sheet() { 2 } else { 1 }
    }

    /// Whether its triangles are written twice, once each way round: where it has no outside, and where it is the face
    /// of a medium or of a solid, for light goes in and out of that.
    pub(crate) fn two_sided(&self) -> bool {
        self.clockwise.is_none() || self.medium().is_some() || self.solid.is_some()
    }

    /// How many triangles there are to it; none where it could not be captured.
    pub(crate) fn triangles(&self) -> u32 {
        let captured = &self.captured;
        if captured.outputs == 0 || captured.vertices == 0 {
            return 0;
        }
        self.shape.triangles(match captured.indices {
            0 => captured.vertices,
            _ => captured.index_count,
        })
    }

    /// What the kernels are to read of it, seen by a camera from a place, and enlarged around that by as much.
    pub(crate) fn moved(&self, (seen, eye, scale): (&Camera, [f32; 3], f32), to: &To) -> Moved {
        let captured = &self.captured;
        // Clockwise in the picture is counter-clockwise in a left-handed world's numbers
        let flipped = self.clockwise.unwrap_or(true) != left_handed(&self.camera);
        let plain = FLOATS.contains(&captured.position_type) && captured.normals != 0;
        // (clear matter and the face of a medium are not dyed: their colours are what gets through)
        let dye = self
            .finish
            .dye
            .filter(|_| captured.painted & 1 != 0 && self.finish.through.behind.is_none());
        let mut flags = 0;
        for (on, bit) in [
            (flipped, FLIPPED),
            (captured.painted & 1 != 0, PAINTED),
            (captured.painted & 2 != 0 && self.finish.second.is_none(), PAINTED_ALPHA),
            (self.finish.linear_paint, LINEAR),
            (self.two_sided(), TWO_SIDED),
            (dye.is_some(), DYED),
        ] {
            if on {
                flags |= bit;
            }
        }
        if let Some(part) = self.finish.second {
            // (as D3DCOLOR has them: blue lowest)
            flags |= SECOND | [16, 8, 0, 24][usize::from(part & 3)] << SECOND_AT;
        }
        Moved {
            eye,
            vertices: captured.vertices,
            forward: add([0.0; 3], seen.forward, scale),
            triangles: self.triangles(),
            right: add([0.0; 3], seen.right, seen.tangent[0] * scale),
            index_size: if captured.indices == 0 { 0 } else { captured.index_size },
            up: add([0.0; 3], seen.up, seen.tangent[1] * scale),
            shape: self.shape as u32,
            captured: captured.outputs,
            indices: captured.indices,
            positions: if plain { captured.positions } else { 0 },
            normals: captured.normals,
            position_stride: captured.position_stride,
            normal_stride: captured.normal_stride,
            normal_type: captured.normal_type,
            lowest: captured.lowest,
            to: to.vertices,
            to_indices: to.indices,
            first_vertex: to.first_vertex,
            nearer: to.nearer,
            flags,
            backing: 0.0,
            size: to.size,
            dye: dye.map_or([0.0; 12], bytemuck::cast),
        }
    }
}

/// Where the kernels put what they make of a draw.
pub struct To {
    /// Of all draws.
    pub vertices: u64,
    /// Its own.
    pub indices: u64,
    pub first_vertex: u32,
    /// It is moved out of what it lies on by this share of how far it is from the eye.
    pub nearer: f32,
    /// Where how large it is gets added up.
    pub size: u64,
}

/// How often its triangles are written.
pub fn sides(draw: &Drawn) -> u32 {
    if draw.sheet() { 4 } else if draw.two_sided() { 2 } else { 1 }
}

/// Records the making of the vertices and triangles of draws, whose records are at this address.
pub fn dispatch(work: &Work, makers: &Makers, list: u64, records: &[Moved]) {
    let device = &work.gpu.device;
    for (pipeline, triangles) in [(makers.vertices, false), (makers.triangles, true)] {
        // SAFETY: the kernels read what DXVK captured for this frame and write where the records say there is room.
        unsafe {
            let compute = vk::PipelineBindPoint::COMPUTE;
            device.cmd_bind_pipeline(work.commands, compute, pipeline);
            for (number, record) in records.iter().enumerate() {
                let at = list + (number * size_of::<Moved>()) as u64;
                device.cmd_push_constants(
                    work.commands,
                    makers.layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    &at.to_le_bytes(),
                );
                let count = if triangles { record.triangles } else { record.vertices };
                device.cmd_dispatch(work.commands, count.div_ceil(64), 1, 1);
            }
        }
        full_barrier(device, work.commands);
    }
}

/// A draw as a structure takes it, from the lists of all vertices and indices by their addresses.
pub fn geometry(
    draw: &Drawn,
    (vertices, indices): (u64, u64),
    all_vertices: u32,
) -> vk::AccelerationStructureGeometryKHR<'static> {
    let triangles = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
        .vertex_format(vk::Format::R32G32B32_SFLOAT)
        .vertex_data(vk::DeviceOrHostAddressConstKHR { device_address: vertices })
        .vertex_stride(size_of::<GpuVertex>() as u64)
        .max_vertex(all_vertices - 1)
        .index_type(vk::IndexType::UINT32)
        .index_data(vk::DeviceOrHostAddressConstKHR { device_address: indices });
    vk::AccelerationStructureGeometryKHR::default()
        .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
        .geometry(vk::AccelerationStructureGeometryDataKHR { triangles })
        // (light goes through the face of a medium, and through clear matter, however the game blends it)
        .flags(match draw.blend {
            Blend::None if draw.medium().is_none() && !draw.clear() => vk::GeometryFlagsKHR::OPAQUE,
            _ => vk::GeometryFlagsKHR::NO_DUPLICATE_ANY_HIT_INVOCATION,
        })
}

/// And which of those are its own, after `first` triangles of others.
pub fn range(record: &Moved, first: &mut u32) -> vk::AccelerationStructureBuildRangeInfoKHR {
    let count = record.triangles * if record.backing > 0.0 { 4 } else if record.flags & TWO_SIDED != 0 { 2 } else { 1 };
    let range = vk::AccelerationStructureBuildRangeInfoKHR::default()
        .primitive_count(count)
        .primitive_offset(*first * 12);
    *first += count;
    range
}

/// What the kernels read of a draw: `Moved` in shaders/moving.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Moved {
    eye: [f32; 3],
    vertices: u32,
    forward: [f32; 3],
    triangles: u32,
    right: [f32; 3],
    index_size: u32,
    up: [f32; 3],
    shape: u32,
    captured: u64,
    indices: u64,
    positions: u64,
    normals: u64,
    position_stride: u32,
    normal_stride: u32,
    normal_type: u32,
    lowest: u32,
    to: u64,
    to_indices: u64,
    first_vertex: u32,
    nearer: f32,
    flags: u32,
    backing: f32,
    /// Where how large it is gets added up.
    size: u64,
    /// Of one that is dyed: its colour where its vertices' red, green and blue are nothing, then where each is full.
    dye: [f32; 12],
}

/// For `Glare::how`: each of its triangles is followed by its turned copy (`GLARE_TWICE`).
const GLARE_TWICE: u32 = 4;

/// A draw that shows how something dazzles the eye: `Glare` in shaders/scene.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Glare {
    indices: u64,
    vertices: u64,
    vertices_before: u64,
    shift: i32,
    triangles: u32,
    /// How many the ones before it have together.
    first: u32,
    how: u32,
}

/// Writes down what dazzles the eye in a frame, into a list that nothing on the card may be reading any more, and tells
/// where that is and how many triangles are in it.
pub fn write_glares<'a>(
    work: &mut Work,
    list: &mut Buffer,
    glares: impl Iterator<Item = &'a Glare>,
) -> Result<(u64, u32)> {
    let mut all = 0;
    let glares: Vec<_> = glares
        .map(|glare| {
            let first = all;
            all += glare.triangles;
            Glare { first, ..*glare }
        })
        .collect();
    if all > 0 {
        let bytes: &[u8] = bytemuck::cast_slice(&glares);
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        room(work, list, "glares", bytes.len() as u64, usage, MemoryLocation::CpuToGpu)?;
        let to = list.bytes().ok_or_else(|| Error("memory the CPU cannot reach".into()))?;
        to[..bytes.len()].copy_from_slice(bytes);
    }
    Ok((list.address, all))
}

/// Its triangles run the other way round than the scene's.
const FLIPPED: u32 = 1;
/// The colours of its vertices count.
const PAINTED: u32 = 2;
/// And are light, not on the screen's curve.
const LINEAR: u32 = 4;
/// Its triangles are written twice, once each way round.
const TWO_SIDED: u32 = 8;
/// Its vertices' alpha counts.
const PAINTED_ALPHA: u32 = 16;
/// Its vertices' red, green and blue say how much of each of three dyes it has: `Moved::dye`.
const DYED: u32 = 64;
/// How much of its second texture shows is in what was captured as their alpha, from the bit on that is in the flags too,
/// as a number after so many bits.
const SECOND: u32 = 32;
const SECOND_AT: u32 = 8;

/// In place of [`Captured::normal_type`]: two bytes, as Source packs a normal into them.
pub const FOLDED: u32 = 100;

/// `D3DDECLTYPE` of three and of four plain numbers.
const FLOATS: [u32; 2] = [2, 3];

/// What a frame's draws leave for the next one to know them again by.
#[derive(Default)]
pub struct Trail {
    /// All their vertices, by address.
    vertices: u64,
    draws: HashMap<Name, Vec<Left>>,
    found: HashSet<u32>,
    // Persistent screen glows versus additive particle bursts.
    overlays: HashSet<u64>,
    /// How many things there have been in all frames so far.
    things: u32,
}

/// A name, how many vertices it has, and its layer.
type Name = (u64, u32, Layer);

struct Left {
    place: [f32; 3],
    first_vertex: u32,
    /// A number it keeps for as long as it is drawn.
    thing: u32,
}

impl Trail {
    fn names(draw: &Drawn) -> [Name; 2] {
        draw.names.map(|name| (name, draw.captured.vertices, draw.layer))
    }

    fn leave(&mut self, draw: &Drawn, first_vertex: u32, thing: u32) {
        for name in Self::names(draw) {
            let left = self.draws.entry(name).or_default();
            left.push(Left { place: draw.place, first_vertex, thing });
        }
    }

    /// Where the vertices of a draw began in the frame before, and its number. Each is given out once, to the nearest.
    fn find(&mut self, draw: &Drawn) -> Option<(u32, u32)> {
        // What went further in one frame is something else
        const FURTHEST: f32 = 200.0;
        let apart = |left: &Left| {
            let parts = left.place.iter().zip(draw.place).map(|(a, b)| (a - b) * (a - b));
            parts.sum::<f32>()
        };
        Self::names(draw).iter().find_map(|name| {
            let left = self.draws.get(name)?.iter();
            let left = left.filter(|left| !self.found.contains(&left.first_vertex));
            let nearest = left.map(|left| (apart(left), left.first_vertex, left.thing));
            let (apart, first, thing) = nearest.min_by(|a, b| a.0.total_cmp(&b.0))?;
            (apart < FURTHEST * FURTHEST && self.found.insert(first)).then_some((first, thing))
        })
    }
}

/// The pipelines that turn captured draws into geometry.
pub struct Makers {
    pub layout: vk::PipelineLayout,
    pub vertices: vk::Pipeline,
    pub triangles: vk::Pipeline,
}

/// One frame's moving things on the card.
#[derive(Default)]
pub struct Moving {
    vertices: Buffer,
    indices: Buffer,
    /// What the kernels read of each draw, then the parts of the structures.
    lists: Buffer,
    /// How large each draw is.
    sizes: Buffer,
    scratch: Buffer,
    structures: [Option<Structure>; LAYERS.len() + 1],
    /// Those of them whose light is looked for by itself.
    shiners: Vec<Shiner>,
    glares: Vec<Glare>,
    /// What they wear, which stays as long as it is here.
    worn: Vec<Arc<Worn>>,
}

/// Those with a structure of their own. One more is for what dazzles the eye, wherever its source is.
const LAYERS: [Layer; 4] = [Layer::World, Layer::Held, Layer::Far, Layer::Own];

/// The number of the structure a draw goes into.
fn structure_of(draw: &Drawn) -> usize {
    let layer = LAYERS.iter().position(|one| *one == draw.layer).filter(|_| !draw.glare);
    layer.unwrap_or(LAYERS.len())
}

/// Where a layer stands in a frame: its eye, and by how much it is enlarged around it.
pub struct Around<'a> {
    /// Scene-owned maps are valid until the renderer changes world.
    pub coatings: &'a [Worn],
    /// The camera of the frame's world.
    pub camera: Camera,
    /// The surroundings are this much larger here than where the game draws them.
    pub far_scale: f32,
    /// How many of the world's units make a metre.
    pub units_per_meter: f32,
    /// To map first-person markings to display white as the eye adapts.
    pub exposure: f32,
}

/// How far the `number`th draw that lies on something else is moved out of it, as a share of how far it is from the eye,
/// as a depth bias does: alike in a world of inches and one of metres. Each a little more than the one before, so that
/// none hides another by chance. (Two hundred units away, as far as they were in Garry's Mod's inches before.)
fn lift(number: usize) -> f32 {
    1e-4 + 5e-7 * number as f32
}

fn add(a: [f32; 3], b: [f32; 3], by: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + b[i] * by)
}

/// Whether right, up and forward make a left-handed set, as Direct3D's own pictures do.
fn left_handed(camera: &Camera) -> bool {
    let ([a, b, c], [d, e, f]) = (camera.right, camera.up);
    let across = [b * f - c * e, c * d - a * f, a * e - b * d];
    across.iter().zip(camera.forward).map(|(a, b)| a * b).sum::<f32>() > 0.0
}

/// Makes room for at least `size` bytes. The card may still be reading the old ones for the frame after theirs.
pub fn room(
    work: &mut Work,
    buffer: &mut Buffer,
    name: &str,
    size: u64,
    usage: vk::BufferUsageFlags,
    location: MemoryLocation,
) -> Result<()> {
    if buffer.size < size {
        let larger = work.gpu.buffer(name, size + size / 2, usage, location)?;
        work.held.buffers.push(std::mem::replace(buffer, larger));
    }
    Ok(())
}

impl Moving {
    pub fn shiners(&self) -> &[Shiner] {
        &self.shiners
    }

    pub fn glares(&self) -> &[Glare] {
        &self.glares
    }

    pub fn retire(&mut self, held: &mut Held) {
        self.shiners.clear();
        self.glares.clear();
        self.worn.clear();
        let Moving { vertices, indices, lists, sizes, scratch, .. } = self;
        for buffer in [vertices, indices, lists, sizes, scratch] {
            held.buffers.push(std::mem::take(buffer));
        }
        for structure in self.structures.iter_mut().filter_map(Option::take) {
            held.structures.push(structure.raw);
            held.buffers.push(structure.buffer);
        }
    }

    /// Records the making of everything drawn, and gives what to put into the frame's scene. `slot` is the number of the
    /// frame's part of the store's lists; nothing on the card may be writing to that or this any more. `trail` is what the
    /// frame before left, and what this one leaves afterwards.
    pub fn make(
        &mut self,
        work: &mut Work,
        makers: &Makers,
        (store, slot, cache): (&Store, u32, &mut Cache),
        (drawn, closed): (&[Drawn], &mut Closed),
        around: &Around,
        trail: &mut Trail,
    ) -> Result<Vec<Placed>> {
        let gpu = work.gpu;
        let mut drawn: Vec<Drawn> =
            drawn.iter().map(|draw| Drawn { solid: closed.chord(draw), ..*draw }).collect();
        self.shiners.clear();
        self.glares.clear();
        self.worn.clear();
        let mut before = std::mem::take(trail);
        // A group of newly appearing small additive sheets can be the
        // actual emitter. Keep persistent halos in the optical glare path.
        let particle = |draw: &Drawn| draw.glare && draw.layer == Layer::World
            && draw.shines() && draw.triangles() <= 32 && draw.captured.images[0] != 0;
        for draw in drawn.iter().filter(|draw| particle(draw)) {
            trail.overlays.insert(draw.captured.images[0]);
        }
        if before.vertices != 0 && trail.overlays.difference(&before.overlays).take(2).count() == 2 {
            for draw in &mut drawn {
                if particle(draw) && !before.overlays.contains(&draw.captured.images[0]) {
                    draw.glare = false;
                }
            }
        }
        // The camera rig has no valid third-person pose. Only draw an
        // actual world attachment supplied with the character in Layer::Own.
        // Layer by layer, and in the game's order within each
        let mut draws: Vec<&Drawn> = drawn
            .iter()
            .filter(|draw| draw.triangles() > 0)
            .take(MOVING_MATERIALS as usize)
            .collect();
        draws.sort_by_key(|draw| structure_of(draw));
        if draws.is_empty() {
            return Ok(Vec::new());
        }
        let all_vertices: u32 = draws.iter().map(|draw| draw.output_vertices()).sum();
        let all_triangles: u32 = draws.iter().map(|draw| draw.triangles() * sides(draw)).sum();
        // (and copied from, to see whether they close round a solid)
        let read = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR
            | vk::BufferUsageFlags::TRANSFER_SRC;
        let vertex_size = size_of::<GpuVertex>() as u64;
        let size = u64::from(all_vertices) * vertex_size;
        room(work, &mut self.vertices, "moving vertices", size, read, MemoryLocation::GpuOnly)?;
        let size = u64::from(all_triangles) * 12;
        room(work, &mut self.indices, "moving indices", size, read, MemoryLocation::GpuOnly)?;
        let parts_at = draws.len() * size_of::<Moved>();
        let size = (parts_at + draws.len() * size_of::<GpuPart>()) as u64;
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        room(work, &mut self.lists, "moving draws", size, usage, MemoryLocation::CpuToGpu)?;
        let size = draws.len() as u64 * 4;
        let usage = usage | vk::BufferUsageFlags::TRANSFER_DST;
        room(work, &mut self.sizes, "moving sizes", size, usage, MemoryLocation::GpuOnly)?;
        trail.vertices = self.vertices.address;
        trail.things = before.things;

        let (mut records, mut parts) = (Vec::new(), Vec::new());
        let (mut textures, mut numbers) = (Vec::new(), HashMap::new());
        let (mut materials, mut asks) = (Vec::new(), Vec::new());
        let (mut first_vertex, mut first_triangle) = (0, 0);
        for (number, draw) in draws.iter().enumerate() {
            let Drawn { captured, camera, .. } = draw;
            // What is held is drawn with a camera of its own, to look right in front of the world's
            let seen = if draw.layer == Layer::Held { &around.camera } else { camera };
            let (eye, scale) = match draw.layer {
                Layer::Far => (around.camera.position, around.far_scale),
                _ => (seen.position, 1.0),
            };
            let count = draw.triangles();
            let mut record = draw.moved(
                (seen, eye, scale),
                &To {
                    vertices: self.vertices.address,
                    indices: self.indices.address + u64::from(first_triangle) * 12,
                    first_vertex,
                    // (not the faces of what may be a solid of clear matter: they hide nothing they lie on, and moved
                    // out each along its own way they would part where they meet at an edge, and the solid be open)
                    nearer: if draw.on_top && !draw.same_surface && !Closed::may_be(draw) { lift(number) } else { 0.0 },
                    size: self.sizes.address + number as u64 * 4,
                },
            );
            if draw.sheet() {
                // No thickness was supplied by this mesh. Model a 10 mm pane.
                record.backing = 0.01 * around.units_per_meter;
            }
            records.push(record);
            let shown: [_; BASES] = std::array::from_fn(|i| match captured.textures[i] {
                view if view == vk::ImageView::null() => None,
                view => numbers.get(&view).copied().or_else(|| {
                    let number = textures.len() as u32;
                    (number < MOVING_FREE).then(|| {
                        textures.push((view, captured.layouts[i]));
                        numbers.insert(view, number);
                        number
                    })
                }),
            });
            let shown = shown.map(|one| one.map(|number| Store::moving_texture(slot, number)));
            // The live frame follows the scene's recognition results and
            // fades. Lasting captures own their textures across frames.
            let shared = draw.finish.coating.filter(|_| slot < SLOTS as u32)
                .and_then(|id| around.coatings.get(id as usize));
            // A display is a render target for this draw, never a still material.
            let wish = if shared.is_none() && !draw.finish.display && draw.finish.crystal.is_none() { Wish::of(draw) } else { None };
            if let (Some(number), Some(wish)) = (shown[0], &wish) {
                // (what is drawn once stays as long as the frame's part of the lists that has it)
                cache.shown_as(number, wish, slot >= SLOTS as u32);
            }
            let worn = wish.and_then(|wish| cache.ask(&wish).0);
            let bare = shared.or(worn.as_deref()).unwrap_or(&Worn::BARE);
            let mut material =
                GpuMaterial::moving(shown, bare, draw, store.levels, around.units_per_meter);
            // The camera and the feedback screen both carry display RGB.
            // Limit adaptive panel white to a daylight-readable display,
            // retaining the ordinary emissive level at low light.
            if draw.finish.display {
                material.bright = material.bright.max((0.7 / around.exposure.max(1e-6)).min(8000.0));
            }
            // Masked self-lit paint can be visible in darkness without being
            // as bright as a screen. Leave additive flashes and lamps alone.
            if draw.layer == Layer::Held && draw.blend == Blend::None
                && draw.finish.tint.iter().any(|&v| v > 0.0)
                && draw.finish.glow_by_alpha.iter().any(|&v| v != 0.0)
            {
                material.bright = material.bright.min(2.0 / around.exposure.max(1e-6));
            }
            materials.push(material);
            self.worn.extend(worn);
            let material = Store::moving_material(slot, number as u32);
            let shines = draw.shines() && !draw.glare;
            if shines && matches!(draw.layer, Layer::World | Layer::Held) {
                let lists =
                    (self.indices.address + u64::from(first_triangle) * 12, self.vertices.address);
                let held = draw.layer == Layer::Held;
                self.shiners.push(Shiner::new(lists, material, (count, sides(draw)), held));
            }
            let (shift, thing) = match before.find(draw) {
                Some((first, thing)) => (first as i32 - first_vertex as i32, thing),
                None => {
                    trail.things = trail.things.wrapping_add(1);
                    (NOT_SEEN, trail.things)
                }
            };
            // Of two that are the same size, one and the same is seen in all frames. Of those that are meant to be seen over
            // what they lie on, the last
            let lies = match draw.on_top {
                true => -1.0 - number as f32,
                false => 1.0 + 0.01 * (f64::from(thing) * 0.618_033_988_75).fract() as f32,
            };
            parts.push(GpuPart { first_index: first_triangle * 3, material, shift, lies });
            if draw.glare {
                self.glares.push(Glare {
                    indices: self.indices.address + u64::from(first_triangle) * 12,
                    vertices: self.vertices.address,
                    vertices_before: before.vertices,
                    shift,
                    triangles: count,
                    first: 0,
                    how: match draw.layer {
                        Layer::Held => 1,
                        Layer::Far => 2,
                        _ => 0,
                    } | if sides(draw) == 2 { GLARE_TWICE } else { 0 },
                });
            }
            trail.leave(draw, first_vertex, thing);
            let at = u64::from(first_vertex) * vertex_size;
            asks.push((*draw, at, first_vertex, u64::from(first_triangle) * 12));
            first_vertex += draw.output_vertices();
            first_triangle += count * sides(draw);
        }
        store.name_moving(slot, &materials, &textures)?;
        let lists = self.lists.bytes();
        let lists = lists.ok_or_else(|| Error("memory the CPU cannot reach".into()))?;
        lists[..parts_at].copy_from_slice(bytemuck::cast_slice(&records));
        let part_bytes: &[u8] = bytemuck::cast_slice(&parts);
        lists[parts_at..][..part_bytes.len()].copy_from_slice(part_bytes);

        // SAFETY: the list was made as long as that above, and nothing on the card is using it.
        unsafe {
            let size = draws.len() as u64 * 4;
            gpu.device.cmd_fill_buffer(work.commands, self.sizes.raw, 0, size, 0);
        }
        dispatch(work, makers, self.lists.address, &records);
        // (what stays once and for all is no thing that stands about)
        if (slot as usize) < SLOTS {
            closed.ask(work, slot as usize, &asks, (&self.vertices, &self.indices))?;
        }
        self.build(work, &draws, &records, (all_vertices, before.vertices), parts_at as u64)
    }

    /// One structure for each layer that has anything.
    fn build(
        &mut self,
        work: &mut Work,
        draws: &[&Drawn],
        records: &[Moved],
        (all_vertices, vertices_before): (u32, u64),
        parts_at: u64,
    ) -> Result<Vec<Placed>> {
        let gpu = work.gpu;
        let parts = self.lists.address + parts_at;
        let addresses = (self.vertices.address, self.indices.address);
        let geometries: Vec<_> =
            draws.iter().map(|draw| geometry(draw, addresses, all_vertices)).collect();
        let mut first = 0;
        let ranges: Vec<_> = records.iter().map(|record| range(record, &mut first)).collect();
        let mut placed = Vec::new();
        let (mut infos, mut scratch_size) = (Vec::new(), 0);
        for (number, kept) in self.structures.iter_mut().enumerate() {
            let start = draws.iter().take_while(|draw| structure_of(draw) < number).count();
            let own = draws[start..].iter().take_while(|draw| structure_of(draw) == number);
            let count = own.count();
            if count == 0 {
                continue;
            }
            let own = start..start + count;
            let info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
                .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL)
                .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_BUILD)
                .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
                .geometries(&geometries[own.clone()]);
            let scratch = Structure::fit(gpu, "moving", &info, &ranges[own.clone()], kept)?;
            let Some(structure) = kept else { continue };
            infos.push((info.dst_acceleration_structure(structure.raw), scratch_size, own));
            scratch_size += scratch.next_multiple_of(gpu.scratch_alignment);
            let parts = parts + (size_of::<GpuPart>() * start) as u64;
            let lists = (self.vertices.address, self.indices.address, parts);
            let seen_by = LAYERS.get(number).map_or(GLARE, |layer| mask(*layer));
            let sizes = Sizes::Parts(self.sizes.address + start as u64 * 4);
            let placed_here = Placed::at(structure.address, lists, sizes, &IN_PLACE, seen_by);
            placed.push(placed_here.moved_from(vertices_before));
        }
        let size = scratch_size + gpu.scratch_alignment;
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        room(work, &mut self.scratch, "moving scratch", size, usage, MemoryLocation::GpuOnly)?;
        let scratch = self.scratch.address.next_multiple_of(gpu.scratch_alignment);
        let own_ranges: Vec<_> = infos.iter().map(|(_, _, own)| &ranges[own.clone()]).collect();
        let infos: Vec<_> = infos
            .iter()
            .map(|(info, at, _)| {
                info.scratch_data(vk::DeviceOrHostAddressKHR { device_address: scratch + at })
            })
            .collect();
        // SAFETY: the infos point at lists that live until here and at buffers kept until the card has run the commands.
        unsafe {
            gpu.acceleration.cmd_build_acceleration_structures(work.commands, &infos, &own_ranges);
        }
        Ok(placed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        assert_eq!(size_of::<Captured>(), 216);
        assert_eq!(size_of::<Moved>(), 200);
        assert_eq!(size_of::<Glare>(), 40);
    }

    #[test]
    fn hands() {
        // Looking along +x with +z up: Garry's Mod's world, right-handed
        let camera = Camera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            right: [0.0, -1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            tangent: [1.0; 2],
        };
        assert!(!left_handed(&camera));
        assert!(left_handed(&Camera { right: [0.0, 1.0, 0.0], ..camera }));
    }

    #[test]
    fn what_lies_on_something_is_lifted_alike_in_inches_and_metres() {
        // Two hundred inches away, as far as before: two hundredths of an inch, and a ten-thousandth more for each draw
        for number in [0, 10, 1000] {
            let before = 0.02 + 1e-4 * number as f32;
            assert!((lift(number) * 200.0 - before).abs() < 1e-5, "{number}");
        }
        // Three metres away in a game of metres: less than a millimetre, and not two centimetres and more
        assert!(lift(0) * 3.0 < 1e-3);
        assert!(lift(4000) * 3.0 < 1e-2);
        assert!(lift(1) > lift(0));
    }
}
