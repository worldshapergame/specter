//! Proves the light on scenes whose answer is known, with no game at all:
//! `proof`, or with `SPECTER_LIGHT=truth` for the slow way that every faster one is measured against.
//!
//! - A room whose white walls all shine a little: whatever they give back comes out as exactly 1 in the end.
//! - A lamp over a grey floor: less by the square of the distance.
//! - The same over a floor in a colour, by the eight wavelengths.
//! - Metal floors in a white room, smooth and rough: what is measured of each metal.
//! - Floors with bumps: nothing is lost on them, they lean the way their picture says, and nothing shines through.
//! - A sealed room under the open sky at noon: nothing at all gets in.
//! - Surfaces that lie in one plane: the smallest is seen over the rest, everywhere, and through it the next larger.
//! - Sheets that only add light, two in one plane and one across: all of them are seen, and no ray goes round for ever.
//! - Rooms that shine, mirror and have panes in them: as the slow way shows them.

use specter_core::levels::{GAME_WHITE, Levels};
use specter_core::scene::*;
use specter_core::{gloss, metals, spectral};
use specter_render::{Game, Gpu, Light, Options, Renderer, Shot, View};
use std::sync::Arc;

const WIDTH: u32 = 480;
const HEIGHT: u32 = 270;
const FRAMES: u32 = 600;
/// Half as wide as the room.
const HALF: f32 = 100.0;

/// A colour as a texture holds it, and how much of it shines by itself.
fn material([red, green, blue]: [u8; 3], shines: u8) -> (Texture, Material) {
    let texture = Texture {
        name: "plain".into(),
        width: 1,
        height: 1,
        pixels: Pixels::Rgba8,
        color: true,
        mips: Arc::new(vec![vec![red, green, blue, shines]]),
    };
    let glow = if shines > 0 { Glow::ByAlpha } else { Glow::None };
    let material = Material {
        name: "plain".into(),
        base: Some(0),
        tint: [1.0; 3],
        alpha: 1.0,
        glow,
        ..Material::default()
    };
    (texture, material)
}

/// A room around the origin, seen from within. `sides` of its six, the floor first.
fn room(color: [u8; 3], shines: u8, sides: usize) -> Scene {
    let (texture, material) = material(color, shines);
    let mut mesh = Mesh { name: "room".into(), ..Mesh::default() };
    let faces = [(2, -1.0), (2, 1.0), (0, -1.0), (0, 1.0), (1, -1.0), (1, 1.0)];
    for &(axis, side) in &faces[..sides] {
        let base = mesh.vertices.len() as u32;
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let (mut position, mut normal) = ([0.0; 3], [0.0; 3]);
            position[axis] = side * HALF;
            (position[u], position[v]) = (a * HALF, b * HALF);
            normal[axis] = -side;
            mesh.vertices.push(Vertex { position, normal, uv: [0.5; 2], second: 0.0 });
        }
        let turned: [u32; 6] = if side < 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
        mesh.indices.extend(turned.map(|corner| base + corner));
    }
    mesh.parts = vec![Part { material: 0, first_index: 0, indices: mesh.indices.len() as u32 }];
    Scene {
        units_per_meter: 40.0,
        textures: vec![texture],
        materials: vec![material],
        meshes: vec![mesh],
        instances: vec![Instance { mesh: 0, transform: IN_PLACE, layer: Layer::World }],
        ..Scene::default()
    }
}

/// A room whose floor is made of something, and whose other sides only shine, each in its own light.
fn hall(gloss: Gloss, color: [f32; 3], shine: [[f32; 3]; 5]) -> Scene {
    let mut scene = room([255; 3], 0, 6);
    for vertex in &mut scene.meshes[0].vertices[..4] {
        vertex.uv = [vertex.position[0] / HALF, vertex.position[1] / HALF];
    }
    // (a tint is on the screen's curve)
    let curve = |light: f32| match light <= 0.003_130_8 {
        true => light * 12.92,
        false => 1.055 * light.powf(1.0 / 2.4) - 0.055,
    };
    let plain = Material { base: None, ..scene.materials[0].clone() };
    scene.materials = vec![Material { gloss, tint: color.map(curve), ..plain.clone() }];
    scene.materials.extend(shine.map(|light| Material {
        glow: Glow::Whole,
        tint: light.map(curve),
        ..plain.clone()
    }));
    scene.meshes[0].parts =
        (0..6).map(|side| Part { material: side, first_index: side * 6, indices: 6 }).collect();
    scene
}

