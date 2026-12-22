//! Compiled maps: the world's surfaces, terrain, brush models, static props, lamps and entities.

use crate::bytes::{Bytes, Result, fail};
use crate::zip;
use std::borrow::Cow;
use std::collections::HashMap;

// The numbers of the parts a map file is made of
const ENTITIES: usize = 0;
const PLANES: usize = 1;
const TEXDATA: usize = 2;
const VERTICES: usize = 3;
const NODES: usize = 5;
const TEXINFO: usize = 6;
const FACES: usize = 7;
const LEAVES: usize = 10;
const EDGES: usize = 12;
const SURFEDGES: usize = 13;
const MODELS: usize = 14;
const LAMPS: usize = 15;
const LEAF_FACES: usize = 16;
const DISPLACEMENTS: usize = 26;
const NORMALS: usize = 30;
const NORMAL_PLACES: usize = 31;
const DISPLACED_VERTICES: usize = 33;
const GAME: usize = 35;
const FILES: usize = 40;
const CUBEMAPS: usize = 42;
const NAME_TEXT: usize = 43;
const NAME_PLACES: usize = 44;
const LAMPS_HDR: usize = 54;
const FACES_HDR: usize = 58;

/// What a surface is flagged as by the map compiler.
pub mod flag {
    pub const SKY_2D: i32 = 0x2;
    pub const SKY: i32 = 0x4;
    pub const TRIGGER: i32 = 0x40;
    pub const NO_DRAW: i32 = 0x80;
    pub const HINT: i32 = 0x100;
    pub const SKIP: i32 = 0x200;
    /// Surfaces that are not part of what is seen.
    pub const UNSEEN: i32 = TRIGGER | HINT | SKIP;
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// How much of the second texture shows, where a surface has two.
    pub second: f32,
}

/// Triangles with one material, counter-clockwise seen from the side that is seen.
#[derive(Debug, Clone, Default)]
pub struct Part {
    /// Place in [`Map::materials`].
    pub material: usize,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct Prop {
    pub model: String,
    pub origin: [f32; 3],
    /// Pitch, yaw, roll in degrees.
    pub angles: [f32; 3],
    pub skin: usize,
    pub scale: f32,
    /// In the small room that is drawn as the far surroundings.
    pub in_sky: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LampKind {
    /// A surface that shines, sampled at one place.
    Surface,
    Point,
    Spot,
    Sun,
    Sky,
}

#[derive(Debug, Clone)]
pub struct Lamp {
    pub kind: LampKind,
    pub origin: [f32; 3],
    pub color: [f32; 3],
    pub direction: [f32; 3],
    /// Cosines of a spot's inner and outer angle.
    pub cone: [f32; 2],
    /// The power the light falls by from the one to the other.
    pub power: f32,
    /// How strong it has to be, over its colour, to give off as much light in all when its light fades as real light does
    /// and not by the engine's own fall-off.
    pub strength: f32,
    pub style: i32,
    /// In the small room that is drawn as the far surroundings.
    pub in_sky: bool,
}

pub type Entity = Vec<(String, String)>;

pub fn value<'a>(entity: &'a Entity, key: &str) -> Option<&'a str> {
    entity.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str())
}

/// Three numbers of an entity's value, such as its origin.
pub fn vector(entity: &Entity, key: &str) -> Option<[f32; 3]> {
    let mut numbers = value(entity, key)?.split_whitespace().map(|part| part.parse().ok());
    Some([numbers.next()??, numbers.next()??, numbers.next()??])
}

/// The miniature room the engine draws as far surroundings, and how it is enlarged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyRoom {
    pub origin: [f32; 3],
    pub scale: f32,
}

pub struct Map {
    pub entities: Vec<Entity>,
    /// Names of the map's materials, without folder or ending.
    pub materials: Vec<String>,
    /// The world, without its sky room.
    pub world: Vec<Part>,
    /// Where the world ends in sky: what passes through here goes on in the sky room, then in the sky itself.
    pub openings: Vec<Part>,
    pub sky_room: Option<SkyRoom>,
    /// What stands in the sky room, at its own small size.
    pub sky_parts: Vec<Part>,
    /// Doors, lifts, glass that breaks: model 1 is `*1` in an entity's `model`. The first is empty.
    pub brushes: Vec<Vec<Part>>,
    pub props: Vec<Prop>,
    pub lamps: Vec<Lamp>,
    pub files: HashMap<String, zip::Entry>,
    pub cubemaps: Vec<[i32; 3]>,
}

