//! What a texture has on the whole, as the smallest of its pictures says: what a shader that reads it at places not known
//! makes of it, as where it blends colours by it.

use crate::com::{Com, Unary};
use std::collections::HashMap;
use std::ffi::c_void;

// Places in the function table of `IDirect3DTexture9`, as Microsoft's d3d9.h orders them
const GET_TYPE: usize = 10;
const GET_LEVEL_COUNT: usize = 13;
const GET_LEVEL_DESC: usize = 17;
const LOCK_RECT: usize = 19;
const UNLOCK_RECT: usize = 20;

/// `D3DRTYPE_TEXTURE`: a flat one.
const FLAT: u32 = 3;
/// `D3DPOOL_DEFAULT`: on the card only.
const ON_THE_CARD: u32 = 0;
/// `D3DLOCK_READONLY`.
const ONLY_READ: u32 = 0x10;

/// `D3DLOCKED_RECT`.
#[repr(C)]
struct Locked {
    pitch: i32,
    bits: *const u8,
}

/// So many texels, or blocks of them, are looked at across and down at most.
const LOOKED_AT: usize = 64;

/// What the textures the game binds have on the whole.
#[derive(Default)]
pub struct Means {
    /// Of those bound in this frame, by address.
    now: HashMap<usize, Option<[f32; 4]>>,
    /// Of all that were, by address and what the texture is: an address may be given out again.
    kept: HashMap<(usize, [u32; 4]), Kept>,
    /// Frames so far.
    frame: u64,
    /// The colours of strips read in this frame, by address.
    strips: HashMap<usize, Option<[[f32; 3]; 4]>>,
}

/// What was read of a texture, and when.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Kept {
    mean: Option<[f32; 4]>,
    /// The frame it was read in, and the last one it was bound in.
    read: u64,
    seen: u64,
}

/// A texture not bound for this many frames may have been let go of, and another made at its address that is just as
/// large (as games that load what is near and let go of what is far do all the time).
const UNSEEN: u64 = 30;
/// And one bound all along may have been written anew: it is read again after so many frames.
const STALE: u64 = 600;

impl Kept {
    /// What was read still holds in `frame`.
    fn holds(&self, frame: u64) -> bool {
        frame.saturating_sub(self.seen) <= UNSEEN && frame.saturating_sub(self.read) <= STALE
    }
}

impl Means {
    /// What the texture at this address has on the whole: red, green, blue and alpha, from 0 to 1. `None`: it cannot be
    /// read here, or not told.
    ///
    /// # Safety
    /// `texture` is 0 or the address of a live texture of Direct3D 9's.
    pub unsafe fn of(&mut self, texture: usize) -> Option<[f32; 4]> {
        if texture == 0 {
            return None;
        }
        if let Some(mean) = self.now.get(&texture) {
            return *mean;
        }
        // SAFETY: by the caller's word.
        let mean = unsafe { self.read(texture) };
        self.now.insert(texture, mean);
        mean
    }

    /// # Safety
    /// As [`of`](Means::of), and not 0.
    unsafe fn read(&mut self, texture: usize) -> Option<[f32; 4]> {
        type Lock =
            unsafe extern "system" fn(*mut c_void, u32, *mut Locked, *const c_void, u32) -> i32;
        type Unlock = unsafe extern "system" fn(*mut c_void, u32) -> i32;
        const MOST: usize = 1 << 16;
        let texture_com = Com(texture as *mut c_void);
        // SAFETY: a live texture, and these are the signatures of the functions in those slots.
        unsafe {
            if texture_com.function::<Unary<u32>>(GET_TYPE)(texture_com.0) != FLAT {
                return None;
            }
            let levels = texture_com.function::<Unary<u32>>(GET_LEVEL_COUNT)(texture_com.0);
            let level = levels.checked_sub(1)?;
            let mut desc = [0_u32; 8];
            if texture_com.function::<Desc>(GET_LEVEL_DESC)(texture_com.0, level, &mut desc) < 0 {
                return None;
            }
            let [format, _, _, pool, _, _, width, height] = desc;
            let key = (texture, [format, width, height, levels]);
            let frame = self.frame;
            if let Some(kept) = self.kept.get_mut(&key).filter(|kept| kept.holds(frame)) {
                kept.seen = frame;
                return kept.mean;
            }
            if self.kept.len() >= MOST {
                self.kept.clear();
            }
            let mut mean = None;
            let mut locked = Locked { pitch: 0, bits: std::ptr::null() };
            if pool != ON_THE_CARD
                && texture_com.function::<Lock>(LOCK_RECT)(
                    texture_com.0,
                    level,
                    &mut locked,
                    std::ptr::null(),
                    ONLY_READ,
                ) >= 0
            {
                let rows = if block(format).is_some() { height.div_ceil(4) } else { height };
                if !locked.bits.is_null() && locked.pitch > 0 {
                    let length = locked.pitch as usize * rows as usize;
                    let bytes = std::slice::from_raw_parts(locked.bits, length);
                    mean = average(format, width, height, locked.pitch as usize, bytes);
                }
                texture_com.function::<Unlock>(UNLOCK_RECT)(texture_com.0, level);
            }
            self.kept.insert(key, Kept { mean, read: frame, seen: frame });
            mean
        }
    }

