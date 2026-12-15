//! What each brush model of a map is made of: `brushes <game folder> <map>`.

use game_gmod::{bsp, files::Files, vmt};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, name] = args.as_slice() else { panic!("brushes <game folder> <map>") };
    let mut files = Files::open(Path::new(root)).expect("the game's archives");
    let map = files.read(&format!("maps/{name}.bsp")).expect("the map");
    let mut map = bsp::read(&map).expect("the map's parts");
    files.set_map(std::mem::take(&mut map.files));
    for (number, parts) in map.brushes.iter().enumerate().skip(1) {
        for part in parts {
            let name = &map.materials[part.material];
            let bounds = |axis: usize| {
                let all = part.vertices.iter().map(|v| v.position[axis]);
                (all.clone().fold(f32::MAX, f32::min), all.fold(f32::MIN, f32::max))
            };
            println!("*{number} {name} {:?} {:?} {:?}", bounds(0), bounds(1), bounds(2));
            println!("    {:?}", vmt::read(&files, name));
        }
    }
}
