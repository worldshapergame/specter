//! Proves the light on scenes whose answer is known, with no game at all:
//! `proof`, or with `SPECTER_LIGHT=truth` for the slow way that every faster one is measured against.
//!
//! - A room whose white walls all shine a little: whatever they give back comes out as exactly 1 in the end.
//! - A lamp over a grey floor: less by the square of the distance.
//! - The same over a floor in a colour, by the eight wavelengths.
//! - A sealed room under the open sky at noon: nothing at all gets in.
//! - Rooms that shine, mirror and have panes in them: as the slow way shows them.

use specter_core::levels::{GAME_WHITE, Levels};
use specter_core::scene::*;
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
        white.materials[0].gloss = Gloss { reflects, rough, polish: None };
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

    let mut sealed = room([255; 3], 0, 6);
    sealed.sun =
        Some(Sun { towards: [0.1, 0.2, 0.97], strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    sealed.sky = Some([1.0; 3]);
    let dark = light(&mut renderer, &sealed, ahead)?;
    let lit = dark.iter().filter(|pixel| pixel.iter().any(|value| *value != 0.0)).count();
    say(&format!("sealed room, pixels not black: {lit}"), [lit as f32; 3], [0.0; 3], 0.0);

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
        scene.materials[0].gloss = Gloss { reflects, rough, polish: None };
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