struct Lumps<'a> {
    file: Bytes<'a>,
}

impl<'a> Lumps<'a> {
    fn get(&self, number: usize) -> Result<Cow<'a, [u8]>> {
        let entry = 8 + number * 16;
        let (at, length) = (self.file.index(entry)?, self.file.index(entry + 4)?);
        let size = self.file.u32(entry + 12)?;
        let data = self.file.slice(at, length)?;
        if size == 0 { Ok(Cow::Borrowed(data.0)) } else { unpack(data).map(Cow::Owned) }
    }
}

/// A packed part: `LZMA`, its size unpacked and packed, five properties, the data.
fn unpack(data: Bytes) -> Result<Vec<u8>> {
    if data.array(0)? != *b"LZMA" {
        return fail("a packed part that is not LZMA");
    }
    zip::unpack(&data.array::<5>(12)?, data.0.get(17..).unwrap_or(&[]), data.u32(4)? as usize)
}

/// All records of one size in a part.
fn all<T>(data: &[u8], size: usize, read: impl Fn(Bytes) -> Result<T>) -> Result<Vec<T>> {
    data.chunks_exact(size).map(|record| read(Bytes(record))).collect()
}

struct Face {
    plane: usize,
    first_edge: usize,
    edges: usize,
    texinfo: i16,
    displacement: i16,
}

struct TexInfo {
    u: [f32; 4],
    v: [f32; 4],
    flags: i32,
    texdata: i32,
}

struct Displacement {
    start: [f32; 3],
    first: usize,
    power: usize,
}

struct Leaf {
    solid: bool,
    area: i16,
    faces: (usize, usize),
}

/// What building a surface needs of the map.
struct Build {
    planes: Vec<([f32; 3], f32)>,
    vertices: Vec<[f32; 3]>,
    edges: Vec<[u16; 2]>,
    surfedges: Vec<i32>,
    texinfo: Vec<TexInfo>,
    /// Width and height, and the material, of each texdata.
    texdata: Vec<([f32; 2], usize)>,
    displacements: Vec<Displacement>,
    displaced: Vec<([f32; 3], f32, f32)>,
    normals: Vec<[f32; 3]>,
    normal_places: Vec<u16>,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: [f32; 3]) -> [f32; 3] {
    let length = dot(a, a).sqrt();
    if length > 1e-12 { a.map(|x| x / length) } else { [0.0, 0.0, 1.0] }
}

/// The way a polygon's corners turn, by Newell's sum: also right where the first corners lie on one line.
fn turn(corners: &[[f32; 3]]) -> [f32; 3] {
    let mut sum = [0.0; 3];
    for i in 1..corners.len().saturating_sub(1) {
        let part = cross(sub(corners[i], corners[0]), sub(corners[i + 1], corners[0]));
        sum = std::array::from_fn(|k| sum[k] + part[k]);
    }
    sum
}

impl Build {
    fn corners(&self, face: &Face) -> Option<Vec<[f32; 3]>> {
        let edges =
            self.surfedges.get(face.first_edge..face.first_edge.checked_add(face.edges)?)?;
        edges
            .iter()
            .map(|&edge| {
                let pair = self.edges.get(edge.unsigned_abs() as usize)?;
                self.vertices.get(pair[usize::from(edge < 0)] as usize).copied()
            })
            .collect()
    }

    /// The side a face is seen from: its own plane's. (The byte after it says how that lies to the plane that cuts the
    /// map there.)
    fn facing(&self, face: &Face) -> Option<[f32; 3]> {
        Some(self.planes.get(face.plane)?.0)
    }

