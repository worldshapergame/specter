//! Meshes and the acceleration structures rays are traced through.

use crate::gpu::{Buffer, Gpu, Held, Work, full_barrier};
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::scene::{Layer, Mesh, Transform, Vertex};

/// A vertex as the kernels read it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuVertex {
    position: [f32; 3],
    normal: u32,
    uv: [f32; 2],
    second: f32,
    /// A colour the texture is multiplied by, on the screen's curve, red lowest.
    paint: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuPart {
    pub first_index: u32,
    pub material: u32,
    /// How much further on its vertices were in the list of the frame before; [`NOT_SEEN`]: they were not there.
    pub shift: i32,
    /// Of surfaces in one plane the smallest is seen. Above 0: how much of its sizes counts for that; below: that is its
    /// size, whatever those are, so it is seen over all others.
    pub lies: f32,
}

/// For [`GpuPart::shift`]: a part that is taken to have stood where it stands now.
pub const NOT_SEEN: i32 = i32::MIN;

/// The material number that means: as each part of the mesh says.
pub const OWN_MATERIAL: u32 = u32::MAX;

/// What a kernel knows of an instance; the structure carries its place in the list of these.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuInstance {
    vertices: u64,
    indices: u64,
    parts: u64,
    /// The vertices as they were a frame ago.
    vertices_before: u64,
    material: u32,
    /// What [`Sizes`] there are: 1 for each triangle, 0 for each part.
    sized_triangles: u32,
    sizes: u64,
    /// Where it stood a frame ago.
    before: [f32; 12],
    /// For rays that retrieve a visible triangle without a Vulkan query.
    now: [f32; 12],
}

/// A direction in two 16-bit numbers: the octahedron unfolded.
fn pack_direction(n: [f32; 3]) -> u32 {
    let sum = (n[0].abs() + n[1].abs() + n[2].abs()).max(1e-20);
    let (mut x, mut y) = (n[0] / sum, n[1] / sum);
    if n[2] < 0.0 {
        (x, y) = ((1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y));
    }
    let short = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16 as u32;
    short(x) | short(y) << 16
}

