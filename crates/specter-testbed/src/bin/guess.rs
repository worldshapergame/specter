//! Has the network look at pictures, as it does in a game: `guess <net.bin> <folder> [judged, or span.bin [dat.bin]]`.
//!
//! For each `<name>.rgba` in the folder (width, height, the clues as 32-bit numbers or none, then four bytes for each
//! pixel) it writes `<name>.each`, `.kinds`, `.whole` and `.verdict`: what tools/matter/net.py answers, and what follows
//! from that, as 32-bit numbers. tools/matter/same.py compares the two. With `judged` behind the folder it writes only
//! the last; with the file of what draws textures finer, only `<name>.dds`: that texture, with heights for an alpha; and
//! with DAT's behind it, as DAT draws it.

use specter_core::clues::{ALL, CLUES, Clues};
use specter_core::scene::{Pixels, Texture};
use specter_render::{Gpu, Options, Renderer};
use std::sync::Arc;
use std::time::Instant;

type Any<T> = Result<T, Box<dyn std::error::Error>>;

/// The levels of a picture down to a single pixel, each made of the one before.
fn levels(size: [usize; 2], first: Vec<u8>) -> Vec<Vec<u8>> {
    let ([mut width, mut height], mut all) = (size, vec![first]);
    while width.max(height) > 1 {
        let last = &all[all.len() - 1];
        let (across, down) = ((width / 2).max(1), (height / 2).max(1));
        let mut next = Vec::with_capacity(across * down * 4);
        for y in 0..down {
            for x in 0..across {
                for channel in 0..4 {
                    let corners = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(right, below)| {
                        let (x, y) =
                            ((2 * x + right).min(width - 1), (2 * y + below).min(height - 1));
                        u32::from(last[(y * width + x) * 4 + channel])
                    });
                    next.push((corners.iter().sum::<u32>() + 2).div_euclid(4) as u8);
                }
            }
        }
        all.push(next);
        (width, height) = (across, down);
    }
    all
}

/// A file with a texture of BC3 blocks that others can open.
fn dds([width, height]: [u32; 2], blocks: &[u8]) -> Vec<u8> {
    let count = width.max(height).ilog2() + 1;
    let mut head = [0u32; 32];
    head[0] = u32::from_le_bytes(*b"DDS ");
    // How large the rest of the head is, what it says, and the texture's own size
    (head[1], head[2], head[3], head[4]) = (124, 0x000a_1007, height, width);
    (head[5], head[7]) = (width.div_ceil(4) * height.div_ceil(4) * 16, count);
    (head[19], head[20], head[21]) = (32, 4, u32::from_le_bytes(*b"DXT5"));
    head[27] = 0x0040_1008;
    head.into_iter().flat_map(u32::to_le_bytes).chain(blocks.iter().copied()).collect()
}

fn main() -> Any<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [net, folder, only @ ..] = &args[..] else {
        return Err("guess <net.bin> <folder> [judged, or span.bin [dat.bin]]".into());
    };
    let renderer = Renderer::new(Gpu::new(specter_testbed::device()?)?, Options::from_env())?;
    let store = renderer.store();
    let finer = only.first().filter(|only| *only != "judged").map(std::fs::read).transpose()?;
    let finest = only.get(1).map(std::fs::read).transpose()?;
    let both = [finer.as_deref().unwrap_or_default(), finest.as_deref().unwrap_or_default()];
    let net = store.net(&std::fs::read(net)?, both)?;
    let (mut spent, mut count) = (0.0, 0);
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "rgba") {
            continue;
        }
        let data = std::fs::read(&path)?;
        let (head, pixels) = data.split_at(8 + 4 * CLUES);
        let (size, told) = head.split_at(8);
        let [width, height] = [0, 1].map(|i| u32::from_le_bytes(size.as_chunks().0[i]));
        let mut clues = Clues::default();
        for (clue, value) in ALL.into_iter().zip(told.as_chunks().0) {
            clues.set(clue, f32::from_le_bytes(*value));
        }
        let texture = Texture {
            name: path.display().to_string(),
            width,
            height,
            pixels: Pixels::Rgba8,
            color: false,
            mips: Arc::new(levels([width as usize, height as usize], pixels.to_vec())),
        };
        let start = Instant::now();
        if finer.is_some() {
            let (fine, blocks) = store.draw(&net, &texture, true, finest.is_some())?;
            spent += start.elapsed().as_secs_f64();
            count += 1;
            std::fs::write(path.with_extension("dds"), dds(fine.drawn(), &blocks))?;
            continue;
        }
        let answers = store.judge(&net, &texture, clues)?;
        spent += start.elapsed().as_secs_f64();
        count += 1;
        let parts = [
            ("each", answers.each),
            ("kinds", answers.kinds),
            ("whole", answers.whole),
            ("verdict", answers.verdict),
        ];
        for (name, numbers) in parts.into_iter().skip(if only.is_empty() { 0 } else { 3 }) {
            let bytes: Vec<u8> = numbers.iter().flat_map(|number| number.to_le_bytes()).collect();
            std::fs::write(path.with_extension(name), bytes)?;
        }
    }
    println!("{count} pictures, {:.1} ms each", spent * 1000.0 / f64::from(count.max(1)));
    store.free_net(net);
    Ok(())
}
