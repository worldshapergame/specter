//! Valve's textures.

use crate::bytes::{Bytes, Result, fail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Four colours in eight bytes for 4x4 texels; alpha is all or nothing.
    Bc1,
    Bc2,
    Bc3,
    /// Red, green, blue, alpha, eight bits each; every other plain format is turned into this.
    Rgba8,
    /// Half floats.
    Rgba16F,
}

impl Format {
    pub fn bytes(self, width: usize, height: usize) -> usize {
        let blocks = width.div_ceil(4) * height.div_ceil(4);
        match self {
            Format::Bc1 => blocks * 8,
            Format::Bc2 | Format::Bc3 => blocks * 16,
            Format::Rgba8 => width * height * 4,
            Format::Rgba16F => width * height * 8,
        }
    }
}

pub struct Vtf {
    pub width: usize,
    pub height: usize,
    pub format: Format,
    /// Whether the file's format holds an alpha channel at all.
    pub has_alpha: bool,
    /// Its colours say how much light comes from each of three sides.
    pub sides: bool,
    /// The file says that its alpha says something (one or eight bits of it): as the engine has it, only then can it
    /// say where a surface glows.
    pub translucent: bool,
    pub frames: usize,
    /// 6 for a cube, else 1.
    pub faces: usize,
    /// One frame's levels, the largest first; a cube's six faces follow one another in each.
    pub mips: Vec<Vec<u8>>,
}

const ENVMAP: u32 = 0x4000;
/// `TEXTUREFLAGS_ONEBITALPHA` and `TEXTUREFLAGS_EIGHTBITALPHA`.
const ALPHA: u32 = 0x1000 | 0x2000;
const SSBUMP: u32 = 0x0800_0000;
/// Sizes past what any card holds in one texture.
const LARGEST: usize = 16384;

/// Turns one pixel of a file into red, green, blue, alpha.
type Turn = fn(&[u8]) -> [u8; 4];

/// How a plain format lays out its pixels: bytes to each, how to read one, and whether it has alpha.
fn plain(id: u32) -> Option<(usize, Turn, bool)> {
    Some(match id {
        0 => (4, |p| [p[0], p[1], p[2], p[3]], true),
        1 => (4, |p| [p[3], p[2], p[1], p[0]], true),
        2 | 9 => (3, |p| [p[0], p[1], p[2], 255], false),
        3 | 10 => (3, |p| [p[2], p[1], p[0], 255], false),
        4 => (2, |p| from_565(u16::from_le_bytes([p[0], p[1]]), true), false),
        17 => (2, |p| from_565(u16::from_le_bytes([p[0], p[1]]), false), false),
        5 => (1, |p| [p[0], p[0], p[0], 255], false),
        6 => (2, |p| [p[0], p[0], p[0], p[1]], true),
        8 => (1, |p| [255, 255, 255, p[0]], true),
        11 => (4, |p| [p[1], p[2], p[3], p[0]], true),
        12 => (4, |p| [p[2], p[1], p[0], p[3]], true),
        16 => (4, |p| [p[2], p[1], p[0], 255], false),
        18 => (2, |p| from_5551(u16::from_le_bytes([p[0], p[1]]), false), false),
        21 => (2, |p| from_5551(u16::from_le_bytes([p[0], p[1]]), true), true),
        19 => (
            2,
            |p| {
                let v = u16::from_le_bytes([p[0], p[1]]);
                let four = |shift: u16| ((v >> shift) & 15) as u8 * 17;
                [four(8), four(4), four(0), four(12)]
            },
            true,
        ),
        22 => (2, |p| [p[0] ^ 0x80, p[1] ^ 0x80, 255, 255], false),
        23 | 26 => (4, |p| [p[0], p[1], p[2], p[3]], true),
        _ => return None,
    })
}

fn from_565(v: u16, red_low: bool) -> [u8; 4] {
    let wide5 = |v: u16| ((v & 31) as u32 * 255 / 31) as u8;
    let (low, high) = (wide5(v), wide5(v >> 11));
    let green = (((v >> 5) & 63) as u32 * 255 / 63) as u8;
    if red_low { [low, green, high, 255] } else { [high, green, low, 255] }
}

fn from_5551(v: u16, alpha: bool) -> [u8; 4] {
    let wide5 = |v: u16| ((v & 31) as u32 * 255 / 31) as u8;
    let a = if alpha && v & 0x8000 == 0 { 0 } else { 255 };
    [wide5(v >> 10), wide5(v >> 5), wide5(v), a]
}

