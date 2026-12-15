//! The scene on the card and the passes that draw it.

use crate::gpu::{self, Buffer, Gpu, Image};
use crate::kernel::Kernel;
use crate::{Error, Result, geometry, textures};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::say;
use specter_core::scene::{Blend, Camera, Material, Scene};

/// What the picture shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The surfaces' own colour, without light.
    Color,
    Normal,
    /// A colour for each material.
    Material,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuMaterial {
    tint: [f32; 3],
    alpha: f32,
    base: i32,
    base2: i32,
    flags: u32,
    cutout: f32,
}

mod flag {
    pub const OPENING: u32 = 1;
    pub const CUTOUT: u32 = 2;
    pub const ALPHA: u32 = 4;
    pub const ADD: u32 = 8;
    pub const TWO_SIDED: u32 = 16;
    pub const UNLIT: u32 = 32;
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    position: [f32; 3],
    units_per_meter: f32,
    forward: [f32; 3],
    width: u32,
    right: [f32; 3],
    height: u32,
    up: [f32; 3],
    view: u32,
    meshes: u64,
    materials: u64,
}

/// A colour from the screen's curve to light.
fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

struct Loaded {
    units_per_meter: f32,
    meshes: Vec<geometry::GpuGeometry>,
    mesh_list: Buffer,
    materials: Buffer,
    textures: Vec<Image>,
    structure: geometry::Structure,
}

pub struct Renderer {
    gpu: Gpu,
    sampler: vk::Sampler,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
    primary: Kernel,
    loaded: Option<Loaded>,
    picture: Option<Image>,
}