    /// The colours of a strip of a texture, a few texels across or down and many the other way, as light: at 0, 1/3,
    /// 2/3 and 1 of the way along its long side, through its middle. `None`: it is no strip, or cannot be read here.
    ///
    /// # Safety
    /// As [`of`](Means::of).
    pub unsafe fn strip(&mut self, texture: usize) -> Option<[[f32; 3]; 4]> {
        if texture == 0 {
            return None;
        }
        if let Some(strip) = self.strips.get(&texture) {
            return *strip;
        }
        // SAFETY: by the caller's word.
        let strip = unsafe { read_strip(texture) };
        self.strips.insert(texture, strip);
        strip
    }

    /// A new frame begins: what is bound may have been made anew at the same address.
    pub fn next(&mut self) {
        self.now.clear();
        self.strips.clear();
        self.frame += 1;
    }
}

type Desc = unsafe extern "system" fn(*mut c_void, u32, *mut [u32; 8]) -> i32;

/// How large a flat texture is at its largest, across and down. `None`: it is no flat one.
///
/// # Safety
/// `texture` is 0 or the address of a live texture of Direct3D 9's.
pub unsafe fn size(texture: usize) -> Option<(u32, u32)> {
    if texture == 0 {
        return None;
    }
    let texture_com = Com(texture as *mut c_void);
    let mut desc = [0_u32; 8];
    // SAFETY: a live texture, and these are the signatures of the functions in those slots.
    unsafe {
        if texture_com.function::<Unary<u32>>(GET_TYPE)(texture_com.0) != FLAT
            || texture_com.function::<Desc>(GET_LEVEL_DESC)(texture_com.0, 0, &mut desc) < 0
        {
            return None;
        }
    }
    Some((desc[6], desc[7]))
}

/// So few texels across or down at most, and so many the other way at least, make a strip.
const STRIP: (u32, u32) = (4, 8);

/// Whether a picture so large across and down is a strip.
pub fn is_strip((width, height): (u32, u32)) -> bool {
    let (few, many) = STRIP;
    width <= few && height >= many || height <= few && width >= many
}

/// # Safety
/// As [`size`], and not 0.
unsafe fn read_strip(texture: usize) -> Option<[[f32; 3]; 4]> {
    type Lock = unsafe extern "system" fn(*mut c_void, u32, *mut Locked, *const c_void, u32) -> i32;
    type Unlock = unsafe extern "system" fn(*mut c_void, u32) -> i32;
    let texture_com = Com(texture as *mut c_void);
    // SAFETY: by the caller's word.
    let (width, height) = unsafe { size(texture)? };
    if !is_strip((width, height)) {
        return None;
    }
    let mut desc = [0_u32; 8];
    let mut locked = Locked { pitch: 0, bits: std::ptr::null() };
    // SAFETY: a live flat texture, and these are the signatures of the functions in those slots.
    unsafe {
        texture_com.function::<Desc>(GET_LEVEL_DESC)(texture_com.0, 0, &mut desc);
        let [format, _, _, pool, ..] = desc;
        if pool == ON_THE_CARD
            || texture_com.function::<Lock>(LOCK_RECT)(
                texture_com.0,
                0,
                &mut locked,
                std::ptr::null(),
                ONLY_READ,
            ) < 0
        {
            return None;
        }
        let rows = if block(format).is_some() { height.div_ceil(4) } else { height };
        let mut strip = None;
        if !locked.bits.is_null() && locked.pitch > 0 {
            let bytes =
                std::slice::from_raw_parts(locked.bits, locked.pitch as usize * rows as usize);
            strip = along(format, width, height, locked.pitch as usize, bytes);
        }
        texture_com.function::<Unlock>(UNLOCK_RECT)(texture_com.0, 0);
        strip
    }
}