/// How large the flat face is that each triangle belongs to: all in its plane that hang together with it.
fn face_sizes(vertices: &[Vertex], indices: &[u32]) -> Vec<f32> {
    /// What leans less than this against its neighbour is in one plane with it.
    const EVEN: f32 = 0.99999;
    let place = |index: u32| vertices[index as usize].position;
    let (mut flats, mut areas) = (Vec::new(), Vec::new());
    // Every corner, by where it is
    let mut corners = Vec::with_capacity(indices.len());
    for (number, corner) in indices.chunks_exact(3).enumerate() {
        let [a, b, c] = [place(corner[0]), place(corner[1]), place(corner[2])];
        let (u, v): ([f32; 3], [f32; 3]) =
            (std::array::from_fn(|i| b[i] - a[i]), std::array::from_fn(|i| c[i] - a[i]));
        let across =
            [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let twice = across.iter().map(|x| x * x).sum::<f32>().sqrt();
        flats.push(across.map(|x| x / twice.max(1e-20)));
        areas.push(twice / 2.0);
        if twice > 0.0 {
            // (0 and -0 are the same place)
            corners.extend([a, b, c].map(|at| (at.map(|x| (x + 0.0).to_bits()), number as u32)));
        }
    }
    corners.sort_unstable();
    let mut faces: Vec<u32> = (0..areas.len() as u32).collect();
    fn first(faces: &mut [u32], mut of: u32) -> u32 {
        while faces[of as usize] != of {
            faces[of as usize] = faces[faces[of as usize] as usize];
            of = faces[of as usize];
        }
        of
    }
    // One of each plane that meets in a corner
    let mut planes: Vec<u32> = Vec::new();
    for here in corners.chunk_by(|a, b| a.0 == b.0) {
        planes.clear();
        for &(_, triangle) in here {
            let flat = flats[triangle as usize];
            let same = planes.iter().find(|other| {
                let other: [f32; 3] = flats[**other as usize];
                other.iter().zip(flat).map(|(a, b)| a * b).sum::<f32>() > EVEN
            });
            match same {
                Some(&other) => {
                    let (a, b) = (first(&mut faces, triangle), first(&mut faces, other));
                    faces[a.max(b) as usize] = a.min(b);
                }
                None => planes.push(triangle),
            }
        }
    }
    let mut sizes = vec![0.0; areas.len()];
    for (number, area) in areas.iter().enumerate() {
        sizes[first(&mut faces, number as u32) as usize] += area;
    }
    (0..areas.len() as u32).map(|number| sizes[first(&mut faces, number) as usize]).collect()
}

/// For each triangle of a structure, or each of its parts, how large it is, by the address of the list.
#[derive(Clone, Copy)]
pub enum Sizes {
    Triangles(u64),
    /// In sixteenths of a half of what its triangles have together.
    Parts(u64),
}

/// A mesh on the card.
pub struct Geometry {
    data: Buffer,
    structure: vk::AccelerationStructureKHR,
    structure_buffer: Buffer,
    /// Where rays find it.
    reference: u64,
    indices: u64,
    parts: u64,
    sizes: u64,
}

impl Geometry {
    pub fn retire(self, held: &mut Held) {
        held.structures.push(self.structure);
        held.buffers.extend([self.data, self.structure_buffer]);
    }
}

/// A mesh whose numbers are on their way to the card, before its structure is built.
pub struct Pending {
    name: String,
    data: Buffer,
    indices: u64,
    parts: u64,
    sizes: u64,
    geometries: Vec<vk::AccelerationStructureGeometryKHR<'static>>,
    ranges: Vec<vk::AccelerationStructureBuildRangeInfoKHR>,
}

/// A part's material on the card, and whether a ray can take its triangles for solid without looking at the texture.
#[derive(Clone, Copy)]
pub struct PartMaterial {
    pub number: u32,
    pub solid: bool,
    /// It is seen from behind too: rays only meet the fronts of triangles, so there it needs them both ways round, each
    /// turned copy right after its triangle (`turnedCopy` in shaders/rays.slang).
    pub two_sided: bool,
}

/// Sends a mesh's numbers to the card. `material` tells of each of its parts, by its number among them.
pub fn send(
    work: &mut Work,
    mesh: &Mesh,
    material: impl Fn(usize) -> Option<PartMaterial>,
) -> Result<Pending> {
    let count = mesh.vertices.len() as u32;
    let inside = |part: &specter_core::scene::Part| {
        let range =
            part.first_index as usize..part.first_index.saturating_add(part.indices) as usize;
        mesh.indices.get(range).is_some_and(|all| all.iter().all(|index| *index < count))
    };
    let materials: Option<Vec<PartMaterial>> = (0..mesh.parts.len()).map(material).collect();
    let materials = match materials {
        Some(materials) if !materials.is_empty() && mesh.parts.iter().all(inside) => materials,
        _ => return Err(Error(format!("{}: a part outside the mesh", mesh.name))),
    };
    let vertices: Vec<GpuVertex> = mesh
        .vertices
        .iter()
        .map(|v| GpuVertex {
            position: v.position,
            normal: pack_direction(v.normal),
            uv: v.uv,
            second: v.second,
            paint: u32::MAX,
        })
        .collect();
    let mut all_indices = Vec::with_capacity(mesh.indices.len());
    let mut parts = Vec::with_capacity(mesh.parts.len());
    let mut ranges = Vec::with_capacity(mesh.parts.len());
    let mut sizes = Vec::with_capacity(mesh.indices.len() / 3);
    for (part, material) in mesh.parts.iter().zip(&materials) {
        let first = all_indices.len() as u32;
        parts.push(GpuPart { first_index: first, material: material.number, shift: 0, lies: 1.0 });
        let own = &mesh.indices[part.first_index as usize..][..part.indices as usize];
        let faces = face_sizes(&mesh.vertices, own);
        if material.two_sided {
            // (each triangle's turned copy comes right after it: so a kernel tells the copy by its odd number)
            for (corner, size) in own.chunks_exact(3).zip(&faces) {
                all_indices.extend_from_slice(corner);
                all_indices.extend([corner[0], corner[2], corner[1]]);
                sizes.extend([*size; 2]);
            }
        } else {
            all_indices.extend_from_slice(own);
            sizes.extend_from_slice(&faces);
        }
        ranges.push(
            vk::AccelerationStructureBuildRangeInfoKHR::default()
                .primitive_count((all_indices.len() as u32 - first) / 3)
                .primitive_offset(first * 4),
        );
    }
    let vertex_bytes: &[u8] = bytemuck::cast_slice(&vertices);
    let index_bytes: &[u8] = bytemuck::cast_slice(&all_indices);
    let part_bytes: &[u8] = bytemuck::cast_slice(&parts);
    let data = [vertex_bytes, index_bytes, part_bytes, bytemuck::cast_slice(&sizes)].concat();
    let data = work.filled(
        &mesh.name,
        &data,
        vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR,
    )?;
    let indices = data.address + vertex_bytes.len() as u64;
    let triangles = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
        .vertex_format(vk::Format::R32G32B32_SFLOAT)
        .vertex_data(vk::DeviceOrHostAddressConstKHR { device_address: data.address })
        .vertex_stride(size_of::<GpuVertex>() as u64)
        .max_vertex(count - 1)
        .index_type(vk::IndexType::UINT32)
        .index_data(vk::DeviceOrHostAddressConstKHR { device_address: indices });
    let geometries = materials
        .iter()
        .map(|material| {
            // A surface that is not simply there has to be looked at where a ray meets it
            let flags = match material.solid {
                true => vk::GeometryFlagsKHR::OPAQUE,
                false => vk::GeometryFlagsKHR::NO_DUPLICATE_ANY_HIT_INVOCATION,
            };
            vk::AccelerationStructureGeometryKHR::default()
                .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
                .geometry(vk::AccelerationStructureGeometryDataKHR { triangles })
                .flags(flags)
        })
        .collect();
    Ok(Pending {
        name: mesh.name.clone(),
        indices,
        parts: indices + index_bytes.len() as u64,
        sizes: indices + (index_bytes.len() + part_bytes.len()) as u64,
        data,
        geometries,
        ranges,
    })
}

/// Builds the structures of meshes sent in the same work, all at once.
pub fn build(work: &mut Work, pending: Vec<Pending>) -> Result<Vec<Geometry>> {
    if pending.is_empty() {
        return Ok(Vec::new());
    }
    let gpu = work.gpu;
    let mut infos = Vec::with_capacity(pending.len());
    let mut structures = Vec::with_capacity(pending.len());
    let mut scratch_size = 0;
    for mesh in &pending {
        let info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
            .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL)
            .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE)
            .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
            .geometries(&mesh.geometries);
        let (structure, scratch) = Structure::room(gpu, &mesh.name, &info, &mesh.ranges)?;
        // (the place in the scratch memory for now; its address is added below)
        let place = vk::DeviceOrHostAddressKHR { device_address: scratch_size };
        infos.push(info.dst_acceleration_structure(structure.raw).scratch_data(place));
        scratch_size += scratch.next_multiple_of(gpu.scratch_alignment);
        structures.push(structure);
    }
    let scratch = gpu.scratch(scratch_size)?;
    for info in &mut infos {
        // SAFETY: the union holds the number put in above.
        let place = unsafe { info.scratch_data.device_address };
        info.scratch_data.device_address = scratch.1 + place;
    }
    work.held.buffers.push(scratch.0);
    let ranges: Vec<_> = pending.iter().map(|mesh| &mesh.ranges[..]).collect();
    full_barrier(&gpu.device, work.commands);
    // SAFETY: the infos point at `pending`'s geometries and at buffers that live until the commands have run.
    unsafe {
        gpu.acceleration.cmd_build_acceleration_structures(work.commands, &infos, &ranges);
    }
    full_barrier(&gpu.device, work.commands);
    Ok(pending
        .into_iter()
        .zip(structures)
        .map(|(mesh, structure)| Geometry {
            data: mesh.data,
            structure: structure.raw,
            structure_buffer: structure.buffer,
            reference: structure.address,
            indices: mesh.indices,
            parts: mesh.parts,
            sizes: mesh.sizes,
        })
        .collect())
}

