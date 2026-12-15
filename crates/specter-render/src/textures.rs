//! The scene's textures on the card, all in one list the kernels pick from by number.

use crate::gpu::{self, Image, Work};
use crate::{Error, Result};
use ash::vk;
use specter_core::scene::{Pixels, Texture};

/// Room in the list; every card that traces rays allows far more.
pub const MOST: u32 = 65536;

fn format(pixels: Pixels, color: bool) -> vk::Format {
    match (pixels, color) {
        (Pixels::Bc1, true) => vk::Format::BC1_RGBA_SRGB_BLOCK,
        (Pixels::Bc1, false) => vk::Format::BC1_RGBA_UNORM_BLOCK,
        (Pixels::Bc2, true) => vk::Format::BC2_SRGB_BLOCK,
        (Pixels::Bc2, false) => vk::Format::BC2_UNORM_BLOCK,
        (Pixels::Bc3, true) => vk::Format::BC3_SRGB_BLOCK,
        (Pixels::Bc3, false) => vk::Format::BC3_UNORM_BLOCK,
        (Pixels::Rgba8, true) => vk::Format::R8G8B8A8_SRGB,
        (Pixels::Rgba8, false) => vk::Format::R8G8B8A8_UNORM,
        (Pixels::Rgba16F, _) => vk::Format::R16G16B16A16_SFLOAT,
    }
}

/// The bytes one level must have, so a short one is never read past its end by the card.
fn level_bytes(pixels: Pixels, width: u32, height: u32) -> usize {
    let blocks = width.div_ceil(4) as usize * height.div_ceil(4) as usize;
    let texels = width as usize * height as usize;
    match pixels {
        Pixels::Bc1 => blocks * 8,
        Pixels::Bc2 | Pixels::Bc3 => blocks * 16,
        Pixels::Rgba8 => texels * 4,
        Pixels::Rgba16F => texels * 8,
    }
}

pub fn upload(work: &mut Work, texture: &Texture) -> Result<Image> {
    let gpu = work.gpu;
    let size = |level: usize| ((texture.width >> level).max(1), (texture.height >> level).max(1));
    let mut data = Vec::new();
    let mut copies = Vec::new();
    for (level, bytes) in texture.mips.iter().enumerate() {
        let (width, height) = size(level);
        if bytes.len() != level_bytes(texture.pixels, width, height) {
            return Err(Error(format!("{}: level {level} has the wrong size", texture.name)));
        }
        data.resize(data.len().next_multiple_of(16), 0);
        copies.push(
            vk::BufferImageCopy::default()
                .buffer_offset(data.len() as u64)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .mip_level(level as u32)
                        .layer_count(1),
                )
                .image_extent(vk::Extent3D { width, height, depth: 1 }),
        );
        data.extend_from_slice(bytes);
    }
    let mips = copies.len() as u32;
    if mips == 0 {
        return Err(Error(format!("{}: no levels", texture.name)));
    }
    let staging = gpu.staging("texture staging", &data)?;
    let from = staging.raw;
    work.held.buffers.push(staging);
    let image = gpu.image(
        &texture.name,
        vk::Extent2D { width: texture.width, height: texture.height },
        format(texture.pixels, texture.color),
        mips,
        vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
    )?;
    let (device, commands) = (&gpu.device, work.commands);
    let write = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
    gpu::transition(device, commands, image.raw, mips, vk::ImageLayout::UNDEFINED, write);
    // SAFETY: every copy lies inside the staging buffer and the image's level, as checked above.
    unsafe { device.cmd_copy_buffer_to_image(commands, from, image.raw, write, &copies) };
    let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
    gpu::transition(device, commands, image.raw, mips, write, read);
    Ok(image)
}
