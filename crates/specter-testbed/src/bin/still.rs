//! Draws places of a Garry's Mod map without the game, from the same list of stops the test tour uses:
//! `still <game folder> <map> <stops.json> <out folder> [color|normal|material] [WxH] [frames] [degrees]`
//!
//! Each place is drawn that many times over, from a camera that turns by so much with each frame and ends where the stop
//! is, so that what is put together from many frames can be seen at rest and in motion.

use game_gmod::{files::Files, world};
use specter_render::{Gpu, Options, Renderer, Shot, View};
use std::path::Path;
use std::time::Instant;

struct Stop {
    name: String,
    position: [f32; 3],
    angles: [f32; 3],
}

/// The tour's stops: names, places and angles picked out of its JSON, which is ours and simple.
fn stops(text: &str) -> Vec<Stop> {
    let plain: String = text.chars().map(|c| if ":,[]".contains(c) { ' ' } else { c }).collect();
    let mut words = plain.split_whitespace().map(|word| word.trim_matches(['{', '}', '"']));
    let mut all = Vec::new();
    while let Some(word) = words.next() {
        let mut number = || words.next().and_then(|word| word.parse().ok()).unwrap_or(0.0);
        match word {
            "pos" => {
                if let Some(stop) = all.last_mut() {
                    let stop: &mut Stop = stop;
                    stop.position = [number(), number(), number()];
                }
            }
            "ang" => {
                if let Some(stop) = all.last_mut() {
                    stop.angles = [number(), number(), 0.0];
                }
            }
            _ => {}
        }
        if word == "name" {
            let name = words.next().unwrap_or_default().to_owned();
            all.push(Stop { name, position: [0.0; 3], angles: [0.0; 3] });
        }
    }
    all
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, map, list, out, rest @ ..] = args.as_slice() else {
        let usage =
            "still <game folder> <map> <stops.json> <out folder> [view] [WxH] [frames] [degrees]";
        return Err(usage.into());
    };
    let view = match rest.first().map(String::as_str) {
        Some("normal") => View::Normal,
        Some("material") => View::Material,
        _ => View::Color,
    };
    let size = rest.get(1).and_then(|size| size.split_once('x'));
    let (width, height) = match size {
        Some((width, height)) => (width.parse()?, height.parse()?),
        None => (1366, 768),
    };
    let frames: u32 = rest.get(2).map_or(Ok(1), |text| text.parse())?;
    let degrees: f32 = rest.get(3).map_or(Ok(0.0), |text| text.parse())?;
    std::fs::create_dir_all(out)?;
    let start = Instant::now();
    let mut files = Files::open(Path::new(root))?;
    let (scene, _) = world::build(&mut files, map)?;
    println!("scene read in {:?}", start.elapsed());
    let start = Instant::now();
    let mut renderer = Renderer::new(Gpu::new(specter_testbed::device()?)?, Options::from_env())?;
    let cleaned = renderer.settle();
    println!("card ready in {:?}, Ray Reconstruction: {cleaned}", start.elapsed());
    let start = Instant::now();
    let scene = renderer.store().load(&scene)?;
    renderer.show(Some(scene));
    println!("scene on the card in {:?}", start.elapsed());
    for stop in stops(&std::fs::read_to_string(list)?) {
        let mut picture = Vec::new();
        for left in (0..frames.max(1)).rev() {
            let [down, across, roll] = stop.angles;
            let angles = [down, across - degrees * left as f32, roll];
            let camera = world::camera(stop.position, angles, 90.0, width, height);
            picture = renderer.still(&Shot { camera, width, height, view })?;
            // (the first ones make the images and the network ready)
            if left == frames / 2 && frames > 2 {
                renderer.card_times();
            }
        }
        let (_, parts) = renderer.card_times();
        let all: f32 = parts.iter().map(|(_, time)| time).sum();
        let parts: Vec<_> = parts.iter().map(|(name, time)| format!("{name} {time:.3}")).collect();
        println!("{}: {all:.3} ms on the card: {}", stop.name, parts.join(", "));
        let path = Path::new(out).join(format!("{}.png", stop.name));
        specter_testbed::save_png(&path, width, height, &picture)?;
    }
    Ok(())
}
