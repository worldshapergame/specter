//! Draws places of a Garry's Mod map without the game, from the same list of stops the test tour uses:
//! `still <game folder> <map> <stops.json> <out folder> [color|normal|material] [WxH]`

use game_gmod::{files::Files, world};
use specter_render::{Gpu, Renderer, Shot, View};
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
        return Err("still <game folder> <map> <stops.json> <out folder> [view] [WxH]".into());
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
    std::fs::create_dir_all(out)?;
    let start = Instant::now();
    let mut files = Files::open(Path::new(root))?;
    let (scene, _) = world::build(&mut files, map)?;
    println!("scene read in {:?}", start.elapsed());
    let start = Instant::now();
    let mut renderer = Renderer::new(Gpu::new(specter_testbed::device()?)?)?;
    println!("card ready in {:?}", start.elapsed());
    let start = Instant::now();
    let scene = renderer.store().load(&scene)?;
    renderer.show(Some(scene));
    println!("scene on the card in {:?}", start.elapsed());
    for stop in stops(&std::fs::read_to_string(list)?) {
        let camera = world::camera(stop.position, stop.angles, 90.0, width, height);
        let start = Instant::now();
        let picture = renderer.still(&Shot { camera, width, height, view })?;
        let (all, card) = (start.elapsed(), renderer.card_time());
        println!("{}: {all:?}, on the card {card:.2} ms", stop.name);
        let path = Path::new(out).join(format!("{}.png", stop.name));
        specter_testbed::save_png(&path, width, height, &picture)?;
    }
    Ok(())
}
