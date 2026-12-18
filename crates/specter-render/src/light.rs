//! What shines, as the kernels read it, and the table that makes wavelengths of colours.

use crate::gpu::{self, Buffer, Gpu, Image, Work};
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::levels::{Levels, Usual};
use specter_core::scene::{Beam, Lamp, Scene, Sun};
use specter_core::spectral::{self, Bands};
use specter_core::{gloss, metals};

/// `Lamp` in shaders/scene.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuLamp {
    place: [f32; 3],
    radius: f32,
    strength: Bands,
    along: [f32; 3],
    /// 0: all round.
    power: f32,
    inner: f32,
    outer: f32,
    far: u32,
    holder: f32,
    right: [f32; 3],
    /// The number of what it throws, in the list of textures.
    picture: i32,
    up: [f32; 3],
    /// It throws one.
    throws: u32,
    /// How bright an eye finds its strength, and that of a lamp that comes and goes while it is there.
    bright: f32,
    usual: f32,
    /// By how much that was another a few frames ago.
    fading: f32,
    /// Not 0: the viewer holds it, and it only gets as far from them as there is room. Then it is the same from frame to
    /// frame.
    carried: u32,
}

impl GpuLamp {
    /// `picture` is the number of what it throws, if it does and that is on the card.
    pub fn new(lamp: &Lamp, picture: Option<u32>) -> Self {
        let mut all = GpuLamp {
            place: lamp.position,
            radius: lamp.radius.max(0.01),
            strength: spectral::light(lamp.strength),
            far: lamp.far.into(),
            carried: lamp.carried.into(),
            holder: lamp.holder,
            bright: spectral::brightness(lamp.strength),
            usual: spectral::brightness(lamp.strength),
            ..GpuLamp::zeroed()
        };
        match lamp.beam {
            Beam::AllRound => {}
            Beam::Cone { along, inner, outer, power } => {
                all = GpuLamp { along, inner, outer, power: power.max(0.01), ..all };
            }
            Beam::Picture { along, right, up, .. } => {
                // (a way there is turned into how far right and up of the middle it goes, 1 being the edge)
                let over = |side: [f32; 3]| {
                    let square = side.iter().map(|part| part * part).sum::<f32>().max(1e-12);
                    side.map(|part| part / square)
                };
                let (right, up) = (over(right), over(up));
                all = match picture {
                    Some(number) => {
                        GpuLamp { along, right, up, picture: number as i32, throws: 1, ..all }
                    }
                    // (as long as it throws nothing, no kernel may look for what that is)
                    None => all.dimmed(0.0),
                };
            }
        }
        all
    }

    /// Whether there is any light of it at all.
    pub fn shines(&self) -> bool {
        self.bright > 0.0
    }

    /// The lamp with this number in the game's list, which those held are known by.
    pub fn numbered(mut self, number: usize) -> Self {
        if self.carried != 0 {
            self.carried = number as u32 + 1;
        }
        self
    }

    /// The same lamp, but as if it always had been this much stronger.
    pub fn stronger(mut self, by: f32) -> Self {
        self.usual *= by;
        self.dimmed(by)
    }

    /// It is, for now.
    pub fn dimmed(mut self, by: f32) -> Self {
        self.strength = self.strength.map(|band| band * by);
        self.bright *= by;
        self
    }

    /// So bright it was lately, in parts of what it usually is.
    pub fn after(mut self, lately: f32) -> Self {
        self.fading = (self.usual * lately - self.bright).abs();
        self
    }
}

/// The lights of a scene that stands still, each with the flicker it follows.
#[derive(Default)]
pub struct Lights {
    pub lamps: Vec<(GpuLamp, u32)>,
    pub sun: Option<Sun>,
    /// What the sky is said to send down.
    pub sky: Option<[f32; 3]>,
    pub usual: Usual,
    /// How much stronger lamps are made than the game has them.
    pub lamps_by: f32,
    /// The scene says where the world ends in sky.
    pub closed: bool,
}

impl Lights {
    /// Each as bright as `levels` has it.
    pub fn of(scene: &Scene, levels: Levels) -> Self {
        let usual = &scene.usual;
        let lamps_by = levels.lamps(usual);
        let lamp = |lamp: &Lamp| (GpuLamp::new(lamp, None).stronger(lamps_by), lamp.style);
        Lights {
            lamps: scene.lamps.iter().map(lamp).collect(),
            sun: scene.sun,
            sky: scene.sky,
            usual: *usual,
            lamps_by,
            closed: scene.materials.iter().any(|material| material.opening),
        }
    }
}

/// The lamps of one frame, in memory the CPU writes.
#[derive(Default)]
pub struct Lamps {
    buffer: Option<Buffer>,
    list: Vec<GpuLamp>,
}