/// Gives a floor a picture of which way it leans at each place, from 0 to 1 across and down.
fn bumped(mut scene: Scene, lean: impl Fn(f32, f32) -> [f32; 2]) -> Scene {
    const SIDE: usize = 64;
    let texel = |at: usize| {
        let [x, y] = [at % SIDE, at / SIDE].map(|part| (part as f32 + 0.5) / SIDE as f32);
        let [right, down] = lean(x, y);
        let out = (1.0 - right * right - down * down).max(0.0).sqrt();
        let [r, g, b] = [right, down, out].map(|part| ((part * 0.5 + 0.5) * 255.0).round() as u8);
        [r, g, b, 255]
    };
    let texture = scene.textures.len() as u32;
    scene.textures.push(Texture {
        name: "bumps".into(),
        width: SIDE as u32,
        height: SIDE as u32,
        pixels: Pixels::Rgba8,
        color: false,
        mips: Arc::new(vec![(0..SIDE * SIDE).flat_map(texel).collect()]),
    });
    scene.materials[0].bumps[0] = Some(Bumps { texture, kind: Leans::Down });
    scene
}

/// Hills and valleys, up to this steep.
fn hills(steep: f32) -> impl Fn(f32, f32) -> [f32; 2] {
    use std::f32::consts::TAU;
    move |x, y| [(x * 4.0 * TAU).sin(), (y * 3.0 * TAU).sin()].map(|part| part * steep * 0.7)
}

/// How much of white surroundings a metal of this colour gives back to an eye straight over it.
fn metal_of(color: [f32; 3], rough: f32) -> [f32; 3] {
    let steps = gloss::STEPS;
    let place = rough * (steps - 1) as f32;
    let (row, part) = (place as usize, place.fract());
    let at = |row: usize| gloss::table()[(row.min(steps - 1) + 1) * steps - 1];
    let [by, plus]: [f32; 2] =
        std::array::from_fn(|i| at(row)[i] * (1.0 - part) + at(row + 1)[i] * part);
    spectral::color(
        &metals::metal(color)
            .map(|straight| (straight * by + plus) * (1.0 + straight * (1.0 / (by + plus) - 1.0))),
    )
}

fn lamp(height: f32, strength: f32) -> Lamp {
    Lamp {
        position: [0.0, 0.0, height],
        strength: [strength; 3],
        radius: 0.01,
        holder: 0.0,
        ..Lamp::DARK
    }
}

fn linear(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

/// Half as wide as each of the squares of [`flush`], and their colours; through the last the one before it is seen.
const SQUARES: [(f32, [u8; 3]); 4] =
    [(40.0, [0, 180, 0]), (90.0, [180, 0, 0]), (8.0, [180, 180, 180]), (20.0, [0, 0, 180])];
/// How all of them lean, and where their middle is.
const LEAN: [[f32; 3]; 3] = [[0.8, 0.0, 0.6], [0.36, 0.8, -0.48], [-0.48, 0.6, 0.64]];
const MIDDLE: [f32; 3] = [4000.3, -2900.7, 350.1];

/// Adds a square of its own: half as wide as this, turned in its plane by an angle, and leaning like this around its
/// middle, which is there.
fn square(
    scene: &mut Scene,
    half: f32,
    color: [u8; 3],
    turn: f32,
    (lean, middle): ([[f32; 3]; 3], [f32; 3]),
) {
    let number = scene.meshes.len() as u32;
    let (texture, mut material) = material(color, 255);
    (material.base, material.glow) = (Some(number), Glow::None);
    let (sin, cos) = turn.sin_cos();
    let vertices = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| Vertex {
        // (turned back here, and forth by the instance)
        position: [half * (a * cos + b * sin), half * (b * cos - a * sin), 0.0],
        normal: [0.0, 0.0, 1.0],
        uv: [0.5; 2],
        second: 0.0,
    });
    scene.meshes.push(Mesh {
        name: "square".into(),
        vertices: vertices.to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
        parts: vec![Part { material: number, first_index: 0, indices: 6 }],
    });
    let transform = std::array::from_fn(|i| {
        let [x, y, z] = [lean[0][i], lean[1][i], lean[2][i]];
        [x * cos + y * sin, y * cos - x * sin, z, middle[i]]
    });
    scene.instances.push(Instance { mesh: number, transform, layer: Layer::World });
    scene.textures.push(texture);
    scene.materials.push(material);
}

