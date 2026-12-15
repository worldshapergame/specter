//! Meshes and the acceleration structures rays are traced through.

use crate::gpu::{Buffer, Gpu, full_barrier};
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::scene::{Blend, Instance, Layer, Material, Mesh};

/// A vertex as the kernels read it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 3],
    normal: u32,
    uv: [f32; 2],
    second: f32,
    spare: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPart {
    first_index: u32,
    material: u32,
}

/// Where a kernel finds a mesh; an instance carries its place in the list of these.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuMesh {
    vertices: u64,
    indices: u64,
    parts: u64,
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

pub struct Structure {
    pub raw: vk::AccelerationStructureKHR,
    pub address: u64,
    buffer: Buffer,
}

pub struct GpuGeometry {
    pub record: GpuMesh,
    pub structure: Structure,
    data: Buffer,
}

impl GpuGeometry {
    pub fn free(self, gpu: &Gpu) {
        self.structure.free(gpu);
        gpu.free(self.data);
    }
}

impl Structure {
    pub fn free(self, gpu: &Gpu) {
        // SAFETY: the caller is done tracing through it.
        unsafe { gpu.acceleration.destroy_acceleration_structure(self.raw, None) };
        gpu.free(self.buffer);
    }

    /// Builds one from what `info` describes, and waits for it.
    fn build(
        gpu: &Gpu,
        name: &str,
        mut info: vk::AccelerationStructureBuildGeometryInfoKHR,
        ranges: &[vk::AccelerationStructureBuildRangeInfoKHR],
    ) -> Result<Self> {
        let counts: Vec<u32> = ranges.iter().map(|range| range.primitive_count).collect();
        let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
        // SAFETY: `info` describes `ranges.len()` geometries whose buffers the caller keeps alive until this returns.
        unsafe {
            gpu.acceleration.get_acceleration_structure_build_sizes(
                vk::AccelerationStructureBuildTypeKHR::DEVICE,
                &info,
                &counts,
                &mut sizes,
            );
            let buffer = gpu.buffer(
                name,
                sizes.acceleration_structure_size,
                vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR,
                MemoryLocation::GpuOnly,
            )?;
            let scratch = gpu.buffer(
                "structure scratch",
                sizes.build_scratch_size + gpu.scratch_alignment,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryLocation::GpuOnly,
            )?;
            let create = vk::AccelerationStructureCreateInfoKHR::default()
                .buffer(buffer.raw)
                .size(sizes.acceleration_structure_size)
                .ty(info.ty);
            let raw = gpu.acceleration.create_acceleration_structure(&create, None)?;
            info.dst_acceleration_structure = raw;
            info.scratch_data = vk::DeviceOrHostAddressKHR {
                device_address: scratch.address.next_multiple_of(gpu.scratch_alignment),
            };
            gpu.once(|commands| {
                full_barrier(&gpu.device, commands);
                gpu.acceleration.cmd_build_acceleration_structures(commands, &[info], &[ranges]);
                full_barrier(&gpu.device, commands);
            })?;
            gpu.free(scratch);
            let address = gpu.acceleration.get_acceleration_structure_device_address(
                &vk::AccelerationStructureDeviceAddressInfoKHR::default()
                    .acceleration_structure(raw),
            );
            Ok(Structure { raw, address, buffer })
        }
    }
}