impl Gpu {
    /// Room for a structure's building, and the first address in it that may be used.
    fn scratch(&self, size: u64) -> Result<(Buffer, u64)> {
        let buffer = self.buffer(
            "structure scratch",
            size + self.scratch_alignment,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            MemoryLocation::GpuOnly,
        )?;
        let first = buffer.address.next_multiple_of(self.scratch_alignment);
        Ok((buffer, first))
    }
}

pub struct Structure {
    pub raw: vk::AccelerationStructureKHR,
    pub address: u64,
    pub buffer: Buffer,
}

/// One of many structures in one buffer, and where in the scratch memory it is built.
pub struct Part {
    pub raw: vk::AccelerationStructureKHR,
    pub address: u64,
    pub scratch: u64,
}

impl Structure {
    /// How large a structure of what `info` describes may get, and the scratch memory its building needs.
    fn sizes(
        gpu: &Gpu,
        info: &vk::AccelerationStructureBuildGeometryInfoKHR,
        ranges: &[vk::AccelerationStructureBuildRangeInfoKHR],
    ) -> (u64, u64) {
        let counts: Vec<u32> = ranges.iter().map(|range| range.primitive_count).collect();
        let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
        // SAFETY: `info` describes as many geometries as there are ranges.
        unsafe {
            gpu.acceleration.get_acceleration_structure_build_sizes(
                vk::AccelerationStructureBuildTypeKHR::DEVICE,
                info,
                &counts,
                &mut sizes,
            );
        }
        (sizes.acceleration_structure_size, sizes.build_scratch_size)
    }