    /// Adds the face's triangles to the part of its material; `normal_at` is its place in the list of normals.
    fn add(&self, face: &Face, normal_at: usize, into: &mut Parts) -> Option<()> {
        let info = self.texinfo.get(usize::try_from(face.texinfo).ok()?)?;
        let opening = info.flags & (flag::SKY | flag::SKY_2D) != 0;
        if info.flags & flag::UNSEEN != 0 || (info.flags & flag::NO_DRAW != 0 && !opening) {
            return None;
        }
        let (size, material) = *self.texdata.get(usize::try_from(info.texdata).ok()?)?;
        let uv = |p: [f32; 3]| {
            let along = |axis: &[f32; 4]| dot(p, [axis[0], axis[1], axis[2]]) + axis[3];
            [along(&info.u) / size[0].max(1.0), along(&info.v) / size[1].max(1.0)]
        };
        let corners = self.corners(face)?;
        if corners.len() < 3 {
            return None;
        }
        let flat = self.facing(face)?;
        let backwards = dot(turn(&corners), flat) < 0.0;
        let parts = if opening { &mut into.openings } else { &mut into.surfaces };
        let part = parts.entry(material).or_insert_with(|| Part { material, ..Part::default() });
        let base = part.vertices.len() as u32;
        let first = part.indices.len();
        if let Ok(number) = usize::try_from(face.displacement) {
            self.add_displacement(number, &corners, backwards, uv, part, base)?;
        } else {
            for (i, &position) in corners.iter().enumerate() {
                let normal = self
                    .normal_places
                    .get(normal_at + i)
                    .and_then(|&place| self.normals.get(place as usize))
                    .filter(|normal| dot(**normal, flat) > 0.0)
                    .map_or(flat, |normal| unit(*normal));
                part.vertices.push(Vertex { position, normal, uv: uv(position), second: 0.0 });
            }
            for i in 1..corners.len() as u32 - 1 {
                part.indices.extend([base, base + i, base + i + 1]);
            }
            if backwards {
                part.indices[first..].chunks_exact_mut(3).for_each(|corner| corner.swap(1, 2));
            }
        }
        Some(())
    }

    /// Terrain: the face's four corners, cut into a grid whose points are each moved.
    fn add_displacement(
        &self,
        number: usize,
        corners: &[[f32; 3]],
        backwards: bool,
        uv: impl Fn([f32; 3]) -> [f32; 2],
        part: &mut Part,
        base: u32,
    ) -> Option<()> {
        let displacement = self.displacements.get(number)?;
        let corners: [[f32; 3]; 4] = corners.try_into().ok()?;
        let far = |p: [f32; 3]| dot(sub(p, displacement.start), sub(p, displacement.start));
        let first = (0..4).min_by(|&a, &b| far(corners[a]).total_cmp(&far(corners[b])))?;
        let corner = |i: usize| corners[(first + i) % 4];
        let side = (1usize << displacement.power) + 1;
        let moves =
            self.displaced.get(displacement.first..displacement.first.checked_add(side * side)?)?;
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
        };
        let mut points = Vec::with_capacity(side * side);
        for row in 0..side {
            let down = row as f32 / (side - 1) as f32;
            let (left, right) = (mix(corner(0), corner(1), down), mix(corner(3), corner(2), down));
            for column in 0..side {
                let flat = mix(left, right, column as f32 / (side - 1) as f32);
                let (way, far, second) = moves[row * side + column];
                points.push(Vertex {
                    position: std::array::from_fn(|i| flat[i] + way[i] * far),
                    normal: [0.0; 3],
                    uv: uv(flat),
                    second: (second / 255.0).clamp(0.0, 1.0),
                });
            }
        }
        let mut triangles = Vec::with_capacity((side - 1) * (side - 1) * 6);
        for row in 0..side - 1 {
            for column in 0..side - 1 {
                let a = (row * side + column) as u32;
                let (b, c, d) = (a + 1, a + side as u32, a + side as u32 + 1);
                // The cut changes direction from square to square, as the engine's does
                if (row + column) % 2 == 0 {
                    triangles.extend([a, c, d, a, d, b]);
                } else {
                    triangles.extend([a, c, b, b, c, d]);
                }
            }
        }
        if backwards {
            triangles.chunks_exact_mut(3).for_each(|corner| corner.swap(1, 2));
        }
        for corner in triangles.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| points[corner[i] as usize].position);
            let normal = cross(sub(b, a), sub(c, a));
            for &i in corner {
                let sum = &mut points[i as usize].normal;
                *sum = std::array::from_fn(|k| sum[k] + normal[k]);
            }
        }
        for point in &mut points {
            point.normal = unit(point.normal);
        }
        part.vertices.extend(points);
        part.indices.extend(triangles.iter().map(|i| i + base));
        Some(())
    }
}