/// Puts a mesh on the card and builds the structure rays find it by.
pub fn mesh(gpu: &Gpu, mesh: &Mesh, materials: &[Material]) -> Result<GpuGeometry> {
    let count = mesh.vertices.len() as u32;
    let inside = |part: &specter_core::scene::Part| {
        let range =
            part.first_index as usize..part.first_index.saturating_add(part.indices) as usize;
        (part.material as usize) < materials.len()
            && mesh.indices.get(range).is_some_and(|all| all.iter().all(|index| *index < count))
    };
    if mesh.parts.is_empty() || !mesh.parts.iter().all(inside) {
        return Err(Error(format!("{}: a part outside the mesh", mesh.name)));
    }
    let vertices: Vec<GpuVertex> = mesh
        .vertices
        .iter()
        .map(|v| GpuVertex {
            position: v.position,
            normal: pack_direction(v.normal),
            uv: v.uv,
            second: v.second,
            spare: 0,
        })
        .collect();
    let parts: Vec<GpuPart> = mesh
        .parts
        .iter()
        .map(|p| GpuPart { first_index: p.first_index, material: p.material })
        .collect();
    let vertex_bytes: &[u8] = bytemuck::cast_slice(&vertices);
    let index_bytes: &[u8] = bytemuck::cast_slice(&mesh.indices);
    let data = [vertex_bytes, index_bytes, bytemuck::cast_slice(&parts)].concat();
    let data = gpu.filled(
        &mesh.name,
        &data,
        vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR,
    )?;
    let indices = data.address + vertex_bytes.len() as u64;
    let record =
        GpuMesh { vertices: data.address, indices, parts: indices + index_bytes.len() as u64 };

    let triangles = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
        .vertex_format(vk::Format::R32G32B32_SFLOAT)
        .vertex_data(vk::DeviceOrHostAddressConstKHR { device_address: data.address })
        .vertex_stride(size_of::<GpuVertex>() as u64)
        .max_vertex(count - 1)
        .index_type(vk::IndexType::UINT32)
        .index_data(vk::DeviceOrHostAddressConstKHR { device_address: indices });
    let geometries: Vec<_> = mesh
        .parts
        .iter()
        .map(|part| {
            let material = &materials[part.material as usize];
            // A surface that is not simply there has to be looked at where a ray meets it
            let flags = match material.blend {
                Blend::None => vk::GeometryFlagsKHR::OPAQUE,
                _ => vk::GeometryFlagsKHR::NO_DUPLICATE_ANY_HIT_INVOCATION,
            };
            vk::AccelerationStructureGeometryKHR::default()
                .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
                .geometry(vk::AccelerationStructureGeometryDataKHR { triangles })
                .flags(flags)
        })
        .collect();
    let ranges: Vec<_> = mesh
        .parts
        .iter()
        .map(|part| {
            vk::AccelerationStructureBuildRangeInfoKHR::default()
                .primitive_count(part.indices / 3)
                .primitive_offset(part.first_index * 4)
        })
        .collect();
    let info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
        .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL)
        .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE)
        .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
        .geometries(&geometries);
    let structure = Structure::build(gpu, &mesh.name, info, &ranges)?;
    Ok(GpuGeometry { record, structure, data })
}

/// Which rays see an instance.
pub fn mask(layer: Layer) -> u8 {
    match layer {
        Layer::World => 1,
        Layer::Far => 2,
    }
}

/// The whole scene: every instance of every mesh.
pub fn scene(gpu: &Gpu, instances: &[Instance], meshes: &[GpuGeometry]) -> Result<Structure> {
    let records: Vec<vk::AccelerationStructureInstanceKHR> = instances
        .iter()
        .filter_map(|instance| {
            let mesh = meshes.get(instance.mesh as usize)?;
            let mut matrix = [0.0; 12];
            for (to, from) in matrix.iter_mut().zip(instance.transform.as_flattened()) {
                *to = *from;
            }
            Some(vk::AccelerationStructureInstanceKHR {
                transform: vk::TransformMatrixKHR { matrix },
                instance_custom_index_and_mask: vk::Packed24_8::new(
                    instance.mesh,
                    mask(instance.layer),
                ),
                instance_shader_binding_table_record_offset_and_flags: vk::Packed24_8::new(0, 0),
                acceleration_structure_reference: vk::AccelerationStructureReferenceKHR {
                    device_handle: mesh.structure.address,
                },
            })
        })
        .collect();
    // SAFETY: the records are plain numbers laid out as Vulkan says, 64 bytes each with nothing between.
    let bytes = unsafe {
        std::slice::from_raw_parts(records.as_ptr().cast::<u8>(), size_of_val(records.as_slice()))
    };
    let data = gpu.filled(
        "instances",
        bytes,
        vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR,
    )?;
    let geometry = vk::AccelerationStructureGeometryKHR::default()
        .geometry_type(vk::GeometryTypeKHR::INSTANCES)
        .geometry(vk::AccelerationStructureGeometryDataKHR {
            instances: vk::AccelerationStructureGeometryInstancesDataKHR::default()
                .data(vk::DeviceOrHostAddressConstKHR { device_address: data.address }),
        });
    let info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
        .ty(vk::AccelerationStructureTypeKHR::TOP_LEVEL)
        .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE)
        .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
        .geometries(std::slice::from_ref(&geometry));
    let range =
        vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(records.len() as u32);
    let structure = Structure::build(gpu, "scene", info, &[range])?;
    gpu.free(data);
    Ok(structure)
}

#[cfg(test)]
mod tests {
    use super::pack_direction;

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
}