/// Squares around the same place in the same plane, each a mesh of its own that is turned in it by another angle, so that
/// no two are in exactly the same place in numbers.
fn flush() -> Scene {
    let mut scene = Scene { units_per_meter: 40.0, ..Scene::default() };
    for (number, (half, color)) in SQUARES.into_iter().enumerate() {
        square(&mut scene, half, color, 0.7 * number as f32, (LEAN, MIDDLE));
    }
    (scene.materials[3].blend, scene.materials[3].alpha) = (Blend::Alpha, 0.5);
    scene
}

/// The colour of the floor of [`marked`], what each of its marks lets through, and the colour of what lies between them. (The first two are grey:
/// only then do three numbers for a colour say exactly what they come to together)
const MARKED: [[u8; 3]; 3] = [[180; 3], [230; 3], [60, 120, 180]];

/// A floor with so many marks in one place that only darken it, a hair over it; with something among them that hides half
/// of what is under it, so many lie `over` that.
fn marked(marks: usize, over: Option<usize>) -> Scene {
    let [floor, mark, between] = MARKED;
    let flat = ([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], [0.0, 0.0, 0.1 - HALF]);
    let mut scene = room(floor, 0, 1);
    for number in 0..marks {
        let half = if over.is_some_and(|over| number < over) { 20.0 } else { 40.0 };
        square(&mut scene, half, mark, 0.01 * number as f32, flat);
        scene.materials[number + 1].blend = Blend::Multiply(1.0);
    }
    if over.is_some() {
        square(&mut scene, 30.0, between, 0.0, flat);
        (scene.materials[marks + 1].blend, scene.materials[marks + 1].alpha) = (Blend::Alpha, 0.5);
    }
    scene.lamps = vec![lamp(20.0, 14_400.0 * std::f32::consts::PI)];
    scene
}

/// How far apart the first two of [`sheets`] are, and by which angle the third leans against them.
const APART: f32 = 0.02;
const CROSSES: f32 = 0.2;

/// Three sheets that only add their light, as flames and flashes are drawn: two so close that they count as one plane, the
/// smaller behind, and one that goes through between them. A ray there gets to the second, the third and then the first.
fn sheets() -> Scene {
    let mut scene = Scene { units_per_meter: 40.0, ..Scene::default() };
    let (sin, cos) = CROSSES.sin_cos();
    let [x, y, z] = LEAN;
    let across = [
        x,
        std::array::from_fn(|i| y[i] * cos + z[i] * sin),
        std::array::from_fn(|i| z[i] * cos - y[i] * sin),
    ];
    for (half, color, lean, under) in [
        (20.0, [120, 0, 0], LEAN, APART),
        (40.0, [0, 120, 0], LEAN, 0.0),
        (30.0, [0, 0, 120], across, APART / 2.0),
    ] {
        square(&mut scene, half, color, 0.0, (lean, MIDDLE));
        let (Some(put), Some(material)) = (scene.instances.last_mut(), scene.materials.last_mut())
        else {
            continue;
        };
        for (row, up) in put.transform.iter_mut().zip(z) {
            row[3] -= up * under;
        }
        (material.blend, material.two_sided) = (Blend::Add, true);
    }
    scene
}

