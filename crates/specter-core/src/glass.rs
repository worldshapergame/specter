//! What is glass among the things that can be seen through: it lets light through evenly, without holes. Leaves, rails and
//! nets have holes; what is painted on glass or holds it lets nothing through. What a thing is called says nothing here.

use crate::scene::{Pixels, Texture};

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
}