/// Of a picture as in [`average`], the colours at 0, 1/3, 2/3 and 1 of the way along its long side through its
/// middle, as light.
fn along(
    format: u32,
    width: u32,
    height: u32,
    pitch: usize,
    bytes: &[u8],
) -> Option<[[f32; 3]; 4]> {
    let (width, height) = (width.max(1) as usize, height.max(1) as usize);
    let across = width >= height;
    let long = if across { width } else { height };
    let mut colors = [[0.0; 3]; 4];
    for (i, color) in colors.iter_mut().enumerate() {
        let along = i * (long - 1) / 3;
        let (x, y) = if across { (along, height / 2) } else { (width / 2, along) };
        let texel = match block(format) {
            Some(size) => {
                let at = y / 4 * pitch + x / 4 * size;
                unpack(format, bytes.get(at..at + size)?)[y % 4 * 4 + x % 4]
            }
            None => {
                let size = texel_size(format)?;
                let at = y * pitch + x * size;
                texel(format, bytes.get(at..at + size)?)?
            }
        };
        *color = std::array::from_fn(|part| light(texel[part]));
    }
    Some(colors)
}

/// Light from a colour as pictures keep it (sRGB).
pub fn light(color: f32) -> f32 {
    if color <= 0.04045 { color / 12.92 } else { ((color + 0.055) / 1.055).powf(2.4) }
}

/// How many bytes a block of four by four texels takes, for a format that is packed so.
fn block(format: u32) -> Option<usize> {
    match &format.to_le_bytes() {
        b"DXT1" => Some(8),
        b"DXT2" | b"DXT3" | b"DXT4" | b"DXT5" => Some(16),
        _ => None,
    }
}

/// The mean of a picture of `width` by `height` in a format of Direct3D 9's (`D3DFORMAT`), its rows `pitch` bytes apart
/// (of blocks, for a packed one). `None`: a format not read here.
fn average(format: u32, width: u32, height: u32, pitch: usize, bytes: &[u8]) -> Option<[f32; 4]> {
    let (width, height) = (width.max(1) as usize, height.max(1) as usize);
    let mut sum = [0.0_f64; 4];
    let mut count = 0_u32;
    let mut add = |texel: [f32; 4]| {
        for (sum, part) in sum.iter_mut().zip(texel) {
            *sum += f64::from(part);
        }
        count += 1;
    };
    // At most so many across and down, spread evenly
    let spread = |all: usize| (0..all.min(LOOKED_AT)).map(move |i| i * all / all.min(LOOKED_AT));
    if let Some(size) = block(format) {
        let (across, down) = (width.div_ceil(4), height.div_ceil(4));
        for y in spread(down) {
            for x in spread(across) {
                let at = y * pitch + x * size;
                let texels = unpack(format, bytes.get(at..at + size)?);
                // (of a picture smaller than a block, only what is in it)
                for (i, texel) in texels.into_iter().enumerate() {
                    if x * 4 + i % 4 < width && y * 4 + i / 4 < height {
                        add(texel);
                    }
                }
            }
        }
    } else {
        let size = texel_size(format)?;
        for y in spread(height) {
            for x in spread(width) {
                let at = y * pitch + x * size;
                add(texel(format, bytes.get(at..at + size)?)?);
            }
        }
    }
    (count > 0).then(|| sum.map(|sum| (sum / f64::from(count)) as f32))
}

fn texel_size(format: u32) -> Option<usize> {
    match format {
        // A8R8G8B8, X8R8G8B8, A8B8G8R8, X8B8G8R8
        21 | 22 | 32 | 33 => Some(4),
        // R8G8B8
        20 => Some(3),
        // R5G6B5, X1R5G5B5, A1R5G5B5, A4R4G4B4, X4R4G4B4, A8L8, L16
        23 | 24 | 25 | 26 | 30 | 51 | 81 => Some(2),
        // A8, L8
        28 | 50 => Some(1),
        _ => None,
    }
}