pub fn read(file: &[u8]) -> Result<Vtf> {
    read_frame(file, 0)
}

/// With the levels of this frame, of those one after another that make a picture that moves; the last if there are
/// fewer.
pub fn read_frame(file: &[u8], frame: usize) -> Result<Vtf> {
    let bytes = Bytes(file);
    if bytes.u32(0)? != u32::from_le_bytes(*b"VTF\0") {
        return fail("not a VTF");
    }
    let minor = bytes.u32(8)?;
    let header = bytes.u32(12)? as usize;
    let (width, height) = (bytes.u16(16)? as usize, bytes.u16(18)? as usize);
    let flags = bytes.u32(20)?;
    let frames = (bytes.u16(24)? as usize).max(1);
    let first = bytes.u16(26)?;
    let id = bytes.u32(52)?;
    let levels = (bytes.u8(56)? as usize).max(1);
    let (low_id, low_width, low_height) =
        (bytes.u32(57)?, bytes.u8(61)? as usize, bytes.u8(62)? as usize);
    let depth = if minor >= 2 { (bytes.u16(63)? as usize).max(1) } else { 1 };
    if width == 0 || height == 0 || width > LARGEST || height > LARGEST || levels > 15 {
        return fail(format!("a VTF of {width}x{height} with {levels} levels"));
    }
    if depth > 1 {
        return fail("a VTF with depth");
    }

    let mut start = header;
    if low_id != u32::MAX && low_width > 0 {
        start += Format::Bc1.bytes(low_width, low_height);
    }
    if minor >= 3 {
        for resource in bytes.records(80, bytes.u32(68)? as usize, 8)? {
            if resource.u32(0)? & 0x00FF_FFFF == 0x30 {
                start = resource.u32(4)? as usize;
            }
        }
    }

    enum How {
        Same(Format),
        Plain(usize, Turn),
    }
    let (how, has_alpha) = match id {
        13 => (How::Same(Format::Bc1), false),
        20 => (How::Same(Format::Bc1), true),
        14 => (How::Same(Format::Bc2), true),
        15 => (How::Same(Format::Bc3), true),
        24 => (How::Same(Format::Rgba16F), true),
        other => match plain(other) {
            Some((size, turn, alpha)) => (How::Plain(size, turn), alpha),
            None => return fail(format!("a VTF of format {other}")),
        },
    };
    let cube = flags & ENVMAP != 0;
    // Before version 7.5 a cube carries a seventh, round picture
    let stored_faces = match cube {
        true if minor < 5 && first != 0xFFFF => 7,
        true => 6,
        false => 1,
    };
    let faces = if cube { 6 } else { 1 };
    let size = |level: usize| {
        let (w, h) = ((width >> level).max(1), (height >> level).max(1));
        match how {
            How::Same(format) => format.bytes(w, h),
            How::Plain(each, _) => w * h * each,
        }
    };
    let mut at = start;
    let mut mips = Vec::with_capacity(levels);
    for level in (0..levels).rev() {
        let one = size(level);
        let data = bytes.slice(at + one * stored_faces * frame.min(frames - 1), one * faces)?.0;
        mips.push(match how {
            How::Same(_) => data.to_vec(),
            How::Plain(each, turn) => data.chunks_exact(each).flat_map(turn).collect(),
        });
        at += one * stored_faces * frames;
    }
    mips.reverse();
    let format = match how {
        How::Same(format) => format,
        How::Plain(..) => Format::Rgba8,
    };
    let sides = flags & SSBUMP != 0;
    let translucent = flags & ALPHA != 0;
    Ok(Vtf { width, height, format, has_alpha, sides, translucent, frames, faces, mips })
}

/// Four texels by four of the colour part of a BC block; `punch` lets the fourth colour be a hole.
fn color_block(block: &[u8], punch: bool) -> [[u8; 4]; 16] {
    let ends = [u16::from_le_bytes([block[0], block[1]]), u16::from_le_bytes([block[2], block[3]])];
    let [a, b] = ends.map(|v| from_565(v, false).map(u32::from));
    let mix = |x: u32, y: u32, over: u32| {
        let mut out = [255u8; 4];
        for c in 0..3 {
            out[c] = ((a[c] * x + b[c] * y) / over) as u8;
        }
        out
    };
    let colors = if ends[0] > ends[1] || !punch {
        [mix(1, 0, 1), mix(0, 1, 1), mix(2, 1, 3), mix(1, 2, 3)]
    } else {
        [mix(1, 0, 1), mix(0, 1, 1), mix(1, 1, 2), [0; 4]]
    };
    let picks = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    std::array::from_fn(|i| colors[(picks >> (2 * i) & 3) as usize])
}

