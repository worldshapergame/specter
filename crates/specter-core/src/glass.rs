//! What is glass among the things that can be seen through: it lets light through evenly, without holes. Leaves, rails and
//! nets have holes; what is painted on glass or holds it lets nothing through. What a thing is called says nothing here.

use crate::scene::{Pixels, Texture};

/// A dielectric declaration shared by game adapters, paint tools and captured geometry.
/// Integer ten-thousandths retain the difference between adjacent optical glasses.
/// Tint is *linear transmittance* at depth, independent of surface coverage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crystal {
    pub ior: u16,
    pub dispersion: f32,
    pub saturation: f32,
    pub tint: [f32; 3],
    pub depth: f32,
    pub roughness: f32,
}

impl Default for Crystal {
    fn default() -> Self {
        Self {
            ior: 15168,
            dispersion: 1.0,
            saturation: 1.0,
            tint: [0.96, 0.99, 0.97],
            depth: 400.0,
            roughness: 0.02,
        }
    }
}

impl Crystal {
    pub fn checked(self) -> Option<Self> {
        ((10000..=30000).contains(&self.ior)
            && (0.0..=4.0).contains(&self.dispersion)
            && (0.0..=1.0).contains(&self.saturation)
            && (1.0..=2000.0).contains(&self.depth)
            && (0.0..=1.0).contains(&self.roughness)
            && self.tint.iter().all(|v| (0.0..=1.0).contains(v)))
            .then_some(self)
    }

    pub fn index(self) -> f32 { f32::from(self.ior) * 0.0001 }

    /// Keep the strongest channel fixed as the other wavelengths are filtered.
    /// A zero channel is a selective filter, never a coverage or opacity flag.
    pub fn transmission(self) -> [f32; 3] {
        let peak = self.tint.into_iter().fold(0.0, f32::max);
        if peak == 0.0 { return [1.0; 3] }
        self.tint.map(|v| (peak + (v - peak) * self.saturation).max(0.0001))
    }

    pub fn gloss(self) -> crate::scene::Gloss {
        let n = self.index();
        crate::scene::Gloss {
            reflects: ((n - 1.0) / (n + 1.0)).powi(2),
            rough: self.roughness,
            metal: 0.0,
        }
    }
}

/// With less alpha than this there is nothing, and with more than that nothing shows through.
const NOTHING: u8 = 8;
const ALL: u8 = 230;

/// Every place's alpha in the largest level of a texture, if it has any.
fn alphas(texture: &Texture) -> Option<Vec<u8>> {
    let level = texture.mips.first()?;
    let places = |block: &[u8]| -> [u8; 16] {
        let bits = block[2..8].iter().rev().fold(0u64, |bits, byte| bits << 8 | u64::from(*byte));
        let [a, b] = [0, 1].map(|i| u32::from(block[i]));
        std::array::from_fn(|i| match (bits >> (3 * i) & 7) as u32 {
            0 => a as u8,
            1 => b as u8,
            by if a > b => (((8 - by) * a + (by - 1) * b) / 7) as u8,
            6 => 0,
            7 => 255,
            by => (((6 - by) * a + (by - 1) * b) / 5) as u8,
        })
    };
    Some(match texture.pixels {
        Pixels::Bc3 => level.as_chunks::<16>().0.iter().flat_map(|block| places(block)).collect(),
        Pixels::Bc2 => {
            let blocks = level.as_chunks::<16>().0.iter();
            blocks
                .flat_map(|it| &it[..8])
                .flat_map(|two| [two & 15, two >> 4])
                .map(|it| it * 17)
                .collect()
        }
        Pixels::Rgba8 => level.as_chunks::<4>().0.iter().map(|it| it[3]).collect(),
        Pixels::Bc1 | Pixels::Rgba16F => return None,
    })
}

/// Whether something is glass that shows what is behind it by as much as this texture's alpha lacks, or, with `alpha`
/// less than 1, by more. `None` is something without a texture.
pub fn is(texture: Option<&Texture>, alpha: f32) -> bool {
    let shown = |of: u8| (f32::from(of) * alpha.clamp(0.0, 1.0)) as u8;
    let even = |of: u8| (NOTHING..ALL).contains(&shown(of));
    let Some(alphas) = texture.and_then(alphas).filter(|alphas| !alphas.is_empty()) else {
        return even(255);
    };
    let count = |is: &dyn Fn(u8) -> bool| alphas.iter().filter(|of| is(**of)).count() as f32;
    let (through, holes) = (count(&even), count(&|of| shown(of) < NOTHING));
    through >= 0.3 * alphas.len() as f32 && through >= 3.0 * holes
}