    fn empty(
        gpu: &Gpu,
        name: &str,
        ty: vk::AccelerationStructureTypeKHR,
        size: u64,
    ) -> Result<Self> {
        let usage = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR;
        let buffer = gpu.buffer(name, size, usage, MemoryLocation::GpuOnly)?;
        let create =
            vk::AccelerationStructureCreateInfoKHR::default().buffer(buffer.raw).size(size).ty(ty);
        // SAFETY: the buffer has the size the structure is made with, and goes only after it.
        unsafe {
            let raw = gpu.acceleration.create_acceleration_structure(&create, None)?;
            let address = gpu.acceleration.get_acceleration_structure_device_address(
                &vk::AccelerationStructureDeviceAddressInfoKHR::default()
                    .acceleration_structure(raw),
            );
            Ok(Structure { raw, address, buffer })
        }
    }

    /// An empty structure with room for what `info` describes, and the scratch memory its building needs.
    fn room(
        gpu: &Gpu,
        name: &str,
        info: &vk::AccelerationStructureBuildGeometryInfoKHR,
        ranges: &[vk::AccelerationStructureBuildRangeInfoKHR],
    ) -> Result<(Self, u64)> {
        let (size, scratch) = Self::sizes(gpu, info, ranges);
        Ok((Self::empty(gpu, name, info.ty, size)?, scratch))
    }