/// Surfaces sorted by material while a model is read.
#[derive(Default)]
struct Parts {
    surfaces: HashMap<usize, Part>,
    openings: HashMap<usize, Part>,
}

fn finish(parts: HashMap<usize, Part>) -> Vec<Part> {
    let mut parts: Vec<Part> = parts.into_values().filter(|p| !p.indices.is_empty()).collect();
    parts.sort_by_key(|part| part.material);
    parts
}

/// The engine's tree of planes, which ends in leaves that are either solid or not.
struct Tree<'a> {
    planes: &'a [([f32; 3], f32)],
    /// A plane and what lies before and behind it: another node, or a leaf.
    nodes: &'a [(usize, [i32; 2])],
    leaves: &'a [Leaf],
}

impl Tree<'_> {
    fn leaf(&self, point: [f32; 3]) -> Option<&Leaf> {
        let mut node = 0i32;
        for _ in 0..=self.nodes.len() {
            let Ok(number) = usize::try_from(node) else {
                return self.leaves.get(!node as usize);
            };
            let (plane, children) = self.nodes.get(number)?;
            let (normal, distance) = self.planes.get(*plane)?;
            node = children[usize::from(dot(*normal, point) < *distance)];
        }
        None
    }

    /// How far it is from a place to the next wall, up to `most`.
    fn open(&self, from: [f32; 3], along: [f32; 3], most: f32) -> f32 {
        // Parts of the way still to be looked at, the nearest last
        let mut waiting = vec![(0i32, 0.0, most)];
        // (each node is come by once at most, in a tree that is one)
        for _ in 0..=2 * self.nodes.len() {
            let Some((node, start, end)) = waiting.pop() else { break };
            let Ok(number) = usize::try_from(node) else {
                if self.leaves.get(!node as usize).is_some_and(|leaf| leaf.solid) {
                    return start;
                }
                continue;
            };
            let Some((plane, children)) = self.nodes.get(number) else { break };
            let Some((normal, distance)) = self.planes.get(*plane) else { break };
            let (here, speed) = (dot(*normal, from) - distance, dot(*normal, along));
            let side = usize::from(here + speed * start < 0.0);
            let meets = -here / speed;
            if meets > start && meets < end {
                waiting.push((children[1 - side], meets, end));
                waiting.push((children[side], start, meets));
            } else {
                // (a start right on the plane belongs to where the way goes)
                let middle = here + speed * (start + end) / 2.0;
                waiting.push((children[usize::from(middle < 0.0)], start, end));
            }
        }
        most
    }

    /// [`Lamp::strength`] of a lamp as the file has it.
    fn strength(&self, r: Bytes) -> Result<f32> {
        const WAYS: usize = 256;
        const FURTHEST: f32 = 2048.0;
        let (from, along) = (r.vec3(0)?, r.vec3(24)?);
        let (inner, outer, power, radius) = (r.f32(48)?, r.f32(52)?, r.f32(56)?, r.f32(60)?);
        let [constant, linear, square] = r.vec3(64)?;
        if constant == 0.0 && linear == 0.0 {
            return Ok(if square > 0.0 { 1.0 / square } else { 1.0 });
        }
        let furthest = if radius > 0.0 { radius.min(FURTHEST) } else { FURTHEST };
        let (mut sum, mut weights) = (0.0, 0.0);
        for number in 0..WAYS {
            // (evenly over a ball, each turned on from the last by the golden angle)
            let up = 1.0 - (2 * number + 1) as f32 / WAYS as f32;
            let (sin, cos) = (number as f32 * 2.399_963).sin_cos();
            let flat = (1.0 - up * up).sqrt();
            let way = [flat * cos, flat * sin, up];
            let weight = match r.i32(40)? {
                1 => 1.0,
                kind => {
                    let ahead = dot(way, along);
                    let part = (ahead - outer) / (inner - outer).max(1e-4);
                    let part = if kind == 2 { part.clamp(0.0, 1.0) } else { 1.0 };
                    ahead.max(0.0) * part.powf(if power > 0.0 { power } else { 1.0 })
                }
            };
            if weight > 0.0 {
                let d = self.open(from, way, furthest).max(1.0);
                sum += weight * d * d / (constant + linear * d + square * d * d);
                weights += weight;
            }
        }
        Ok(if weights > 0.0 { sum / weights } else { 1.0 })
    }
}