/// What a clear thing shows of itself where it shows the same all over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AllOver {
    /// The mean of its texture's colours, on the curve they are kept on; white without a texture.
    pub color: [f32; 3],
    /// How much of what is behind it hides, on the whole.
    pub alpha: f32,
}

/// Of glass (as [`is`] tells it) that shows what is behind it by as much as this texture's alpha lacks, and with `alpha`
/// less than 1 by more: what it shows of itself, where at most a twentieth of it lets nothing through. Frames, paint and
/// labels let nothing through, and are no part of the glass. `None` too where its colours cannot be read.
pub fn all_over(texture: Option<&Texture>, alpha: f32) -> Option<AllOver> {
    let alpha = alpha.clamp(0.0, 1.0);
    if !is(texture, alpha) {
        return None;
    }
    let alphas = texture.and_then(alphas).filter(|alphas| !alphas.is_empty());
    let alphas = alphas.unwrap_or_else(|| vec![255]);
    let shown = |of: u8| f32::from(of) / 255.0 * alpha;
    let none_through = alphas.iter().filter(|of| shown(**of) * 255.0 >= f32::from(ALL)).count();
    if none_through as f32 > 0.05 * alphas.len() as f32 {
        return None;
    }
    let hides = alphas.iter().map(|of| shown(*of)).sum::<f32>() / alphas.len() as f32;
    let color = match texture {
        Some(texture) => mean_color(texture)?,
        None => [1.0; 3],
    };
    Some(AllOver { color, alpha: hides })
}