    /// Empty structures for many things in one buffer, then the scratch memory for building them all at once.
    pub fn together<const N: usize>(
        gpu: &Gpu,
        name: &str,
        infos: &[vk::AccelerationStructureBuildGeometryInfoKHR],
        ranges: &[[vk::AccelerationStructureBuildRangeInfoKHR; N]],
    ) -> Result<(Buffer, Vec<Part>, Buffer)> {
        // (what Vulkan asks of where a structure begins)
        const APART: u64 = 256;
        let (mut room, mut scratch) = (0, 0);
        let mut places = Vec::with_capacity(infos.len());
        for (info, ranges) in infos.iter().zip(ranges) {
            let (size, needed) = Self::sizes(gpu, info, ranges);
            places.push((room, size, scratch));
            room += size.next_multiple_of(APART);
            scratch += needed.next_multiple_of(gpu.scratch_alignment);
        }
        let usage = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR;
        let buffer = gpu.buffer(name, room, usage, MemoryLocation::GpuOnly)?;
        let (scratch, first) = gpu.scratch(scratch)?;
        let mut parts = Vec::with_capacity(infos.len());
        for (info, (offset, size, scratch)) in infos.iter().zip(places) {
            let create = vk::AccelerationStructureCreateInfoKHR::default()
                .buffer(buffer.raw)
                .offset(offset)
                .size(size)
                .ty(info.ty);
            // SAFETY: the buffer has room for all of them, and goes only after them.
            let (raw, address) = unsafe {
                let raw = gpu.acceleration.create_acceleration_structure(&create, None)?;
                let info = vk::AccelerationStructureDeviceAddressInfoKHR::default()
                    .acceleration_structure(raw);
                (raw, gpu.acceleration.get_acceleration_structure_device_address(&info))
            };
            parts.push(Part { raw, address, scratch: first + scratch });
        }
        Ok((buffer, parts, scratch))
    }

    /// Makes `kept` large enough for what `info` describes, with some to spare when it is not, and gives the scratch
    /// memory the building needs. Nothing on the card may be using it any more.
    pub fn fit(
        gpu: &Gpu,
        name: &str,
        info: &vk::AccelerationStructureBuildGeometryInfoKHR,
        ranges: &[vk::AccelerationStructureBuildRangeInfoKHR],
        kept: &mut Option<Structure>,
    ) -> Result<u64> {
        let (size, scratch) = Self::sizes(gpu, info, ranges);
        if kept.as_ref().is_none_or(|kept| kept.buffer.size < size) {
            if let Some(old) = kept.take() {
                // SAFETY: the card is done with it, by the caller's word.
                unsafe { gpu.acceleration.destroy_acceleration_structure(old.raw, None) };
                gpu.free(old.buffer);
            }
            *kept = Some(Self::empty(gpu, name, info.ty, size + size / 2)?);
        }
        Ok(scratch)
    }
}

/// Which rays see an instance.
pub fn mask(layer: Layer) -> u8 {
    match layer {
        Layer::World => 1,
        Layer::Far => 2,
        // First-person geometry never doubles as the character in a mirror.
        Layer::Held => 4,
        Layer::Own => 8,
        Layer::Opening => 16,
    }
}

/// And which see what is only in the eye.
pub const GLARE: u8 = 32;

/// A mesh standing somewhere, as the structure and the kernels want it.
#[derive(Clone, Copy)]
pub struct Placed {
    place: vk::AccelerationStructureInstanceKHR,
    record: GpuInstance,
}

impl Placed {
    /// Actual instance visibility after all overrides, including retained objects.
    pub(crate) fn visibility(&self) -> u8 {
        self.place.instance_custom_index_and_mask.high_8()
    }

    pub fn new(mesh: &Geometry, now: &Transform, layer: Layer) -> Self {
        let lists = (mesh.data.address, mesh.indices, mesh.parts);
        Self::at(mesh.reference, lists, Sizes::Triangles(mesh.sizes), now, mask(layer))
    }

    /// A structure with the lists of its vertices, indices and parts, by their addresses.
    pub fn at(
        structure: u64,
        (vertices, indices, parts): (u64, u64, u64),
        sizes: Sizes,
        now: &Transform,
        mask: u8,
    ) -> Self {
        let mut matrix = [0.0; 12];
        matrix.copy_from_slice(now.as_flattened());
        Placed {
            place: vk::AccelerationStructureInstanceKHR {
                transform: vk::TransformMatrixKHR { matrix },
                // (its number is its place in the list, filled in there)
                instance_custom_index_and_mask: vk::Packed24_8::new(0, mask),
                // (a number the kernels read for free: whether this is where the world ends in sky)
                instance_shader_binding_table_record_offset_and_flags: vk::Packed24_8::new(
                    (mask == self::mask(Layer::Opening)).into(),
                    0,
                ),
                acceleration_structure_reference: vk::AccelerationStructureReferenceKHR {
                    device_handle: structure,
                },
            },
            record: GpuInstance {
                vertices,
                indices,
                parts,
                vertices_before: vertices,
                material: OWN_MATERIAL,
                sized_triangles: matches!(sizes, Sizes::Triangles(_)).into(),
                sizes: match sizes {
                    Sizes::Triangles(list) | Sizes::Parts(list) => list,
                },
                before: matrix,
                now: matrix,
            },
        }
    }

