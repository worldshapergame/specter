//! Draws places of a Garry's Mod map without the game, from the same list of stops the test tour uses:
//! `still <game folder> <map> <stops.json> <out folder> [color|plain|normal|material] [WxH] [frames] [degrees]`
//!
//! Each place is drawn that many times over, from a camera that turns by so much with each frame and ends where the stop
//! is, so that what is put together from many frames can be seen at rest and in motion.
//!
//! With `SPECTER_SUM=1` the light of all frames but the first quarter is also averaged, and written beside the picture as
//! `<name>.light`: width and height, then three numbers for each pixel. tools/testbed/same_light.py compares such files.
//!
//! With `SPECTER_POLISH=<rough> <metal>` every solid surface is like that, for finding out what mirrors cost at most.
//!
//! With `SPECTER_FILM=<count>` the last so many frames of each place are written too, as `<name>_<number>.png`, for
//! finding out what flickers when nothing moves.

use game_gmod::{files::Files, world};
use specter_core::scene::Gloss;
use specter_core::spectral::brightness;
use specter_render::{Game, Gpu, Options, Renderer, Shot, View};
use std::path::Path;
use std::time::Instant;

struct Stop {
    name: String,
    position: [f32; 3],
    angles: [f32; 3],
}

/// The tour's stops: names, places and angles picked out of its JSON, which is ours and simple. A stop's place and angles
/// are said before all else that has such.
fn stops(text: &str) -> Vec<Stop> {
    let text = text.split_once("\"stops\"").map_or(text, |(_, stops)| stops);
    let plain: String = text.chars().map(|c| if ":,[]".contains(c) { ' ' } else { c }).collect();
    let mut words = plain.split_whitespace().map(|word| word.trim_matches(['{', '}', '"']));
    let mut all: Vec<Stop> = Vec::new();
    let (mut placed, mut turned) = (false, false);
    while let Some(word) = words.next() {
        let mut number = || words.next().and_then(|word| word.parse().ok()).unwrap_or(0.0);
        match word {
            "pos" => {
                if let Some(stop) = all.last_mut().filter(|_| !std::mem::replace(&mut placed, true))
                {
                    stop.position = [number(), number(), number()];
                }
            }
            "ang" => {
                if let Some(stop) = all.last_mut().filter(|_| !std::mem::replace(&mut turned, true))
                {
                    stop.angles = [number(), number(), 0.0];
                }
            }
            _ => {}
        }
        if word == "name" {
            let name = words.next().unwrap_or_default().to_owned();
            all.push(Stop { name, position: [0.0; 3], angles: [0.0; 3] });
            (placed, turned) = (false, false);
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
        Some("plain") => View::Plain,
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
    let (mut scene, _) = world::build(&mut files, map)?;
    if let Ok(polish) = std::env::var("SPECTER_POLISH") {
        let (rough, metal) = polish.split_once(' ').unwrap_or((&polish, "0"));
        let gloss = Gloss { rough: rough.parse()?, metal: metal.parse()?, ..Gloss::solid(0.0) };
        for material in scene
            .materials
            .iter_mut()
            .filter(|one| one.gloss.reflects > 0.0 && one.medium.is_none())
        {
            (material.gloss, material.polish) = (gloss, [None; 2]);
        }
    }
    println!("scene read in {:?}", start.elapsed());
    let start = Instant::now();
    let mut renderer = Renderer::new(Gpu::new(specter_testbed::device()?)?, Options::from_env())?;
    let cleaned = renderer.settle();
    println!("card ready in {:?}, Ray Reconstruction: {cleaned}", start.elapsed());
    let start = Instant::now();
    let mut scene = renderer.store().load(&scene)?;
    let found = renderer.store().recall(&mut scene)?;
    renderer.store().think(&mut scene, || true)?;
    renderer.show(Some(scene));
    println!("scene on the card in {:?}, {found} textures seen before", start.elapsed());
    let sum = std::env::var_os("SPECTER_SUM").is_some();
    let film: u32 =
        std::env::var("SPECTER_FILM").ok().and_then(|count| count.parse().ok()).unwrap_or(0);
    for stop in stops(&std::fs::read_to_string(list)?) {
        let mut picture = Vec::new();
        let (mut wide, mut added, mut light, mut squares) = (0, 0.0, Vec::new(), Vec::new());
        for left in (0..frames.max(1)).rev() {
            let [down, across, roll] = stop.angles;
            let angles = [down, across - degrees * left as f32, roll];
            let camera = world::camera(stop.position, angles, 90.0, width, height);
            picture = renderer.still(&Shot { camera, width, height, view }, Game::default())?;
            if left < film {
                let path = Path::new(out).join(format!("{}_{:02}.png", stop.name, film - left));
                specter_testbed::save_png(&path, width, height, &picture)?;
            }
            // (the first ones make the images and the network ready)
            if left == frames / 2 && frames > 2 {
                renderer.card_times();
            }
            if sum && frames - left > frames / 4 {
                let (width, one) = renderer.light()?;
                (wide, added) = (width, added + 1.0);
                light.resize(one.len(), [0.0; 3]);
                squares.resize(one.len(), 0.0);
                for ((all, square), one) in light.iter_mut().zip(&mut squares).zip(one) {
                    *all = std::array::from_fn(|i| all[i] + one[i]);
                    *square += brightness([one[0], one[1], one[2]]).powi(2);
                }
            }
        }
        let (_, parts) = renderer.card_times();
        let all: f32 = parts.iter().map(|(_, time)| time).sum();
        let parts: Vec<_> = parts.iter().map(|(name, time)| format!("{name} {time:.3}")).collect();
        println!("{}: {all:.3} ms on the card: {}", stop.name, parts.join(", "));
        let path = Path::new(out).join(format!("{}.png", stop.name));
        specter_testbed::save_png(&path, width, height, &picture)?;
        if sum {
            // How far a pixel of one picture is off, on average, beside how bright it is
            let off = light.iter().zip(&squares).map(|(all, square)| {
                let mean = brightness(all.map(|all| all / added));
                (square / added - mean * mean).max(0.0).sqrt() / mean.max(1e-4)
            });
            println!("    noise {:.3}", off.sum::<f32>() / light.len().max(1) as f32);
            let size = [wide, light.len() as u32 / wide.max(1)];
            let mut file = size.map(u32::to_le_bytes).as_flattened().to_vec();
            let numbers = light.as_flattened().iter().map(|value| value / added);
            file.extend(numbers.flat_map(f32::to_le_bytes));
            std::fs::write(path.with_extension("light"), file)?;
        }
    }
    Ok(())
}
