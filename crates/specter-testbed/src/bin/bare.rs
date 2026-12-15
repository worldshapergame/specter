//! Lists the surfaces of Garry's Mod maps that Specter has no picture for, and why: `bare <game folder> <map>...`

use game_gmod::{files::Files, vmt, vtf, world};
use std::collections::HashMap;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, maps @ ..] = args.as_slice() else {
        return Err("bare <game folder> <map>...".into());
    };
    for map in maps {
        let mut files = Files::open(Path::new(root))?;
        let scene = match world::build(&mut files, map) {
            Ok((scene, _)) => scene,
            Err(error) => {
                println!("{map}: {error}");
                continue;
            }
        };
        // How many triangles each material has, over all that stands in the map
        let mut triangles: HashMap<u32, u32> = HashMap::new();
        for instance in &scene.instances {
            for part in &scene.meshes[instance.mesh as usize].parts {
                *triangles.entry(part.material).or_default() += part.indices / 3;
            }
        }
        let all: u32 = triangles.values().sum();
        let mut bare: Vec<_> = scene.materials.iter().zip(0u32..).collect();
        bare.retain(|(material, number)| {
            let seen = !material.opening && material.medium.is_none();
            material.base.is_none() && seen && triangles.contains_key(number)
        });
        bare.sort_by_key(|(_, number)| std::cmp::Reverse(triangles[number]));
        let part: u32 = bare.iter().map(|(_, number)| triangles[number]).sum();
        println!(
            "{map}: {} of {} materials without a picture, {part} of {all} triangles",
            bare.len(),
            scene.materials.len()
        );
        for (material, number) in bare {
            let name = &material.name;
            let why = match vmt::read(&files, name) {
                None => "no such material".to_owned(),
                Some(vmt) => match &vmt.base {
                    None => format!("{} names no picture", vmt.shader),
                    Some(base) => {
                        let base = base.strip_suffix(".vtf").unwrap_or(base);
                        match files.read(&format!("materials/{base}.vtf")) {
                            None => format!("{}: no picture {base}", vmt.shader),
                            Some(file) => match vtf::read(&file) {
                                Ok(read) => format!("{base} has {} faces", read.faces),
                                Err(error) => format!("{base}: {error}"),
                            },
                        }
                    }
                },
            };
            println!("  {:6} {name}: {why}", triangles[&number]);
        }
    }
    Ok(())
}
