//! Writes down what can be known about every lit material of the game, its maps and its add-ons, for the recogniser of
//! materials to be scored on: `matter <game folder> <out folder>`. `materials.txt` gets a line for each, `textures`
//! what they show, each once, under a number made from its content. All of it stays on this computer.

use game_gmod::files::Files;
use game_gmod::keyvalues::Value;
use game_gmod::{bsp, mdl, vmt, vtf};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Where and how a material is used in the maps.
#[derive(Default, Clone)]
struct Use {
    maps: BTreeSet<String>,
    /// Square units shown, all maps together, and the same in texture repeats.
    area: f64,
    repeats: f64,
    /// Of the area, what faces up, and what faces down.
    up: f64,
    down: f64,
    /// Of the area, what models show.
    models: f64,
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn add(seen: &mut Use, vertices: &[bsp::Vertex], indices: &[u32], scale: f64, model: bool) {
    for corner in indices.chunks_exact(3) {
        let [a, b, c] = [0, 1, 2].map(|i| vertices[corner[i] as usize]);
        let side = |to: bsp::Vertex| -> [f32; 3] {
            std::array::from_fn(|i| to.position[i] - a.position[i])
        };
        let across = cross(side(b), side(c));
        let size = across.iter().map(|v| v * v).sum::<f32>().sqrt() as f64 / 2.0 * scale * scale;
        let (u, v) =
            ([b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]], [c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]]);
        if !size.is_finite() || size <= 0.0 {
            continue;
        }
        seen.area += size;
        seen.repeats += (u[0] * v[1] - u[1] * v[0]).abs() as f64 / 2.0;
        if model {
            seen.models += size;
        } else if a.normal[2] > 0.7 {
            seen.up += size;
        } else if a.normal[2] < -0.7 {
            seen.down += size;
        }
    }
}

/// A number made from a texture's content.
fn number(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ *byte as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The first level as a DDS file.
fn dds(texture: &vtf::Vtf) -> Option<Vec<u8>> {
    let (flags, name, bits) = match texture.format {
        vtf::Format::Bc1 => (4, *b"DXT1", 0),
        vtf::Format::Bc2 => (4, *b"DXT3", 0),
        vtf::Format::Bc3 => (4, *b"DXT5", 0),
        vtf::Format::Rgba8 => (0x41, [0; 4], 32),
        vtf::Format::Rgba16F => return None,
    };
    let mut head = [0u32; 32];
    head[0] = u32::from_le_bytes(*b"DDS ");
    head[1] = 124;
    head[2] = 0x1007;
    head[3] = texture.height as u32;
    head[4] = texture.width as u32;
    head[19] = 32;
    head[20] = flags;
    head[21] = u32::from_le_bytes(name);
    if bits > 0 {
        head[22..27].copy_from_slice(&[bits, 0xFF, 0xFF00, 0xFF_0000, 0xFF00_0000]);
    }
    head[27] = 0x1000;
    let size = texture.format.bytes(texture.width, texture.height);
    let mut out: Vec<u8> = head.iter().flat_map(|word| word.to_le_bytes()).collect();
    out.extend_from_slice(texture.mips.first()?.get(..size)?);
    Some(out)
}

fn loose(folder: &Path, root: &Path, found: &mut Vec<String>) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = file.path();
        if path.is_dir() {
            loose(&path, root, found);
        } else if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("vmt")) {
            let name = path.strip_prefix(root).expect("a file in the folder");
            found.push(name.to_string_lossy().to_lowercase().replace('\\', "/"));
        }
    }
}

fn short(name: &str) -> String {
    let name = name.to_ascii_lowercase().replace('\\', "/");
    let name = name.strip_suffix(".vmt").unwrap_or(&name);
    name.strip_prefix("materials/").unwrap_or(name).trim_start_matches('/').to_owned()
}

struct Out {
    folder: PathBuf,
    lines: String,
    textures: HashMap<String, Option<(u64, usize, usize)>>,
    written: BTreeSet<u64>,
}

impl Out {
    fn texture(&mut self, files: &Files, from: &str, name: &str) -> Option<(u64, usize, usize)> {
        let key = format!("{from}|{name}");
        if let Some(known) = self.textures.get(&key) {
            return *known;
        }
        let path = format!("materials/{}.vtf", name.strip_suffix(".vtf").unwrap_or(name));
        let read = files.read(&path).and_then(|file| vtf::read(&file).ok());
        let known = read.filter(|read| read.faces == 1).and_then(|read| {
            let file = dds(&read)?;
            let hash = number(&file);
            if self.written.insert(hash) {
                let path = self.folder.join(format!("textures/{hash:016x}.dds"));
                std::fs::write(path, &file).expect("the texture");
            }
            Some((hash, read.width, read.height))
        });
        self.textures.insert(key, known);
        known
    }

