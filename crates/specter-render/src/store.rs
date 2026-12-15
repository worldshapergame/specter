//! What every frame shares: the lists of textures and materials, and the scenes that stand still. Loading fills it on a
//! thread of its own while frames are drawn.

use crate::geometry::{self, Geometry, OWN_MATERIAL, PartMaterial, Placed};
use crate::gpu::{Buffer, Gpu, Held, Image};
use crate::{Error, Result, textures};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::say;
use specter_core::scene::{Blend, Material, Scene};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuMaterial {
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

/// A colour from the screen's curve to light.
fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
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

/// How many materials there is room for.
const MATERIALS: u32 = 65536;

struct Lists {
    textures: Numbers,
    materials: Numbers,
    /// Written by the CPU, read by the card: an entry is written before the first frame that names it.
    material_buffer: Buffer,
}

pub struct Store {
    pub gpu: Gpu,
    pub(crate) sampler: vk::Sampler,
    pub(crate) texture_layout: vk::DescriptorSetLayout,
    pub(crate) texture_set: vk::DescriptorSet,
    pub(crate) materials_address: u64,
    pool: vk::DescriptorPool,
    lists: Mutex<Lists>,
}

/// A scene that stands still, on the card.
pub struct Still {
    pub(crate) units_per_meter: f32,
    pub(crate) placed: Vec<Placed>,
    /// No two scenes have the same.
    pub(crate) number: u64,
    textures: Vec<(u32, Image)>,
    materials: Vec<u32>,
    meshes: Vec<Geometry>,
}

impl Store {
    pub(crate) fn new(gpu: Gpu) -> Result<Self> {
        let device = &gpu.device;
        // SAFETY: everything made here is made from the live device and kept until the store is dropped.
        unsafe {
            let sampler = device.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    .max_lod(vk::LOD_CLAMP_NONE),
                None,
            )?;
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
            let lists = Mutex::new(Lists {
                textures: Numbers::new(textures::MOST),
                materials: Numbers::new(MATERIALS),
                material_buffer,
            });
            Ok(Store { gpu, sampler, texture_layout, texture_set, materials_address, pool, lists })
        }
    }

    fn lists(&self) -> Result<MutexGuard<'_, Lists>> {
        self.lists.lock().map_err(|_| Error("the scene's lists broke earlier".into()))
    }

    /// Gives an image its number in the list of textures.
    fn name_texture(&self, image: &Image) -> Result<u32> {
        let mut lists = self.lists()?;
        let number = lists.textures.take().ok_or_else(|| Error("too many textures".into()))?;
        let infos = [vk::DescriptorImageInfo::default()
            .image_view(image.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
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

    fn name_material(&self, material: GpuMaterial) -> Result<u32> {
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

    /// Puts a scene on the card, beside whatever is there. Slow: for a thread of its own.
    pub fn load(&self, scene: &Scene) -> Result<Still> {
        static NUMBER: AtomicU64 = AtomicU64::new(1);
        let gpu = &self.gpu;
        let mut still = Still {
            units_per_meter: scene.units_per_meter,
            placed: Vec::new(),
            number: NUMBER.fetch_add(1, Relaxed),
            textures: Vec::new(),
            materials: Vec::new(),
            meshes: Vec::new(),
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
                let named = image.and_then(|image| match self.name_texture(&image) {
                    Ok(number) => {
                        still.textures.push((number, image));
                        Ok(number)
                    }
                    Err(error) => {
                        gpu.free_image(image);
                        Err(error)
                    }
                });
                places.push(match named {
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
        for material in &scene.materials {
            still.materials.push(self.name_material(GpuMaterial {
                tint: material.tint.map(linear),
                alpha: material.alpha,
                base: place(material.base),
                base2: place(material.base2),
                flags: flags(material),
                cutout: match material.blend {
                    Blend::Cutout(least) => least,
                    _ => 0.0,
                },
            })?);
        }
        let part_material = |number: u32| {
            Some(PartMaterial {
                number: *still.materials.get(number as usize)?,
                solid: scene.materials[number as usize].blend == Blend::None,
            })
        };
        for meshes in scene.meshes.chunks(256) {
            still.meshes.extend(gpu.once(|work| {
                let pending = meshes
                    .iter()
                    .map(|mesh| geometry::send(work, mesh, part_material))
                    .collect::<Result<Vec<_>>>()?;
                geometry::build(work, pending)
            })?);
        }
        still.placed = scene
            .instances
            .iter()
            .filter_map(|at| {
                let mesh = still.meshes.get(at.mesh as usize)?;
                Some(Placed::new(mesh, &at.transform, &at.transform, at.layer, OWN_MATERIAL))
            })
            .collect();
        Ok(still)
    }
}

impl Still {
    /// Hands everything to a frame that holds it until the card is done.
    pub(crate) fn retire(self, held: &mut Held) {
        held.textures.extend(self.textures.iter().map(|(number, _)| number));
        held.materials.extend(self.materials);
        self.meshes.into_iter().for_each(|mesh| mesh.retire(held));
        held.images.extend(self.textures.into_iter().map(|(_, image)| image));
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
        // SAFETY: the renderer, the last to use the store, waited for the card.
        unsafe {
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.texture_layout, None);
            device.destroy_sampler(self.sampler, None);
        }
        if let Ok(lists) = self.lists.get_mut() {
            self.gpu.free(std::mem::take(&mut lists.material_buffer));
        }
    }
}