/// One texel as a shader reads it: what a format has not is nothing, but alpha, which is full.
fn texel(format: u32, bytes: &[u8]) -> Option<[f32; 4]> {
    let byte = |i: usize| f32::from(bytes[i]) / 255.0;
    let short = || u16::from_le_bytes([bytes[0], bytes[1]]);
    let bits = |value: u16, from: u32, count: u32| {
        f32::from((value >> from) & ((1 << count) - 1)) / ((1 << count) - 1) as f32
    };
    Some(match format {
        21 => [byte(2), byte(1), byte(0), byte(3)],
        22 | 20 => [byte(2), byte(1), byte(0), 1.0],
        32 => [byte(0), byte(1), byte(2), byte(3)],
        33 => [byte(0), byte(1), byte(2), 1.0],
        23 => [bits(short(), 11, 5), bits(short(), 5, 6), bits(short(), 0, 5), 1.0],
        24 => [bits(short(), 10, 5), bits(short(), 5, 5), bits(short(), 0, 5), 1.0],
        25 => {
            [bits(short(), 10, 5), bits(short(), 5, 5), bits(short(), 0, 5), bits(short(), 15, 1)]
        }
        26 => [bits(short(), 8, 4), bits(short(), 4, 4), bits(short(), 0, 4), bits(short(), 12, 4)],
        30 => [bits(short(), 8, 4), bits(short(), 4, 4), bits(short(), 0, 4), 1.0],
        28 => [0.0, 0.0, 0.0, byte(0)],
        50 => [byte(0), byte(0), byte(0), 1.0],
        51 => [byte(0), byte(0), byte(0), byte(1)],
        81 => {
            let l = f32::from(short()) / 65535.0;
            [l, l, l, 1.0]
        }
        _ => return None,
    })
}

/// The sixteen texels of a block, row by row.
fn unpack(format: u32, block: &[u8]) -> [[f32; 4]; 16] {
    let color_at = if format.to_le_bytes() == *b"DXT1" { 0 } else { 8 };
    let color = &block[color_at..color_at + 8];
    let ends = [0, 2].map(|at| u16::from_le_bytes([color[at], color[at + 1]]));
    let rgb = |c: u16| {
        let part = |from: u32, count: u32| {
            f32::from((c >> from) & ((1 << count) - 1)) / ((1 << count) - 1) as f32
        };
        [part(11, 5), part(5, 6), part(0, 5)]
    };
    let [a, b] = ends.map(rgb);
    let mix = |x: f32, y: f32| std::array::from_fn::<f32, 3, _>(|i| a[i] * x + b[i] * y);
    // DXT1 has three colours and a hole where the first end is not above the second; the others always four
    let holed = color_at == 0 && ends[0] <= ends[1];
    let colors: [[f32; 4]; 4] = {
        let with = |rgb: [f32; 3], alpha: f32| [rgb[0], rgb[1], rgb[2], alpha];
        match holed {
            true => [with(a, 1.0), with(b, 1.0), with(mix(0.5, 0.5), 1.0), [0.0; 4]],
            false => [
                with(a, 1.0),
                with(b, 1.0),
                with(mix(2.0 / 3.0, 1.0 / 3.0), 1.0),
                with(mix(1.0 / 3.0, 2.0 / 3.0), 1.0),
            ],
        }
    };
    let indices = u32::from_le_bytes([color[4], color[5], color[6], color[7]]);
    let alphas = alphas(format, block);
    std::array::from_fn(|i| {
        let mut texel = colors[(indices >> (2 * i) & 3) as usize];
        if let Some(alphas) = alphas {
            texel[3] = alphas[i];
        }
        texel
    })
}

