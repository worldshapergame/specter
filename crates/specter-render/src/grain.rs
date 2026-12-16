//! What surfaces are like closer up than their textures go: a small piece of a real one for each kind of material, which
//! tools/matter/grain.py cut out of free scans. How it gets onto a surface is said in shaders/grain.slang.

use crate::gpu::{Buffer, Gpu};
use crate::learned::KINDS;
use crate::matter::{self, Named};
use crate::store::Store;
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::say;
use std::borrow::Cow;

/// The pieces; `SPECTER_GRAIN` names another file, or says `off`.
fn known() -> Cow<'static, [u8]> {
    match specter_settings::var("SPECTER_GRAIN").as_deref() {
        Some("off") => Cow::Borrowed(&[]),
        Some(path) => Cow::Owned(std::fs::read(path).unwrap_or_else(|error| {
            say!("{path}: {error}");
            Vec::new()
        })),
        None => Cow::Borrowed(include_bytes!(concat!(env!("OUT_DIR"), "/grain.bin"))),
    }
}

/// As in shaders/grain.slang: how many levels and places each piece has.
const LEVELS: usize = 10;
const PLACES: u32 = 512;
const HEAD: &[u8; 8] = b"grain002";

/// `Grain` in shaders/scene.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Grain {
    leans: u32,
    besides: u32,
    /// How it turns, how many meters it is wide, then the mean square of how it leans in each level.
    told: [f32; 2 + LEVELS],
}

pub struct Grains {
    images: Named,
    table: Buffer,
}

impl Grains {
    /// None: there are no pieces.
    pub fn new(store: &Store) -> Result<Option<Self>> {
        let file = known();
        if file.is_empty() {
            return Ok(None);
        }
        let bad = || Error("the pieces of grain are broken".into());
        let told = KINDS as usize * (2 + LEVELS) * 4;
        let (head, rest) = file.split_at_checked(HEAD.len() + 12).ok_or_else(bad)?;
        let (told, blocks) = rest.split_at_checked(told).ok_or_else(bad)?;
        let same = [KINDS, PLACES, LEVELS as u32].map(u32::to_le_bytes);
        let (levels, _, each) = matter::levels([PLACES; 2]);
        let each = each * matter::BLOCK;
        if head[..8] != *HEAD
            || head[8..] != *same.as_flattened()
            || blocks.len() as u64 != 2 * u64::from(KINDS) * each
        {
            return Err(bad());
        }
        let told: Vec<f32> =
            told.as_chunks().0.iter().map(|four| f32::from_le_bytes(*four)).collect();
        let gpu = &store.gpu;
        let from = gpu.staging("grain", blocks)?;
        let mut images: Named = Vec::new();
        let made = gpu.once(|work| {
            for number in 0..2 * KINDS {
                let format = match number < KINDS {
                    true => vk::Format::BC5_SNORM_BLOCK,
                    false => vk::Format::BC5_UNORM_BLOCK,
                };
                let first = u64::from(number) * each / matter::BLOCK;
                let image = matter::image(
                    work,
                    ("grain", format),
                    from.raw,
                    &levels,
                    (first, matter::BLOCK),
                )?;
                match store.name_texture(&image) {
                    Ok(number) => images.push((number, image)),
                    Err(error) => {
                        work.held.images.push(image);
                        return Err(error);
                    }
                }
            }
            Ok(())
        });
        gpu.free(from);
        let table = made.and_then(|()| {
            let all: Vec<Grain> = (0..KINDS as usize)
                .zip(told.as_chunks().0)
                .map(|(kind, told)| Grain {
                    leans: images[kind].0,
                    besides: images[KINDS as usize + kind].0,
                    told: *told,
                })
                .collect();
            let (usage, bytes) = (vk::BufferUsageFlags::STORAGE_BUFFER, bytemuck::cast_slice(&all));
            let mut table =
                gpu.buffer("grains", bytes.len() as u64, usage, MemoryLocation::CpuToGpu)?;
            let to = table.bytes().ok_or_else(|| Error("memory the CPU cannot reach".into()))?;
            to[..bytes.len()].copy_from_slice(bytes);
            Ok(table)
        });
        match table {
            Ok(table) => Ok(Some(Grains { images, table })),
            Err(error) => {
                images.into_iter().for_each(|(_, image)| gpu.free_image(image));
                Err(error)
            }
        }
    }

    pub fn address(&self) -> u64 {
        self.table.address
    }

    pub fn free(self, gpu: &Gpu) {
        self.images.into_iter().for_each(|(_, image)| gpu.free_image(image));
        gpu.free(self.table);
    }
}