/// How much of a picture of [`flush`] is not as it should be, seen from so far over it and to the side.
fn fights(
    renderer: &mut Renderer,
    over: f32,
    aside: f32,
) -> Result<f32, Box<dyn std::error::Error>> {
    let along = |by: [f32; 3]| -> [f32; 3] {
        std::array::from_fn(|i| by[0] * LEAN[0][i] + by[1] * LEAN[1][i] + by[2] * LEAN[2][i])
    };
    let far = (over * over + aside * aside).sqrt();
    let (up, out) = (over / far, aside / far);
    let camera = Camera {
        position: std::array::from_fn(|i| MIDDLE[i] + along([-aside, 0.0, over])[i]),
        forward: along([out, 0.0, -up]),
        right: along([0.0, -1.0, 0.0]),
        up: along([up, 0.0, out]),
        tangent: [16.0 / 9.0 * 40.0 / far, 40.0 / far],
    };
    let shot = Shot { camera, width: WIDTH, height: HEIGHT, view: View::Plain };
    renderer.still(&shot, Game::default())?;
    let pixels = renderer.light()?.1;
    let plain = |number: usize| SQUARES[number].1.map(linear);
    let (mut wrong, mut all) = (0.0, 0.0);
    for (number, pixel) in pixels.iter().enumerate() {
        let x = (number as u32 % WIDTH) as f32 + 0.5;
        let y = (number as u32 / WIDTH) as f32 + 0.5;
        let a = (x / WIDTH as f32 * 2.0 - 1.0) * camera.tangent[0];
        let b = (1.0 - y / HEIGHT as f32 * 2.0) * camera.tangent[1];
        // In the squares' plane: the way there is (out + b up, -a, b out - up)
        let by = over / (up - b * out);
        if by <= 0.0 {
            continue;
        }
        let at = (by * (out + b * up) - aside, -a * by);
        // (what a pixel sees is as large as this, and the one beside it is another matter)
        let edge = 3.0 * by * camera.tangent[0] / WIDTH as f32 / (up - b * out).max(0.02);
        let within = |number: usize| SQUARES[number].0 - at.0.abs().max(at.1.abs());
        if (0..4).any(|number| within(number).abs() < edge) || within(1) < 0.0 {
            continue;
        }
        let right = match () {
            _ if within(2) > 0.0 => plain(2),
            _ if within(3) > 0.0 => {
                let (over, under) = (plain(3), plain(0));
                std::array::from_fn(|i| (over[i] + under[i]) / 2.0)
            }
            _ if within(0) > 0.0 => plain(0),
            _ => plain(1),
        };
        let off = right.iter().zip(pixel).map(|(a, b)| (a - b).abs());
        all += 1.0;
        wrong += f32::from(off.fold(0.0, f32::max) > 0.05);
    }
    Ok(if all > 1000.0 { wrong / all } else { 1.0 })
}

/// What [`sheets`] add up to, seen from close by, where a ray is to get through all of them.
fn added(renderer: &mut Renderer) -> Result<[f32; 3], Box<dyn std::error::Error>> {
    let [x, y, z] = LEAN;
    let camera = Camera {
        position: std::array::from_fn(|i| MIDDLE[i] + z[i] * 2.0),
        forward: z.map(|along| -along),
        right: x,
        up: y,
        tangent: [16.0 / 90.0, 0.1],
    };
    let shot = Shot { camera, width: WIDTH, height: HEIGHT, view: View::Plain };
    renderer.still(&shot, Game::default())?;
    Ok(mean(renderer.light()?.1.iter().map(|all| [all[0], all[1], all[2]])))
}

/// The light in the picture, averaged over many frames, for each pixel: 1 is white.
fn light(
    renderer: &mut Renderer,
    scene: &Scene,
    camera: Camera,
) -> Result<Vec<[f32; 3]>, Box<dyn std::error::Error>> {
    let scene = renderer.store().load(scene)?;
    renderer.show(Some(scene));
    let shot = Shot { camera, width: WIDTH, height: HEIGHT, view: View::Color };
    let mut sum = vec![[0.0f32; 3]; (WIDTH * HEIGHT) as usize];
    let from = FRAMES / 4;
    for frame in 0..FRAMES {
        renderer.still(&shot, Game::default())?;
        if frame >= from {
            for (sum, one) in sum.iter_mut().zip(renderer.light()?.1) {
                let count = (FRAMES - from) as f32 * GAME_WHITE;
                *sum = std::array::from_fn(|i| sum[i] + one[i] / count);
            }
        }
    }
    Ok(sum)
}

