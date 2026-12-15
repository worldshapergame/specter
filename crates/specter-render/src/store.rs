//! What every frame shares: the lists of textures and materials, and the scenes that stand still. Loading fills it on a
//! thread of its own while frames are drawn.

use crate::geometry::{self, Geometry, PartMaterial, Placed};
use crate::gpu::{Buffer, Gpu, Held, Image, Work};
use crate::light::{self, Lights};
use crate::moving::Drawn;
use crate::{Error, Result, textures};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::levels::Levels;
use specter_core::say;
use specter_core::scene::{Blend, Gloss, Glow, Layer, Material, Says, Scene, Texture};
use std::collections::HashMap;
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
    /// How far into what begins at this surface half of the light gets.
    half: f32,
    /// What the two above have more where the texture's alpha is full.
    tint_by_alpha: [f32; 3],
    /// How it mirrors, a byte each: how rough, how much it reflects, how rough where it is polished, what says where.
    gloss: u32,
    glow_by_alpha: [f32; 3],
    /// The texture that says where it is polished, or -1.
    polish: i32,
    /// How bright its own light is where that is white.
    bright: f32,
}

/// A texture of the game's, and the layout it is in.
pub type Shown = (vk::ImageView, vk::ImageLayout);

/// What a surface does with its texture, as far as the game's own shader says.
#[derive(Debug, Clone, Copy)]
pub struct Finish {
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
    /// Its second texture shows as much over the first as one part of its vertices' alpha says: this one.
    pub second: Option<u8>,
    /// Across and down, the texture's edge goes on for ever instead of the texture starting again.
    pub clamped: [bool; 2],
    /// The colours of its vertices are light, not on the screen's curve.
    pub linear_paint: bool,
    /// It shows what it reflects, and the game has drawn a picture of that.
    pub mirror: bool,
    /// (with nothing that says it is smoother in places)
    pub gloss: Gloss,
}

impl Finish {
    /// Light that falls on it comes back.
    pub fn lit(&self) -> bool {
        (0..3).any(|i| self.tint[i].max(self.tint[i] + self.tint_by_alpha[i]) > 0.0)
    }

    /// All of it in plain numbers, to tell whether two are the same.
    pub fn numbers(&self) -> impl Iterator<Item = u32> + use<> {
        let Finish { tint, glow, tint_by_alpha, glow_by_alpha, alpha, gloss, .. } = *self;
        let colors = [tint, glow, tint_by_alpha, glow_by_alpha].into_iter().flatten();
        let polish = gloss.polish.map_or([u32::MAX; 3], |polish| {
            [polish.texture, polish.by as u32, polish.rough.to_bits()]
        });
        let [u, v] = self.clamped;
        let yes = [self.even, self.shape, u, v, self.linear_paint, self.mirror];
        let yes = yes.into_iter().fold(0, |all, one| all << 1 | u32::from(one));
        let yes = yes | self.second.map_or(0, |part| 1 + u32::from(part)) << 8;
        let rest = [alpha, gloss.reflects, gloss.rough];
        colors.chain(rest).map(f32::to_bits).chain(polish).chain([yes])
    }
}

