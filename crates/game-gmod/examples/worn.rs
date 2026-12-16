//! Writes down how every model of the game and its add-ons wears its materials, for weighing evidence about what they
//! are: `worn <game folder> <out file>`. A line for each material: how many models wear it, how large they are, how
//! much of them bends, how round and how boxy they are, and how fine the picture lies on them.

use game_gmod::files::Files;
use game_gmod::mdl;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

/// Sums over what shows a material, each weighed by its area, but every model counts the same.
#[derive(Default)]
struct Worn {
    models: f64,
    size: f64,
    bends: f64,
    bones: f64,
    round: f64,
    boxy: f64,
    repeat: f64,
    share: f64,
}

fn loose(folder: &Path, root: &Path, found: &mut Vec<String>) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = file.path();
        if path.is_dir() {
            loose(&path, root, found);
        } else if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("mdl")) {
            let name = path.strip_prefix(root).expect("a file in the folder");
            found.push(name.to_string_lossy().to_lowercase().replace('\\', "/"));
        }
    }
}

/// The share of a model's vertices that hang on more than one bone.
fn bends(file: &[u8]) -> f64 {
    let word = |at: usize| {
        file.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let (Some(count), Some(first)) = (word(16), word(56)) else { return 0.0 };
    let hung = (0..count).filter(|i| file.get(first + i * 48 + 15).is_some_and(|bones| *bones > 1));
    hung.count() as f64 / count.max(1) as f64
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, out] = args.as_slice() else { panic!("worn <game folder> <out file>") };
    let root = Path::new(root);
    let files = Files::open(root).expect("the game's archives");
    let mut names: Vec<String> =
        files.archived().filter(|name| name.ends_with(".mdl")).map(str::to_owned).collect();
    for folder in std::fs::read_dir(root.join("garrysmod/addons")).into_iter().flatten().flatten() {
        loose(&folder.path().join("models"), &folder.path(), &mut names);
    }
    names.sort();
    names.dedup();
    let mut all: BTreeMap<String, Worn> = BTreeMap::new();
    let (mut read, mut left) = (0, 0);
    for name in &names {
        let Ok(model) = mdl::read(&files, name) else {
            left += 1;
            continue;
        };
        read += 1;
        let stem = name.strip_suffix(".mdl").unwrap_or(name);
        let hung = files.read(&format!("{stem}.vvd")).map_or(0.0, |file| bends(&file));
        let bones = files
            .read(name)
            .and_then(|file| Some(u32::from_le_bytes(file.get(156..160)?.try_into().ok()?)))
            .unwrap_or(0) as f64;
        let points = || model.meshes.iter().flat_map(|mesh| &mesh.vertices).map(|v| v.position);
        let across: f32 = (0..3)
            .map(|i| {
                let low = points().map(|p| p[i]).fold(f32::MAX, f32::min);
                let high = points().map(|p| p[i]).fold(f32::MIN, f32::max);
                (high - low).max(0.0).powi(2)
            })
            .sum::<f32>()
            .sqrt();
        // For each place in a row of skins: area, round, boxy, repeats
        let mut sums: BTreeMap<usize, [f64; 4]> = BTreeMap::new();
        for mesh in &model.meshes {
            let sum = sums.entry(mesh.material).or_default();
            for corner in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[corner[i] as usize]);
                let side =
                    |to: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| to[i] - a.position[i]) };
                let (p, q) = (side(b.position), side(c.position));
                let over = [
                    p[1] * q[2] - p[2] * q[1],
                    p[2] * q[0] - p[0] * q[2],
                    p[0] * q[1] - p[1] * q[0],
                ];
                let twice = over.iter().map(|v| v * v).sum::<f32>().sqrt() as f64;
                if !twice.is_finite() || twice <= 0.0 {
                    continue;
                }
                let middle: [f32; 3] =
                    std::array::from_fn(|i| a.normal[i] + b.normal[i] + c.normal[i]);
                let long = middle.iter().map(|v| v * v).sum::<f32>().sqrt() as f64 / 3.0;
                let boxy = over.iter().any(|v| v.abs() as f64 > 0.985 * twice);
                let (u, v) = (
                    [b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]],
                    [c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]],
                );
                sum[0] += twice / 2.0;
                sum[1] += twice / 2.0 * (1.0 - long.min(1.0));
                sum[2] += if boxy { twice / 2.0 } else { 0.0 };
                sum[3] += (u[0] * v[1] - u[1] * v[0]).abs() as f64 / 2.0;
            }
        }
        let whole: f64 = sums.values().map(|sum| sum[0]).sum();
        for skin in &model.skins {
            for (place, sum) in &sums {
                let Some(material) = skin.get(*place).filter(|_| sum[0] > 0.0) else { continue };
                let worn = all.entry(material.trim_start_matches('/').to_owned()).or_default();
                worn.models += 1.0;
                worn.size += (across.max(0.1) as f64).log2();
                worn.bends += hung;
                worn.bones += bones.max(1.0).log2();
                worn.round += sum[1] / sum[0];
                worn.boxy += sum[2] / sum[0];
                worn.repeat += (sum[0] / sum[3].max(1e-9)).sqrt().clamp(0.1, 1e5).log2();
                worn.share += sum[0] / whole;
            }
        }
    }
    let mut lines = String::new();
    for (name, w) in &all {
        let of = |sum: f64| sum / w.models;
        let _ = writeln!(
            lines,
            "{name}\tworn={}\tsize={:.2}\tbends={:.3}\tbones={:.2}\tround={:.4}\tboxy={:.3}\tlies={:.2}\tpart={:.3}",
            w.models,
            of(w.size),
            of(w.bends),
            of(w.bones),
            of(w.round),
            of(w.boxy),
            of(w.repeat),
            of(w.share)
        );
    }
    std::fs::write(out, lines).expect("the list");
    println!("{read} models read, {left} not, {} materials worn", all.len());
}