impl Lamps {
    /// Writes them down; nothing on the card may be reading the list any more. Gives its address and how many there are.
    pub fn write(
        &mut self,
        work: &mut Work,
        lamps: impl Iterator<Item = GpuLamp>,
    ) -> Result<(u64, u32)> {
        self.list.clear();
        self.list.extend(lamps);
        let bytes: &[u8] = bytemuck::cast_slice(&self.list);
        let size = bytes.len() as u64;
        if self.buffer.as_ref().is_none_or(|buffer| buffer.size < size) {
            work.held.buffers.extend(self.buffer.take());
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let room = (size * 2).max(16 << 10);
            self.buffer = Some(work.gpu.buffer("lamps", room, usage, MemoryLocation::CpuToGpu)?);
        }
        let Some(buffer) = &mut self.buffer else { return Err(Error("no lamps".into())) };
        let address = buffer.address;
        match buffer.bytes() {
            Some(to) => to[..bytes.len()].copy_from_slice(bytes),
            None => return Err(Error("memory the CPU cannot reach".into())),
        }
        Ok((address, self.list.len() as u32))
    }

    /// What was written last.
    pub fn list(&self) -> &[GpuLamp] {
        &self.list
    }

    pub fn retire(&mut self) -> Option<Buffer> {
        self.buffer.take()
    }
}

/// The two halves of [`spectral::table`] on the card: red across, green down, blue into the depth.
pub fn table(gpu: &Gpu) -> Result<[Image; 2]> {
    let steps = spectral::STEPS as u32;
    let extent = vk::Extent3D { width: steps, height: steps, depth: steps };
    let make = |half: usize| {
        let number = |band: f32| (band.clamp(0.0, 1.0) * 65535.0).round() as u16;
        let numbers: Vec<[u16; 4]> = spectral::table()
            .iter()
            .map(|bands| std::array::from_fn(|i| number(bands[half * 4 + i])))
            .collect();
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let image = gpu.volume("surfaces", extent, vk::Format::R16G16B16A16_UNORM, usage)?;
        fill(gpu, image, extent, bytemuck::cast_slice(&numbers))
    };
    Ok([make(0)?, make(1)?])
}

/// The one of [`gloss::table`].
pub fn gloss(gpu: &Gpu) -> Result<Image> {
    let steps = gloss::STEPS as u32;
    let extent = vk::Extent2D { width: steps, height: steps };
    let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
    let image = gpu.image("gloss", extent, vk::Format::R16G16B16A16_UNORM, 1, usage)?;
    let number = |part: f32| (part.clamp(0.0, 1.0) * 65535.0).round() as u16;
    let numbers: Vec<_> = gloss::table().iter().map(|both| both.map(number)).collect();
    fill(gpu, image, extent.into(), bytemuck::cast_slice(&numbers))
}

/// The two halves of [`metals::table`] on the card: red across, blue down; and under each, the tables of
/// [`metals::drops`].
pub fn metals(gpu: &Gpu) -> Result<[Image; 2]> {
    let steps = metals::STEPS as u32;
    let extent = vk::Extent2D { width: steps, height: (1 + metals::BRIGHTS.len() as u32) * steps };
    let make = |half: usize| {
        let number = |band: f32| ((band / metals::MOST).clamp(0.0, 1.0) * 65535.0).round() as u16;
        let numbers: Vec<[u16; 4]> = metals::table()
            .iter()
            .chain(metals::drops())
            .map(|bands| std::array::from_fn(|i| number(bands[half * 4 + i])))
            .collect();
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let image = gpu.image("metals", extent, vk::Format::R16G16B16A16_UNORM, 1, usage)?;
        fill(gpu, image, extent.into(), bytemuck::cast_slice(&numbers))
    };
    Ok([make(0)?, make(1)?])
}

/// Puts all there is into an image, and makes it ready to be read.
pub(crate) fn fill(gpu: &Gpu, image: Image, extent: vk::Extent3D, bytes: &[u8]) -> Result<Image> {
    gpu.once(|work| {
        let staging = gpu.staging("table staging", bytes)?;
        let from = staging.raw;
        work.held.buffers.push(staging);
        let copy = vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .image_extent(extent);
        let write = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
        let (device, commands) = (&gpu.device, work.commands);
        gpu::transition(device, commands, image.raw, 1, vk::ImageLayout::UNDEFINED, write);
        // SAFETY: the buffer holds the whole image, and both live until `once` returns.
        unsafe { device.cmd_copy_buffer_to_image(commands, from, image.raw, write, &[copy]) };
        let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        gpu::transition(device, commands, image.raw, 1, write, read);
        Ok(())
    })?;
    Ok(image)
}
