//! Proves the light on scenes whose answer is known, with no game at all:
//! `proof`, or with `SPECTER_LIGHT=truth` for the slow way that every faster one is measured against.
//!
//! - A room whose white walls all shine a little: whatever they give back comes out as exactly 1 in the end.
//! - A lamp over a grey floor: less by the square of the distance.
//! - The same over a floor in a colour, by the eight wavelengths.
//! - A sealed room under the open sky at noon: nothing at all gets in.

use specter_core::scene::*;
use specter_render::{Game, Gpu, Options, Renderer, Shot, View};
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

fn lamp(height: f32, strength: f32) -> Lamp {
    Lamp {
        position: [0.0, 0.0, height],
        strength: [strength; 3],
        radius: 0.01,
        holder: 0.0,
        style: 0,
        beam: Beam::AllRound,
        far: false,
    }
}

fn linear(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

/// The light in the picture, averaged over many frames, for each pixel.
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
                *sum = std::array::from_fn(|i| sum[i] + one[i] / (FRAMES - from) as f32);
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

    let mut sealed = room([255; 3], 0, 6);
    sealed.sun =
        Some(Sun { towards: [0.1, 0.2, 0.97], strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    sealed.sky = Some([1.0; 3]);
    let dark = light(&mut renderer, &sealed, ahead)?;
    let lit = dark.iter().filter(|pixel| pixel.iter().any(|value| *value != 0.0)).count();
    say(&format!("sealed room, pixels not black: {lit}"), [lit as f32; 3], [0.0; 3], 0.0);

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
