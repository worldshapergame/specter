//! Has the network look at pictures, as it does in a game: `guess <net.bin> <folder>`.
//!
//! For each `<name>.rgba` in the folder (width, height, the clues as 32-bit numbers or none, then four bytes for each
//! pixel) it writes `<name>.each`, `.kinds`, `.whole` and `.verdict`: what tools/matter/net.py answers, and what follows
//! from that, as 32-bit numbers. tools/matter/same.py compares the two. With `judged` behind the folder it writes only
//! the last.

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

fn main() -> Any<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [net, folder, only @ ..] = &args[..] else {
        return Err("guess <net.bin> <folder> [judged]".into());
    };
    let renderer = Renderer::new(Gpu::new(specter_testbed::device()?)?, Options::from_env())?;
    let store = renderer.store();
    let net = store.net(&std::fs::read(net)?)?;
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