/// One level of one face as plain RGBA, for the CPU's eyes (tests, the material network).
pub fn to_rgba(format: Format, width: usize, height: usize, data: &[u8]) -> Option<Vec<[u8; 4]>> {
    if data.len() < format.bytes(width, height) {
        return None;
    }
    let mut out = vec![[0u8; 4]; width * height];
    let size = match format {
        Format::Rgba8 => {
            for (to, from) in out.iter_mut().zip(data.chunks_exact(4)) {
                to.copy_from_slice(from);
            }
            return Some(out);
        }
        Format::Rgba16F => return None,
        Format::Bc1 => 8,
        Format::Bc2 | Format::Bc3 => 16,
    };
    let across = width.div_ceil(4);
    for (n, block) in data.chunks_exact(size).take(across * height.div_ceil(4)).enumerate() {
        let mut texels = color_block(&block[size - 8..], format == Format::Bc1);
        match format {
            Format::Bc2 => {
                for (i, texel) in texels.iter_mut().enumerate() {
                    texel[3] = (block[i / 2] >> (4 * (i % 2)) & 15) * 17;
                }
            }
            Format::Bc3 => {
                let (a, b) = (block[0] as u32, block[1] as u32);
                let mut steps = [a as u8, b as u8, 0, 0, 0, 0, 0, 255];
                if a > b {
                    for i in 1..7 {
                        steps[i as usize + 1] = (((7 - i) * a + i * b) / 7) as u8;
                    }
                } else {
                    for i in 1..5 {
                        steps[i as usize + 1] = (((5 - i) * a + i * b) / 5) as u8;
                    }
                }
                let mut picks = [0u8; 8];
                picks[..6].copy_from_slice(&block[2..8]);
                let picks = u64::from_le_bytes(picks);
                for (i, texel) in texels.iter_mut().enumerate() {
                    texel[3] = steps[(picks >> (3 * i) & 7) as usize];
                }
            }
            _ => {}
        }
        for (i, texel) in texels.into_iter().enumerate() {
            let (x, y) = (n % across * 4 + i % 4, n / across * 4 + i / 4);
            if x < width && y < height {
                out[y * width + x] = texel;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bc1_colors_and_hole() {
        // White and black ends in the order that makes the fourth pick a hole; every texel picks it
        let block = [0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
        assert_eq!(to_rgba(Format::Bc1, 4, 4, &block).unwrap()[5], [0, 0, 0, 0]);
        let block = [0xFF, 0xFF, 0, 0, 0, 0, 0, 0];
        assert_eq!(to_rgba(Format::Bc1, 4, 4, &block).unwrap()[0], [255, 255, 255, 255]);
    }

    #[test]
    fn each_frame_of_a_picture_that_moves() {
        // Version 7.2, 1 by 1, plain RGBA, one level, three frames of one texel each
        let mut file = vec![0u8; 80];
        file[..4].copy_from_slice(b"VTF\0");
        file[4..8].copy_from_slice(&7u32.to_le_bytes());
        file[8..12].copy_from_slice(&2u32.to_le_bytes());
        file[12..16].copy_from_slice(&80u32.to_le_bytes());
        file[16..20].copy_from_slice(&[1, 0, 1, 0]);
        file[24..26].copy_from_slice(&3u16.to_le_bytes());
        file[56] = 1;
        file[57..61].copy_from_slice(&u32::MAX.to_le_bytes());
        file[63..65].copy_from_slice(&1u16.to_le_bytes());
        file.extend([10, 0, 0, 255, 20, 0, 0, 255, 30, 0, 0, 255]);
        let red = |frame| read_frame(&file, frame).unwrap().mips[0][0];
        // (past the last, the last)
        assert_eq!([red(0), red(1), red(2), red(7)], [10, 20, 30, 30]);
        assert_eq!(read(&file).unwrap().frames, 3);
    }

    #[test]
    fn rubbish_is_refused() {
        assert!(read(b"VTF\0").is_err());
        assert!(read(&[0xFF; 200]).is_err());
    }
}