    /// `own`: the map whose own file it is, else nothing.
    fn material(&mut self, files: &Files, from: &str, own: &str, name: &str, seen: &Use) {
        let Some((shader, pairs)) = vmt::written(files, name) else { return };
        if shader.starts_with("unlit") || shader == "sky" {
            return;
        }
        let Some(read) = vmt::read(files, name) else { return };
        let mut line = format!("from={from}\tname={name}\tshader={shader}");
        for (key, texture) in [
            ("base", &read.base),
            ("base2", &read.base2),
            ("normal", &read.normal),
            ("normal2", &read.normal2),
        ] {
            let Some(texture) = texture else { continue };
            if let Some((hash, width, height)) = self.texture(files, own, texture) {
                let _ = write!(line, "\t{key}={hash:016x}:{width}x{height}:{texture}");
            }
        }
        for (key, value) in &pairs {
            if let Value::Text(text) = value {
                let _ = write!(line, "\t{key}={}", text.replace(['\t', '\n', '\r'], " "));
            }
        }
        if !seen.maps.is_empty() {
            let maps: Vec<&str> = seen.maps.iter().map(String::as_str).collect();
            let _ = write!(
                line,
                "\tmaps={}\tarea={:.0}\trepeat={:.1}\tup={:.3}\tdown={:.3}\tmodels={:.3}",
                maps.join(","),
                seen.area,
                (seen.area / seen.repeats.max(1e-6)).sqrt(),
                seen.up / seen.area.max(1e-6),
                seen.down / seen.area.max(1e-6),
                seen.models / seen.area.max(1e-6)
            );
        }
        self.lines.push_str(&line);
        self.lines.push('\n');
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, folder] = args.as_slice() else { panic!("matter <game folder> <out folder>") };
    let (root, folder) = (Path::new(root), PathBuf::from(folder));
    std::fs::create_dir_all(folder.join("textures")).expect("the out folder");
    let mut files = Files::open(root).expect("the game's archives");
    let mut out =
        Out { folder, lines: String::new(), textures: HashMap::new(), written: BTreeSet::new() };

    let addons = root.join("garrysmod/addons");
    let mut maps = Vec::new();
    let added = std::fs::read_dir(&addons).into_iter().flatten().flatten().map(|f| f.path());
    let added: Vec<PathBuf> = added.filter(|path| path.is_dir()).collect();
    for folder in added.iter().cloned().chain([root.join("garrysmod")]) {
        for file in std::fs::read_dir(folder.join("maps")).into_iter().flatten().flatten() {
            if file.path().extension().is_some_and(|end| end == "bsp") {
                maps.push(file.path());
            }
        }
    }

    // What each map shows, and what it brings itself
    let mut shared: BTreeMap<String, Use> = BTreeMap::new();
    let mut models: HashMap<String, Option<mdl::Model>> = HashMap::new();
    for path in &maps {
        let title = path.file_stem().expect("a map's name").to_string_lossy().to_lowercase();
        let Ok(mut map) = bsp::read(&std::fs::read(path).expect("a map")) else {
            println!("{title} cannot be read");
            continue;
        };
        let own = std::mem::take(&mut map.files);
        let brought: BTreeSet<String> =
            own.keys().filter(|name| name.ends_with(".vmt")).map(|name| short(name)).collect();
        files.set_map(own);
        let mut uses: BTreeMap<String, Use> = BTreeMap::new();
        for part in map.world.iter().chain(&map.sky_parts).chain(map.brushes.iter().flatten()) {
            let seen = uses.entry(short(&map.materials[part.material])).or_default();
            add(seen, &part.vertices, &part.indices, 1.0, false);
        }
        for prop in &map.props {
            let key = format!("{}|{}", if brought.is_empty() { "" } else { &title }, prop.model);
            let model = models.entry(key).or_insert_with(|| mdl::read(&files, &prop.model).ok());
            let Some(model) = model else { continue };
            let Some(skin) = model.skins.get(prop.skin).or(model.skins.first()) else { continue };
            for mesh in &model.meshes {
                if let Some(name) = skin.get(mesh.material) {
                    let seen = uses.entry(short(name)).or_default();
                    add(seen, &mesh.vertices, &mesh.indices, prop.scale as f64, true);
                }
            }
        }
        let count = uses.len();
        for (name, mut seen) in uses {
            seen.maps.insert(title.clone());
            if brought.contains(&name) {
                out.material(&files, "map", &title, &name, &seen);
                continue;
            }
            let all = shared.entry(name).or_default();
            all.maps.extend(seen.maps);
            all.area += seen.area;
            all.repeats += seen.repeats;
            all.up += seen.up;
            all.down += seen.down;
            all.models += seen.models;
        }
        println!("{title}: {count} materials");
    }
    files.set_map(HashMap::new());

    let mut names: BTreeMap<String, &str> = BTreeMap::new();
    for name in files.archived().filter(|name| name.ends_with(".vmt")) {
        names.insert(short(name), "game");
    }
    for folder in &added {
        let mut found = Vec::new();
        loose(&folder.join("materials"), folder, &mut found);
        for name in found {
            names.insert(short(&name), "addon");
        }
    }
    for (name, from) in &names {
        let seen = shared.get(name).cloned().unwrap_or_default();
        out.material(&files, from, "", name, &seen);
    }
    std::fs::write(out.folder.join("materials.txt"), &out.lines).expect("the list");
    println!("{} materials, {} textures", out.lines.lines().count(), out.written.len());
}