pub fn read(file: &[u8]) -> Result<Map> {
    let bytes = Bytes(file);
    if bytes.array(0)? != *b"VBSP" {
        return fail("not a Source map");
    }
    let version = bytes.u32(4)?;
    if !(19..=21).contains(&version) {
        return fail(format!("a map of version {version}"));
    }
    let lumps = Lumps { file: bytes };
    let entities = entities(&lumps.get(ENTITIES)?);
    let names = lumps.get(NAME_TEXT)?;
    let materials = all(&lumps.get(NAME_PLACES)?, 4, |r| {
        Ok(Bytes(&names).text(r.index(0)?)?.to_ascii_lowercase())
    })?;

    let build = Build {
        planes: all(&lumps.get(PLANES)?, 20, |r| Ok((r.vec3(0)?, r.f32(12)?)))?,
        vertices: all(&lumps.get(VERTICES)?, 12, |r| r.vec3(0))?,
        edges: all(&lumps.get(EDGES)?, 4, |r| Ok([r.u16(0)?, r.u16(2)?]))?,
        surfedges: all(&lumps.get(SURFEDGES)?, 4, |r| r.i32(0))?,
        texinfo: all(&lumps.get(TEXINFO)?, 72, |r| {
            let axis = |at| -> Result<[f32; 4]> {
                Ok([r.f32(at)?, r.f32(at + 4)?, r.f32(at + 8)?, r.f32(at + 12)?])
            };
            Ok(TexInfo { u: axis(0)?, v: axis(16)?, flags: r.i32(64)?, texdata: r.i32(68)? })
        })?,
        texdata: all(&lumps.get(TEXDATA)?, 32, |r| {
            let name = r.index(12)?;
            if name >= materials.len() {
                return fail("a surface names no material");
            }
            Ok(([r.i32(16)? as f32, r.i32(20)? as f32], name))
        })?,
        displacements: all(&lumps.get(DISPLACEMENTS)?, 176, |r| {
            let power = r.index(20)?;
            if power > 4 {
                return fail("terrain finer than the engine has");
            }
            Ok(Displacement { start: r.vec3(0)?, first: r.index(12)?, power })
        })?,
        displaced: all(&lumps.get(DISPLACED_VERTICES)?, 20, |r| {
            Ok((r.vec3(0)?, r.f32(12)?, r.f32(16)?))
        })?,
        normals: all(&lumps.get(NORMALS)?, 12, |r| r.vec3(0))?,
        normal_places: all(&lumps.get(NORMAL_PLACES)?, 2, |r| r.u16(0))?,
    };
    let mut faces = lumps.get(FACES_HDR)?;
    if faces.is_empty() {
        faces = lumps.get(FACES)?;
    }
    let faces = all(&faces, 56, |r| {
        Ok(Face {
            plane: r.u16(0)? as usize,
            first_edge: r.index(4)?,
            edges: r.i16(8)?.max(0) as usize,
            texinfo: r.i16(10)?,
            displacement: r.i16(12)?,
        })
    })?;
    // Normals lie in one list, face after face
    let mut normal_at = Vec::with_capacity(faces.len());
    let mut sum = 0;
    for face in &faces {
        normal_at.push(sum);
        sum += face.edges;
    }

    // The sky room is told from the world by the area its camera stands in
    let leaf_version = bytes.u32(8 + LEAVES * 16 + 8)?;
    let leaves = all(&lumps.get(LEAVES)?, if leaf_version == 0 { 56 } else { 32 }, |r| {
        let faces = (r.u16(20)? as usize, r.u16(22)? as usize);
        Ok(Leaf { solid: r.i32(0)? & 1 != 0, area: r.i16(6)? & 0x1FF, faces })
    })?;
    let nodes = all(&lumps.get(NODES)?, 32, |r| Ok((r.index(0)?, [r.i32(4)?, r.i32(8)?])))?;
    let tree = Tree { planes: &build.planes, nodes: &nodes, leaves: &leaves };
    let area_at = |point: [f32; 3]| tree.leaf(point).map(|leaf| leaf.area);
    let camera = entities.iter().find(|e| value(e, "classname") == Some("sky_camera"));
    let sky_room = camera.and_then(|camera| {
        let scale = value(camera, "scale").and_then(|text| text.parse().ok()).unwrap_or(16.0);
        Some(SkyRoom { origin: vector(camera, "origin")?, scale })
    });
    let sky_area = sky_room.and_then(|room| area_at(room.origin));
    let mut in_sky = vec![false; faces.len()];
    if let Some(area) = sky_area {
        let leaf_faces = all(&lumps.get(LEAF_FACES)?, 2, |r| r.u16(0))?;
        for leaf in leaves.iter().filter(|leaf| leaf.area == area) {
            for &face in leaf_faces.iter().skip(leaf.faces.0).take(leaf.faces.1) {
                if let Some(mark) = in_sky.get_mut(face as usize) {
                    *mark = true;
                }
            }
        }
        // Terrain is in no leaf's list
        for (face, mark) in faces.iter().zip(&mut in_sky).filter(|(f, _)| f.displacement >= 0) {
            let (Some(corners), Some(normal)) = (build.corners(face), build.facing(face)) else {
                continue;
            };
            let count = corners.len().max(1) as f32;
            let middle = std::array::from_fn(|i| {
                corners.iter().map(|corner| corner[i]).sum::<f32>() / count + normal[i] * 4.0
            });
            *mark = area_at(middle) == Some(area);
        }
    }

    let models = all(&lumps.get(MODELS)?, 48, |r| Ok((r.index(40)?, r.index(44)?)))?;
    let mut world = Vec::new();
    let mut sky_parts = Vec::new();
    let mut brushes = Vec::new();
    let mut openings = Vec::new();
    for (number, &(first, count)) in models.iter().enumerate() {
        let (mut here, mut far) = (Parts::default(), Parts::default());
        for i in first..first.saturating_add(count).min(faces.len()) {
            let into = if number == 0 && in_sky[i] { &mut far } else { &mut here };
            build.add(&faces[i], normal_at[i], into);
        }
        if number == 0 {
            (world, sky_parts) = (finish(here.surfaces), finish(far.surfaces));
            openings = finish(here.openings);
            brushes.push(Vec::new());
        } else {
            brushes.push(finish(here.surfaces));
        }
    }

    let mut lamps = lumps.get(LAMPS_HDR)?;
    if lamps.is_empty() {
        lamps = lumps.get(LAMPS)?;
    }
    let lamps = all(&lamps, 88, |r| {
        let kind = match r.i32(40)? {
            0 => LampKind::Surface,
            1 => LampKind::Point,
            2 => LampKind::Spot,
            3 => LampKind::Sun,
            5 => LampKind::Sky,
            _ => return Ok(None),
        };
        Ok(Some(Lamp {
            kind,
            origin: r.vec3(0)?,
            color: r.vec3(12)?,
            direction: r.vec3(24)?,
            style: r.i32(44)?,
            cone: [r.f32(48)?, r.f32(52)?],
            power: r.f32(56)?,
            strength: tree.strength(r)?,
            in_sky: false,
        }))
    })?;
    let mut props = props(&lumps)?;
    for prop in &mut props {
        prop.in_sky = sky_area.is_some() && area_at(prop.origin) == sky_area;
    }
    let mut lamps: Vec<Lamp> = lamps.into_iter().flatten().collect();
    for lamp in &mut lamps {
        lamp.in_sky = sky_area.is_some() && area_at(lamp.origin) == sky_area;
    }
    let packed = lumps.get(FILES)?;
    let files = if packed.is_empty() { HashMap::new() } else { zip::read(Bytes(&packed))? };
    // Cubemap samples are optional. A damaged lighting lump should not
    // prevent the geometry and all its other materials from loading.
    let cubemaps = lumps.get(CUBEMAPS).and_then(|bytes| {
        all(&bytes, 16, |entry| Ok([entry.i32(0)?, entry.i32(4)?, entry.i32(8)?]))
    }).unwrap_or_default();
    Ok(Map {
        cubemaps,
        entities,
        materials,
        world,
        openings,
        sky_room,
        sky_parts,
        brushes,
        props,
        lamps,
        files,
    })
}

