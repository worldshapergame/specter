//! Reads a map and everything it uses, and says what was found: `inspect <game folder> <map>`.

use game_gmod::files::Files;
use game_gmod::{bsp, mdl, vmt, vtf};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, name] = args.as_slice() else { panic!("inspect <game folder> <map>") };
    let start = Instant::now();
    let mut files = Files::open(Path::new(root)).expect("the game's archives");
    let map = files.read(&format!("maps/{name}.bsp")).expect("the map");
    let mut map = bsp::read(&map).expect("the map's parts");
    println!("read in {:?}", start.elapsed());
    let own = std::mem::take(&mut map.files);
    println!("{} files of its own", own.len());
    files.set_map(own);
    let count = |parts: &[bsp::Part]| -> usize { parts.iter().map(|p| p.indices.len() / 3).sum() };
    println!("world {} triangles in {} parts", count(&map.world), map.world.len());
    println!("openings to the sky {} triangles", count(&map.openings));
    println!("sky room {:?}: {} triangles", map.sky_room, count(&map.sky_parts));
    let brushes: usize = map.brushes.iter().map(|b| count(b)).sum();
    println!("{} brush models, {brushes} triangles", map.brushes.len() - 1);
    let mut kinds = BTreeMap::new();
    for lamp in &map.lamps {
        *kinds.entry(format!("{:?}", lamp.kind)).or_insert(0) += 1;
    }
    println!("lamps {kinds:?}");
    let bright = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    for lamp in &map.lamps {
        if matches!(lamp.kind, bsp::LampKind::Sun | bsp::LampKind::Sky) {
            println!("  {:?} {:?} towards {:?}", lamp.kind, lamp.color, lamp.direction);
        }
    }
    let of_lamp =
        |lamp: &bsp::Lamp| (lamp.strength > 0.0).then(|| bright(lamp.color) * lamp.strength);
    let mut strengths: Vec<f32> = map.lamps.iter().filter_map(of_lamp).collect();
    strengths.sort_by(f32::total_cmp);
    if let Some(last) = strengths.len().checked_sub(1) {
        let at = |part: f32| strengths[(last as f32 * part) as usize] / 1e4;
        let parts = [0.0, 0.1, 0.5, 0.9, 1.0].map(at);
        println!("  as bright 100 units away, from the least to the most: {parts:.3?}");
    }

    let mut materials: BTreeSet<String> = BTreeSet::new();
    for part in map.world.iter().chain(&map.sky_parts).chain(map.brushes.iter().flatten()) {
        materials.insert(map.materials[part.material].clone());
    }
    let models: BTreeSet<&str> = map.props.iter().map(|p| p.model.as_str()).collect();
    let (mut triangles, mut broken) = (0, 0);
    for path in &models {
        match mdl::read(&files, path) {
            Ok(model) => {
                triangles += model.meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>();
                materials.extend(model.skins.into_iter().flatten());
            }
            Err(error) => {
                broken += 1;
                println!("  {error}");
            }
        }
    }
    println!(
        "{} props of {} models, {triangles} triangles, {broken} unread, {} in the sky room",
        map.props.len(),
        models.len(),
        map.props.iter().filter(|p| p.in_sky).count()
    );

    let (mut shaders, mut blends) = (BTreeMap::new(), BTreeMap::new());
    let mut textures = BTreeSet::new();
    for name in &materials {
        match vmt::read(&files, name) {
            Some(read) => {
                textures.extend(
                    [read.base, read.base2, read.normal, read.normal2].into_iter().flatten(),
                );
                *shaders.entry(read.shader).or_insert(0) += 1;
                *blends.entry(format!("{:?}", read.blend)).or_insert(0) += 1;
                if let Some(tint) = read.mirrored {
                    println!(
                        "  {name} mirrors up to {tint}, by {:?}, {:?}",
                        read.mirrored_by, read.blend
                    );
                }
            }
            None => println!("  no material {name}"),
        }
    }
    println!("{} materials {shaders:?} {blends:?}", materials.len());
    let (mut formats, mut bytes) = (BTreeMap::new(), 0);
    for name in &textures {
        match files.read(&format!("materials/{name}.vtf")).map(|file| vtf::read(&file)) {
            Some(Ok(read)) => {
                *formats.entry(format!("{:?}", read.format)).or_insert(0) += 1;
                bytes += read.mips.iter().map(Vec::len).sum::<usize>();
            }
            Some(Err(error)) => println!("  {name}: {error}"),
            None => println!("  no texture {name}"),
        }
    }
    println!("{} textures {formats:?}, {} MB", textures.len(), bytes >> 20);
    println!("all in {:?}", start.elapsed());
}