/// The alpha of each texel of a block that has it apart from its colour.
fn alphas(format: u32, block: &[u8]) -> Option<[f32; 16]> {
    match &format.to_le_bytes() {
        b"DXT2" | b"DXT3" => {
            let bits = u64::from_le_bytes(block[..8].try_into().ok()?);
            Some(std::array::from_fn(|i| ((bits >> (4 * i)) & 15) as f32 / 15.0))
        }
        b"DXT4" | b"DXT5" => {
            let (a, b) = (f32::from(block[0]) / 255.0, f32::from(block[1]) / 255.0);
            let levels: [f32; 8] = match block[0] > block[1] {
                true => std::array::from_fn(|i| match i {
                    0 => a,
                    1 => b,
                    _ => (a * (8 - i) as f32 + b * (i - 1) as f32) / 7.0,
                }),
                false => std::array::from_fn(|i| match i {
                    0 => a,
                    1 => b,
                    6 => 0.0,
                    7 => 1.0,
                    _ => (a * (6 - i) as f32 + b * (i - 1) as f32) / 5.0,
                }),
            };
            let mut indices = [0_u8; 8];
            indices[..6].copy_from_slice(&block[2..8]);
            let indices = u64::from_le_bytes(indices);
            Some(std::array::from_fn(|i| levels[((indices >> (3 * i)) & 7) as usize]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DXT1: u32 = u32::from_le_bytes(*b"DXT1");
    const DXT5: u32 = u32::from_le_bytes(*b"DXT5");

    fn near(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-3)
    }

    #[test]
    fn a_block_of_two_colours_is_their_mean_by_how_many_of_each() {
        // Pure red and pure blue; twelve texels red, four blue
        let (red, blue) = (0xf800_u16, 0x001f_u16);
        let indices: u32 = 0b01 << 30 | 0b01 << 28 | 0b01 << 26 | 0b01 << 24;
        let block = [&red.to_le_bytes()[..], &blue.to_le_bytes(), &indices.to_le_bytes()].concat();
        let mean = average(DXT1, 4, 4, 8, &block).expect("a mean");
        assert!(near(mean, [0.75, 0.0, 0.25, 1.0]), "{mean:?}");
        // Of a picture of one texel, only that texel: the first, which is red
        let mean = average(DXT1, 1, 1, 8, &block).expect("a mean");
        assert!(near(mean, [1.0, 0.0, 0.0, 1.0]), "{mean:?}");
    }

    #[test]
    fn a_hole_in_a_block_is_nothing_at_all() {
        // The first end not above the second: the fourth is a hole
        let (black, white) = (0_u16, 0xffff_u16);
        let indices: u32 = 0xffff_ffff;
        let block =
            [&black.to_le_bytes()[..], &white.to_le_bytes(), &indices.to_le_bytes()].concat();
        assert_eq!(average(DXT1, 4, 4, 8, &block), Some([0.0; 4]));
    }

    #[test]
    fn alpha_of_its_own() {
        // Alpha from 1 to 0 in eight steps, all at the second; the colour all white
        let mut block = vec![255, 0, 0x49, 0x92, 0x24, 0x49, 0x92, 0x24];
        block.extend([0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0]);
        let mean = average(DXT5, 4, 4, 16, &block).expect("a mean");
        assert!(near(mean, [1.0, 1.0, 1.0, 0.0]), "{mean:?}");
    }

    #[test]
    fn texels_of_their_own() {
        // Two texels in A8R8G8B8: blue and half-solid red; rows further apart than they are long
        let bytes = [255, 0, 0, 255, 0, 0, 255, 128, 9, 9];
        let mean = average(21, 2, 1, 10, &bytes).expect("a mean");
        assert!(near(mean, [0.5, 0.0, 0.5, (1.0 + 128.0 / 255.0) / 2.0]), "{mean:?}");
        assert_eq!(average(50, 1, 1, 4, &[51]), Some([0.2, 0.2, 0.2, 1.0]));
        assert_eq!(average(113, 1, 1, 8, &[0; 8]), None);
    }

    #[test]
    fn a_strip_is_read_along_its_long_side_as_light() {
        // Ten texels across in X8R8G8B8, red rising from 0 to 255 in even steps; twice that many down, green falling
        let across: Vec<u8> = (0..10).flat_map(|i| [0, 0, (i * 255 / 9) as u8, 0]).collect();
        let colors = along(22, 10, 1, 40, &across).expect("colours");
        let red: Vec<f32> = colors.iter().map(|color| color[0]).collect();
        let expected = [0, 3, 6, 9].map(|i| light((i * 255 / 9) as f32 / 255.0));
        assert!(red.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-6), "{red:?}");
        assert!(colors.iter().all(|color| color[1] == 0.0 && color[2] == 0.0));
        let down: Vec<u8> = (0..19).flat_map(|i| [0, 255 - (i * 255 / 18) as u8, 0, 0]).collect();
        let colors = along(22, 1, 19, 4, &down).expect("colours");
        assert_eq!(colors[0][1], 1.0);
        assert_eq!(colors[3][1], 0.0);
        assert!(colors[1][1] > colors[2][1]);
        assert!((light(0.5) - 0.214).abs() < 1e-3);
    }

    #[test]
    fn a_texture_is_read_again_once_it_was_let_alone_for_a_while_or_long_ago() {
        let kept = Kept { mean: Some([0.5; 4]), read: 100, seen: 100 };
        assert!(kept.holds(100) && kept.holds(100 + UNSEEN));
        // (not bound since: another may have been made at its address)
        assert!(!kept.holds(100 + UNSEEN + 1));
        // (bound all along, but it may have been written anew)
        let bound = Kept { seen: 100 + STALE, ..kept };
        assert!(bound.holds(100 + STALE) && !bound.holds(100 + STALE + 1));
    }
}