fn entities(text: &[u8]) -> Vec<Entity> {
    let mut all = Vec::new();
    let mut entity = Entity::new();
    let mut key: Option<String> = None;
    let mut rest = text;
    while let Some(at) = rest.iter().position(|b| matches!(b, b'{' | b'}' | b'"')) {
        let mark = rest[at];
        rest = &rest[at + 1..];
        match mark {
            b'{' => (entity, key) = (Entity::new(), None),
            b'}' => all.push(std::mem::take(&mut entity)),
            _ => {
                let end = rest.iter().position(|&b| b == b'"').unwrap_or(rest.len());
                let text = String::from_utf8_lossy(&rest[..end]).into_owned();
                rest = rest.get(end + 1..).unwrap_or(&[]);
                match key.take() {
                    Some(key) => entity.push((key.to_ascii_lowercase(), text)),
                    None => key = Some(text),
                }
            }
        }
    }
    all
}

/// The props the map compiler placed. Their records grew from version to version; what is read here never moved.
fn props(lumps: &Lumps) -> Result<Vec<Prop>> {
    let game = lumps.get(GAME)?;
    let list = Bytes(&game);
    if game.len() < 4 {
        return Ok(Vec::new());
    }
    for entry in list.records(4, list.index(0)?, 16)? {
        if entry.u32(0)? != u32::from_be_bytes(*b"sprp") {
            continue;
        }
        let version = entry.u16(6)?;
        let (at, length) = (entry.index(8)?, entry.index(12)?);
        let data = match entry.u16(4)? & 1 {
            0 => Cow::Borrowed(lumps.file.slice(at, length)?.0),
            // Packed: the length given is the unpacked one, the packed one is in the data's own head
            _ => {
                let packed = lumps.file.u32(at + 8)? as usize;
                Cow::Owned(unpack(lumps.file.slice(at, packed + 17)?)?)
            }
        };
        let data = Bytes(&data);
        let count = data.index(0)?;
        let names =
            data.records(4, count, 128)?.map(|name| name.text(0)).collect::<Result<Vec<_>>>()?;
        let mut at = 4 + count * 128;
        at += 4 + data.index(at)? * 2;
        let count = data.index(at)?;
        at += 4;
        if count == 0 {
            return Ok(Vec::new());
        }
        let size = data.0.len().saturating_sub(at) / count;
        if size < 56 {
            return fail(format!("props of version {version} with {size} bytes each"));
        }
        let mut out = Vec::new();
        for record in data.records(at, count, size)? {
            let Some(model) = names.get(record.u16(24)? as usize) else { continue };
            // Version 11 ends with an even scale
            let scale = if version >= 11 { record.f32(size - 4)? } else { 1.0 };
            out.push(Prop {
                model: model.to_ascii_lowercase(),
                origin: record.vec3(0)?,
                angles: record.vec3(12)?,
                skin: record.i32(32)?.max(0) as usize,
                scale: if scale.is_finite() && scale > 0.0 { scale } else { 1.0 },
                in_sky: false,
            });
        }
        return Ok(out);
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_are_read() {
        let all =
            entities(b"{\n\"classname\" \"light\"\n\"Origin\" \"1 -2 3.5\"\n}\n{\n\"a\" \"\"\n}\0");
        assert_eq!(all.len(), 2);
        assert_eq!(vector(&all[0], "origin"), Some([1.0, -2.0, 3.5]));
        assert_eq!(value(&all[1], "a"), Some(""));
    }

    #[test]
    fn ways_end_at_walls() {
        // Open between x = -50 and x = 100
        let planes = [([1.0, 0.0, 0.0], 100.0), ([1.0, 0.0, 0.0], -50.0)];
        let nodes = [(0, [!0, 1]), (1, [!1, !0])];
        let leaf = |solid| Leaf { solid, area: 0, faces: (0, 0) };
        let leaves = [leaf(true), leaf(false)];
        let tree = Tree { planes: &planes, nodes: &nodes, leaves: &leaves };
        let open = |along| tree.open([0.0; 3], along, 1000.0);
        assert_eq!(open([1.0, 0.0, 0.0]), 100.0);
        assert_eq!(open([-1.0, 0.0, 0.0]), 50.0);
        assert_eq!(open([0.0, 1.0, 0.0]), 1000.0);
        assert_eq!(open([0.6, 0.8, 0.0]).round(), 167.0);
        assert!(tree.leaf([200.0, 0.0, 0.0]).unwrap().solid);
    }

    #[test]
    fn rubbish_is_refused() {
        assert!(read(b"VBSP").is_err());
        let mut file = vec![0xFFu8; 4096];
        file[..8].copy_from_slice(b"VBSP\x14\0\0\0");
        assert!(read(&file).is_err());
    }
}