/// The mean of a texture's colours as they are kept, in its smallest level. Not of colours kept as halves of numbers.
pub fn mean_color(texture: &Texture) -> Option<[f32; 3]> {
    let at = texture.mips.len().checked_sub(1)?;
    let level = &texture.mips[at];
    let width = (texture.width >> at).max(1) as usize;
    let height = (texture.height >> at).max(1) as usize;
    let (mut sum, mut count) = ([0.0f64; 3], 0usize);
    let mut add = |color: [f32; 3]| {
        for (sum, part) in sum.iter_mut().zip(color) {
            *sum += f64::from(part);
        }
        count += 1;
    };
    match texture.pixels {
        Pixels::Rgba8 => {
            for texel in level.as_chunks::<4>().0.iter().take(width * height) {
                add([0, 1, 2].map(|i| f32::from(texel[i]) / 255.0));
            }
        }
        Pixels::Bc1 | Pixels::Bc2 | Pixels::Bc3 => {
            let size = if texture.pixels == Pixels::Bc1 { 8 } else { 16 };
            let across = width.div_ceil(4);
            for (number, block) in level.chunks_exact(size).enumerate() {
                let colors = &block[size - 8..];
                let ends = [0, 2].map(|i| u16::from_le_bytes([colors[i], colors[i + 1]]));
                let [a, b] = ends.map(|end| {
                    let part = |at: u16, bits: u16| f32::from(end >> at & bits) / f32::from(bits);
                    [part(11, 31), part(5, 63), part(0, 31)]
                });
                // (four colours, but in Direct3D's first kind where the second end is the larger: three and a hole)
                let four = size == 16 || ends[0] > ends[1];
                let between =
                    |by: f32| -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * by) };
                let palette = if four {
                    [a, b, between(1.0 / 3.0), between(2.0 / 3.0)]
                } else {
                    [a, b, between(0.5), a]
                };
                let bits = u32::from_le_bytes([colors[4], colors[5], colors[6], colors[7]]);
                for place in 0..16 {
                    let (x, y) = (number % across * 4 + place % 4, number / across * 4 + place / 4);
                    let which = (bits >> (2 * place) & 3) as usize;
                    if x < width && y < height && (four || which != 3) {
                        add(palette[which]);
                    }
                }
            }
        }
        Pixels::Rgba16F => return None,
    }
    (count > 0).then(|| sum.map(|sum| (sum / count as f64) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn texture(pixels: Pixels, level: Vec<u8>) -> Texture {
        let mips = Arc::new(vec![level]);
        Texture { name: String::new(), width: 4, height: 4, pixels, color: true, mips }
    }

    /// So many places with each alpha.
    fn with(parts: &[(u8, usize)]) -> Texture {
        let level = parts.iter().flat_map(|(alpha, count)| [[9, 9, 9, *alpha]].repeat(*count));
        texture(Pixels::Rgba8, level.flatten().collect())
    }

    #[test]
    fn panes_are_glass_and_leaves_are_not() {
        assert!(is(Some(&with(&[(90, 16)])), 1.0));
        // A pane in its frame, and with a bullet hole
        assert!(is(Some(&with(&[(90, 10), (255, 6)])), 1.0));
        assert!(is(Some(&with(&[(90, 12), (0, 2), (255, 2)])), 1.0));
        // Leaves with soft edges, a rail, and what nothing shows through
        assert!(!is(Some(&with(&[(0, 9), (120, 3), (255, 4)])), 1.0));
        assert!(!is(Some(&with(&[(0, 8), (255, 8)])), 1.0));
        assert!(!is(Some(&with(&[(255, 16)])), 1.0));
        // All of it as weak as the material says
        assert!(is(Some(&with(&[(255, 16)])), 0.5) && is(None, 0.5) && !is(None, 1.0));
    }

    #[test]
    fn alpha_in_blocks() {
        let mut block = vec![200, 60, 0, 0, 0, 0, 0, 0];
        block.extend([0; 8]);
        let read = |block: &[u8]| alphas(&texture(Pixels::Bc3, block.to_vec())).expect("alpha");
        assert_eq!(read(&block), [200; 16]);
        // The second place is the second value, the third the sixth of those between, the fourth the last of them
        block[2..4].copy_from_slice(&(1u16 << 3 | 2 << 6 | 7 << 9).to_le_bytes());
        assert_eq!(read(&block)[..4], [200, 60, 180, 80]);
        // With the smaller one first, the last two are nothing and all
        (block[0], block[1]) = (60, 200);
        assert_eq!(read(&block)[..4], [60, 200, 88, 255]);
        let half = [[0x8f; 8], [0; 8]].concat();
        assert_eq!(alphas(&texture(Pixels::Bc2, half)).expect("alpha")[..2], [255, 136]);
    }

    #[test]
    fn glass_all_over_and_glass_in_a_frame() {
        // Even, faint and blue-grey: what is behind hides by a third
        let pane = all_over(Some(&with(&[(85, 16)])), 1.0).expect("all over");
        assert!((pane.alpha - 1.0 / 3.0).abs() < 1e-6);
        assert_eq!(pane.color, [9.0 / 255.0; 3]);
        // As weak again as the material says; and without a texture, white
        assert!(
            (all_over(Some(&with(&[(170, 16)])), 0.5).expect("weaker").alpha - 1.0 / 3.0).abs()
                < 1e-6
        );
        assert_eq!(all_over(None, 0.25), Some(AllOver { color: [1.0; 3], alpha: 0.25 }));
        // A pane in its frame is glass, but not all over; nor is what is not glass at all
        assert_eq!(all_over(Some(&with(&[(90, 10), (255, 6)])), 1.0), None);
        assert_eq!(all_over(Some(&with(&[(255, 16)])), 1.0), None);
        assert_eq!(all_over(None, 1.0), None);
    }

    #[test]
    fn mean_colours_in_blocks() {
        // Pure red and pure blue at the ends, all places at the first third between: two thirds red, one third blue
        let red: u16 = 31 << 11;
        let blue: u16 = 31;
        let colors = [red.to_le_bytes(), blue.to_le_bytes()].concat();
        let block = [colors.clone(), vec![0b1010_1010; 4]].concat();
        let color = mean_color(&texture(Pixels::Bc1, block.clone())).expect("colours");
        assert!(
            (color[0] - 2.0 / 3.0).abs() < 1e-6
                && color[1] == 0.0
                && (color[2] - 1.0 / 3.0).abs() < 1e-6
        );
        // The same after alpha of its own
        let color =
            mean_color(&texture(Pixels::Bc3, [vec![255; 8], block].concat())).expect("colours");
        assert!((color[0] - 2.0 / 3.0).abs() < 1e-6);
        // With the larger end second, three colours and a hole: holes are no colour
        let three = [blue.to_le_bytes(), red.to_le_bytes()].concat();
        let block = [three, vec![0b0000_0011, 0, 0, 0]].concat();
        let color = mean_color(&texture(Pixels::Bc1, block)).expect("colours");
        assert_eq!(color, [0.0, 0.0, 1.0]);
        // Only the places that the smallest level has
        let small = Texture {
            width: 1,
            height: 1,
            ..texture(Pixels::Bc1, [colors, vec![0b10, 0xff, 0xff, 0xff]].concat())
        };
        let color = mean_color(&small).expect("colours");
        assert!((color[0] - 2.0 / 3.0).abs() < 1e-6);
    }
}