impl Default for Finish {
    fn default() -> Self {
        Finish {
            tint: [1.0; 3],
            glow: [0.0; 3],
            tint_by_alpha: [0.0; 3],
            glow_by_alpha: [0.0; 3],
            alpha: 1.0,
            even: false,
            shape: false,
            second: None,
            clamped: [false; 2],
            linear_paint: false,
            mirror: false,
            gloss: Gloss::default(),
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
    pub const FOUND: u32 = 16384;
    pub const DRIFTS: u32 = 32768;
    pub const SHAPE: u32 = 65536;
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
    let (polished, by) = gloss.polish.map_or((0.0, 0), |polish| {
        let by = match polish.by {
            Says::Alpha => 1,
            Says::AlphaLess => 2,
            Says::Color => 3,
        };
        (polish.rough, by)
    });
    u32::from_le_bytes([byte(gloss.rough), byte(gloss.reflects), byte(polished), by])
}

/// The number that goes with a way to blend.
fn strength(blend: Blend) -> f32 {
    match blend {
        Blend::Cutout(least) => least,
        Blend::Multiply(by) => by,
        _ => 0.0,
    }
}

impl GpuMaterial {
    /// Of something the game draws, with a texture of its own.
    pub fn moving([texture, second]: [Option<u32>; 2], draw: &Drawn, levels: Levels) -> Self {
        let Drawn { finish, blend, .. } = draw;
        let mut flags = blend_flags(*blend);
        for (on, bit) in [
            (finish.even, flag::EVEN),
            (finish.shape, flag::SHAPE),
            (finish.clamped[0], flag::CLAMPED_U),
            (finish.clamped[1], flag::CLAMPED_V),
            (finish.mirror, flag::MIRROR),
            // (the surroundings are too far away, and too small, to bother)
            (draw.shines() && draw.layer != Layer::Far, flag::FOUND),
            (draw.shines() && *blend == Blend::Alpha, flag::DRIFTS),
        ] {
            if on {
                flags |= bit;
            }
        }
        GpuMaterial {
            tint: finish.tint,
            alpha: finish.alpha,
            glow: finish.glow,
            cutout: strength(*blend),
            base: texture.map_or(-1, |number| number as i32),
            base2: second.filter(|_| finish.second.is_some()).map_or(-1, |number| number as i32),
            flags,
            tint_by_alpha: finish.tint_by_alpha,
            glow_by_alpha: finish.glow_by_alpha,
            gloss: pack_gloss(&Gloss { polish: None, ..finish.gloss }),
            polish: -1,
            // (what is in the eye is as bright as the game has it on the screen)
            bright: if draw.glare { 0.0 } else { levels.glow(*blend) },
            half: 0.0,
        }
    }
}

fn flags(material: &Material) -> u32 {
    let mut flags = blend_flags(material.blend);
    for (on, bit) in [
        (material.opening, flag::OPENING),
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

/// How many materials there is room for.
const MATERIALS: u32 = 131_072;

/// How many of those, and of the textures, are kept for what moves in each frame on its way to the screen.
pub const MOVING_MATERIALS: u32 = 4096;
pub const MOVING_TEXTURES: u32 = 2048;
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
    /// And that of how much of it comes back as from a mirror.
    pub(crate) gloss: Image,
    pub(crate) texture_layout: vk::DescriptorSetLayout,
    pub(crate) texture_set: vk::DescriptorSet,
    pub(crate) materials_address: u64,
    pool: vk::DescriptorPool,
    lists: Mutex<Lists>,
    /// What lamps throw, each with its number in the list of textures; none: it cannot be used.
    pictures: Mutex<HashMap<String, Option<(u32, Image)>>>,
}

/// A scene that stands still, on the card.
pub struct Still {
    pub(crate) units_per_meter: f32,
    pub(crate) far_scale: f32,
    pub(crate) placed: Vec<Placed>,
    pub(crate) lights: Lights,
    /// No two scenes have the same.
    pub(crate) number: u64,
    textures: Vec<(u32, Image)>,
    materials: Vec<u32>,
    meshes: Vec<Geometry>,
}

impl Store {
    pub(crate) fn new(gpu: Gpu, levels: Levels) -> Result<Self> {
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
                textures: Numbers::new(STILL_TEXTURES),
                materials: Numbers::new(STILL_MATERIALS),
                material_buffer,
            });
            Ok(Store {
                gpu,
                levels,
                sampler,
                within,
                surfaces,
                gloss,
                texture_layout,
                texture_set,
                materials_address,
                pool,
                lists,
                pictures: Mutex::default(),
            })
        }
    }

    fn lists(&self) -> Result<MutexGuard<'_, Lists>> {
        self.lists.lock().map_err(|_| Error("the scene's lists broke earlier".into()))
    }

    /// Gives an image its number in the list of textures.
    fn name_texture(&self, image: &Image) -> Result<u32> {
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
    pub fn name_sky(&self, slot: u32, (view, layout): Shown) -> Result<u32> {
        let number = Self::moving_texture(slot, MOVING_TEXTURES - 1);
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
            units_per_meter: scene.units_per_meter,
            far_scale: scene.far.scale,
            placed: Vec::new(),
            lights: Lights::of(scene, self.levels),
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
            let (tint, none) = (material.tint.map(linear), [0.0; 3]);
            let (tint, glow, glow_by_alpha) = match (&material.medium, material.glow) {
                (Some(medium), _) => (none, medium.color.map(linear), none),
                (_, Glow::Whole) => (none, tint, none),
                (_, Glow::ByAlpha) => (tint, none, tint),
                _ => (tint, none, none),
            };
            still.materials.push(self.name_material(GpuMaterial {
                tint,
                alpha: material.alpha,
                glow,
                cutout: strength(material.blend),
                base: place(material.base),
                base2: place(material.base2),
                flags: flags(material),
                half: material.medium.map_or(0.0, |medium| medium.half),
                tint_by_alpha: glow_by_alpha.map(|glow| -glow),
                glow_by_alpha,
                gloss: pack_gloss(&material.gloss),
                polish: place(material.gloss.polish.map(|polish| polish.texture)),
                bright: self.levels.glow(material.blend),
            })?);
        }
        let part_material = |number: u32| {
            Some(PartMaterial {
                number: *still.materials.get(number as usize)?,
                solid: scene.materials[number as usize].blend == Blend::None,
                two_sided: scene.materials[number as usize].two_sided,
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
                Some(Placed::new(mesh, &at.transform, at.layer))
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
            device.destroy_sampler(self.within, None);
        }
        let surfaces = std::mem::take(&mut self.surfaces);
        let gloss = std::mem::take(&mut self.gloss);
        surfaces.into_iter().chain([gloss]).for_each(|image| self.gpu.free_image(image));
        if let Ok(pictures) = self.pictures.get_mut() {
            let images = pictures.drain().filter_map(|(_, made)| made);
            images.for_each(|(_, image)| self.gpu.free_image(image));
        }
        if let Ok(lists) = self.lists.get_mut() {
            self.gpu.free(std::mem::take(&mut lists.material_buffer));
        }
    }
}