fn mean(pixels: impl Iterator<Item = [f32; 3]>) -> [f32; 3] {
    let (mut sum, mut count) = ([0.0f64; 3], 0.0);
    for pixel in pixels {
        sum = std::array::from_fn(|i| sum[i] + f64::from(pixel[i]));
        count += 1.0;
    }
    sum.map(|sum| (sum / count) as f32)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = Options::from_env();
    options.model = None;
    options.levels = Levels::Game;
    let mut renderer = Renderer::new(Gpu::new(specter_testbed::device()?)?, options)?;
    let ahead = Camera {
        position: [-50.0, 10.0, 0.0],
        forward: [1.0, 0.0, 0.0],
        right: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        tangent: [16.0 / 9.0, 1.0],
    };
    let mut wrong = 0;
    let mut say = |what: &str, found: [f32; 3], right: [f32; 3], within: f32| {
        // (by its share, or where there is next to nothing, by what an eye could still tell)
        let off = found.iter().zip(right).map(|(a, b)| (a - b).abs() / b.max(0.05));
        let good = off.fold(0.0, f32::max) <= within;
        wrong += u32::from(!good);
        println!("{} {what}: {found:.4?}, to be {right:.4?}", if good { "ok   " } else { "WRONG" });
    };

    // With white all that comes back is what went in, so nothing is lost but to what shines: a part of 1 over the same
    // (the less shines, the more often all the rest goes round, and with it what the table of surfaces is off by)
    for (shines, within) in [(128, 0.01), (26, 0.02)] {
        let furnace = light(&mut renderer, &room([255; 3], shines, 6), ahead)?;
        let mean = mean(furnace.iter().copied());
        say(&format!("white room, {shines}/255 of it shining"), mean, [1.0; 3], within);
    }
    // Nor does it matter how much of that comes back as from a mirror
    // (with much of it, what that table is off by adds up)
    for (reflects, rough, within) in [
        (0.04, 0.85, 0.01),
        (0.04, 0.02, 0.01),
        (0.5, 0.5, 0.01),
        (0.8, 0.2, 0.02),
        (0.95, 0.02, 0.01),
    ] {
        let mut white = room([255; 3], 128, 6);
        white.materials[0].gloss = Gloss { reflects, rough, ..Gloss::MATT };
        let mean = mean(light(&mut renderer, &white, ahead)?.iter().copied());
        say(&format!("the same, mirroring {reflects}, rough {rough}"), mean, [1.0; 3], within);
    }

    // Looking down from beside the lamp at the spot below it, which is 120 away
    let down = Camera {
        position: [0.0, 0.0, 10.0],
        forward: [0.0, 0.0, -1.0],
        right: [0.0, -1.0, 0.0],
        up: [1.0, 0.0, 0.0],
        tangent: [16.0 / 90.0, 0.1],
    };
    let middle = |pixels: &[[f32; 3]]| {
        let at = |x: u32, y: u32| pixels[(y * WIDTH + x) as usize];
        let spots = (0..20).flat_map(|y| (0..20).map(move |x| (x, y)));
        mean(spots.map(|(x, y)| at(WIDTH / 2 - 10 + x, HEIGHT / 2 - 10 + y)))
    };
    for color in [[128, 128, 128], [200, 60, 30], [20, 90, 200]] {
        let mut floor = room(color, 0, 1);
        floor.lamps = vec![lamp(20.0, 14_400.0 * std::f32::consts::PI)];
        let found = middle(&light(&mut renderer, &floor, down)?);
        say(&format!("floor {color:?} under a lamp"), found, color.map(linear), 0.01);
    }

    // All around is white light, so what comes back is what the floor gives back of it
    let names = ["iron", "copper", "gold", "aluminium", "brass", "chrome"];
    for (name, color) in names.into_iter().zip(metals::MEASURED.each_ref().map(spectral::color)) {
        for rough in [0.02, 0.5] {
            let gloss = Gloss { reflects: 0.04, rough, metal: 1.0 };
            let found = middle(&light(&mut renderer, &hall(gloss, color, [[1.0; 3]; 5]), down)?);
            say(&format!("floor of {name}, rough {rough}"), found, metal_of(color, rough), 0.01);
        }
    }
    for (reflects, rough, within) in [(0.0, 0.5, 0.01), (0.04, 0.85, 0.02), (0.04, 0.02, 0.02)] {
        let gloss = Gloss { reflects, rough, ..Gloss::MATT };
        let white = bumped(hall(gloss, [1.0; 3], [[1.0; 3]; 5]), hills(0.6));
        let found = middle(&light(&mut renderer, &white, down)?);
        say(&format!("white bumps, mirroring {reflects}, rough {rough}"), found, [1.0; 3], within);
    }
    // A smooth floor that leans shows the side it leans to: the ceiling shines in none, the others each in another light
    let mirror = Gloss { reflects: 0.04, rough: 0.02, metal: 1.0 };
    let shine = [[0.0; 3], [0.2, 0.0, 0.0], [0.4, 0.0, 0.0], [0.6, 0.0, 0.0], [0.8, 0.0, 0.0]];
    for (number, lean) in
        [[-0.34, 0.0], [0.34, 0.0], [0.0, -0.34], [0.0, 0.34]].into_iter().enumerate()
    {
        let leaning = bumped(hall(mirror, [0.9; 3], shine), |_, _| lean);
        let found = middle(&light(&mut renderer, &leaning, down)?);
        let right = shine[number + 1][0] * 0.9;
        say(&format!("a mirror leaning {lean:?}"), [found[0]; 3], [right; 3], 0.04);
    }
    for (what, gloss) in [("matt", Gloss::MATT), ("metal", Gloss { rough: 0.4, ..mirror })] {
        let mut floor = bumped(hall(gloss, [0.9; 3], [[0.0; 3]; 5]), hills(0.9));
        floor.meshes[0].parts.truncate(1);
        floor.materials[0].two_sided = true;
        floor.lamps = vec![lamp(-120.0, 14_400.0)];
        let seen = light(&mut renderer, &floor, down)?;
        let lit = seen.iter().filter(|pixel| pixel.iter().any(|value| *value != 0.0)).count();
        let found = [lit as f32; 3];
        say(
            &format!("steep {what} bumps with a lamp behind them, lit: {lit}"),
            found,
            [0.0; 3],
            0.0,
        );
    }

    // What lies on the floor darkens it once, and does not stand in its light as well
    for (marks, over) in [(1, None), (4, None), (12, Some(5)), (300, None)] {
        let start = std::time::Instant::now();
        let found = middle(&light(&mut renderer, &marked(marks, over), down)?);
        let [floor, mark, between] = MARKED.map(|color| color.map(linear));
        let right = std::array::from_fn(|i| {
            let lets = |marks: usize| mark[i].powi(marks as i32);
            match over {
                Some(over) => lets(over) * 0.5 * (between[i] + lets(marks - over) * floor[i]),
                None => lets(marks) * floor[i],
            }
        });
        let among = if over.is_some() { " and something among them" } else { "" };
        say(&format!("{marks} marks on a floor{among}"), found, right, 0.02);
        println!("      {:.2} ms each", start.elapsed().as_secs_f32() * 1000.0 / FRAMES as f32);
    }

    let mut sealed = room([255; 3], 0, 6);
    sealed.sun =
        Some(Sun { towards: [0.1, 0.2, 0.97], strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    sealed.sky = Some([1.0; 3]);
    let dark = light(&mut renderer, &sealed, ahead)?;
    let lit = dark.iter().filter(|pixel| pixel.iter().any(|value| *value != 0.0)).count();
    say(&format!("sealed room, pixels not black: {lit}"), [lit as f32; 3], [0.0; 3], 0.0);

    let squares = renderer.store().load(&flush())?;
    renderer.show(Some(squares));
    for (over, aside) in [(150.0, 0.0), (60.0, 200.0), (12.0, 250.0), (3000.0, 2000.0)] {
        let wrong = fights(&mut renderer, over, aside)?;
        let what = format!("surfaces in one plane, from {over} over them and {aside} aside");
        say(&what, [wrong; 3], [0.0; 3], 0.0);
    }
    let across = renderer.store().load(&sheets())?;
    renderer.show(Some(across));
    let found = added(&mut renderer)?;
    // (where the third is between the two, the smaller is met again behind it: a strip as narrow as they are close)
    let strip = APART / CROSSES.tan() / 0.4;
    let right = [1.0 + strip, 1.0, 1.0].map(|times| times * linear(120));
    say("sheets that cross where two lie in one plane", found, right, 0.02);

    // Whatever mirrors, beside the slow way
    let mut slow = Renderer::new(
        Gpu::new(specter_testbed::device()?)?,
        Options { light: Light::Truth, ..options },
    )?;
    // (of light that comes over another surface, only for what is straight from a lamp is it known which way it goes on)
    for (what, reflects, rough, within) in [
        ("dull room", 0.04, 0.85, 0.02),
        ("satin room", 0.3, 0.4, 0.02),
        ("polished room", 0.04, 0.1, 0.02),
        ("room of mirrors", 0.9, 0.02, 0.02),
    ] {
        let mut scene = room([90, 140, 200], 0, 6);
        scene.materials[0].gloss = Gloss { reflects, rough, ..Gloss::MATT };
        scene.lamps = vec![Lamp { radius: 4.0, ..lamp(40.0, 14_400.0) }];
        let found = light(&mut renderer, &scene, ahead)?;
        let right = light(&mut slow, &scene, ahead)?;
        say(what, mean(found.iter().copied()), mean(right.iter().copied()), within);
        // (the worst of 16 by 9 parts of the picture)
        let part = |pixels: &[[f32; 3]], x: u32, y: u32| {
            let (wide, high) = (WIDTH / 16, HEIGHT / 9);
            let spots =
                (0..high).flat_map(|b| (0..wide).map(move |a| (x * wide + a, y * high + b)));
            mean(spots.map(|(x, y)| pixels[(y * WIDTH + x) as usize]))[1]
        };
        let parts = (0..9).flat_map(|y| (0..16).map(move |x| (x, y)));
        let off = parts.map(|(x, y)| part(&found, x, y) / part(&right, x, y).max(1e-3) - 1.0);
        let worst = off.max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0);
        println!("      its worst part is {:+.1}% off", worst * 100.0);
    }

    // Of very many lamps just one shines here, the last: every patch has to find it, and soon
    let mut many = room([128; 3], 0, 1);
    many.lamps = vec![lamp(-500.0, 14_400.0); 1999];
    many.lamps.push(lamp(40.0, 14_400.0));
    let scene = renderer.store().load(&many)?;
    renderer.show(Some(scene));
    let high = Camera { position: [0.0, 0.0, 60.0], ..down };
    let shot = Shot { camera: high, width: WIDTH, height: HEIGHT, view: View::Color };
    for _ in 0..30 {
        renderer.still(&shot, Game::default())?;
    }
    let all = renderer.light()?.1;
    let unlit = all.iter().filter(|pixel| pixel[1] <= 0.0).count() as f32 / all.len() as f32;
    say("one lamp of 2000, what is dark under it", [unlit; 3], [0.0; 3], 0.01);

    // A lamp goes out, in a room that gives back most of its light: how much is left so many pictures later
    let mut room = room([230; 3], 0, 6);
    room.lamps = vec![Lamp { style: 1, ..lamp(20.0, 14_400.0) }];
    let scene = renderer.store().load(&room)?;
    renderer.show(Some(scene));
    let shot = Shot { camera: ahead, width: WIDTH, height: HEIGHT, view: View::Color };
    let mut seen = Vec::new();
    for frame in 0..600 {
        let flickers = [1.0, if frame < 500 { 1.0 } else { 0.0 }];
        renderer.still(&shot, Game { flickers: &flickers, ..Game::default() })?;
        seen.push(mean(renderer.light()?.1.iter().map(|all| [all[0], all[1], all[2]]))[1]);
    }
    let left = [499, 500, 501, 502, 504, 508, 516, 532, 564, 599].map(|at| seen[at] / seen[490]);
    println!(
        "a lamp goes out, what is left after 0, 1, 2, 3, 5, 9, 17, 33, 65 and 100 pictures: {left:.4?}"
    );
    if wrong > 0 { Err(format!("{wrong} of them are wrong").into()) } else { Ok(()) }
}