    /// The same, standing here now and there a frame ago, for the rays that see `mask`.
    pub fn standing(mut self, now: &Transform, before: &Transform, mask: u8) -> Self {
        self.place.transform.matrix.copy_from_slice(now.as_flattened());
        self.place.instance_custom_index_and_mask = vk::Packed24_8::new(0, mask);
        self.record.before.copy_from_slice(before.as_flattened());
        self.record.now.copy_from_slice(now.as_flattened());
        self
    }

    /// Its vertices were in another list a frame ago, or none.
    pub fn moved_from(mut self, vertices: u64) -> Self {
        self.record.vertices_before = vertices;
        self
    }
}

/// The structure over everything in one frame, built anew for each.
#[derive(Default)]
pub struct Top {
    built: Option<TopParts>,
    /// Which still scene the first records are of, so they are written once.
    still: u64,
}

struct TopParts {
    room: u32,
    structure: Structure,
    scratch: (Buffer, u64),
    places: Buffer,
    records: Buffer,
}

impl Top {
    pub fn retire(&mut self, held: &mut Held) {
        if let Some(parts) = self.built.take() {
            held.structures.push(parts.structure.raw);
            held.buffers.extend([
                parts.structure.buffer,
                parts.scratch.0,
                parts.places,
                parts.records,
            ]);
        }
        self.still = 0;
    }