impl Renderer {
    pub fn new(gpu: Gpu) -> Result<Self> {
        let device = &gpu.device;
        let binding = |number, kind, count| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(number)
                .descriptor_type(kind)
                .descriptor_count(count)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        };
        let bindings = [
            binding(0, vk::DescriptorType::ACCELERATION_STRUCTURE_KHR, 1),
            binding(1, vk::DescriptorType::STORAGE_IMAGE, 1),
            binding(2, vk::DescriptorType::SAMPLER, 1),
            binding(3, vk::DescriptorType::SAMPLED_IMAGE, textures::MOST),
        ];
        let none = vk::DescriptorBindingFlags::empty();
        let list = vk::DescriptorBindingFlags::PARTIALLY_BOUND
            | vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT
            | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND;
        // SAFETY: everything made here is made from the live device and kept until the renderer is dropped.
        unsafe {
            let sampler = device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    .max_lod(vk::LOD_CLAMP_NONE),
                None,
            )?;
            let flags = [none, none, none, list];
            let mut flags =
                vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
            let set_layout = device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default()
                    .flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
                    .bindings(&bindings)
                    .push_next(&mut flags),
                None,
            )?;
            let constants = vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
                .size(size_of::<u64>() as u32);
            let layout = device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[set_layout])
                    .push_constant_ranges(&[constants]),
                None,
            )?;
            let size = |kind, count| vk::DescriptorPoolSize { ty: kind, descriptor_count: count };
            let sizes = [
                size(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR, 1),
                size(vk::DescriptorType::STORAGE_IMAGE, 1),
                size(vk::DescriptorType::SAMPLER, 1),
                size(vk::DescriptorType::SAMPLED_IMAGE, textures::MOST),
            ];
            let pool = device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
                    .max_sets(1)
                    .pool_sizes(&sizes),
                None,
            )?;
            let counts = [textures::MOST];
            let mut counts = vk::DescriptorSetVariableDescriptorCountAllocateInfo::default()
                .descriptor_counts(&counts);
            let set = device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&[set_layout])
                    .push_next(&mut counts),
            )?[0];
            let samplers = [vk::DescriptorImageInfo::default().sampler(sampler)];
            let write = vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(2)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .image_info(&samplers);
            device.update_descriptor_sets(&[write], &[]);
            let primary = include_bytes!(concat!(env!("OUT_DIR"), "/primary.spv"));
            let primary = Kernel::new(device, layout, primary)?;
            Ok(Renderer {
                gpu,
                sampler,
                set_layout,
                layout,
                pool,
                set,
                primary,
                loaded: None,
                picture: None,
            })
        }
    }

    /// Puts a scene on the card in place of the one before.
    pub fn load(&mut self, scene: &Scene) -> Result<()> {
        self.unload()?;
        let gpu = &self.gpu;
        // A texture that cannot be used leaves its surfaces white, and is named in the log
        let mut images = Vec::new();
        let mut places = Vec::with_capacity(scene.textures.len());
        for texture in &scene.textures {
            places.push(match textures::upload(gpu, texture) {
                Ok(image) if images.len() < textures::MOST as usize => {
                    images.push(image);
                    images.len() as i32 - 1
                }
                Ok(image) => {
                    gpu.free_image(image);
                    -1
                }
                Err(error) => {
                    say!("a texture is left out: {error}");
                    -1
                }
            });
        }
        let place = |texture: Option<u32>| {
            texture.and_then(|number| places.get(number as usize)).copied().unwrap_or(-1)
        };
        let materials: Vec<GpuMaterial> = scene
            .materials
            .iter()
            .map(|material| GpuMaterial {
                tint: material.tint.map(linear),
                alpha: material.alpha,
                base: place(material.base),
                base2: place(material.base2),
                flags: flags(material),
                cutout: match material.blend {
                    Blend::Cutout(least) => least,
                    _ => 0.0,
                },
            })
            .collect();
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let materials = gpu.filled("materials", bytemuck::cast_slice(&materials), storage)?;
        let meshes = scene
            .meshes
            .iter()
            .map(|mesh| geometry::mesh(gpu, mesh, &scene.materials))
            .collect::<Result<Vec<_>>>()?;
        let records: Vec<geometry::GpuMesh> = meshes.iter().map(|mesh| mesh.record).collect();
        let mesh_list = gpu.filled("meshes", bytemuck::cast_slice(&records), storage)?;
        let structure = geometry::scene(gpu, &scene.instances, &meshes)?;

        let infos: Vec<_> = images
            .iter()
            .map(|image| {
                vk::DescriptorImageInfo::default()
                    .image_view(image.view)
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            })
            .collect();
        let structures = [structure.raw];
        let mut structures = vk::WriteDescriptorSetAccelerationStructureKHR::default()
            .acceleration_structures(&structures);
        let mut writes = vec![
            vk::WriteDescriptorSet::default()
                .dst_set(self.set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
                .descriptor_count(1)
                .push_next(&mut structures),
        ];
        if !infos.is_empty() {
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(self.set)
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&infos),
            );
        }
        // SAFETY: nothing on the card uses the set now: `unload` waited for it.
        unsafe { gpu.device.update_descriptor_sets(&writes, &[]) };
        self.loaded = Some(Loaded {
            units_per_meter: scene.units_per_meter,
            meshes,
            mesh_list,
            materials,
            textures: images,
            structure,
        });
        Ok(())
    }

    fn unload(&mut self) -> Result<()> {
        let Some(loaded) = self.loaded.take() else { return Ok(()) };
        let gpu = &self.gpu;
        // SAFETY: waits until nothing on the card can still use what is freed next.
        unsafe { gpu.device.device_wait_idle()? };
        loaded.structure.free(gpu);
        loaded.meshes.into_iter().for_each(|mesh| mesh.free(gpu));
        loaded.textures.into_iter().for_each(|image| gpu.free_image(image));
        gpu.free(loaded.mesh_list);
        gpu.free(loaded.materials);
        Ok(())
    }

    fn picture(&mut self, width: u32, height: u32) -> Result<(vk::Image, bool)> {
        let extent = vk::Extent2D { width, height };
        if let Some(picture) = &self.picture
            && picture.extent == extent
        {
            return Ok((picture.raw, false));
        }
        if let Some(old) = self.picture.take() {
            // SAFETY: waits until nothing on the card can still use the old picture.
            unsafe { self.gpu.device.device_wait_idle()? };
            self.gpu.free_image(old);
        }
        let usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC;
        let format = vk::Format::R8G8B8A8_UNORM;
        let picture = self.gpu.image("picture", extent, format, 1, usage)?;
        let infos = [vk::DescriptorImageInfo::default()
            .image_view(picture.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(self.set)
            .dst_binding(1)
            .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
            .image_info(&infos);
        // SAFETY: as above, the set is not in use.
        unsafe { self.gpu.device.update_descriptor_sets(&[write], &[]) };
        let raw = picture.raw;
        self.picture = Some(picture);
        Ok((raw, true))
    }

    /// Draws one picture and brings it back: rows from the top, four bytes to a pixel. For tests; a game's frame never
    /// waits for the card like this.
    pub fn still(
        &mut self,
        camera: &Camera,
        width: u32,
        height: u32,
        view: View,
    ) -> Result<Vec<u8>> {
        let (picture, fresh) = self.picture(width, height)?;
        let Some(loaded) = &self.loaded else { return Err(Error("no scene".into())) };
        let gpu = &self.gpu;
        let scaled = |axis: [f32; 3], by: f32| axis.map(|value| value * by);
        let frame = Frame {
            position: camera.position,
            units_per_meter: loaded.units_per_meter,
            forward: camera.forward,
            width,
            right: scaled(camera.right, camera.tangent[0]),
            height,
            up: scaled(camera.up, camera.tangent[1]),
            view: view as u32,
            meshes: loaded.mesh_list.address,
            materials: loaded.materials.address,
        };
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let frame = gpu.filled("frame", bytemuck::bytes_of(&frame), storage)?;
        let size = u64::from(width) * u64::from(height) * 4;
        let back = vk::BufferUsageFlags::TRANSFER_DST;
        let mut back = gpu.buffer("picture back", size, back, MemoryLocation::GpuToCpu)?;
        gpu.once(|commands| {
            let device = &gpu.device;
            let general = vk::ImageLayout::GENERAL;
            if fresh {
                let new = vk::ImageLayout::UNDEFINED;
                gpu::transition(device, commands, picture, 1, new, general);
            }
            // SAFETY: the set, the pipeline and the buffers all live until `once` returns.
            unsafe {
                let compute = vk::PipelineBindPoint::COMPUTE;
                device.cmd_bind_pipeline(commands, compute, self.primary.pipeline);
                device.cmd_bind_descriptor_sets(
                    commands,
                    compute,
                    self.layout,
                    0,
                    &[self.set],
                    &[],
                );
                device.cmd_push_constants(
                    commands,
                    self.layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    &frame.address.to_le_bytes(),
                );
                device.cmd_dispatch(commands, width.div_ceil(8), height.div_ceil(8), 1);
                gpu::full_barrier(device, commands);
                let copy = vk::BufferImageCopy::default()
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D { width, height, depth: 1 });
                device.cmd_copy_image_to_buffer(commands, picture, general, back.raw, &[copy]);
                gpu::full_barrier(device, commands);
            }
        })?;
        let bytes = back.bytes().map(|bytes| bytes[..size as usize].to_vec());
        gpu.free(back);
        gpu.free(frame);
        bytes.ok_or_else(|| Error("memory the CPU cannot reach".into()))
    }
}

fn flags(material: &Material) -> u32 {
    let mut flags = match material.blend {
        Blend::None => 0,
        Blend::Cutout(_) => flag::CUTOUT,
        Blend::Alpha => flag::ALPHA,
        Blend::Add => flag::ADD,
    };
    for (on, bit) in [
        (material.opening, flag::OPENING),
        (material.two_sided, flag::TWO_SIDED),
        (material.unlit, flag::UNLIT),
    ] {
        if on {
            flags |= bit;
        }
    }
    flags
}

impl Drop for Renderer {
    fn drop(&mut self) {
        if self.unload().is_err() {
            return;
        }
        if let Some(picture) = self.picture.take() {
            self.gpu.free_image(picture);
        }
        // SAFETY: `unload` waited for the card; nothing made here is used after this.
        unsafe {
            let device = &self.gpu.device;
            device.destroy_pipeline(self.primary.pipeline, None);
            device.destroy_pipeline_layout(self.layout, None);
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
            device.destroy_sampler(self.sampler, None);
        }
    }
}