    fn describe(places: u64) -> vk::AccelerationStructureGeometryKHR<'static> {
        vk::AccelerationStructureGeometryKHR::default()
            .geometry_type(vk::GeometryTypeKHR::INSTANCES)
            .geometry(vk::AccelerationStructureGeometryDataKHR {
                instances: vk::AccelerationStructureGeometryInstancesDataKHR::default()
                    .data(vk::DeviceOrHostAddressConstKHR { device_address: places }),
            })
    }

    fn info<'a>(
        geometry: &'a [vk::AccelerationStructureGeometryKHR<'a>],
    ) -> vk::AccelerationStructureBuildGeometryInfoKHR<'a> {
        vk::AccelerationStructureBuildGeometryInfoKHR::default()
            .ty(vk::AccelerationStructureTypeKHR::TOP_LEVEL)
            .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE)
            .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
            .geometries(geometry)
    }

    /// Writes the instances and records the building. `still` are the ones that never move, with a number that changes
    /// when they do; nothing on the card may be using this any more. Gives the structure and the records' address.
    pub fn build(
        &mut self,
        work: &mut Work,
        still: (&[Placed], u64),
        moving: &[Placed],
    ) -> Result<(vk::AccelerationStructureKHR, u64)> {
        let gpu = work.gpu;
        let count = (still.0.len() + moving.len()) as u32;
        let range =
            |count| [vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(count)];
        if self.built.as_ref().is_none_or(|parts| parts.room < count) {
            self.retire(work.held);
            let room = (count + count / 4).next_multiple_of(1024);
            let geometry = [Self::describe(0)];
            let (structure, scratch) =
                Structure::room(gpu, "scene", &Self::info(&geometry), &range(room))?;
            let written = |name, size: usize, usage| {
                let size = u64::from(room) * size as u64;
                gpu.buffer(name, size, usage, MemoryLocation::CpuToGpu)
            };
            self.built = Some(TopParts {
                room,
                structure,
                scratch: gpu.scratch(scratch)?,
                places: written(
                    "places",
                    size_of::<vk::AccelerationStructureInstanceKHR>(),
                    vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR,
                )?,
                records: written(
                    "instances",
                    size_of::<GpuInstance>(),
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )?,
            });
        }
        let Some(parts) = &mut self.built else { return Err(Error("no scene".into())) };
        let skip = if self.still == still.1 { still.0.len() } else { 0 };
        self.still = still.1;
        let all = still.0.iter().chain(moving).enumerate().skip(skip);
        let (Some(places), Some(records)) = (parts.places.bytes(), parts.records.bytes()) else {
            return Err(Error("memory the CPU cannot reach".into()));
        };
        const PLACE: usize = size_of::<vk::AccelerationStructureInstanceKHR>();
        const RECORD: usize = size_of::<GpuInstance>();
        let targets =
            places.chunks_exact_mut(PLACE).zip(records.chunks_exact_mut(RECORD)).skip(skip);
        for ((number, placed), (place, record)) in all.zip(targets) {
            let mut at = placed.place;
            let seen = at.instance_custom_index_and_mask.high_8();
            at.instance_custom_index_and_mask = vk::Packed24_8::new(number as u32, seen);
            // SAFETY: the instance is 64 bytes of plain numbers with nothing between them, as Vulkan lays them out.
            place.copy_from_slice(unsafe {
                std::slice::from_raw_parts((&raw const at).cast::<u8>(), PLACE)
            });
            record.copy_from_slice(bytemuck::bytes_of(&placed.record));
        }
        let geometry = [Self::describe(parts.places.address)];
        let info = Self::info(&geometry)
            .dst_acceleration_structure(parts.structure.raw)
            .scratch_data(vk::DeviceOrHostAddressKHR { device_address: parts.scratch.1 });
        full_barrier(&gpu.device, work.commands);
        // SAFETY: everything the info points at lives in `self`, which the caller keeps until the commands have run.
        unsafe {
            gpu.acceleration.cmd_build_acceleration_structures(
                work.commands,
                &[info],
                &[&range(count)],
            );
        }
        full_barrier(&gpu.device, work.commands);
        Ok((parts.structure.raw, parts.records.address))
    }
}

#[cfg(test)]
mod tests {
    use super::{Vertex, face_sizes, pack_direction};

    fn unpack(packed: u32) -> [f32; 3] {
        let part = |v: u32| v as u16 as i16 as f32 / 32767.0;
        let (mut x, mut y) = (part(packed), part(packed >> 16));
        let z = 1.0 - x.abs() - y.abs();
        if z < 0.0 {
            (x, y) = ((1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y));
        }
        let length = (x * x + y * y + z * z).sqrt();
        [x / length, y / length, z / length]
    }

    #[test]
    fn directions_survive() {
        for n in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [0.6, -0.8, 0.0], [-0.48, 0.6, -0.64]] {
            let back = unpack(pack_direction(n));
            assert!(n.iter().zip(back).all(|(a, b)| (a - b).abs() < 1e-3), "{n:?} {back:?}");
        }
    }

    #[test]
    fn faces() {
        // Two squares side by side of two triangles each, the second with corners of its own; one upright at their end;
        // and a small one in the plane of the first two that touches neither
        let square = |x: f32, size: f32, rise: f32| {
            let across = size * (1.0 - rise);
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|[u, v]| Vertex {
                position: [x + u * across, v * size, u * rise * size],
                ..Vertex::default()
            })
        };
        let squares = [
            square(0.0, 2.0, 0.0),
            square(2.0, 2.0, 0.0),
            square(4.0, 2.0, 1.0),
            square(9.0, 1.0, 0.0),
        ];
        let indices: Vec<u32> =
            (0..4).flat_map(|i| [0, 1, 2, 0, 2, 3].map(|n| i * 4 + n)).collect();
        let sizes = face_sizes(squares.as_flattened(), &indices);
        assert_eq!(sizes, [8.0, 8.0, 8.0, 8.0, 4.0, 4.0, 1.0, 1.0]);
    }
}
