//! Proves the light on scenes whose answer is known, with no game at all:
//! `proof`, or with `SPECTER_LIGHT=truth` for the slow way that every faster one is measured against.
//!
//! - A room whose white walls all shine a little: whatever they give back comes out as exactly 1 in the end.
//! - A lamp over a grey floor: less by the square of the distance.
//! - The same over a floor in a colour, by the eight wavelengths.
//! - Metal floors in a white room, smooth and rough: what is measured of each metal.
//! - Floors with bumps: nothing is lost on them, they lean the way their picture says, and nothing shines through.
//! - A sealed room under the open sky at noon: nothing at all gets in, and the screen is given code 0 everywhere.
//! - The 24 colours of the ColorChecker, as measured, in daylight: what the screen gives of them looks as they do (the
//!   finished picture's codes, through the screen's curve, beside CIELAB of the measured spectra); its greys stay grey
//!   in every pixel.
//! - Surfaces that lie in one plane: the smallest is seen over the rest, everywhere, and through it the next larger.
//! - Sheets that only add light, two in one plane and one across: all of them are seen, and no ray goes round for ever.
//! - What has depth only as a picture of heights: as the same built of triangles (`proof depth` for that alone;
//!   `SPECTER_PICTURES=folder` keeps the pictures).
//! - Rooms that shine, mirror and have panes in them: as the slow way shows them.
//! - A clear pane in the white room: all comes back or through but what window glass takes on the way.
//! - Water: white water in the white room, from above and from under it, as the slow way shows it; pure water over a
//!   white light takes red sooner than blue, as measured; and from under its surface the sky is seen only within a cone,
//!   beyond which the surface gives back all (Snell's window), as exact Fresnel and the measured index say. An eye under
//!   water that sees no surface of it knows from the first frame that it is in water. Deep water over black, under white
//!   light all round: what its surface gives back, and what its depths do of what gets in (two streams of light, by what
//!   water's particles were measured to send back). A room whose lamp shines on its pool only, so that all else in it is
//!   lit by what comes back out of the pool, drained and filled: its colours as the slow way shows them.
//! - The sun through calm water onto a floor under it: what exact Fresnel lets in, bent to water's index, and what the
//!   water takes over the longer way down, the fast way and the slow; where nothing bends the sun's light, the paths
//!   sent from it change nothing, to the bit. A mirror and calm water on the floor throw the sun onto a wall: all of
//!   it and exact Fresnel's share, the mirror's in a patch with sharp edges; a polished floor as the slow way finds.
//! - Glass that closes round a solid, clear and grey, looked down through over a white light: what its faces give back and
//!   let through by exact Fresnel, and what it takes on the way, as its gloss and colour say.
//! - What the screen shows (`proof tone` alone): a sealed room is black on it however used to the dark the eye gets;
//!   greys rise from none, and stay within the screen; white walls in lamplight of each colour look white, as far as an
//!   eye used to that light gets there; a red room by moonlight is darker, greyer and bluer than by day.
//! - Colours that part, the slow way: looked through aslant, glass that closes round a box shows the same to the bit with
//!   its colours parting as with none, since faces that lie the same way part none. A 60 degree prism of window glass
//!   shows a line of white light beyond it where each wavelength's own index bends it, and as much light of it.
//! - What the eye and a camera's lens do (`proof sight` for that alone): the eye's spread keeps all the light it spreads
//!   but what leaves the picture, a sealed room stays black to an eye, and a lens blurs a point out of focus over the
//!   circle the thin lens says.

use specter_core::levels::{GAME_WHITE, Levels};
use specter_core::scene::*;
use specter_core::{appearance, gloss, metals, optics, sight, spectral};
use specter_render::screen::{self, Tables, Viewing};
use specter_render::{Game, Gpu, Light, Options, Renderer, Shot, View, Viewer};
use std::f64::consts::PI;
use std::sync::Arc;

const WIDTH: u32 = 480;
const HEIGHT: u32 = 270;
const FRAMES: u32 = 600;
/// So many frames for what the eye sees of light that goes round a room many times before it gets there. What patches
/// remember of the light that comes over others settles slowly there: where of what comes over them a share `a` is what
/// others remember, what they are off by on the whole gets less by about 1 - (1 - a) / 512 a frame, once they count 512
/// frames (shaders/learn.slang's STEADY). Measured in the white room 26/255 of it shining (a about 0.86): a first frame
/// off by up to 2.5% either way, still 1.5% at frame 600, 0.9% at 2400. Here that is under 1%. (The slow way needs none
/// of that: it remembers nothing)
const SETTLED: u32 = 8 * FRAMES;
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
    let [by, plus, less]: [f32; 3] =
        std::array::from_fn(|i| at(row)[i] * (1.0 - part) + at(row + 1)[i] * part);
    let (straight, drop) = (metals::metal(color), metals::drop(color));
    spectral::color(&std::array::from_fn(|band| {
        let once = straight[band] * (by - drop[band] * less) + plus;
        once * (1.0 + straight[band] * (1.0 / (by + plus) - 1.0))
    }))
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
        ..Mesh::default()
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
    light_over(renderer, scene, camera, FRAMES)
}

/// The same over so many frames, from the first after the scene is loaded.
fn light_over(
    renderer: &mut Renderer,
    scene: &Scene,
    camera: Camera,
    frames: u32,
) -> Result<Vec<[f32; 3]>, Box<dyn std::error::Error>> {
    let scene = renderer.store().load(scene)?;
    renderer.show(Some(scene));
    let shot = Shot { camera, width: WIDTH, height: HEIGHT, view: View::Color };
    let mut sum = vec![[0.0f32; 3]; (WIDTH * HEIGHT) as usize];
    let from = frames / 4;
    for frame in 0..frames {
        renderer.still(&shot, Game::default())?;
        if frame >= from {
            for (sum, one) in sum.iter_mut().zip(renderer.light()?.1) {
                let count = (frames - from) as f32 * GAME_WHITE;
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

/// How many places the heights of [`slab`] have along each side of what repeats, and how many times it does.
const PLACES: usize = 128;
const TIMES: usize = 2;
/// How long a side of what repeats is, how deep it goes, and how high its top is.
const REPEATS: f32 = 50.0;
const DEEP: f32 = 1.6;
/// How many triangles stand for a place.
const FINE: usize = 3;
const TOP: f32 = -90.0;

/// A level sheet as wide as `half` both ways at `height`, facing up or down, of a material of its own and maybe a texture.
fn sheet(scene: &mut Scene, height: f32, half: f32, up: bool, made: (Option<Texture>, Material)) {
    sheet_over(scene, height, [half; 2], up, made);
}

/// The same, as wide as `half` says along each way.
fn sheet_over(
    scene: &mut Scene,
    height: f32,
    [across, along]: [f32; 2],
    up: bool,
    (texture, mut material): (Option<Texture>, Material),
) {
    if let Some(texture) = texture {
        material.base = Some(scene.textures.len() as u32);
        scene.textures.push(texture);
    }
    let number = scene.meshes.len() as u32;
    let normal = [0.0, 0.0, if up { 1.0 } else { -1.0 }];
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let vertices = corners.map(|(a, b)| Vertex {
        position: [a * across, b * along, height],
        normal,
        uv: [0.5; 2],
        second: 0.0,
    });
    let indices = if up { vec![0, 1, 2, 0, 2, 3] } else { vec![0, 2, 1, 0, 3, 2] };
    let material_number = scene.materials.len() as u32;
    scene.meshes.push(Mesh {
        name: "sheet".into(),
        vertices: vertices.to_vec(),
        indices,
        parts: vec![Part { material: material_number, first_index: 0, indices: 6 }],
        ..Mesh::default()
    });
    scene.instances.push(Instance { mesh: number, transform: IN_PLACE, layer: Layer::World });
    scene.materials.push(material);
}

/// Water with its surface at `height`, as wide as `half` both ways: seen from above, and from under it. What is seen where
/// nothing gets through any more, and how deep half of daylight gets (pure water where that is far).
fn water(scene: &mut Scene, height: f32, half: f32, color: [f32; 3], deep: f32) {
    water_over(scene, height, [half; 2], color, deep);
}

/// The same, as wide as `half` says along each way.
fn water_over(scene: &mut Scene, height: f32, half: [f32; 2], color: [f32; 3], deep: f32) {
    for leaving in [false, true] {
        let material = Material {
            name: "water".into(),
            medium: Some(Medium { color, half: deep, leaving }),
            gloss: if leaving { Gloss::MATT } else { Gloss::WATER },
            ..Material::default()
        };
        sheet_over(scene, height, half, !leaving, (None, material));
    }
}

/// Faces of one colour, added to a scene as a mesh of their own: each its four corners going round, and the way it faces.
fn faces(scene: &mut Scene, all: &[([[f32; 3]; 4], [f32; 3])], color: [u8; 3]) {
    let (texture, material) = material(color, 0);
    faces_of(scene, all, (texture, material));
}

/// The same, of that texture and material.
fn faces_of(
    scene: &mut Scene,
    all: &[([[f32; 3]; 4], [f32; 3])],
    (texture, mut material): (Texture, Material),
) {
    let number = scene.meshes.len() as u32;
    material.base = Some(scene.textures.len() as u32);
    let mut mesh = Mesh { name: "faces".into(), ..Mesh::default() };
    for &(corners, normal) in all {
        let base = mesh.vertices.len() as u32;
        for position in corners {
            mesh.vertices.push(Vertex { position, normal, uv: [0.5; 2], second: 0.0 });
        }
        // (seen from where it faces, its corners go round the other way from the clock)
        let [a, b, c] = [corners[0], corners[1], corners[2]];
        let (u, v) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
        let across =
            [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let turned: [u32; 6] =
            if dot(across, normal) > 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
        mesh.indices.extend(turned.map(|corner| base + corner));
    }
    let material_number = scene.materials.len() as u32;
    let indices = mesh.indices.len() as u32;
    mesh.parts = vec![Part { material: material_number, first_index: 0, indices }];
    scene.meshes.push(mesh);
    scene.instances.push(Instance { mesh: number, transform: IN_PLACE, layer: Layer::World });
    scene.textures.push(texture);
    scene.materials.push(material);
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Four corners going round a level rectangle at `z`, from `low` to `high` across and along.
fn level([x0, y0]: [f32; 2], [x1, y1]: [f32; 2], z: f32) -> [[f32; 3]; 4] {
    [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]]
}

/// How wide (x), long (y) and high a [`pool_room`] is, each half of that; and its pool's, and how deep that is.
const ROOM: [f32; 3] = [200.0, 160.0, 160.0];
const POOL: [f32; 3] = [80.0, 60.0, 60.0];

/// A room 10 by 8 m and 4 m high, grey all round, with a pool 4 by 3 m and 1.5 m deep let into its floor, white within,
/// and a lamp under its ceiling over the pool's middle that shines down onto the pool only, as the sun may fall through a
/// roof onto a pool and nowhere else: all else in the room is lit by what comes back out of the pool. `filled` with water
/// that fogs to the colour of a swimming pool's, half of daylight 2 m deep, its surface a hair under the floor's.
fn pool_room(filled: bool) -> Scene {
    let mut scene = Scene { units_per_meter: 40.0, ..Scene::default() };
    let [x, y, top] = ROOM;
    let [px, py, deep] = POOL;
    let wall = |a: [f32; 2], b: [f32; 2], normal: [f32; 3]| {
        ([[a[0], a[1], 0.0], [b[0], b[1], 0.0], [b[0], b[1], top], [a[0], a[1], top]], normal)
    };
    faces(
        &mut scene,
        &[
            (level([-x, -y], [x, y], top), [0.0, 0.0, -1.0]),
            wall([-x, -y], [-x, y], [1.0, 0.0, 0.0]),
            wall([x, -y], [x, y], [-1.0, 0.0, 0.0]),
            wall([-x, -y], [x, -y], [0.0, 1.0, 0.0]),
            wall([-x, y], [x, y], [0.0, -1.0, 0.0]),
            // (the floor round the pool)
            (level([-x, -y], [-px, y], 0.0), [0.0, 0.0, 1.0]),
            (level([px, -y], [x, y], 0.0), [0.0, 0.0, 1.0]),
            (level([-px, -y], [px, -py], 0.0), [0.0, 0.0, 1.0]),
            (level([-px, py], [px, y], 0.0), [0.0, 0.0, 1.0]),
        ],
        [188; 3],
    );
    let side = |a: [f32; 2], b: [f32; 2], normal: [f32; 3]| {
        ([[a[0], a[1], -deep], [b[0], b[1], -deep], [b[0], b[1], 0.0], [a[0], a[1], 0.0]], normal)
    };
    faces(
        &mut scene,
        &[
            (level([-px, -py], [px, py], -deep), [0.0, 0.0, 1.0]),
            side([-px, -py], [-px, py], [1.0, 0.0, 0.0]),
            side([px, -py], [px, py], [-1.0, 0.0, 0.0]),
            side([-px, -py], [px, -py], [0.0, 1.0, 0.0]),
            side([-px, py], [px, py], [0.0, -1.0, 0.0]),
        ],
        [231; 3],
    );
    if filled {
        water_over(&mut scene, -2.0, [px, py], [0.25, 0.63, 0.7], 80.0);
    }
    // (its outer cone meets the water 1.4 m from the middle, within the pool's 1.5 m to its long sides)
    let beam = Beam::Cone { along: [0.0, 0.0, -1.0], inner: 0.95, outer: 0.93, power: 1.0 };
    scene.lamps = vec![Lamp { radius: 4.0, beam, ..lamp(top - 20.0, 240_000.0) }];
    scene
}

/// A closed box around `middle`, as wide as `half` each way and its faces turned out, each face with corners of its own as
/// where a texture's seams part them: of glass whose texture is `color`, showing half of that over what is behind it.
fn block(scene: &mut Scene, middle: [f32; 3], half: f32, color: [u8; 3]) {
    let number = scene.meshes.len() as u32;
    let (texture, mut material) = material(color, 255);
    (material.base, material.glow) = (Some(scene.textures.len() as u32), Glow::None);
    (material.blend, material.alpha, material.gloss) = (Blend::Alpha, 0.5, Gloss::GLASS);
    let mut mesh = Mesh { name: "block".into(), ..Mesh::default() };
    for (axis, side) in [(2, -1.0), (2, 1.0), (0, -1.0), (0, 1.0), (1, -1.0), (1, 1.0)] {
        let base = mesh.vertices.len() as u32;
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let (mut position, mut normal) = (middle, [0.0; 3]);
            position[axis] += side * half;
            position[u] += a * half;
            position[v] += b * half;
            normal[axis] = side;
            mesh.vertices.push(Vertex { position, normal, uv: [0.5; 2], second: 0.0 });
        }
        let turned: [u32; 6] = if side > 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
        mesh.indices.extend(turned.map(|corner| base + corner));
    }
    let material_number = scene.materials.len() as u32;
    let indices = mesh.indices.len() as u32;
    mesh.parts = vec![Part { material: material_number, first_index: 0, indices }];
    scene.meshes.push(mesh);
    scene.instances.push(Instance { mesh: number, transform: IN_PLACE, layer: Layer::World });
    scene.textures.push(texture);
    scene.materials.push(material);
}

/// Faces that close round a solid of glass whose texture is `color`, as [`block`]'s: each its corners going round and the
/// way it faces, out.
fn solid_of(scene: &mut Scene, all: &[(Vec<[f32; 3]>, [f32; 3])], color: [u8; 3]) {
    let number = scene.meshes.len() as u32;
    let (texture, mut material) = material(color, 255);
    (material.base, material.glow) = (Some(scene.textures.len() as u32), Glow::None);
    (material.blend, material.alpha, material.gloss) = (Blend::Alpha, 0.5, Gloss::GLASS);
    let mut mesh = Mesh { name: "solid".into(), ..Mesh::default() };
    for (corners, normal) in all {
        let base = mesh.vertices.len() as u32;
        for &position in corners {
            mesh.vertices.push(Vertex { position, normal: *normal, uv: [0.5; 2], second: 0.0 });
        }
        // (a fan from the first corner, each turned the other way from the clock seen from where the face faces)
        for corner in 1..corners.len() as u32 - 1 {
            let [a, b, c] = [0, corner, corner + 1].map(|at| corners[at as usize]);
            let (u, v) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
            let across =
                [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let turned = if dot(across, *normal) > 0.0 {
                [0, corner, corner + 1]
            } else {
                [0, corner + 1, corner]
            };
            mesh.indices.extend(turned.map(|at| base + at));
        }
    }
    let material_number = scene.materials.len() as u32;
    let indices = mesh.indices.len() as u32;
    mesh.parts = vec![Part { material: material_number, first_index: 0, indices }];
    scene.meshes.push(mesh);
    scene.instances.push(Instance { mesh: number, transform: IN_PLACE, layer: Layer::World });
    scene.textures.push(texture);
    scene.materials.push(material);
}

/// How wide each side of [`prism`] is, how long its edges are, and how far beyond its far side a wall stands with the
/// line of light on it; how many units make a meter there.
const PRISM: f32 = 20.0;
const PRISM_LONG: f32 = 400.0;
const PRISM_WALL: f32 = 2000.0;
const PRISM_UNITS: f32 = 400.0;

/// The corners of an end of [`prism`] in x and z, going round: its base from left to right, then its top edge.
fn prism_corners() -> [[f64; 2]; 3] {
    let side = f64::from(PRISM);
    [[-side / 2.0, 0.0], [side / 2.0, 0.0], [0.0, side * 3f64.sqrt() / 2.0]]
}

/// A prism of clear glass, its edges along y, standing on its base: each of its ends a triangle whose sides are as long
/// and whose corners are 60 degrees.
fn prism(scene: &mut Scene) {
    let corners = prism_corners().map(|[x, z]| [x as f32, z as f32]);
    let ends = [-PRISM_LONG / 2.0, PRISM_LONG / 2.0];
    let at = |[x, z]: [f32; 2], y: f32| [x, y, z];
    let mut all: Vec<_> = ends
        .iter()
        .zip([-1.0, 1.0])
        .map(|(&y, side)| (corners.map(|c| at(c, y)).to_vec(), [0.0, side, 0.0]))
        .collect();
    for at_corner in 0..3 {
        let [a, b] = [corners[at_corner], corners[(at_corner + 1) % 3]];
        // (out: to the right going round)
        let [across, up] = [b[0] - a[0], b[1] - a[1]];
        let long = across.hypot(up);
        let normal = [up / long, 0.0, -across / long];
        all.push((vec![at(a, ends[0]), at(b, ends[0]), at(b, ends[1]), at(a, ends[1])], normal));
    }
    solid_of(scene, &all, [255; 3]);
}

/// Where a way from `from` going `along` meets the line through `a` and `b` (in x and z), how far along the way.
fn meets(from: [f64; 2], along: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let edge = [b[0] - a[0], b[1] - a[1]];
    let to = [a[0] - from[0], a[1] - from[1]];
    (to[1] * edge[0] - to[0] * edge[1]) / (along[1] * edge[0] - along[0] * edge[1])
}

/// The way on through a smooth face (in x and z), coming `along` where its `normal` faces where it comes from, `eta`
/// times slower beyond it; none where none gets out.
fn bend(along: [f64; 2], normal: [f64; 2], eta: f64) -> Option<[f64; 2]> {
    let c = -(along[0] * normal[0] + along[1] * normal[1]);
    let sideways = (1.0 - c * c) / (eta * eta);
    let k = c / eta - (1.0 - sideways).sqrt();
    (sideways < 1.0).then(|| [along[0] / eta + normal[0] * k, along[1] / eta + normal[1] * k])
}

/// From `eye` going `up` (radians over level) into [`prism`]'s left side and out of its right, light `n` times slower in
/// it, that the glass takes `takes` of over each unit of the way: how high it meets the wall beyond, and how much of it
/// gets there, by exact Fresnel at both faces and what the glass takes. None where it does not get through.
fn through_prism(eye: [f64; 2], up: f64, n: f64, takes: f64) -> Option<(f64, f64)> {
    let [left, right, top] = prism_corners();
    let root = 3f64.sqrt() / 2.0;
    let (near, far) = ([-root, 0.5], [root, 0.5]);
    let along = [up.cos(), up.sin()];
    let to = meets(eye, along, left, top);
    let at = [eye[0] + along[0] * to, eye[1] + along[1] * to];
    let inside = bend(along, near, n)?;
    let way = meets(at, inside, right, top);
    let out_at = [at[0] + inside[0] * way, at[1] + inside[1] * way];
    let out = bend(inside, far.map(|f| -f), 1.0 / n)?;
    let wall = f64::from(PRISM / 2.0 + PRISM_WALL);
    let high = out_at[1] + out[1] * (wall - out_at[0]) / out[0];
    let upright = |a: [f64; 2], b: [f64; 2]| (a[0] * b[0] + a[1] * b[1]).abs() as f32;
    let kept = (1.0 - optics::dielectric(upright(along, near), n as f32))
        * (1.0 - optics::dielectric(upright(inside, far), 1.0 / n as f32));
    Some((high, f64::from(kept) * (-takes * way).exp()))
}

/// What the traced picture holds of light of this red, green and blue: as purer ones (shaders/scene.slang's `wide`), none
/// below 0, and back (`narrow`, as `Renderer::light` has it). Light of one wavelength may lie outside of what it holds.
fn held(color: [f32; 3]) -> [f32; 3] {
    const WIDE: [[f32; 3]; 3] = [
        [0.627404, 0.329283, 0.043313],
        [0.069097, 0.919540, 0.011362],
        [0.016391, 0.088013, 0.895595],
    ];
    const NARROW: [[f32; 3]; 3] = [
        [1.660491, -0.587641, -0.072850],
        [-0.124550, 1.1329, -0.008349],
        [-0.018151, -0.100579, 1.11873],
    ];
    let wide = WIDE.map(|row| dot(row, color).max(0.0));
    NARROW.map(|row| dot(row, wide))
}

/// Glass whose faces lie the same way parts no colours: looked through aslant, a box of it shows the same to the bit
/// with colours parting as with none. A 60 degree prism of window glass parts them: an eye that looks up through it at
/// a line of white light on a far wall, where the glass's middle wavelength comes from it straight ahead, sees each of
/// red, green and blue as high as the mean of where each wavelength comes from (by its own index, and by how much of
/// it the glass lets through), and as much of each as the picture holds of them. The slow way: the eye's own picture
/// parts no colours yet (shaders/scene.slang's SEEN_PARTS).
fn parted(options: Options, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    // (the box as [`block`], looked into aslant: light that gets into a box of glass slower than 1.41 times can only get
    // out again by the face it came in by or the one across from it)
    let mut lit = room([255; 3], 255, 6);
    block(&mut lit, [0.0; 3], 4.0, [255; 3]);
    let slant = 30f32.to_radians();
    let aslant = [slant.sin(), 0.0, -slant.cos()];
    let from = std::array::from_fn(|i| [0.0, 0.0, 4.0][i] - 6.0 * aslant[i]);
    let into_box = facing(from, aslant, [0.0, -1.0, 0.0], [16.0 / 90.0, 0.1]);

    // The prism, its middle wavelength's way through it level, as light that goes through it bent the least
    let mut scene = Scene { units_per_meter: PRISM_UNITS, ..Scene::default() };
    prism(&mut scene);
    let n = optics::index_of(Gloss::GLASS.reflects);
    let bands = optics::dispersed(n).map(f64::from);
    let level = (bands[4] * 0.5).asin() - 30f64.to_radians();
    let [left, _, top] = prism_corners();
    let middle = [(left[0] + top[0]) / 2.0, (left[1] + top[1]) / 2.0];
    let eye = [middle[0] - 100.0 * level.cos(), middle[1] - 100.0 * level.sin()];
    let takes = |band: usize| f64::from(optics::CROWN.takes[band] / PRISM_UNITS);
    let Some((line, _)) = through_prism(eye, level, bands[4], takes(4)) else {
        return Err("the prism's middle wavelength does not get through it".into());
    };
    let (wall, [low, high]) = (PRISM / 2.0 + PRISM_WALL, [line as f32 - 0.5, line as f32 + 0.5]);
    let strip =
        [[wall, -600.0, low], [wall, 600.0, low], [wall, 600.0, high], [wall, -600.0, high]];
    faces(&mut scene, &[(strip, [-1.0, 0.0, 0.0])], [255; 3]);
    if let Some(glows) = scene.materials.last_mut() {
        glows.glow = Glow::Whole;
    }
    let tangent = [0.08, 0.045];
    let ahead = [level.cos() as f32, 0.0, level.sin() as f32];
    let through = facing([eye[0] as f32, 0.0, eye[1] as f32], ahead, [0.0, -1.0, 0.0], tangent);

    // Where each wavelength is seen, as high up the picture as from -1 at its bottom to 1 at its top, and how much of it
    let seen_at = |band: usize| -> Option<(f64, f64)> {
        let (mut low, mut up) = (level - 0.03, level + 0.03);
        for _ in 0..60 {
            let half = (low + up) / 2.0;
            let (at, _) = through_prism(eye, half, bands[band], takes(band))?;
            if at < line { low = half } else { up = half }
        }
        let (_, kept) = through_prism(eye, low, bands[band], takes(band))?;
        Some(((low - level).tan() / f64::from(tangent[1]), kept))
    };
    // (each wavelength apart from the others where it parts, and all together where none part: there the glass takes of
    // each as much as of the middle one's way)
    let glows = spectral::light([1.0; 3]);
    let (mut right, mut together) = ([[0.0f64; 2]; 3], [0.0f64; 3]);
    for band in 0..8 {
        let found = seen_at(band).zip(through_prism(eye, level, bands[4], takes(band)));
        let Some(((at, kept), (_, whole))) = found else {
            return Err("a wavelength does not get through the prism".into());
        };
        let mut alone = [0.0; 8];
        alone[band] = 1.0;
        let color = spectral::color(&alone);
        for (channel, held) in held(color).into_iter().enumerate() {
            let weight = f64::from(held * glows[band]) * kept;
            right[channel] = [right[channel][0] + weight * at, right[channel][1] + weight];
            together[channel] += f64::from(color[channel] * glows[band]) * whole;
        }
    }
    // (where, from the middle columns only: the further aside a way goes, the more a prism bends it; how much, from all,
    // as which of them goes on is picked by chance)
    let sums = |pixels: &[[f32; 3]], columns: std::ops::Range<u32>| {
        let mut sums = [[0.0f64; 2]; 3];
        for row in 0..HEIGHT {
            let high = 1.0 - (f64::from(row) + 0.5) / f64::from(HEIGHT) * 2.0;
            for column in columns.clone() {
                for (sum, light) in sums.iter_mut().zip(pixels[(row * WIDTH + column) as usize]) {
                    *sum = [sum[0] + f64::from(light) * high, sum[1] + f64::from(light)];
                }
            }
        }
        sums
    };
    let (mut boxes, mut prisms) = (Vec::new(), Vec::new());
    for parts in [true, false] {
        let gpu = Gpu::new(specter_testbed::device()?)?;
        let mut renderer = Renderer::new(gpu, Options { parts, light: Light::Truth, ..options })?;
        boxes.push(light_over(&mut renderer, &lit, into_box, 30)?);
        let seen = light_over(&mut renderer, &scene, through, 256)?;
        if let Some(folder) = std::env::var_os("SPECTER_PICTURES") {
            let name = if parts { "prism_parting.png" } else { "prism_whole.png" };
            save(&std::path::Path::new(&folder).join(name), &seen)?;
        }
        prisms.push((sums(&seen, WIDTH / 2 - 10..WIDTH / 2 + 10), sums(&seen, 0..WIDTH)));
    }
    let differ = boxes[0].iter().zip(&boxes[1]).filter(|(a, b)| a != b).count();
    let what =
        "pixels not the same as with no colours parting, through a box of glass looked into aslant";
    say(what, [differ as f32; 3], [0.0; 3], 0.0);

    // (how many degrees over the middle wavelength red, green and blue are seen, and how far off; within 0.05)
    let degrees = |sums: [[f64; 2]; 3]| {
        sums.map(|[moment, all]| {
            (moment / all.max(1e-30) * f64::from(tangent[1])).atan().to_degrees() as f32
        })
    };
    let [parting, whole, right_at] = [degrees(prisms[0].0), degrees(prisms[1].0), degrees(right)];
    println!(
        "      seen at {parting:.4?} degrees parting, {whole:.4?} with none, to be {right_at:.4?}"
    );
    let off = |found: [f32; 3], right: [f32; 3]| std::array::from_fn(|i| found[i] - right[i]);
    let what = "degrees off that red, green and blue of a line of light are seen through a prism";
    say(what, off(parting, right_at), [0.0; 3], 1.0);
    let what = "the same with no colours parting, all where the middle wavelength is seen";
    say(what, off(whole, [0.0; 3]), [0.0; 3], 1.0);
    let more = std::array::from_fn(|i| (prisms[0].1[i][1] / prisms[1].1[i][1].max(1e-30)) as f32);
    let right_more = std::array::from_fn(|i| (right[i][1] / together[i].max(1e-30)) as f32);
    let what = "light of each through the prism, of that with no colours parting";
    say(what, more, right_more, 0.02);
    Ok(())
}

/// A camera at `from` looking along `forward`, with `right` to its right.
fn facing(from: [f32; 3], forward: [f32; 3], right: [f32; 3], tangent: [f32; 2]) -> Camera {
    let [f, r] = [forward, right];
    let up = [r[1] * f[2] - r[2] * f[1], r[2] * f[0] - r[0] * f[2], r[0] * f[1] - r[1] * f[0]];
    Camera { position: from, forward, right, up, tangent }
}

/// Bricks with sunken mortar, and soft hills: from 0 at the deepest to 1, by the place among all that repeats.
fn bricks(x: usize, y: usize) -> f32 {
    let row = y / 32;
    let (x, y) = ((x + row % 2 * 32) % 64, y % 32);
    let edge = [x, 63 - x, y, 31 - y].into_iter().min().unwrap_or(0) as f32;
    ((edge - 1.0) / 3.0).clamp(0.0, 1.0)
}
fn mounds(x: usize, y: usize) -> f32 {
    let turn = |at: usize, times: f32| (at as f32 * times / 128.0 * std::f32::consts::TAU).cos();
    0.5 + 0.2 * turn(x, 3.0) + 0.2 * turn(y, 2.0) + 0.1 * turn(x + 2 * y, 4.0)
}

/// A slab on the floor of a room that shines. Its top has depth: as a picture of heights, or `built` of triangles.
fn slab(high: fn(usize, usize) -> f32, gloss: Gloss, built: bool) -> Scene {
    let mut scene = hall(Gloss::MATT, [0.5; 3], [0.35, 0.1, 0.5, 0.2, 0.3].map(|light| [light; 3]));
    let all = || (0..PLACES * PLACES).map(|at| high(at % PLACES, at / PLACES));
    let picture = |name: &str, color, value: &dyn Fn(f32) -> [u8; 4]| Texture {
        name: name.into(),
        width: PLACES as u32,
        height: PLACES as u32,
        pixels: Pixels::Rgba8,
        color,
        mips: Arc::new(vec![all().flat_map(value).collect()]),
    };
    let byte = |part: f32| (part * 255.0).round() as u8;
    let base = scene.textures.len() as u32;
    scene.textures.push(picture("colors", true, &|high| {
        [byte(0.4 + 0.4 * high), byte(0.4 + 0.2 * high), byte(0.4 + 0.1 * high), 255]
    }));
    scene.textures.push(picture("heights", false, &|high| [byte(high); 4]));
    let heights = Heights { texture: base + 1, deep: DEEP / REPEATS };
    let side = Material { tint: [1.0; 3], gloss, ..scene.materials[0].clone() };
    let top = Material { base: Some(base), heights: [Some(heights), None], ..side.clone() };
    // (built of triangles, its top is as deep as they are: of no depth by heights, and none guessed from its colours)
    let flat = Heights { deep: 0.0, ..heights };
    let plain = Material { heights: [Some(flat), None], ..top.clone() };

    let long = TIMES * PLACES;
    let half = REPEATS * TIMES as f32 / 2.0;
    // (each from the middle of one place to that of the next)
    let steps = || {
        let last = long * FINE + FINE;
        (0..=last)
            .filter(move |at| *at > FINE / 2 && *at < last - FINE / 2)
            .map(move |at| (at as f32 / FINE as f32 - 0.5).clamp(0.0, long as f32) / PLACES as f32)
    };
    // (as it is read between the middles of four)
    let height = |u: f32, v: f32| {
        let part = |at: f32| {
            let at = at * PLACES as f32 - 0.5;
            (at.floor() as i32, at - at.floor())
        };
        let ((x, a), (y, b)) = (part(u), part(v));
        let one = |x: i32, y: i32| {
            let [x, y] = [x, y].map(|at| at.rem_euclid(PLACES as i32) as usize);
            high(x, y)
        };
        (one(x, y) * (1.0 - a) + one(x + 1, y) * a) * (1.0 - b)
            + (one(x, y + 1) * (1.0 - a) + one(x + 1, y + 1) * a) * b
    };
    let mut mesh = Mesh { name: "slab".into(), ..Mesh::default() };
    let vertex = |u: f32, v: f32, high: f32, normal: [f32; 3]| Vertex {
        position: [u * REPEATS - half, v * REPEATS - half, TOP - (1.0 - high) * DEEP],
        normal,
        uv: [u, v],
        second: 0.0,
    };
    let grid = |mesh: &mut Mesh, wide: u32, high: u32, turned: bool| {
        let base = mesh.vertices.len() as u32 - wide * high;
        for (y, x) in (0..high - 1).flat_map(|y| (0..wide - 1).map(move |x| (y, x))) {
            let at = base + y * wide + x;
            let [a, b, c, d] = [at, at + 1, at + wide + 1, at + wide];
            mesh.indices.extend(if turned { [a, c, b, a, d, c] } else { [a, b, c, a, c, d] });
        }
    };
    let times = TIMES as f32;
    if built {
        let one = 1.0 / PLACES as f32;
        for (v, u) in steps().flat_map(|v| steps().map(move |u| (v, u))) {
            let lean = |a: f32, b: f32| (a - b) * DEEP / (2.0 * one * REPEATS);
            let x = lean(height(u - one, v), height(u + one, v));
            let y = lean(height(u, v - one), height(u, v + one));
            let size = (x * x + y * y + 1.0).sqrt();
            mesh.vertices.push(vertex(u, v, height(u, v), [x / size, y / size, 1.0 / size]));
        }
        let wide = steps().count() as u32;
        grid(&mut mesh, wide, wide, false);
    } else {
        for (v, u) in [(0.0, 0.0), (0.0, times), (times, 0.0), (times, times)] {
            mesh.vertices.push(vertex(u, v, 1.0, [0.0, 0.0, 1.0]));
        }
        grid(&mut mesh, 2, 2, false);
    }
    let tops = mesh.indices.len() as u32;
    for (side, normal) in [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]]
        .into_iter()
        .enumerate()
    {
        let place = |along: f32| match side {
            0 => (along, 0.0),
            1 => (times, along),
            2 => (times - along, times),
            _ => (0.0, times - along),
        };
        let profile: Vec<f32> = if built { steps().collect() } else { vec![0.0, times] };
        for low in [true, false] {
            for &along in &profile {
                let (u, v) = place(along);
                let high = match low {
                    true => 1.0 - (TOP + HALF) / DEEP,
                    false if built => height(u, v),
                    false => 1.0,
                };
                mesh.vertices.push(vertex(u, v, high, normal));
            }
        }
        grid(&mut mesh, profile.len() as u32, 2, false);
    }
    let first = scene.materials.len() as u32;
    let all = mesh.indices.len() as u32;
    mesh.parts = vec![
        Part { material: first + u32::from(built), first_index: 0, indices: tops },
        Part { material: first + 2, first_index: tops, indices: all - tops },
    ];
    scene.materials.extend([top, plain, side]);
    scene.meshes.push(mesh);
    scene.instances.push(Instance { mesh: 1, transform: IN_PLACE, layer: Layer::World });
    scene.lamps =
        vec![Lamp { position: [35.0, -30.0, TOP + 25.0], radius: 1.0, ..lamp(0.0, 1500.0) }];
    scene
}

/// Where to look at [`slab`] from: at its middle from above, at a slant, nearly along it, and over its far edge.
const LOOKS: [(&str, [f32; 3], [f32; 3], f32); 4] = [
    ("from above", [3.0, 2.0, TOP + 40.0], [4.0, 3.0, TOP], 0.25),
    ("at a slant", [-30.0, -20.0, TOP + 30.0], [4.0, 3.0, TOP], 0.2),
    ("nearly along it", [-45.0, -20.0, TOP + 9.0], [0.0, 3.0, TOP], 0.12),
    ("over its edge", [-10.0, 5.0, TOP + 5.0], [50.0, 0.0, TOP], 0.1),
];

fn look([from, to]: [[f32; 3]; 2], tangent: f32) -> Camera {
    let unit = |way: [f32; 3]| {
        let size = way.iter().map(|part| part * part).sum::<f32>().sqrt();
        way.map(|part| part / size)
    };
    let forward = unit(std::array::from_fn(|i| to[i] - from[i]));
    let right = unit([forward[1], -forward[0], 0.0]);
    let up = [
        right[1] * forward[2] - right[2] * forward[1],
        right[2] * forward[0] - right[0] * forward[2],
        right[0] * forward[1] - right[1] * forward[0],
    ];
    Camera { position: from, forward, right, up, tangent: [tangent * 16.0 / 9.0, tangent] }
}

/// How far off a picture is from the right one: as a whole, and for each part of 8 by 8 pixels, if it may lie anywhere
/// within a pixel of where it should, the mean and what 1 in 100 of them are over.
fn apart(found: &[[f32; 3]], right: &[[f32; 3]]) -> [f32; 3] {
    let (wide, high) = (WIDTH as i32, HEIGHT as i32);
    let part =
        |pixels: &[[f32; 3]], x: i32, y: i32| {
            let spots = (0..8).flat_map(|b| (0..8).map(move |a| (x + a, y + b)));
            mean(spots.map(|(x, y)| {
                pixels[(y.clamp(0, high - 1) * wide + x.clamp(0, wide - 1)) as usize]
            }))[1]
        };
    let mut off: Vec<f32> = (0..high / 8)
        .flat_map(|y| (0..wide / 8).map(move |x| (x * 8, y * 8)))
        .map(|(x, y)| {
            let it = part(found, x, y);
            let near = (-1..=1).flat_map(|b| (-1..=1).map(move |a| (a, b)));
            let near: Vec<f32> = near.map(|(a, b)| part(right, x + a, y + b)).collect();
            let (least, most) =
                near.iter().fold((f32::MAX, 0.0f32), |(a, b), &one| (a.min(one), b.max(one)));
            (least - it).max(it - most).max(0.0) / least.max(0.01)
        })
        .collect();
    off.sort_by(f32::total_cmp);
    let [found, right] = [found, right].map(|all| mean(all.iter().copied())[1]);
    [found / right, mean(off.iter().map(|&off| [off; 3]))[0], off[off.len() * 99 / 100]]
}

/// A black ball of many small triangles, with depth, in a white room.
fn ball() -> Scene {
    const ROUND: u32 = 48;
    const RISES: u32 = 24;
    let mut scene = hall(Gloss::MATT, [1.0; 3], [[1.0; 3]; 5]);
    let heights = Texture {
        name: "heights".into(),
        width: PLACES as u32,
        height: PLACES as u32,
        pixels: Pixels::Rgba8,
        color: false,
        mips: Arc::new(vec![
            (0..PLACES * PLACES)
                .flat_map(|at| [(bricks(at % PLACES, at / PLACES) * 255.0).round() as u8; 4])
                .collect(),
        ]),
    };
    let heights_of = Heights { texture: scene.textures.len() as u32, deep: 0.1 };
    scene.textures.push(heights);
    let black = Material {
        tint: [0.0; 3],
        heights: [Some(heights_of), None],
        ..scene.materials[0].clone()
    };
    let mut mesh = Mesh { name: "ball".into(), ..Mesh::default() };
    for (rise, round) in (0..=RISES).flat_map(|rise| (0..=ROUND).map(move |round| (rise, round))) {
        let [round, rise] = [round as f32 / ROUND as f32, rise as f32 / RISES as f32];
        let (up, out) = (rise * std::f32::consts::PI).sin_cos();
        let (y, x) = (round * std::f32::consts::TAU).sin_cos();
        let normal = [x * up, y * up, -out];
        let position = normal.map(|part| part * BALL);
        let uv = [round * 4.0, rise * 2.0];
        mesh.vertices.push(Vertex { position, normal, uv, second: 0.0 });
    }
    for (rise, round) in (0..RISES).flat_map(|rise| (0..ROUND).map(move |round| (rise, round))) {
        let at = rise * (ROUND + 1) + round;
        let [a, b, c, d] = [at, at + 1, at + ROUND + 2, at + ROUND + 1];
        mesh.indices.extend([a, b, c, a, c, d]);
    }
    let indices = mesh.indices.len() as u32;
    let material = scene.materials.len() as u32;
    mesh.parts = vec![Part { material, first_index: 0, indices }];
    scene.materials.push(black);
    scene.meshes.push(mesh);
    scene.instances.push(Instance { mesh: 1, transform: IN_PLACE, layer: Layer::World });
    scene
}

/// Half as wide as [`ball`].
const BALL: f32 = 30.0;

/// Says whether something is as it should be, and by how much it may be off.
type Say<'a> = &'a mut dyn FnMut(&str, [f32; 3], [f32; 3], f32);

fn save(path: &std::path::Path, pixels: &[[f32; 3]]) -> Result<(), Box<dyn std::error::Error>> {
    let curve = |light: f32| (light.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
    let bytes = pixels.iter().flat_map(|all| [curve(all[0]), curve(all[1]), curve(all[2]), 255]);
    specter_testbed::save_png(path, WIDTH, HEIGHT, &bytes.collect::<Vec<u8>>())
}

/// What has depth looks as if it was built of triangles.
fn depths(
    fast: &mut Renderer,
    slow: &mut Renderer,
    say: Say,
) -> Result<(), Box<dyn std::error::Error>> {
    let pictures = std::env::var_os("SPECTER_PICTURES").map(std::path::PathBuf::from);
    // Nothing is seen through a ball, wherever its triangles meet, but for a little less of it at its rim
    let camera = look([[-80.0, 20.0, 30.0], [0.0; 3]], 0.45);
    let scene = ball();
    for (way, renderer) in [("the slow way", &mut *slow), ("live", &mut *fast)] {
        let seen = light(renderer, &scene, camera)?;
        if let Some(folder) = &pictures {
            save(&folder.join(format!("ball_{way}.png").replace(' ', "_")), &seen)?;
        }
        let away = camera.position.iter().map(|part| part * part).sum::<f32>().sqrt();
        let wide = (BALL / away).asin().tan() / camera.tangent[1] * HEIGHT as f32 / 2.0;
        let inside = seen.iter().enumerate().filter(|(at, _)| {
            let (x, y) = ((at % WIDTH as usize) as f32, (at / WIDTH as usize) as f32);
            let [x, y] = [x + 0.5 - WIDTH as f32 / 2.0, y + 0.5 - HEIGHT as f32 / 2.0];
            x.hypot(y) < 0.97 * wide
        });
        let through = inside.filter(|(_, pixel)| pixel[1] > 0.0).count();
        say(
            &format!("a ball with depth, {way}, seen through: {through}"),
            [through as f32; 3],
            [0.0; 3],
            0.0,
        );
    }
    let smooth = Gloss { reflects: 0.3, rough: 0.35, ..Gloss::MATT };
    for (name, high, gloss) in [
        ("bricks", bricks as fn(usize, usize) -> f32, Gloss::MATT),
        ("mounds", mounds, Gloss::MATT),
        ("smooth bricks", bricks, smooth),
    ] {
        for (from, position, towards, tangent) in LOOKS {
            let camera = look([position, towards], tangent);
            let right = light(slow, &slab(high, gloss, true), camera)?;
            let carved = light(slow, &slab(high, gloss, false), camera)?;
            let live = light(fast, &slab(high, gloss, false), camera)?;
            // (what patches remember of the sides of bricks is as if those were flat, which shows a little if they mirror)
            // And shiny bricks at a slant show 1.03% less than those of triangles, which have sharp edges and no bumps
            let within = if gloss.reflects > 0.0 { [0.015, 0.02] } else { [0.01; 2] };
            for (way, found, within) in
                [("the slow way", &carved, within[0]), ("live", &live, within[1])]
            {
                let [whole, parts, worst] = apart(found, &right);
                say(&format!("{name} {from}, {way}"), [whole; 3], [1.0; 3], within);
                println!(
                    "      parts {:.1}% off, 1 in 100 over {:.1}%",
                    parts * 100.0,
                    worst * 100.0
                );
            }
            if let Some(folder) = &pictures {
                let name = format!("{name} {from}").replace(' ', "_");
                for (kind, pixels) in [("built", &right), ("slow", &carved), ("live", &live)] {
                    save(&folder.join(format!("{name}_{kind}.png")), pixels)?;
                }
            }
        }
    }
    Ok(())
}

/// How far from straight up the sun is over calm water, and how deep the water is over the floor and the eye over it.
const SLANT: f32 = 40.0;
const DEEP_FLOOR: f32 = 2.0;
const EYE_OVER: f32 = 1.0;

/// Sunlight through calm pure water onto a dark floor under it, seen from within the water, beside the same floor in
/// air: of the sun's light that falls on the surface, what exact Fresnel lets in, bent to the index of water, over the
/// longer way down that bending makes, and what the water takes of it there and on the way up to the eye (which sees n
/// squared less bright in water). (The floor gives back so little that what the surface turns back down of it is lost)
fn calm(renderer: &mut Renderer, way: &str, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    let slant = SLANT.to_radians();
    let towards = [slant.sin(), 0.0, slant.cos()];
    let mut dry = Scene { units_per_meter: 40.0, ..Scene::default() };
    dry.sun = Some(Sun { towards, strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    let (wide, floor, dark) = (4000.0, -DEEP_FLOOR * dry.units_per_meter, 20);
    sheet(&mut dry, floor, wide, true, {
        let (texture, material) = material([dark; 3], 0);
        (Some(texture), material)
    });
    let mut wet = dry.clone();
    water(&mut wet, 0.0, wide, [0.0; 3], 1e9);
    let from = [0.0, 0.0, floor + EYE_OVER * dry.units_per_meter];
    let camera = facing(from, [0.0, 0.0, -1.0], [0.0, -1.0, 0.0], [16.0 / 90.0, 0.1]);
    let [dry, wet] = [dry, wet].map(|scene| light(renderer, &scene, camera));
    counted(renderer, &format!("calm water, {way}"), say)?;
    let [dry, wet] = [mean(dry?.iter().copied()), mean(wet?.iter().copied())];
    // (the sun is as white as light can be; the water bends every wavelength by the same index)
    let sun = spectral::light([1.0; 3]);
    let floor = spectral::surface([linear(dark); 3]);
    let n = optics::WATER.n[4];
    let upright = slant.cos();
    let bent = (1.0 - (slant.sin() / n).powi(2)).sqrt();
    let lets = (1.0 - optics::dielectric(upright, n)) / (n * n);
    let seen = |band: usize| sun[band] * floor[band];
    let through = |band: usize| {
        seen(band) * lets * (-optics::WATER.takes[band] * (DEEP_FLOOR / bent + EYE_OVER)).exp()
    };
    let [right, all] = [
        spectral::color(&std::array::from_fn(through)),
        spectral::color(&std::array::from_fn(seen)),
    ];
    let found = std::array::from_fn(|i| wet[i] / dry[i].max(1e-12));
    let right = std::array::from_fn(|i| right[i] / all[i]);
    let what = format!("the sun {SLANT} degrees aside, {DEEP_FLOOR} m under calm water, {way}");
    say(&what, found, right, 0.02);
    Ok(())
}

/// Where nothing bends or mirrors the sun's light, the paths sent from it change nothing: what is seen is the same to
/// the bit as with none sent, and the card's time for them, which is for the few that look whether anything mirrors
/// it, is next to nothing.
fn unbent(options: Options, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = room([180; 3], 0, 1);
    scene.sun =
        Some(Sun { towards: [0.3, 0.2, 0.93], strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    scene.sky = Some([1.0; 3]);
    let camera = facing([0.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0], [16.0 / 9.0, 1.0]);
    let mut seen = Vec::new();
    // (sent as many as chosen, or as usual where none are)
    let sent = if options.caustics > 0 { options.caustics } else { Options::default().caustics };
    for caustics in [sent, 0] {
        let mut renderer =
            Renderer::new(Gpu::new(specter_testbed::device()?)?, Options { caustics, ..options })?;
        seen.push(light_over(&mut renderer, &scene, camera, 30)?);
        let (_, times) = renderer.card_times();
        let parts = times.iter().filter(|(part, _)| part.starts_with("caustic"));
        let listed: Vec<_> = parts.clone().map(|(part, ms)| format!("{part} {ms:.3}")).collect();
        if !listed.is_empty() {
            let ms: f32 = parts.map(|(_, ms)| ms).sum();
            let what = "the card's time over 0.02 ms for paths from the sun, where none bend";
            say(what, [(ms - 0.02).max(0.0); 3], [0.0; 3], 0.0);
            println!("      {}", listed.join(", "));
        }
    }
    let differ = seen[0].iter().zip(&seen[1]).filter(|(a, b)| a != b).count();
    say(
        "pixels not the same as with no paths from the sun, where nothing bends its light",
        [differ as f32; 3],
        [0.0; 3],
        0.0,
    );
    Ok(())
}

/// How far from the middle of a square on the floor a wall stands that the square throws the sun onto, and half as
/// wide as the square is; how high a canopy is that keeps the sun off that wall; and an eye so far before the wall and
/// as high, and how far it sees to either side and up, as the tangents of half of that.
const WALL: f32 = 200.0;
const THROWER: f32 = 40.0;
const CANOPY: f32 = 300.0;
const BEFORE_WALL: f32 = 100.0;
const EYE_HIGH: f32 = 225.0;
const SEES: [f32; 2] = [1.28, 0.72];

/// The sun [`SLANT`] degrees aside over a grey wall that faces it as much aside, in the open with nothing else; or with
/// a square that `lay` lays on the floor before the wall, that throws what it mirrors of the sun onto the wall, where a
/// black canopy keeps the sun's own light off it.
fn thrown(lay: Option<&dyn Fn(&mut Scene)>) -> Scene {
    let slant = SLANT.to_radians();
    let mut scene = Scene { units_per_meter: 40.0, ..Scene::default() };
    let towards = [slant.sin(), 0.0, slant.cos()];
    scene.sun = Some(Sun { towards, strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    let x = -WALL;
    let wall = [[x, -400.0, -100.0], [x, 400.0, -100.0], [x, 400.0, 600.0], [x, -400.0, 600.0]];
    faces(&mut scene, &[(wall, [1.0, 0.0, 0.0])], [180; 3]);
    if let Some(lay) = lay {
        lay(&mut scene);
        let canopy = level([x, -400.0], [-50.0, 400.0], CANOPY);
        faces(&mut scene, &[(canopy, [0.0, 0.0, -1.0])], [0; 3]);
    }
    scene
}

/// How far the place on the wall that a pixel of a picture of [`thrown`] shows is outside the patch the square throws
/// the sun onto, by the sun's middle: less than 0 within it, by as much as its nearest edge is away.
fn beyond(pixel: usize) -> f32 {
    let at = |place: u32, size: u32| (place as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    let (x, y) = (pixel as u32 % WIDTH, pixel as u32 / WIDTH);
    let across = BEFORE_WALL * SEES[0] * at(x, WIDTH);
    let up = EYE_HIGH - BEFORE_WALL * SEES[1] * at(y, HEIGHT);
    // (light that leaves the floor at the sun's slant on the far side climbs to the wall as much)
    let slope = SLANT.to_radians().tan();
    let [low, high] = [WALL - THROWER, WALL + THROWER].map(|far| far / slope);
    (across.abs() - THROWER).max(low - up).max(up - high)
}

/// The mean of the pixels as far beyond the edges of that patch as from `near` to `far`.
fn between(pixels: &[[f32; 3]], near: f32, far: f32) -> [f32; 3] {
    let kept = pixels.iter().enumerate().filter(|&(at, _)| (near..=far).contains(&beyond(at)));
    mean(kept.map(|(_, light)| *light))
}

/// Each of one light for each of another.
fn times(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] / b[i].max(1e-12))
}

/// How many tiles were sent paths from the sun in the last frame, and how many patches hold their light: none of those
/// may have found no room.
fn counted(
    renderer: &mut Renderer,
    what: &str,
    say: Say,
) -> Result<(), Box<dyn std::error::Error>> {
    let [sent, laid, cells, lost, squares, explored] = renderer.caustic_counts()?;
    println!(
        "      {what}: {sent} tiles sent paths ({squares} squares many, {explored} one), {laid} laid light down, \
         {cells} patches of it"
    );
    say(&format!("{what}: patches that found no room"), [lost as f32; 3], [0.0; 3], 0.0);
    Ok(())
}

/// What a mirror, calm water and a polished floor throw of the sun onto a wall. Of the mirror and the water, the light
/// on the wall from them, for each of the sun's own on it, is what they give back at the sun's slant (the wall faces
/// both the same way): all for the mirror, exact Fresnel for water. The mirror's patch has edges as sharp as the sun's
/// disc makes them. The polished floor throws as much as the slow way finds.
fn throws(
    renderer: &mut Renderer,
    slow: &mut Renderer,
    say: Say,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::array::from_fn;
    let from = [BEFORE_WALL - WALL, 0.0, EYE_HIGH];
    let camera = facing(from, [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], SEES);
    let core = |pixels: &[[f32; 3]]| between(pixels, f32::MIN, -10.0);
    let sunlit = core(&light(renderer, &thrown(None), camera)?);

    let mirror = |scene: &mut Scene| {
        let (texture, mut material) = material([0; 3], 0);
        material.gloss = Gloss { reflects: 1.0, rough: 0.0, ..Gloss::MATT };
        sheet(scene, 0.0, THROWER, true, (Some(texture), material));
    };
    let seen = light(renderer, &thrown(Some(&mirror)), camera)?;
    counted(renderer, "a mirror on the floor", say)?;
    let inside = core(&seen);
    let what = "the sun a mirror on the floor throws onto a wall, for each of its own";
    say(what, times(inside, sunlit), [1.0; 3], 0.02);
    let dark = times(between(&seen, 1.5, 10.0), inside).map(|part| 1.0 - part);
    say("how dark the wall is 1.5 to 10 units beyond that patch's edges", dark, [1.0; 3], 0.02);
    let edges = times(between(&seen, -10.0, -1.5), inside);
    say("and how bright 1.5 to 10 units within them", edges, [1.0; 3], 0.02);
    // (and of no texture: for what is off, if something is)
    let bare = |scene: &mut Scene| {
        let (_, mut material) = material([0; 3], 0);
        material.gloss = Gloss { reflects: 1.0, rough: 0.0, ..Gloss::MATT };
        sheet(scene, 0.0, THROWER, true, (None, material));
    };
    let found = times(core(&light(renderer, &thrown(Some(&bare)), camera)?), sunlit);
    counted(renderer, "a mirror of no texture", say)?;
    println!("      that one throws {:.4?} of the sun's own", found);

    let calm = |scene: &mut Scene| water(scene, 0.0, THROWER, [0.0; 3], 1e9);
    let found = times(core(&light(renderer, &thrown(Some(&calm)), camera)?), sunlit);
    counted(renderer, "calm water before a wall", say)?;
    let sun = spectral::light([1.0; 3]);
    let wall = spectral::surface([linear(180); 3]);
    let upright = SLANT.to_radians().cos();
    let lit = |band: usize| sun[band] * wall[band];
    // (the water bends every wavelength by the same index, as in `calm`)
    let back = |band: usize| lit(band) * optics::dielectric(upright, optics::WATER.n[4]);
    let right = times(spectral::color(&from_fn(back)), spectral::color(&from_fn(lit)));
    say("the sun calm water throws onto a wall, for each of its own", found, right, 0.02);

    let polished = |scene: &mut Scene| {
        let (texture, mut material) = material([128; 3], 0);
        material.gloss = Gloss { reflects: 0.04, rough: 0.2, ..Gloss::MATT };
        sheet(scene, 0.0, THROWER, true, (Some(texture), material));
    };
    let floor = thrown(Some(&polished));
    let found = mean(light(renderer, &floor, camera)?.iter().copied());
    counted(renderer, "a polished floor", say)?;
    let right = mean(light_over(slow, &floor, camera, 4 * FRAMES)?.iter().copied());
    say("the sun a polished floor throws onto a wall, beside the slow way", found, right, 0.02);
    Ok(())
}

/// How far before the wall of [`beamed`] the eye is, and how high it sees on it, half of that; how far below the
/// prism's top a floor lies, and how high a black canopy over the wall is that keeps the sun's own light off it.
const BEAM_EYE: f32 = 400.0;
const BEAM_SEES: f32 = 150.0;
const BEAM_FLOOR: f32 = 300.0;
const BEAM_CANOPY: f32 = 790.0;

/// [`prism`] turned over, its edge down, under the sun so low on one side that the glass's middle wavelength goes
/// through it bent the least, up onto a wall beyond: so a band of light lies on the wall, where nothing the eye sees has
/// the glass on its way to the sun. A grey floor below takes what the glass gives back. `prism` and `canopy`: whether
/// the glass is there, and a black canopy that keeps the sun's own light off where the band falls.
fn beamed_scene(prism_there: bool, canopy: bool) -> (Scene, f64) {
    let n = optics::index_of(Gloss::GLASS.reflects);
    let rise = (f64::from(optics::dispersed(n)[4]) * 0.5).asin() - 30f64.to_radians();
    let mut scene = Scene { units_per_meter: PRISM_UNITS, ..Scene::default() };
    let towards = [-rise.cos() as f32, 0.0, rise.sin() as f32];
    scene.sun = Some(Sun { towards, strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    if prism_there {
        prism(&mut scene);
        if let Some(mesh) = scene.meshes.last_mut() {
            for vertex in &mut mesh.vertices {
                vertex.position[2] *= -1.0;
                vertex.normal[2] *= -1.0;
            }
            for corners in mesh.indices.chunks_exact_mut(3) {
                corners.swap(1, 2);
            }
        }
    }
    let x = PRISM / 2.0 + PRISM_WALL;
    let wall = [
        [x, -800.0, -BEAM_FLOOR],
        [x, 800.0, -BEAM_FLOOR],
        [x, 800.0, 1600.0],
        [x, -800.0, 1600.0],
    ];
    faces(&mut scene, &[(wall, [-1.0, 0.0, 0.0])], [180; 3]);
    let floor = level([-3000.0, -800.0], [x, 800.0], -BEAM_FLOOR);
    faces(&mut scene, &[(floor, [0.0, 0.0, 1.0])], [128; 3]);
    if canopy {
        let over = level([x - 1000.0, -800.0], [x, 800.0], BEAM_CANOPY);
        faces(&mut scene, &[(over, [0.0, 0.0, -1.0])], [0; 3]);
    }
    (scene, rise)
}

/// The band of light a prism throws onto a wall that nothing the eye sees asks paths for (see [`beamed_scene`]): over
/// the height of the wall, it adds as much light to it, for each of the sun's own there, as the glass lets through of
/// all the sun's light on its face, by exact Fresnel at both faces and what the glass takes; with the sun's own light on
/// the wall and with none. Red, green and blue of it lie as high as the mean of where each wavelength falls.
fn beamed(renderer: &mut Renderer, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    let (_, level) = beamed_scene(false, false);
    let n = optics::index_of(Gloss::GLASS.reflects);
    let bands = optics::dispersed(n).map(f64::from);
    let takes = |band: usize| f64::from(optics::CROWN.takes[band] / PRISM_UNITS);
    // (as [`through_prism`] has it: the prism edge up and the light going up into it; here all is upside down)
    let [left, _, top] = prism_corners();
    let middle = [(left[0] + top[0]) / 2.0, (left[1] + top[1]) / 2.0];
    let eye = [middle[0] - 100.0 * level.cos(), middle[1] - 100.0 * level.sin()];
    let Some((line, _)) = through_prism(eye, level, bands[4], takes(4)) else {
        return Err("the prism's middle wavelength does not get through it".into());
    };
    let band_middle = -line as f32;
    let x = PRISM / 2.0 + PRISM_WALL;
    let tangent = [BEAM_SEES / BEAM_EYE * 16.0 / 9.0, BEAM_SEES / BEAM_EYE];
    let camera =
        facing([x - BEAM_EYE, 0.0, band_middle], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0], tangent);
    let row_high = 2.0 * BEAM_SEES / HEIGHT as f32;
    let high_of =
        |row: u32| band_middle + BEAM_SEES * (1.0 - (row as f32 + 0.5) / HEIGHT as f32 * 2.0);
    // (the middle columns only: away from the prism's ends)
    let columns = WIDTH / 2 - WIDTH / 6..WIDTH / 2 + WIDTH / 6;
    let rows = |pixels: &[[f32; 3]]| -> Vec<[f32; 3]> {
        (0..HEIGHT)
            .map(|row| {
                let kept = columns.clone().map(|column| pixels[(row * WIDTH + column) as usize]);
                mean(kept)
            })
            .collect()
    };

    // What should be: of each wavelength, all that falls on the face it comes in by, of the sun's own on the wall, and
    // where it falls; red, green and blue as the picture holds each wavelength
    let entering = (level + 30f64.to_radians()).cos();
    let face = f64::from(PRISM) * entering / level.cos();
    let glows = spectral::light([1.0; 3]);
    let (mut right, mut all) = ([[0.0f64; 2]; 3], [0.0f64; 3]);
    for band in 0..8 {
        let Some((at, kept)) = through_prism(eye, level, bands[band], takes(band)) else {
            return Err("a wavelength does not get through the prism".into());
        };
        let mut alone = [0.0; 8];
        alone[band] = 1.0;
        for (channel, held) in held(spectral::color(&alone)).into_iter().enumerate() {
            let weight = f64::from(held * glows[band]);
            right[channel] =
                [right[channel][0] + weight * kept * -at, right[channel][1] + weight * kept];
            all[channel] += weight;
        }
    }
    let right_light: [f32; 3] = std::array::from_fn(|i| (right[i][1] / all[i] * face) as f32);
    let right_high: [f32; 3] =
        std::array::from_fn(|i| (right[i][0] / right[i][1].max(1e-30)) as f32 - band_middle);

    let (open, _) = beamed_scene(false, false);
    let sunlit = rows(&light(renderer, &open, camera)?);
    let sun = mean(sunlit.iter().copied());
    for canopy in [false, true] {
        let way = if canopy { "with none of the sun's own light on it" } else { "in the sun" };
        let (without, _) = beamed_scene(false, canopy);
        let (with, _) = beamed_scene(true, canopy);
        let without = rows(&light(renderer, &without, camera)?);
        let seen = light(renderer, &with, camera)?;
        counted(renderer, &format!("a prism before a wall {way}"), say)?;
        if let Some(folder) = std::env::var_os("SPECTER_PICTURES") {
            let name = if canopy { "beam_shaded.png" } else { "beam_sunlit.png" };
            save(&std::path::Path::new(&folder).join(name), &seen)?;
        }
        let seen = rows(&seen);
        let (mut found, mut moment) = ([0.0f64; 3], [0.0f64; 3]);
        for (row, (with, without)) in seen.iter().zip(&without).enumerate() {
            // (under the canopy only, if there is one)
            let high = high_of(row as u32);
            if canopy && high > BEAM_CANOPY - 10.0 {
                continue;
            }
            for i in 0..3 {
                let more = f64::from((with[i] - without[i]) / sun[i].max(1e-12) * row_high);
                found[i] += more;
                moment[i] += more * f64::from(high - band_middle);
            }
        }
        let found_light = found.map(|sum| sum as f32);
        let what = format!(
            "light a prism throws onto a wall {way}, all up it, in units of the sun's own there"
        );
        say(&what, found_light, right_light, 0.05);
        let found_high: [f32; 3] =
            std::array::from_fn(|i| (moment[i] / found[i].max(1e-30)) as f32);
        println!(
            "      red, green and blue of it lie {found_high:.2?} units over its middle, to be {right_high:.2?}"
        );
        // (within as far as the sun's disc blurs it either way: wavelengths that part less than it is wide go on
        // together, at the index of the middle one of them, rays.slang's Parting)
        let blur = SUN_RADIUS * PRISM_WALL;
        let off = std::array::from_fn(|i| (found_high[i] - right_high[i]) / blur * 0.05);
        let what = format!(
            "how far off red, green and blue of it lie {way}, in 20ths of what the sun's disc blurs"
        );
        say(&what, off, [0.0; 3], 1.0);
    }
    Ok(())
}

/// How wide a ball of glass is, half of it, and how far from its middle the spot it gathers the sun into lies on the
/// floor, in its halves (a ball of index 1.5 gathers what passes near its middle 1.5 of them away, and what passes
/// farther out nearer: so the spot is a little nearer than that).
const LENS: f32 = 20.0;
const LENS_FOCUS: f32 = 1.4;

/// The sun 30 degrees aside over a grey floor, and a ball of clear glass so far towards the sun from a place on the floor
/// that it gathers the sun into a spot there.
fn lens() -> Scene {
    let slant = 30f32.to_radians();
    let towards = [slant.sin(), 0.0, slant.cos()];
    let mut scene = Scene { units_per_meter: 40.0, ..Scene::default() };
    scene.sun = Some(Sun { towards, strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    sheet(&mut scene, 0.0, 400.0, true, {
        let (texture, material) = material([128; 3], 0);
        (Some(texture), material)
    });
    glass_ball(&mut scene, towards.map(|part| part * LENS_FOCUS * LENS));
    scene
}

/// How far beyond the ball of glass of [`lens`] another one hangs, towards the sun, from middle to middle, in halves
/// of either: so that the sun it gathers comes together near the first one's top.
const LENSES_APART: f32 = 2.4;

/// That, and another ball of glass so far beyond it: what the second one gathers the first one gathers again.
fn lenses() -> Scene {
    let mut scene = lens();
    let towards = scene.sun.map_or([0.0, 0.0, 1.0], |sun| sun.towards);
    glass_ball(&mut scene, towards.map(|part| part * (LENS_FOCUS + LENSES_APART) * LENS));
    scene
}

/// A ball of clear glass [`LENS`] wide (half of it) about `middle`.
fn glass_ball(scene: &mut Scene, middle: [f32; 3]) {
    const ROUND: u32 = 64;
    const RISES: u32 = 32;
    let number = scene.meshes.len() as u32;
    let (texture, mut material) = material([255; 3], 255);
    (material.base, material.glow) = (Some(scene.textures.len() as u32), Glow::None);
    (material.blend, material.alpha, material.gloss) = (Blend::Alpha, 0.5, Gloss::GLASS);
    // (a ball closed all round: rings between a top and a bottom, each corner once)
    let mut mesh = Mesh { name: "lens".into(), ..Mesh::default() };
    let mut corner = |normal: [f32; 3]| {
        let position = std::array::from_fn(|i| middle[i] + normal[i] * LENS);
        mesh.vertices.push(Vertex { position, normal, uv: [0.5; 2], second: 0.0 });
    };
    corner([0.0, 0.0, 1.0]);
    for rise in 1..RISES {
        let (up, out) = (rise as f32 / RISES as f32 * std::f32::consts::PI).sin_cos();
        for round in 0..ROUND {
            let (y, x) = (round as f32 / ROUND as f32 * std::f32::consts::TAU).sin_cos();
            corner([x * up, y * up, out]);
        }
    }
    corner([0.0, 0.0, -1.0]);
    let ring = |rise: u32, round: u32| 1 + (rise - 1) * ROUND + round % ROUND;
    let bottom = 1 + (RISES - 1) * ROUND;
    for round in 0..ROUND {
        mesh.indices.extend([0, ring(1, round), ring(1, round + 1)]);
        for rise in 1..RISES - 1 {
            let [a, b] = [ring(rise, round), ring(rise, round + 1)];
            let [c, d] = [ring(rise + 1, round + 1), ring(rise + 1, round)];
            mesh.indices.extend([a, d, c, a, c, b]);
        }
        mesh.indices.extend([bottom, ring(RISES - 1, round + 1), ring(RISES - 1, round)]);
    }
    let material_number = scene.materials.len() as u32;
    let indices = mesh.indices.len() as u32;
    mesh.parts = vec![Part { material: material_number, first_index: 0, indices }];
    scene.meshes.push(mesh);
    scene.instances.push(Instance { mesh: number, transform: IN_PLACE, layer: Layer::World });
    scene.textures.push(texture);
    scene.materials.push(material);
}

/// How wide a square pipe of mirrors is inside, half of it, and how high; how far aside the sun is; and how far aside of
/// the pipe the floor is seen in the open.
const PIPE: f32 = 20.0;
const PIPE_HIGH: f32 = 400.0;
const PIPE_SLANT: f32 = 60.0;
const PIPE_APART: f32 = 300.0;

/// The sun [`PIPE_SLANT`] degrees aside over a grey floor, and on it a square pipe of mirrors open at the top, which the
/// sun's light comes down by way of some 17 of them. (The pipe's side that faces the sun throws what it mirrors away from
/// it, and its sides along the way the sun comes get none: so the floor as far aside as [`PIPE_APART`] has none of that)
fn pipe() -> Scene {
    pipe_of(PIPE_HIGH, PIPE)
}

/// The same, so `high`.
fn pipe_of(high: f32, half: f32) -> Scene {
    let slant = PIPE_SLANT.to_radians();
    let towards = [slant.sin(), 0.0, slant.cos()];
    let mut scene = Scene { units_per_meter: 40.0, ..Scene::default() };
    scene.sun = Some(Sun { towards, strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    sheet(&mut scene, 0.0, 1000.0, true, {
        let (texture, material) = material([128; 3], 0);
        (Some(texture), material)
    });
    let (texture, mut mirror) = material([0; 3], 0);
    mirror.gloss = Gloss { reflects: 1.0, rough: 0.0, ..Gloss::MATT };
    let (p, h) = (half, high);
    let walls = [
        ([[p, -p, 0.0], [p, p, 0.0], [p, p, h], [p, -p, h]], [-1.0, 0.0, 0.0]),
        ([[-p, -p, 0.0], [-p, p, 0.0], [-p, p, h], [-p, -p, h]], [1.0, 0.0, 0.0]),
        ([[-p, p, 0.0], [p, p, 0.0], [p, p, h], [-p, p, h]], [0.0, -1.0, 0.0]),
        ([[-p, -p, 0.0], [p, -p, 0.0], [p, -p, h], [-p, -p, h]], [0.0, 1.0, 0.0]),
    ];
    faces_of(&mut scene, &walls, (texture, mirror));
    scene
}

/// The sun that comes down the pipe of mirrors of [`pipe`] to the floor in it, for each of the sun's own on the floor in
/// the open: all of it, as perfect mirrors give back all, however many of them it takes.
fn piped(renderer: &mut Renderer, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    let looking = |x: f32, y: f32| {
        let from = [x, y, PIPE_HIGH + 50.0];
        facing(from, [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.025; 2])
    };
    let scene = pipe();
    let seen = light(renderer, &scene, looking(0.0, 0.0))?;
    let inside = mean(seen.iter().copied());
    counted(renderer, "a pipe of mirrors", say)?;
    if let Some(folder) = std::env::var_os("SPECTER_PICTURES").map(std::path::PathBuf::from) {
        save(&folder.join("pipe_inside.png"), &seen)?;
        // (from aside and above, all of it; and lower pipes, with fewer mirrors on the way)
        let aside = look([[-500.0, -700.0, 900.0], [0.0, 0.0, 150.0]], 0.5);
        save(&folder.join("pipe_aside.png"), &light(renderer, &scene, aside)?)?;
        counted(renderer, "a pipe of mirrors, from aside", say)?;
        // (SPECTER_PIPES: others, as high:half wide, by commas)
        let others: Vec<(f32, f32)> = std::env::var("SPECTER_PIPES")
            .ok()
            .map(|all| {
                all.split(',')
                    .filter_map(|one| one.split_once(':'))
                    .filter_map(|(h, p)| Some((h.parse().ok()?, p.parse().ok()?)))
                    .collect()
            })
            .unwrap_or_else(|| vec![(30.0, PIPE), (100.0, PIPE)]);
        for (high, half) in others {
            let low = pipe_of(high, half);
            let from = [0.0, 0.0, high + 50.0];
            let near = facing(from, [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.25 * half / PIPE; 2]);
            let seen = light(renderer, &low, near)?;
            save(&folder.join(format!("pipe_{high}_{half}.png")), &seen)?;
            counted(renderer, &format!("a pipe of mirrors {high} high, {half} wide"), say)?;
            println!("      {high} high, {half} wide: {:.4?} inside", mean(seen.iter().copied()));
        }
    }
    let open = mean(light(renderer, &scene, looking(0.0, PIPE_APART))?.iter().copied());
    let what = "the sun a pipe of mirrors brings down to the floor, for each of its own";
    say(what, times(inside, open), [1.0; 3], 0.03);
    Ok(())
}

/// So many frames of a scene, each on its own, after so many to settle.
fn each_of(
    renderer: &mut Renderer,
    scene: &Scene,
    camera: Camera,
    settle: u32,
    frames: u32,
) -> Result<Vec<Vec<[f32; 3]>>, Box<dyn std::error::Error>> {
    let scene = renderer.store().load(scene)?;
    renderer.show(Some(scene));
    let shot = Shot { camera, width: WIDTH, height: HEIGHT, view: View::Color };
    let mut all = Vec::new();
    for frame in 0..settle + frames {
        renderer.still(&shot, Game::default())?;
        if frame >= settle {
            let pixels = renderer.light()?.1;
            all.push(pixels.iter().map(|one| [0, 1, 2].map(|i| one[i] / GAME_WHITE)).collect());
        }
    }
    Ok(all)
}

/// The brightest mean of 3 by 3 pixels, of each colour, of those that `seen` keeps, all of them.
fn peak(pixels: &[[f32; 3]], seen: &dyn Fn(usize) -> bool) -> [f32; 3] {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let mut best = [0.0f32; 3];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            if !(0..9).all(|k| seen((y + k / 3 - 1) * w + x + k % 3 - 1)) {
                continue;
            }
            let around = (0..9).map(|k| pixels[(y + k / 3 - 1) * w + x + k % 3 - 1]);
            let one = mean(around);
            if one.iter().sum::<f32>() > best.iter().sum::<f32>() {
                best = one;
            }
        }
    }
    best
}

/// What lamps throw that is bent or mirrored: through calm water (the fast way and the slow way), off a mirror, through a
/// ball of glass, and as one moves.
fn lamped(
    renderer: &mut Renderer,
    slow: &mut Renderer,
    say: Say,
) -> Result<(), Box<dyn std::error::Error>> {
    lamp_calm(renderer, "the fast way", say)?;
    lamp_calm(slow, "the slow way", say)?;
    lamp_mirrored(renderer, say)?;
    let mut scene = lens();
    scene.sun = None;
    scene.lamps = vec![lens_lamp()];
    gathered(renderer, slow, scene, "of a lamp", say)?;
    lamp_moves(renderer, say)
}

/// Whether a pixel of a picture from `camera` sees the ball of glass of [`lens`], or is within a unit of it.
fn sees_lens(camera: Camera, pixel: usize) -> bool {
    let at = |place: u32, size: u32| (place as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    let (x, y) = (pixel as u32 % WIDTH, pixel as u32 / WIDTH);
    let [a, b] = [at(x, WIDTH) * camera.tangent[0], -at(y, HEIGHT) * camera.tangent[1]];
    let way: [f32; 3] =
        std::array::from_fn(|i| camera.forward[i] + camera.right[i] * a + camera.up[i] * b);
    let length = way.iter().map(|part| part * part).sum::<f32>().sqrt();
    let towards = lens().sun.map_or([0.0, 0.0, 1.0], |sun| sun.towards);
    let to: [f32; 3] = std::array::from_fn(|i| towards[i] * LENS_FOCUS * LENS - camera.position[i]);
    let along = to.iter().zip(way).map(|(a, b)| a * b / length).sum::<f32>();
    let square = to.iter().map(|part| part * part).sum::<f32>() - along * along;
    along > 0.0 && square < (LENS + 1.0) * (LENS + 1.0)
}

/// Whether a pixel of a picture from `camera` sees the floor within [`LENS`] of the middle of where the ball of glass of
/// [`lens`] gathers light.
fn near_spot(camera: Camera, pixel: usize) -> bool {
    let at = |place: u32, size: u32| (place as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    let (x, y) = (pixel as u32 % WIDTH, pixel as u32 / WIDTH);
    let [a, b] = [at(x, WIDTH) * camera.tangent[0], -at(y, HEIGHT) * camera.tangent[1]];
    let way: [f32; 3] =
        std::array::from_fn(|i| camera.forward[i] + camera.right[i] * a + camera.up[i] * b);
    if way[2] >= 0.0 {
        return false;
    }
    let far = -camera.position[2] / way[2];
    let [x, y] = [0, 1].map(|i| camera.position[i] + way[i] * far);
    x * x + y * y < LENS * LENS
}

/// Whether a pixel of a picture from `camera` sees the floor where the ball of glass of [`lens`] stands between it and
/// the light of `scene` (its lamp, else the sun), as far as the ball is wide and a little more: its shade, where all
/// light comes through the ball, as paths bring it.
fn in_shade(camera: Camera, pixel: usize, scene: &Scene) -> bool {
    let at = |place: u32, size: u32| (place as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    let (x, y) = (pixel as u32 % WIDTH, pixel as u32 / WIDTH);
    let [a, b] = [at(x, WIDTH) * camera.tangent[0], -at(y, HEIGHT) * camera.tangent[1]];
    let way: [f32; 3] =
        std::array::from_fn(|i| camera.forward[i] + camera.right[i] * a + camera.up[i] * b);
    if way[2] >= 0.0 {
        return false;
    }
    let far = -camera.position[2] / way[2];
    let floor: [f32; 3] = std::array::from_fn(|i| camera.position[i] + way[i] * far);
    let towards = lens().sun.map_or([0.0, 0.0, 1.0], |sun| sun.towards);
    let middle = towards.map(|part| part * LENS_FOCUS * LENS);
    let to_light: [f32; 3] = match scene.lamps.first() {
        Some(lamp) => std::array::from_fn(|i| lamp.position[i] - floor[i]),
        None => towards,
    };
    let length = to_light.iter().map(|part| part * part).sum::<f32>().sqrt();
    let to: [f32; 3] = std::array::from_fn(|i| middle[i] - floor[i]);
    let along = to.iter().zip(to_light).map(|(a, b)| a * b / length).sum::<f32>();
    let square = to.iter().map(|part| part * part).sum::<f32>() - along * along;
    along > 0.0 && square < (LENS + 1.0) * (LENS + 1.0)
}

/// The eye that looks at the floor under the ball of glass of [`lens`].
fn lens_eye() -> Camera {
    let from = [-100.0f32, 0.0, 70.0];
    let length = (from[0] * from[0] + from[2] * from[2]).sqrt();
    facing(from, [-from[0] / length, 0.0, -from[2] / length], [0.0, -1.0, 0.0], [0.33, 0.19])
}

/// How far from the middle of the ball of glass of [`lens`] a lamp hangs, in its halves, on the side of the sun (so
/// that it gathers the lamp's light into a spot beyond the floor, which the floor cuts as a disc); how wide the lamp is,
/// half of it; and how far a lamp moves at once in [`lamp_moves`].
const LAMP_FROM_LENS: f32 = 4.0;
const LAMP_RADIUS: f32 = 1.0;
const LAMP_MOVES: f32 = 35.0;

/// The ball of glass of [`lens`] with no sun, and a lamp over it, as bright on the floor under it as the sun there.
fn lens_lamp() -> Lamp {
    let towards = lens().sun.map_or([0.0, 0.0, 1.0], |sun| sun.towards);
    let position = towards.map(|part| part * (LENS_FOCUS + LAMP_FROM_LENS) * LENS);
    let far = (LENS_FOCUS + LAMP_FROM_LENS) * LENS;
    Lamp { position, radius: LAMP_RADIUS, ..lamp(0.0, 10.0 * far * far) }
}

/// The light a ball of glass gathers into a spot on the floor, of the sun or a lamp: how much it changes from frame to
/// frame where nothing moves (its noise), how bright the spot is at its brightest and how much light there is in all,
/// each beside the slow way, which sends 64 times as many paths and adds all frames up.
fn gathered(
    renderer: &mut Renderer,
    slow: &mut Renderer,
    scene: Scene,
    what: &str,
    say: Say,
) -> Result<(), Box<dyn std::error::Error>> {
    let camera = lens_eye();
    let frames = each_of(renderer, &scene, camera, 120, 16)?;
    counted(renderer, &format!("a ball of glass, {what}"), say)?;
    let count = frames.len() as f32;
    let pixels = frames[0].len();
    let still: Vec<[f32; 3]> = (0..pixels)
        .map(|at| std::array::from_fn(|i| frames.iter().map(|one| one[at][i]).sum::<f32>() / count))
        .collect();
    let (mut changes, mut all) = (0.0f64, 0.0f64);
    // (and of that, how much is where the ball is seen, near where it gathers light, and elsewhere: where the noise is;
    // and how much is where the ball decides the light, seen or in its shade, where paths bring it)
    let mut parts = [0.0f64; 3];
    let (mut ball_changes, mut shade_changes, mut shade_all) = (0.0f64, 0.0f64, 0.0f64);
    let mut apart_each = vec![0.0f32; pixels];
    for at in 0..pixels {
        let middle: f32 = still[at].iter().sum();
        let apart: f32 =
            frames.iter().map(|one| (one[at].iter().sum::<f32>() - middle).powi(2)).sum::<f32>()
                / count;
        changes += f64::from(apart.sqrt());
        all += f64::from(middle);
        let part = if sees_lens(camera, at) {
            0
        } else if near_spot(camera, at) {
            1
        } else {
            2
        };
        parts[part] += f64::from(apart.sqrt());
        apart_each[at] = apart.sqrt();
        let shade = part != 0 && in_shade(camera, at, &scene);
        if shade {
            shade_changes += f64::from(apart.sqrt());
            shade_all += f64::from(middle);
        }
        if part != 2 || shade {
            ball_changes += f64::from(apart.sqrt());
        }
    }
    let noise = (changes / all.max(1e-12)) as f32;
    let by_ball = (ball_changes / all.max(1e-12)) as f32;
    let shaded = (shade_changes / shade_all.max(1e-12)) as f32;
    let shares = parts.map(|part| (part / changes.max(1e-12)) as f32);
    println!(
        "      {what}: of the noise {:.2} where the ball is seen, {:.2} near its spot, {:.2} elsewhere",
        shares[0], shares[1], shares[2]
    );
    let right = light_over(slow, &scene, camera, 4 * FRAMES)?;
    // (of the floor only, and only near where the ball gathers light: not where the ball itself is seen, with the sun or
    // the lamp it mirrors, nor the odd bright pixel of the slow way far from it)
    let floor = |pixel: usize| !sees_lens(camera, pixel) && near_spot(camera, pixel);
    let [found, wanted] = [peak(&still, &floor), peak(&right, &floor)];
    if let Some(folder) = std::env::var_os("SPECTER_PICTURES").map(std::path::PathBuf::from) {
        let name = what.replace(' ', "_");
        // (how much each pixel changes from frame to frame, 1 where that is a fifth of the light on the whole)
        let mean = (all / pixels as f64) as f32;
        let changing: Vec<[f32; 3]> =
            apart_each.iter().map(|apart| [apart / (0.2 * mean).max(1e-12); 3]).collect();
        save(&folder.join(format!("lens_{name}_noise.png")), &changing)?;
        for (kind, pixels) in [("live", &still), ("slow", &right)] {
            save(&folder.join(format!("lens_{name}_{kind}.png")), pixels)?;
            let dim: Vec<[f32; 3]> = pixels.iter().map(|one| one.map(|part| part / 16.0)).collect();
            save(&folder.join(format!("lens_{name}_{kind}_dim.png")), &dim)?;
        }
    }
    println!(
        "      {what}: noise {noise:.4} of all light, {by_ball:.4} where the ball decides it, {shaded:.4} of that in its shade; brightest {found:.3?}, the slow way {wanted:.3?}"
    );
    // (where the ball decides the light: where it is seen, near its spot and in its shade, as a share of all light. Where
    // the light falls straight it changes by the plain paths of the eye, which the denoiser takes away, not by these
    // paths; and in the shade there is light from all round too. 1 less that is to be 1, give or take 0.03)
    say(
        &format!("how steady the light a ball of glass decides is from frame to frame, {what}"),
        [1.0 - by_ball; 3],
        [1.0; 3],
        0.03,
    );
    say(
        &format!(
            "the brightest of the spot a ball of glass gathers {what} into, beside the slow way"
        ),
        found,
        wanted,
        0.1,
    );
    say(
        &format!("all light seen under a ball of glass, {what}, beside the slow way"),
        mean(still.iter().copied()),
        mean(right.iter().copied()),
        0.02,
    );
    Ok(())
}

/// The last `kept` of `count` frames of what is shown, with the game's lamps.
fn game_frames(
    renderer: &mut Renderer,
    shot: &Shot,
    lamps: &[Lamp],
    count: u32,
    kept: u32,
) -> Result<Vec<Vec<[f32; 3]>>, Box<dyn std::error::Error>> {
    let mut all = Vec::new();
    for frame in 0..count {
        renderer.still(shot, Game { lamps, ..Game::default() })?;
        if frame + kept >= count {
            let pixels = renderer.light()?.1;
            all.push(pixels.iter().map(|one| [0, 1, 2].map(|i| one[i] / GAME_WHITE)).collect());
        }
    }
    Ok(all)
}

/// The mean of each pixel over frames.
fn still_of(frames: &[Vec<[f32; 3]>]) -> Vec<[f32; 3]> {
    let count = frames.len() as f32;
    (0..frames[0].len())
        .map(|at| std::array::from_fn(|i| frames.iter().map(|one| one[at][i]).sum::<f32>() / count))
        .collect()
}

/// A lamp of the game moves at once, aside of the ball of glass of [`lens`]: the spot it gathers moves with it. Within
/// two frames as good as all of its light is at the new place, and as good as none at the old one.
fn lamp_moves(renderer: &mut Renderer, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = lens();
    scene.sun = None;
    let loaded = renderer.store().load(&scene)?;
    renderer.show(Some(loaded));
    let shot = Shot { camera: lens_eye(), width: WIDTH, height: HEIGHT, view: View::Color };
    let before = lens_lamp();
    let mut after = lens_lamp();
    after.position[1] += LAMP_MOVES;
    let was = still_of(&game_frames(renderer, &shot, std::slice::from_ref(&before), 120, 16)?);
    let soon = game_frames(renderer, &shot, std::slice::from_ref(&after), 2, 2)?;
    let now = still_of(&game_frames(renderer, &shot, std::slice::from_ref(&after), 120, 16)?);
    let sum = |one: &[f32; 3]| one.iter().sum::<f32>();
    let most = was.iter().chain(&now).map(sum).fold(0.0, f32::max);
    // Where the spot was and not now, and where it is now and was not
    let left: Vec<usize> =
        (0..was.len()).filter(|&at| sum(&was[at]) - sum(&now[at]) > 0.2 * most).collect();
    let came: Vec<usize> =
        (0..was.len()).filter(|&at| sum(&now[at]) - sum(&was[at]) > 0.2 * most).collect();
    let over = |pixels: &[[f32; 3]], at: &[usize]| {
        at.iter().map(|&at| f64::from(sum(&pixels[at]))).sum::<f64>()
    };
    for (frame, seen) in soon.iter().enumerate() {
        let stays = (over(seen, &left) - over(&now, &left))
            / (over(&was, &left) - over(&now, &left)).max(1e-12);
        let comes = (over(seen, &came) - over(&was, &came))
            / (over(&now, &came) - over(&was, &came)).max(1e-12);
        println!(
            "      {} frame(s) after a lamp moved {LAMP_MOVES} units: {:.3} of its spot's light still at the old \
             place ({} pixels), {:.3} at the new ({} pixels)",
            frame + 1,
            stays,
            left.len(),
            comes,
            came.len()
        );
        if frame + 1 == 2 {
            // (with too few pixels to tell, it is wrong too)
            let few = left.len().min(came.len()) < 20;
            let [stays, comes] = if few { [1.0, 0.0] } else { [stays as f32, comes as f32] };
            say(
                "light a lamp's spot leaves where it was, 2 frames after the lamp moved",
                [1.0 - stays; 3],
                [1.0; 3],
                0.1,
            );
            say("light it brings where it is now, by then", [comes; 3], [1.0; 3], 0.1);
        }
    }
    Ok(())
}

/// How high a lamp hangs over calm water in [`lamp_calm`], in meters.
const LAMP_OVER: f32 = 4.0;

/// A lamp straight over calm pure water, and its light on the dark floor under it, right below, seen from within the
/// water, beside the same in air: through the surface goes what exact Fresnel lets in, as it falls upright, spread as
/// if the floor were as far under the water as the water is deep over n (the light bends towards upright on the way in,
/// so it spreads less beyond), less what the water takes on the way down and up to the eye; seen n squared less bright
/// from within it. The lamp's light that would have come straight through the water is not counted again.
fn lamp_calm(
    renderer: &mut Renderer,
    way: &str,
    say: Say,
) -> Result<(), Box<dyn std::error::Error>> {
    lamp_calm_at(renderer, way, DEEP_FLOOR, EYE_OVER, say)
}

/// The same, with the floor `deep` metres under the water and the eye `eye` metres over the floor.
fn lamp_calm_at(
    renderer: &mut Renderer,
    way: &str,
    deep: f32,
    eye: f32,
    say: Say,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut dry = Scene { units_per_meter: 40.0, ..Scene::default() };
    let meter = dry.units_per_meter;
    let (wide, floor, dark) = (4000.0, -deep * meter, 20);
    sheet(&mut dry, floor, wide, true, {
        let (texture, material) = material([dark; 3], 0);
        (Some(texture), material)
    });
    let over = LAMP_OVER * meter;
    // (as bright on the floor in air as the sun in `calm`)
    let strength = 10.0 * (over - floor) * (over - floor);
    dry.lamps = vec![Lamp { radius: LAMP_RADIUS, ..lamp(over, strength) }];
    let mut wet = dry.clone();
    water(&mut wet, 0.0, wide, [0.0; 3], 1e9);
    let from = [0.0, 0.0, floor + eye * meter];
    let camera = facing(from, [0.0, 0.0, -1.0], [0.0, -1.0, 0.0], [16.0 / 90.0, 0.1]);
    let [dry, wet] = [dry, wet].map(|scene| light(renderer, &scene, camera));
    counted(renderer, &format!("a lamp over calm water, {way}"), say)?;
    let (each_dry, each_wet) = (dry?, wet?);
    let [dry, wet] = [mean(each_dry.iter().copied()), mean(each_wet.iter().copied())];
    let white = spectral::light([1.0; 3]);
    let ground = spectral::surface([linear(dark); 3]);
    let n = optics::WATER.n[4];
    let spread = ((LAMP_OVER + deep) / (LAMP_OVER + deep / n)).powi(2);
    let lets = (1.0 - optics::dielectric(1.0, n)) / (n * n) * spread;
    let seen = |band: usize| white[band] * ground[band];
    let through =
        |band: usize| seen(band) * lets * (-optics::WATER.takes[band] * (deep + eye)).exp();
    let [right, all] = [
        spectral::color(&std::array::from_fn(through)),
        spectral::color(&std::array::from_fn(seen)),
    ];
    let found = std::array::from_fn(|i| wet[i] / dry[i].max(1e-12));
    let right = std::array::from_fn(|i| right[i] / all[i]);
    let what = format!("a lamp {LAMP_OVER} m over calm water {deep} m deep, under it, {way}");
    // (pixel by pixel, beside what is right: grey where it is, a quarter brighter for each tenth more)
    if let Some(folder) = std::env::var_os("SPECTER_PICTURES").map(std::path::PathBuf::from) {
        let want = (right[0] + right[1] + right[2]) / 3.0;
        let each: Vec<f32> = each_dry
            .iter()
            .zip(&each_wet)
            .map(|(d, w)| {
                w.iter().sum::<f32>() / d.iter().sum::<f32>().max(1e-12) / want.max(1e-12)
            })
            .collect();
        let high = each.iter().filter(|&&one| one > 1.05).count();
        let low = each.iter().filter(|&&one| one < 0.95).count();
        println!(
            "      {deep} m, {way}: {high} pixels 5% too bright, {low} 5% too dark, of {}",
            each.len()
        );
        let shown: Vec<[f32; 3]> =
            each.iter().map(|&one| [((one - 1.0) * 2.5 + 0.5).clamp(0.0, 1.0); 3]).collect();
        let name = format!("lampwater_{}_{deep}.png", way.replace(' ', "_"));
        save(&folder.join(name), &shown)?;
    }
    say(&what, found, right, 0.02);
    Ok(())
}

/// Where a lamp hangs over the floor before the wall of [`lamp_mirrored`], and how bright it is.
const MIRRORED_LAMP: [f32; 3] = [40.0, 0.0, 60.0];
const MIRRORED_STRENGTH: f32 = 900_000.0;

/// A lamp over a mirror on the floor before a wall, and the wall beside it, with or without the mirror; or only a lamp
/// as far under the floor as that one is over it, the one an eye sees in the mirror.
fn lamp_wall(mirror: bool, under: bool) -> Scene {
    let mut scene = Scene { units_per_meter: 40.0, ..Scene::default() };
    let x = -WALL;
    let wall = [[x, -400.0, -100.0], [x, 400.0, -100.0], [x, 400.0, 600.0], [x, -400.0, 600.0]];
    faces(&mut scene, &[(wall, [1.0, 0.0, 0.0])], [180; 3]);
    if mirror {
        let (texture, mut material) = material([0; 3], 0);
        material.gloss = Gloss { reflects: 1.0, rough: 0.0, ..Gloss::MATT };
        sheet(&mut scene, 0.0, THROWER, true, (Some(texture), material));
    }
    let [a, b, c] = MIRRORED_LAMP;
    let position = [a, b, if under { -c } else { c }];
    scene.lamps = vec![Lamp { position, radius: LAMP_RADIUS, ..lamp(0.0, MIRRORED_STRENGTH) }];
    scene
}

/// What a mirror on the floor throws of a lamp onto a wall, beside the lamp's own light there, is all the light of the
/// lamp an eye sees in the mirror: of one as far under the floor, where the way from the wall to that one crosses the
/// mirror.
fn lamp_mirrored(renderer: &mut Renderer, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    let from = [BEFORE_WALL - WALL, 0.0, EYE_HIGH];
    let camera = facing(from, [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], SEES);
    let with = light(renderer, &lamp_wall(true, false), camera)?;
    counted(renderer, "a lamp over a mirror before a wall", say)?;
    let without = light(renderer, &lamp_wall(false, false), camera)?;
    let under = light(renderer, &lamp_wall(false, true), camera)?;
    // The pixels whose place on the wall sees the lamp under the floor through the mirror, not near its edges
    let at = |place: u32, size: u32| (place as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    let inside = |pixel: usize| {
        let (x, y) = (pixel as u32 % WIDTH, pixel as u32 / WIDTH);
        let wall = [
            -WALL,
            BEFORE_WALL * SEES[0] * at(x, WIDTH),
            EYE_HIGH - BEFORE_WALL * SEES[1] * at(y, HEIGHT),
        ];
        let image = [MIRRORED_LAMP[0], MIRRORED_LAMP[1], -MIRRORED_LAMP[2]];
        let part = wall[2] / (wall[2] - image[2]);
        let cross: [f32; 2] = std::array::from_fn(|i| wall[i] + (image[i] - wall[i]) * part);
        wall[2] > 0.0 && cross.iter().all(|side| side.abs() < THROWER - 5.0)
    };
    let kept: Vec<usize> = (0..with.len()).filter(|&pixel| inside(pixel)).collect();
    let thrown =
        mean(kept.iter().map(|&pixel| std::array::from_fn(|i| with[pixel][i] - without[pixel][i])));
    let seen = mean(kept.iter().map(|&pixel| under[pixel]));
    println!("      {} pixels see the lamp in the mirror", kept.len());
    say(
        "a lamp's light a mirror on the floor throws onto a wall, beside the lamp seen in it",
        times(thrown, seen),
        [1.0; 3],
        0.03,
    );
    Ok(())
}

/// How far the ColorChecker is from the camera of [`charted`], how wide each of its squares is, and how far apart they are.
const CHART: f32 = 80.0;
const CHART_HALF: f32 = 8.0;
const CHART_APART: f32 = 20.0;

/// The 24 colours of the ColorChecker (ISO 17321-1, as Ohta measured them), each as light as it reflects of each
/// wavelength, every 5 nm from 380 to 780: data/colour/colorchecker.csv.
fn colorchecker() -> Vec<(String, Vec<f64>)> {
    let file = include_str!("../../../../data/colour/colorchecker.csv");
    let mut lines = file.lines();
    let names: Vec<String> =
        lines.next().unwrap_or_default().split(',').skip(1).map(str::to_owned).collect();
    let rows: Vec<Vec<f64>> = lines
        .map(|line| line.split(',').skip(1).filter_map(|n| n.trim().parse().ok()).collect())
        .collect();
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            (name.clone(), rows.iter().map(|row| row.get(i).copied().unwrap_or(0.0)).collect())
        })
        .collect()
}

/// CIE 1931 XYZ of a reflectance (every 5 nm from 380 to 780) under a light (a function of the wavelength in nm), a
/// perfect white being Y = 1.
fn seen_under(reflects: &[f64], light: &dyn Fn(f64) -> f64) -> [f64; 3] {
    let file = include_str!("../../../../data/spectral/cie.csv");
    let (mut xyz, mut white) = ([0.0; 3], 0.0);
    for (line, reflects) in file.lines().skip(1).zip(reflects) {
        let row: Vec<f64> = line.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        let power = light(row[0]);
        for (i, part) in xyz.iter_mut().enumerate() {
            *part += row[1 + i] * power * reflects;
        }
        white += row[2] * power;
    }
    xyz.map(|part| part / white)
}

/// Daylight D65, relative (CIE), at a wavelength in nm, from data/spectral/cie.csv.
fn d65(nm: f64) -> f64 {
    let file = include_str!("../../../../data/spectral/cie.csv");
    file.lines()
        .skip(1)
        .map(|line| line.split(',').filter_map(|n| n.trim().parse().ok()).collect::<Vec<f64>>())
        .find(|row| (row[0] - nm).abs() < 0.5)
        .map_or(0.0, |row| row[4])
}

/// Greys under the ColorChecker of [`chart`], from nearly black to nearly white.
const GREYS: [f32; 6] = [0.0004, 0.002, 0.01, 0.05, 0.25, 0.8];

/// The ColorChecker, as it looks in daylight (D65, the screen's own white): each colour as a square of its own, 6 across
/// and 4 down, facing the camera, of what it looks like as linear sRGB (but for what lies beyond what sRGB has: a
/// surface has no less than nothing of a colour); and a row of [`GREYS`] under it. Also what each colour looks like (CIE
/// XYZ, white Y = 1).
fn chart() -> (Scene, Vec<Square>) {
    let mut scene = Scene { units_per_meter: 40.0, ..Scene::default() };
    let to_xyz = specter_core::display::srgb_to_xyz();
    let to_srgb =
        specter_core::display::inverse(&to_xyz).unwrap_or(specter_core::display::IDENTITY);
    let white = specter_core::display::apply(&to_xyz, [1.0; 3]);
    let daylight = seen_under(&[1.0; 81], &d65);
    let mut seen = Vec::new();
    let colours = colorchecker().into_iter().map(|(name, reflects)| {
        let xyz = seen_under(&reflects, &d65);
        (name, std::array::from_fn(|i| xyz[i] * white[i] / daylight[i]))
    });
    let greys = GREYS.iter().map(|grey| {
        (
            format!("grey {grey}"),
            [f64::from(*grey) * white[0], f64::from(*grey), f64::from(*grey) * white[2]],
        )
    });
    for (number, (name, xyz)) in colours.chain(greys).enumerate() {
        let xyz: [f64; 3] = xyz;
        let rgb =
            specter_core::display::apply(&to_srgb, xyz).map(|part| part.clamp(0.0, 1.0) as f32);
        let rgb = if number >= 24 { [GREYS[number - 24]; 3] } else { rgb };
        // (a tint is as a texture holds a colour: encoded the sRGB way)
        let encoded = rgb.map(|part| {
            if part <= 0.0031308 { part * 12.92 } else { 1.055 * part.powf(1.0 / 2.4) - 0.055 }
        });
        let [y, z] = chart_place(number);
        let mesh = scene.meshes.len() as u32;
        let (texture, mut material) = material([255; 3], 0);
        (material.base, material.tint) = (Some(mesh), encoded);
        let vertices = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| Vertex {
            position: [CHART, y + CHART_HALF * a, z + CHART_HALF * b],
            normal: [-1.0, 0.0, 0.0],
            uv: [0.5; 2],
            second: 0.0,
        });
        scene.meshes.push(Mesh {
            name: name.clone(),
            vertices: vertices.to_vec(),
            indices: vec![0, 2, 1, 0, 3, 2],
            parts: vec![Part { material: mesh, first_index: 0, indices: 6 }],
            ..Mesh::default()
        });
        let transform = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        scene.instances.push(Instance { mesh, transform, layer: Layer::World });
        scene.textures.push(texture);
        scene.materials.push(material);
        seen.push((name, xyz, rgb));
    }
    (scene, seen)
}

/// A square of [`chart`]: its name, what it looks like (CIE XYZ, white Y = 1), and as linear sRGB.
type Square = (String, [f64; 3], [f32; 3]);

/// Where the middle of a square of the ColorChecker is, across (y) and up (z): row by row from the top left, as it is
/// held up.
fn chart_place(number: usize) -> [f32; 2] {
    let (across, down) = ((number % 6) as f32, (number / 6) as f32);
    [(2.5 - across) * CHART_APART, (2.0 - down) * CHART_APART]
}

/// The ColorChecker of [`chart`], its colours as they are (the plain view, without light), on the screen the sRGB standard
/// has in mind: what the screen gives for the finished picture's codes, averaged over the middle of each square, beside
/// what each colour looks like. And whether its greys are grey in every pixel.
fn charted(renderer: &mut Renderer, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    let (scene, seen) = chart();
    let scene = renderer.store().load(&scene)?;
    renderer.show(Some(scene));
    let tangent = 0.75;
    let camera = Camera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        right: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        tangent: [16.0 / 9.0 * tangent, tangent],
    };
    let shot = Shot { camera, width: WIDTH, height: HEIGHT, view: View::Plain };
    let mut codes = Vec::new();
    for _ in 0..4 {
        codes = renderer.still(&shot, Game::default())?;
    }
    if let Some(folder) = std::env::var_os("SPECTER_PICTURES") {
        let mut file = format!("P6 {WIDTH} {HEIGHT} 255\n").into_bytes();
        file.extend(codes.chunks(4).flat_map(|pixel| pixel[..3].to_vec()));
        std::fs::write(std::path::Path::new(&folder).join("chart.ppm"), file)?;
    }
    let tables = Tables::new(&specter_core::display::Display::assumed(), Viewing::default());
    let (width, light) = renderer.light()?;
    let mut input_off = 0.0f32;
    let to_xyz = specter_core::display::srgb_to_xyz();
    let white = specter_core::display::apply(&to_xyz, [1.0; 3]);
    let (mut sum, mut worst) = (0.0, (0.0f64, String::new()));
    // (of the greys: pixels not grey, how far from grey their light was, and pixels not as their light says)
    let (mut not_grey, mut spread, mut unlike, mut greys) = (0, 0.0f32, 0, 0);
    for (number, (name, xyz, rgb)) in seen.iter().enumerate() {
        let [y, z] = chart_place(number);
        let pixel = |along: f32, of: u32, tangent: f32| along / (CHART * tangent) * of as f32 / 2.0;
        let (middle_x, middle_y) = (
            WIDTH as f32 / 2.0 - pixel(y, WIDTH, camera.tangent[0]),
            HEIGHT as f32 / 2.0 - pixel(z, HEIGHT, tangent),
        );
        let reach = (0.6 * pixel(CHART_HALF, HEIGHT, tangent)) as i32;
        let traced = light[middle_y as usize * width as usize + middle_x as usize];
        input_off = (0..3).map(|i| (traced[i] - rgb[i]).abs()).fold(input_off, f32::max);
        let (mut given, mut count) = ([0.0f64; 3], 0.0);
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (x, y) = (middle_x as i32 + dx, middle_y as i32 + dy);
                let at = 4 * (y as usize * WIDTH as usize + x as usize);
                let code = [codes[at], codes[at + 1], codes[at + 2]];
                for (i, sum) in given.iter_mut().enumerate() {
                    *sum += tables.light(i, code[i]);
                }
                count += 1.0;
                // (the greys at the bottom: the codes as the light there says, with the threshold of that pixel,
                // unless the threshold is so close to where the code changes that a rounding could change it)
                if number >= 24 && width == WIDTH {
                    greys += 1;
                    let there = light[y as usize * width as usize + x as usize];
                    let there: [f32; 3] = std::array::from_fn(|i| there[i].clamp(0.0, 1.0));
                    let most = there.iter().copied().fold(0.0, f32::max);
                    let least = there.iter().copied().fold(1.0, f32::min);
                    spread = spread.max((most - least) / most.max(1e-6));
                    not_grey += usize::from(code[0] != code[1] || code[1] != code[2]);
                    let threshold = screen::threshold(x as u32, y as u32);
                    unlike += usize::from((0..3).any(|i| {
                        let at = |threshold: f64| tables.code(i, f64::from(there[i]), threshold);
                        let (low, high) = (at(threshold - 1e-3), at(threshold + 1e-3));
                        low == high && code[i] != low
                    }));
                }
            }
        }
        let given = specter_core::display::apply(&to_xyz, given.map(|sum| sum / count));
        if number >= 24 {
            continue;
        }
        let off = screen::delta_e(screen::lab(*xyz, white), screen::lab(given, white));
        sum += off;
        if off > worst.0 {
            worst = (off, name.clone());
        }
    }
    let mean = sum / 24.0;
    let (most, name) = (worst.0, worst.1);
    println!("      (what the screen was to show of them was off by at most {input_off:.5})");
    let what = format!(
        "ColorChecker in daylight on the screen: mean ΔE2000 {mean:.3} (to be at most 1), most {most:.2} at {name} (at most 2.5)"
    );
    let found = [mean as f32, most as f32, 0.0];
    say(&what, found, [found[0].min(1.0), found[1].min(2.5), 0.0], 0.0);
    // (a grey that is not quite grey in the light may show as two codes side by side, as often as its light says)
    let what = format!(
        "ColorChecker greys on the screen, pixels not as their light says: {unlike} of {greys} ({not_grey} not grey, \
         from light up to {:.2}% from grey)",
        100.0 * spread
    );
    let found = [unlike as f32, if greys > 0 { 0.0 } else { 1.0 }, 0.0];
    say(&what, found, [0.0; 3], 0.0);
    Ok(())
}

/// The camera that sees the whole ColorChecker of [`chart`].
fn chart_camera() -> Camera {
    let tangent = 0.75;
    Camera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        right: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        tangent: [16.0 / 9.0 * tangent, tangent],
    }
}

/// The pixels in the middle of a square of [`chart`], as [`chart_camera`] sees it, by row and column.
fn chart_pixels(number: usize) -> impl Iterator<Item = usize> {
    let camera = chart_camera();
    let [y, z] = chart_place(number);
    let pixel = |along: f32, of: u32, tangent: f32| along / (CHART * tangent) * of as f32 / 2.0;
    let (middle_x, middle_y) = (
        (WIDTH as f32 / 2.0 - pixel(y, WIDTH, camera.tangent[0])) as i32,
        (HEIGHT as f32 / 2.0 - pixel(z, HEIGHT, camera.tangent[1])) as i32,
    );
    let reach = (0.6 * pixel(CHART_HALF, HEIGHT, camera.tangent[1])) as i32;
    (-reach..=reach).flat_map(move |dy| {
        (-reach..=reach).map(move |dx| ((middle_y + dy) * WIDTH as i32 + middle_x + dx) as usize)
    })
}

/// CIE illuminant A, the light of a tungsten lamp (CIE 15:2018), relative, at a wavelength in nm.
fn illuminant_a(nm: f64) -> f64 {
    const C2: f64 = 1.435e7;
    100.0 * (560.0 / nm).powi(5) * (C2 / (2848.0 * 560.0)).exp_m1() / (C2 / (2848.0 * nm)).exp_m1()
}

/// The ColorChecker of [`chart`] in the light of a tungsten lamp (CIE illuminant A) far behind the camera, as lit as a
/// room at home, all the way to the screen. Beside it, what its measured colours look like in the lamp's true light to an
/// eye standing there (`appearance::Look`: white balance and all, for the light of a white there), on the same screen.
/// The squares are given as colours, so what Specter makes of their light from those is part of what is off.
fn lamp_charted(options: Options, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    let to_xyz = specter_core::display::srgb_to_xyz();
    let to_srgb =
        specter_core::display::inverse(&to_xyz).unwrap_or(specter_core::display::IDENTITY);
    // (the lamp's colour as linear sRGB, as bright as 1)
    let lamp = specter_core::display::apply(&to_srgb, seen_under(&[1.0; 81], &illuminant_a));
    let (mut scene, _) = chart();
    // (from behind the camera and above it, so that all squares get alike of it: a white that faces it 100 cd/m2)
    let towards = [-0.9f32, 0.0, 0.436];
    let length = towards.iter().map(|part| part * part).sum::<f32>().sqrt();
    let towards = towards.map(|part| part / length);
    let strength = 0.1 * std::f32::consts::PI / -towards[0];
    scene.sun = Some(Sun {
        towards,
        strength: lamp.map(|part| part as f32 * strength),
        radius: SUN_RADIUS,
        style: 0,
    });
    let mut renderer = Renderer::new(Gpu::new(specter_testbed::device()?)?, options)?;
    let loaded = renderer.store().load(&scene)?;
    renderer.show(Some(loaded));
    let shot = Shot { camera: chart_camera(), width: WIDTH, height: HEIGHT, view: View::Color };
    let tables = Tables::new(
        &specter_core::display::Display::assumed(),
        Viewing::of(options.screen, options.room),
    );
    // (what the screen gives and the light there, as the mean of the frames once the eye got used to it)
    let count = (WIDTH * HEIGHT) as usize;
    let (mut given, mut lit) = (vec![[0.0f64; 3]; count], vec![[0.0f64; 3]; count]);
    let (frames, from) = (96, 24);
    for frame in 0..frames {
        let codes = renderer.still(&shot, Game::default())?;
        if frame >= from {
            for (sum, pixel) in given.iter_mut().zip(codes.chunks_exact(4)) {
                for (i, sum) in sum.iter_mut().enumerate() {
                    *sum += tables.light(i, pixel[i]);
                }
            }
            for (sum, one) in lit.iter_mut().zip(renderer.light()?.1) {
                for (i, sum) in sum.iter_mut().enumerate() {
                    *sum += f64::from(one[i]);
                }
            }
        }
    }
    let square = |pixels: &[[f64; 3]], number: usize| {
        let (mut sum, mut many) = ([0.0; 3], 0.0);
        for at in chart_pixels(number) {
            sum = std::array::from_fn(|i| sum[i] + pixels[at][i]);
            many += 1.0;
        }
        sum.map(|sum| sum / many / f64::from(frames - from))
    };
    // How bright a white is there: of the two lightest greys under the chart, their light over what they give back
    let brightness = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let white_there = [28, 29]
        .iter()
        .map(|number| brightness(square(&lit, *number)) / f64::from(GREYS[number - 24]))
        .sum::<f64>()
        / 2.0;
    let look = appearance::look(
        lamp.map(|part| (part * white_there) as f32),
        (0.2 * white_there) as f32,
        options.screen,
        options.room,
    );
    let white = specter_core::display::apply(&to_xyz, [1.0; 3]);
    let (mut sum, mut worst) = (0.0, (0.0f64, String::new()));
    for (number, (name, reflects)) in colorchecker().into_iter().enumerate() {
        let wanted = specter_core::display::apply(&to_srgb, seen_under(&reflects, &illuminant_a));
        let wanted = look.show(wanted.map(|part| part as f32)).map(f64::from);
        let wanted = specter_core::display::apply(&to_xyz, tables.shown_exactly(wanted));
        let shown = specter_core::display::apply(&to_xyz, square(&given, number));
        let off = screen::delta_e(screen::lab(wanted, white), screen::lab(shown, white));
        sum += off;
        if off > worst.0 {
            worst = (off, name);
        }
    }
    let mean = sum / 24.0;
    let (most, name) = worst;
    let what = format!(
        "ColorChecker under a tungsten lamp (white {white_there:.0} cd/m2), as an eye there sees it, on the screen: mean \
         ΔE2000 {mean:.2} (to be at most 2), most {most:.2} at {name}"
    );
    let found = [mean as f32, most as f32, 0.0];
    say(&what, found, [found[0].min(2.0), found[1], 0.0], 0.0);
    Ok(())
}

/// A colour for each pixel.
type Colours = Vec<[f32; 3]>;

/// What the screen shows, 1 its white, as the mean of so many frames from the first after the scene is loaded, once the
/// eye got used to it; and the light there, in candela per square meter. With a renderer of its own, the eye sees the
/// scene from its first frame on.
fn screen_over(
    options: Options,
    scene: &Scene,
    camera: Camera,
    frames: u32,
) -> Result<(Colours, Colours), Box<dyn std::error::Error>> {
    let mut renderer = Renderer::new(Gpu::new(specter_testbed::device()?)?, options)?;
    let scene = renderer.store().load(scene)?;
    renderer.show(Some(scene));
    let shot = Shot { camera, width: WIDTH, height: HEIGHT, view: View::Color };
    let count = (WIDTH * HEIGHT) as usize;
    let (mut shown, mut light) = (vec![[0.0f32; 3]; count], vec![[0.0f32; 3]; count]);
    // (the screen's codes back to its light, as the screen the renderer makes them for gives it)
    let tables = Tables::new(&specter_core::display::Display::assumed(), Viewing::default());
    let from = frames / 4;
    let each = 1.0 / (frames - from) as f32;
    for frame in 0..frames {
        let picture = renderer.still(&shot, Game::default())?;
        if frame >= from {
            for (sum, pixel) in shown.iter_mut().zip(picture.chunks_exact(4)) {
                *sum = std::array::from_fn(|i| sum[i] + tables.light(i, pixel[i]) as f32 * each);
            }
            for (sum, one) in light.iter_mut().zip(renderer.light()?.1) {
                *sum = std::array::from_fn(|i| sum[i] + one[i] * each);
            }
        }
    }
    Ok((shown, light))
}

/// The middle of a picture, so many pixels across and down.
fn middle_of(pixels: &[[f32; 3]], half: u32) -> [f32; 3] {
    let rows = HEIGHT / 2 - half..HEIGHT / 2 + half;
    mean(rows.flat_map(|y| {
        (WIDTH / 2 - half..WIDTH / 2 + half).map(move |x| pixels[(y * WIDTH + x) as usize])
    }))
}

/// A colour by its share of how bright it is: white is 1, 1, 1.
fn hue_of(c: [f32; 3]) -> [f32; 3] {
    let bright = spectral::brightness(c).max(1e-9);
    c.map(|part| part / bright)
}

/// A room of a colour lit by a lamp behind the eye, of a colour, as strong as that.
fn lamp_lit(color: [u8; 3], light: [f32; 3], strength: f32) -> Scene {
    let mut scene = room(color, 0, 6);
    let lamp = lamp(0.0, strength);
    scene.lamps = vec![Lamp {
        position: [-80.0, 0.0, 0.0],
        strength: light.map(|part| part * strength),
        ..lamp
    }];
    scene
}

/// What the screen shows, as an eye standing there would see it: `proof tone`.
fn toned(options: Options, ahead: Camera, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    fn holds(say: Say, what: &str, good: bool) {
        say(what, [f32::from(u8::from(good)); 3], [1.0; 3], 0.0);
    }
    // No light, no picture: however used to the dark the eye gets
    let mut sealed = room([255; 3], 0, 6);
    sealed.sun =
        Some(Sun { towards: [0.1, 0.2, 0.97], strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    sealed.sky = Some([1.0; 3]);
    let (shown, _) = screen_over(options, &sealed, ahead, 64)?;
    let lit = shown.iter().filter(|pixel| pixel.iter().any(|value| *value != 0.0)).count();
    say(
        &format!("sealed room on the screen, pixels not black: {lit}"),
        [lit as f32; 3],
        [0.0; 3],
        0.0,
    );

    // Greys from none to far brighter than white, to an eye used to night, dusk, a room and the sun: none stays none,
    // each brighter one up to white is shown brighter, and nothing is past the screen's white. (Brighter than white they
    // only get nearer to it, as light as each other; how bright that looks also goes with how colourful it is, which at
    // night the rods change: so there they may be shown a little darker, as no more than 2% of it)
    for adapting in [1e-3f32, 1.0, 100.0, 10_000.0] {
        let look = appearance::look([adapting / 0.2; 3], adapting, options.screen, options.room);
        let greys: Vec<f32> = (0..=64)
            .map(|step| if step == 0 { 0.0 } else { 2f32.powf((step as f32 - 48.0) / 4.0) })
            .map(|grey| spectral::brightness(look.show([grey; 3])))
            .collect();
        let rising = greys[..=48].windows(2).all(|pair| pair[1] > pair[0]);
        let mut most = 0.0f32;
        let mut fall = 0.0f32;
        for grey in &greys[48..] {
            most = most.max(*grey);
            fall = fall.max(1.0 - grey / most);
        }
        holds(
            say,
            &format!(
                "greys to an eye used to {adapting} cd/m2: none is {:.1e}, rising to white {rising}, white {:.3}, \
                 past it falling {fall:.4}, the most {most:.3}",
                greys[0], greys[48]
            ),
            greys[0] == 0.0 && rising && fall <= 0.02 && most <= 1.0,
        );
    }

    // A white room in the light of lamps of each colour of what glows by heat, and one a little green, as lit as a room
    // at home: it looks white, but for as much of the lamp's colour as an eye used to so little light keeps (CAM16's D,
    // of how bright a white surface is there; with a tenth of white more or less for all the rest)
    for (name, light) in [
        ("2200 K", [1.0, 0.3045, 0.0284]),
        ("2856 K", [1.0, 0.4497, 0.1273]),
        ("4000 K", [1.0, 0.6532, 0.3774]),
        ("6500 K", [1.0, 0.9436, 0.9928]),
        ("10000 K", [0.6099, 0.6951, 1.0]),
        ("a little green", [0.8, 1.0, 0.75]),
    ] {
        let scene = lamp_lit([230; 3], light, 500.0 / spectral::brightness(light));
        let (shown, lit) = screen_over(options, &scene, ahead, 160)?;
        let (shown, lit) = (middle_of(&shown, 20), middle_of(&lit, 20));
        let white = spectral::brightness(lit) / linear(230);
        let kept = 1.0 - appearance::degree(0.2 * white, appearance::Room::Average);
        let off = |c: [f32; 3]| hue_of(c).iter().map(|part| (part - 1.0).abs()).fold(0.0, f32::max);
        let most = kept * off(lit) + 0.1;
        let what = format!(
            "white wall in the light of {name} at {:.1} cd/m2, {:.3} off white ({:.3?}); shown {:.3} off ({:.3?}), \
             at most {most:.3}",
            spectral::brightness(lit),
            off(lit),
            hue_of(lit),
            off(shown),
            hue_of(shown)
        );
        holds(say, &what, off(shown) <= most);
    }

    // Something red on a grey wall in white light, by day, at dusk and by moonlight: the darker, the darker it is shown,
    // and greyer, and bluer
    let mut seen = Vec::new();
    for (when, strength) in [("by day", 2.0e5), ("at dusk", 20.0), ("by moonlight", 1.0)] {
        let mut scene = lamp_lit([128; 3], [1.0; 3], strength);
        let upright = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
        square(&mut scene, 40.0, [200, 40, 30], 0.0, (upright, [98.0, 10.0, 0.0]));
        let (shown, lit) = screen_over(options, &scene, ahead, 160)?;
        let (shown, lit) = (middle_of(&shown, 20), middle_of(&lit, 20));
        println!("      red {when}, at {:.4} cd/m2: shown {shown:.4?}", spectral::brightness(lit));
        seen.push((when, shown));
    }
    let bright = |c: [f32; 3]| spectral::brightness(c);
    let pale = |c: [f32; 3]| {
        let most = c[0].max(c[1]).max(c[2]);
        (most - c[0].min(c[1]).min(c[2])) / most.max(1e-9)
    };
    let blue = |c: [f32; 3]| c[2] / c[0].max(1e-9);
    for pair in seen.windows(2) {
        let ((before, was), (now, is)) = (pair[0], pair[1]);
        holds(
            say,
            &format!(
                "red {now} darker, greyer and bluer than {before}: {:.4} to {:.4}, {:.3} to {:.3} of its brightest, \
                 blue {:.3} to {:.3} of red",
                bright(was),
                bright(is),
                pale(was),
                pale(is),
                blue(was),
                blue(is)
            ),
            bright(is) < bright(was)
                && pale(is) < pale(was)
                && blue(is) > blue(was)
                && bright(is) > 0.0,
        );
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = Options::from_env();
    options.model = None;
    options.levels = Levels::Game;
    // (relief as deep as the heights say, as what it is held against is built: not as deep as players like it)
    options.depth = 1.0;
    // (the light as it is: what the eye or a lens does to it is proved apart, by `sighted`)
    options.glare = false;
    options.viewer = Viewer::Eye;
    let mut renderer = Renderer::new(Gpu::new(specter_testbed::device()?)?, options)?;
    let mut slow = Renderer::new(
        Gpu::new(specter_testbed::device()?)?,
        Options { light: Light::Truth, ..options },
    )?;
    let ahead = Camera {
        position: [-50.0, 10.0, 0.0],
        forward: [1.0, 0.0, 0.0],
        right: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        tangent: [16.0 / 9.0, 1.0],
    };
    let mut wrong = 0;
    let mut say = |what: &str, found: [f32; 3], right: [f32; 3], within: f32| {
        // (by its share, or where there is next to nothing, by what an eye could still tell; colours past what screens
        // show have parts below 0, by their size)
        let off = found.iter().zip(right).map(|(a, b)| (a - b).abs() / b.abs().max(0.05));
        let good = off.fold(0.0, f32::max) <= within;
        wrong += u32::from(!good);
        println!("{} {what}: {found:.4?}, to be {right:.4?}", if good { "ok   " } else { "WRONG" });
    };

    // (or only what the eye and a camera's lens do)
    if std::env::args().nth(1).is_some_and(|only| only == "sight") {
        sighted(options, &mut say)?;
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of them are wrong").into()) };
    }
    if std::env::args().nth(1).is_some_and(|only| only == "depth") {
        return depths(&mut renderer, &mut slow, &mut say);
    }
    // (or only what the screen is given)
    if std::env::args().nth(1).is_some_and(|only| only == "screen") {
        charted(&mut renderer, &mut say)?;
        lamp_charted(options, &mut say)?;
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of them are wrong").into()) };
    }
    // (or only what paths from the sun bring)
    // (or only colours that part)
    if std::env::args().nth(1).is_some_and(|only| only == "parts") {
        parted(options, &mut say)?;
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of them are wrong").into()) };
    }
    // (or only lamps over calm water of some depths, with colours parting and not)
    if std::env::args().nth(1).is_some_and(|only| only == "lampwater") {
        for parts in [true, false] {
            let gpu = Gpu::new(specter_testbed::device()?)?;
            let mut renderer = Renderer::new(gpu, Options { parts, ..options })?;
            for deep in [0.5f32, 2.0, 6.0] {
                let way = if parts { "parting" } else { "not parting" };
                lamp_calm_at(&mut renderer, way, deep, deep / 2.0, &mut say)?;
            }
        }
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of them are wrong").into()) };
    }
    // (or only the pipe of mirrors, with pictures where SPECTER_PICTURES says)
    if std::env::args().nth(1).is_some_and(|only| only == "pipe") {
        piped(&mut renderer, &mut say)?;
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of them are wrong").into()) };
    }
    // (or only the band a prism throws onto a wall)
    if std::env::args().nth(1).is_some_and(|only| only == "beam") {
        beamed(&mut renderer, &mut say)?;
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of them are wrong").into()) };
    }
    // (or only what the screen shows)
    if std::env::args().nth(1).is_some_and(|only| only == "tone") {
        toned(options, ahead, &mut say)?;
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of them are wrong").into()) };
    }
    if std::env::args().nth(1).is_some_and(|only| only == "caustics") {
        calm(&mut renderer, "the fast way", &mut say)?;
        calm(&mut slow, "the slow way", &mut say)?;
        unbent(options, &mut say)?;
        throws(&mut renderer, &mut slow, &mut say)?;
        beamed(&mut renderer, &mut say)?;
        gathered(&mut renderer, &mut slow, lens(), "in the sun", &mut say)?;
        gathered(&mut renderer, &mut slow, lenses(), "behind another", &mut say)?;
        piped(&mut renderer, &mut say)?;
        lamped(&mut renderer, &mut slow, &mut say)?;
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of them are wrong").into()) };
    }
    // With white all that comes back is what went in, so nothing is lost but to what shines: a part of 1 over the same
    // (the less shines, the more often all the rest goes round, and with it what the table of surfaces is off by)
    for (shines, within, frames) in [(128, 0.01, FRAMES), (26, 0.02, SETTLED)] {
        let furnace = light_over(&mut renderer, &room([255; 3], shines, 6), ahead, frames)?;
        let mean = mean(furnace.iter().copied());
        say(&format!("white room, {shines}/255 of it shining"), mean, [1.0; 3], within);
    }
    if std::env::args().nth(1).is_some_and(|only| only == "white") {
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of them are wrong").into()) };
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
    // A clear pane in it, leaning so that it is looked at by `upright`, gives back and lets through all but what the glass
    // takes on the way: as measured of window glass 4 mm thick, which is what a pane is taken to be when nothing says more
    for (upright, within) in [(1.0f32, 0.005), (0.5, 0.01)] {
        let mut white = room([255; 3], 128, 6);
        let aside = (1.0 - upright * upright).sqrt();
        let lean = [[aside, 0.0, upright], [0.0, 1.0, 0.0], [-upright, 0.0, aside]];
        square(&mut white, 12.0, [255; 3], 0.0, (lean, [-20.0, 10.0, 0.0]));
        let pane = &mut white.materials[1];
        (pane.blend, pane.alpha, pane.gloss) = (Blend::Alpha, 0.0, Gloss::GLASS);
        let seen = light(&mut renderer, &white, ahead)?;
        let spots = (0..16).flat_map(|y| (0..16).map(move |x| (x, y)));
        let found = mean(
            spots.map(|(x, y)| seen[((HEIGHT / 2 - 8 + y) * WIDTH + WIDTH / 2 - 8 + x) as usize]),
        );
        let (back, through) = optics::WINDOW.pane(upright, 0.004);
        let right = spectral::color(&std::array::from_fn(|band| back[band] + through[band]));
        say(&format!("a clear pane in it, looked at by {upright}"), found, right, within);
    }
    // White water in the white room, looked at from above it and from under it: what its surface gives back, what gets
    // through bent, what it takes and what its depths give back, as the slow way shows them. (It does not stay white:
    // pure water takes red, and gives none of it back)
    let slant = std::f32::consts::FRAC_1_SQRT_2;
    for (name, from, forward) in [
        ("above", [-50.0, 10.0, 0.0], [slant, 0.0, -slant]),
        ("under", [-50.0, 10.0, -70.0], [slant, 0.0, slant]),
    ] {
        let mut white = room([255; 3], 128, 6);
        water(&mut white, -40.0, HALF, [1.0; 3], 120.0);
        let camera = facing(from, forward, [0.0, -1.0, 0.0], [16.0 / 9.0, 1.0]);
        let found = mean(light(&mut renderer, &white, camera)?.iter().copied());
        let right = mean(light(&mut slow, &white, camera)?.iter().copied());
        say(
            &format!("white water in the white room, from {name} it, beside the slow way"),
            found,
            right,
            0.02,
        );
    }
    // Looking straight down into deep water over a black floor, under a white light that fills all above it: its surface
    // gives back what Fresnel says, and of what gets in, its depths give back what two streams of light say of what is
    // dissolved in it (optics::gives_back), before the light gets down to the floor; as the eye sees it and the slow way
    {
        let mut pool = Scene { units_per_meter: 40.0, ..Scene::default() };
        let (wide, deep, half) = (4000.0, 160.0, 20.0);
        let (_, white) = material([255; 3], 0);
        let shining = Material { base: None, glow: Glow::Whole, ..white };
        sheet(&mut pool, 20.0, wide, false, (None, shining));
        sheet(&mut pool, -deep, wide, true, {
            let (texture, material) = material([0; 3], 0);
            (Some(texture), material)
        });
        let fogs = [0.45, 0.8, 0.95];
        water(&mut pool, 0.0, wide, fogs, half);
        let camera =
            facing([0.0, 0.0, 10.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0], [16.0 / 90.0, 0.1]);
        let units = pool.units_per_meter;
        let more = optics::dissolved(half, units);
        // (the colour it fogs to is on the screen's curve, as the still scene takes it)
        let light_of = |value: f32| match value <= 0.04045 {
            true => value / 12.92,
            false => ((value + 0.055) / 1.055).powf(2.4),
        };
        let back = optics::gives_back(more, fogs.map(light_of), units);
        let surface = optics::dielectric(1.0, optics::WATER.n[4]);
        // (what comes up out of the water opens out of a narrower cone: less bright by n squared)
        let opens = optics::WATER.n[4] * optics::WATER.n[4];
        let right = spectral::color(&std::array::from_fn(|band| {
            let takes = optics::WATER.takes[band] / units + more;
            surface + (1.0 - surface) * back[band] * (1.0 - (-takes * deep).exp()) / opens
        }));
        for (renderer, how) in [(&mut renderer, "as the eye sees it"), (&mut slow, "the slow way")]
        {
            let found = mean(light(renderer, &pool, camera)?.iter().copied());
            say(&format!("deep water over black under white light, {how}"), found, right, 0.02);
        }
    }
    // A room lit by what comes back out of its pool, drained and filled: its colours as the slow way shows them, looking
    // at the pool as one does standing at its edge, at what of it is in the middle of the picture, and level at a wall
    // across it (the drained room first: what is off in it is not the water's)
    {
        let [x, _, _] = ROOM;
        let at_pool = facing(
            [40.0 - x * 0.9, 0.0, 68.0],
            [slant, 0.0, -slant],
            [0.0, -1.0, 0.0],
            [16.0 / 9.0, 1.0],
        );
        let at_wall =
            facing([0.0, 120.0, 68.0], [0.0, -1.0, 0.0], [-1.0, 0.0, 0.0], [16.0 / 90.0, 0.1]);
        let tint = |pixels: &[[f32; 3]]| {
            let [r, g, b] = mean(pixels.iter().copied());
            [1.0, g / r.max(1e-9), b / r.max(1e-9)]
        };
        let middle = |pixels: &[[f32; 3]]| -> Vec<[f32; 3]> {
            let (wide, high) = (WIDTH / 3, HEIGHT / 3);
            let spots = (high..2 * high).flat_map(|y| (wide..2 * wide).map(move |x| (x, y)));
            spots.map(|(x, y)| pixels[(y * WIDTH + x) as usize]).collect()
        };
        for (what, filled) in [("drained", false), ("filled", true)] {
            let scene = pool_room(filled);
            for (view, camera) in [("the pool", at_pool), ("a wall", at_wall)] {
                let found = light_over(&mut renderer, &scene, camera, SETTLED)?;
                let right = light(&mut slow, &scene, camera)?;
                let name =
                    format!("lit pool room {what}, looking at {view}: green and blue for red");
                say(&name, tint(&found), tint(&right), 0.02);
                if view == "the pool" {
                    let name = format!(
                        "lit pool room {what}, the middle of the pool: green and blue for red"
                    );
                    say(&name, tint(&middle(&found)), tint(&middle(&right)), 0.02);
                }
                let bright =
                    mean(found.iter().copied())[1] / mean(right.iter().copied())[1].max(1e-9);
                println!("      as bright as the slow way has it, by {bright:.3}");
            }
        }
    }
    // Looking straight down through 1.5 m of pure water at what only shines, white: its surface gives back the white above,
    // and of what gets in, pure water takes what was measured of each wavelength. (What shines keeps how bright it is for
    // an eye: in water it is n squared brighter, in a narrower cone, and out of it as bright as in air again)
    {
        let mut lit = room([255; 3], 255, 6);
        water(&mut lit, -40.0, HALF, [0.0; 3], 1e9);
        let camera =
            facing([0.0, 0.0, 10.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0], [16.0 / 90.0, 0.1]);
        let seen = light(&mut renderer, &lit, camera)?;
        let found = mean(seen.iter().copied());
        let back = Gloss::WATER.reflects;
        let right = spectral::color(&std::array::from_fn(|band| {
            back + (1.0 - back) * (-optics::WATER.takes[band] * 1.5).exp()
        }));
        say("1.5 m of pure water over white light, looked down through", found, right, 0.01);
    }
    // From 1 m under the surface of pure water, looking straight up at a white light above it: along the middle row the
    // light gets out only within the cone that the measured index makes, by exact Fresnel, and beyond all comes back from
    // what is black under the water
    {
        let mut pool = Scene { units_per_meter: 40.0, ..Scene::default() };
        let wide = 4000.0;
        sheet(&mut pool, 20.0, wide, false, {
            let (texture, material) = material([255; 3], 255);
            (Some(texture), material)
        });
        sheet(&mut pool, -60.0, wide, true, {
            let (texture, material) = material([0; 3], 0);
            (Some(texture), material)
        });
        water(&mut pool, 0.0, wide, [0.0; 3], 1e9);
        let tangent = [16.0 / 9.0, 1.0];
        let camera = facing([0.0, 0.0, -40.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], tangent);
        let seen = &light(&mut renderer, &pool, camera)?;
        let eta = 1.0 / optics::WATER.n[4];
        let rows = [HEIGHT / 2 - 1, HEIGHT / 2];
        let found = mean(
            rows.iter().flat_map(|&y| (0..WIDTH).map(move |x| seen[(y * WIDTH + x) as usize])),
        );
        let right = mean(rows.iter().flat_map(|&y| {
            (0..WIDTH).map(move |x| {
                let at = [
                    (x as f32 + 0.5) / WIDTH as f32 * 2.0 - 1.0,
                    (y as f32 + 0.5) / HEIGHT as f32 * 2.0 - 1.0,
                ];
                let [a, b] = [at[0] * tangent[0], at[1] * tangent[1]];
                let upright = 1.0 / (1.0 + a * a + b * b).sqrt();
                let out = 1.0 - optics::dielectric(upright, eta);
                spectral::color(&std::array::from_fn(|band| {
                    out * (-optics::WATER.takes[band] / upright).exp()
                }))
            })
        }));
        say("from under pure water, the sky within its cone", found, right, 0.01);
    }
    // From under pure water, looking level at a wall that only shines, with no surface in view: the eye knows it is in
    // water before its rays meet anything, in the first frame after the scene is loaded as in all others, and pure water
    // takes what was measured of each wavelength on the way to the wall. (An eye in water sees all n squared less bright
    // than it is there; what shines is so much brighter in water, so it looks as bright as in air)
    {
        let mut lit = room([255; 3], 255, 6);
        water(&mut lit, 0.0, HALF, [0.0; 3], 1e9);
        let tangent = [16.0 / 90.0, 0.1];
        let from = [-50.0, 0.0, -60.0];
        let camera = facing(from, [1.0, 0.0, 0.0], [0.0, -1.0, 0.0], tangent);
        let far = (HALF - from[0]) / lit.units_per_meter;
        let right = mean((0..HEIGHT).flat_map(|y| {
            (0..WIDTH).map(move |x| {
                let at = [
                    (x as f32 + 0.5) / WIDTH as f32 * 2.0 - 1.0,
                    (y as f32 + 0.5) / HEIGHT as f32 * 2.0 - 1.0,
                ];
                let [a, b] = [at[0] * tangent[0], at[1] * tangent[1]];
                let way = far * (1.0 + a * a + b * b).sqrt();
                spectral::color(&std::array::from_fn(|band| {
                    (-optics::WATER.takes[band] * way).exp()
                }))
            })
        }));
        for (frames, when) in [(1, "in the first frame"), (FRAMES, "over many frames")] {
            let found = mean(light_over(&mut renderer, &lit, camera, frames)?.iter().copied());
            say(
                &format!("level under pure water at a wall, no surface seen, {when}"),
                found,
                right,
                0.01,
            );
        }
    }
    // Sunlight bent by calm water, the fast way and the slow; and where nothing bends it, nothing changes
    calm(&mut renderer, "the fast way", &mut say)?;
    calm(&mut slow, "the slow way", &mut say)?;
    unbent(options, &mut say)?;
    throws(&mut renderer, &mut slow, &mut say)?;
    beamed(&mut renderer, &mut say)?;
    gathered(&mut renderer, &mut slow, lens(), "in the sun", &mut say)?;
    // What a ball of glass gathers that another gathered, and the sun down a pipe of mirrors, however many it takes
    gathered(&mut renderer, &mut slow, lenses(), "behind another", &mut say)?;
    piped(&mut renderer, &mut say)?;
    // And what lamps throw that way
    lamped(&mut renderer, &mut slow, &mut say)?;
    // Looking straight down through a box of glass 20 cm high at what only shines, white: its faces give back and let through
    // by exact Fresnel at the index its gloss says, light goes back and forth between them, and on the way the glass takes
    // what the game's colour says gets through its mean thickness, or what crown glass takes where that is more: glass
    // that shows half of white, which is clear, and glass that shows half of black, which lets half through
    for (color, lets, name) in [([255; 3], 1.0, "clear"), ([0; 3], 0.5, "grey")] {
        let mut lit = room([255; 3], 255, 6);
        let half = 4.0;
        block(&mut lit, [0.0; 3], half, color);
        let tangent = [16.0 / 90.0, 0.1];
        let camera = facing([0.0, 0.0, 10.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0], tangent);
        let found = mean(light(&mut renderer, &lit, camera)?.iter().copied());
        let lets = spectral::surface([lets; 3]);
        let chord = 4.0 * half / 3.0 / lit.units_per_meter;
        let n = optics::index_of(Gloss::GLASS.reflects);
        let takes =
            |band: usize| (-lets[band].max(1e-4).ln() / chord).max(optics::CROWN.takes[band]);
        let glass = optics::Clear { n: [n; 8], takes: std::array::from_fn(takes) };
        let (back, through) = glass.pane(1.0, 2.0 * half / lit.units_per_meter);
        let right = spectral::color(&std::array::from_fn(|band| back[band] + through[band]));
        say(
            &format!("{name} glass 20 cm thick over white light, looked down through"),
            found,
            right,
            0.01,
        );
    }

    // Colours that part where glass's faces do not lie the same way, and nowhere else
    parted(options, &mut say)?;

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
    let shot = Shot { camera: ahead, width: WIDTH, height: HEIGHT, view: View::Color };
    let codes = renderer.still(&shot, Game::default())?;
    let given = codes.chunks(4).filter(|pixel| pixel[..3].iter().any(|code| *code != 0)).count();
    say(
        &format!("sealed room, pixels not code 0 on the screen: {given}"),
        [given as f32; 3],
        [0.0; 3],
        0.0,
    );
    charted(&mut renderer, &mut say)?;
    lamp_charted(options, &mut say)?;
    sighted(options, &mut say)?;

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

    depths(&mut renderer, &mut slow, &mut say)?;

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

/// Where the eye of [`sighted`] is, and a small square that glows white so far (m) ahead of it, in a black room.
const SIGHT_FROM: f32 = -90.0;

fn glowing(half: f32, far: f32) -> Scene {
    let mut scene = room([0; 3], 0, 6);
    let lean = [[0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]];
    square(&mut scene, half, [255; 3], 0.0, (lean, [SIGHT_FROM + far * 40.0, 0.0, 0.0]));
    if let Some(material) = scene.materials.last_mut() {
        material.glow = Glow::Whole;
    }
    scene
}

/// As `narrow` in shaders/scene.slang the other way round: the picture's colours as the card holds them.
fn widened([r, g, b]: [f32; 3]) -> [f64; 3] {
    let [r, g, b] = [r, g, b].map(f64::from);
    [
        0.627404 * r + 0.329283 * g + 0.043313 * b,
        0.069097 * r + 0.919540 * g + 0.011362 * b,
        0.016391 * r + 0.088013 * g + 0.895595 * b,
    ]
}

/// What the eye and a camera's lens do to light (`specter_core::sight`). The eye spreads what is too bright for a
/// screen around it, and keeps all of it but what it spreads past the picture's edges, as much as its spread says; a
/// sealed room stays black to it; a camera's lens blurs a point that is not where it is focused over as wide a circle
/// as the thin lens says.
fn sighted(options: Options, say: Say) -> Result<(), Box<dyn std::error::Error>> {
    let tangent = [0.25, 0.25 * HEIGHT as f32 / WIDTH as f32];
    let camera = Camera {
        position: [SIGHT_FROM, 0.0, 0.0],
        forward: [1.0, 0.0, 0.0],
        right: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        tangent,
    };
    // (white a thousandth of what the square shines)
    let exposure = 1.0;
    let plain = Options { glare: false, viewer: Viewer::Eye, exposure: Some(exposure), ..options };
    let mut without = Renderer::new(Gpu::new(specter_testbed::device()?)?, plain)?;
    let mut with =
        Renderer::new(Gpu::new(specter_testbed::device()?)?, Options { glare: true, ..plain })?;
    let scene = glowing(0.5, 4.0);
    let off = light_over(&mut without, &scene, camera, 8)?;
    let on = light_over(&mut with, &scene, camera, 8)?;
    let white = 1.0 / (f64::from(exposure) * f64::from(GAME_WHITE));
    let (mut before, mut after, mut spread_in) = ([0.0f64; 3], [0.0f64; 3], [0.0f64; 3]);
    for (off, on) in off.iter().zip(&on) {
        let (off, on) = (widened(*off), widened(*on));
        for i in 0..3 {
            before[i] += off[i];
            after[i] += on[i];
            spread_in[i] += (off[i] - white).max(0.0);
        }
    }
    // What of it the spread keeps in the picture, as the card lays it out (each pixel as wide as at the middle)
    let pixel = 2.0 * f64::from(tangent[0]) / f64::from(WIDTH);
    let eye =
        sight::Eye { pupil: f64::from(with.pupil()), age: 25.0, pigment: 0.5, halo: plain.halo };
    let spread = sight::Spread::eye(&eye, pixel);
    let near = 20.0;
    let mut kept = spread.within(near * pixel);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let r = (f64::from(x) + 0.5 - f64::from(WIDTH) / 2.0)
                .hypot(f64::from(y) + 0.5 - f64::from(HEIGHT) / 2.0);
            if r >= near {
                let at = spread.at(r * pixel);
                for i in 0..3 {
                    kept[i] += at[i] * pixel * pixel;
                }
            }
        }
    }
    println!(
        "      {:.3} mm pupil, as much light spread as {:.0} white pixels, {kept:.4?} of it kept in the picture",
        with.pupil() * 1000.0,
        spread_in[1] / white
    );
    let found: [f32; 3] =
        std::array::from_fn(|i| (after[i] / (before[i] - (1.0 - kept[i]) * spread_in[i])) as f32);
    say("light kept by the eye's spread, but for what leaves the picture", found, [1.0; 3], 0.01);
    let spread_share: [f32; 3] = std::array::from_fn(|i| (1.0 - after[i] / before[i]) as f32);
    println!("      (left the picture: {spread_share:.4?})");

    let mut sealed = room([255; 3], 0, 6);
    sealed.sun =
        Some(Sun { towards: [0.1, 0.2, 0.97], strength: [10.0; 3], radius: SUN_RADIUS, style: 0 });
    sealed.sky = Some([1.0; 3]);
    let mut eye =
        Renderer::new(Gpu::new(specter_testbed::device()?)?, Options { glare: true, ..options })?;
    let dark = light(&mut eye, &sealed, camera)?;
    let lit = dark.iter().filter(|pixel| pixel.iter().any(|value| *value != 0.0)).count();
    say(&format!("sealed room to an eye, pixels not black: {lit}"), [lit as f32; 3], [0.0; 3], 0.0);

    // A camera focused 2 m away, and a small square 1.5 m away: the circle it is blurred over, as wide as where it is
    // at least half as bright as in its middle
    let tangent = [0.1, 0.1 * HEIGHT as f32 / WIDTH as f32];
    let lens_options = Options {
        viewer: Viewer::Camera,
        glare: false,
        grain: false,
        dof: true,
        focus: Some(2.0),
        sensor: 0,
        exposure: Some(exposure),
        ..options
    };
    let mut lensed = Renderer::new(Gpu::new(specter_testbed::device()?)?, lens_options)?;
    // A small glowing square half a meter before where the lens is focused
    let far = 1.5;
    let blurred =
        light_over(&mut lensed, &glowing(0.02, far as f32), Camera { tangent, ..camera }, 8)?;
    let (_, sensor, pixels) = sight::SENSORS[0];
    let lens = sight::Camera {
        sensor: sensor / 1000.0,
        pixels,
        f_number: sight::WIDEST,
        blades: 9,
        ghosts: false,
    };
    let pixel = 2.0 * f64::from(tangent[0]) / f64::from(WIDTH);
    let opening = lens.opening(f64::from(tangent[0]), 2.0);
    let wide = sight::blur_angle(opening, 2.0, far) / pixel;
    let middle = |x: u32, y: u32| {
        (f64::from(x) + 0.5 - f64::from(WIDTH) / 2.0)
            .hypot(f64::from(y) + 0.5 - f64::from(HEIGHT) / 2.0)
    };
    let (mut inner, mut count) = (0.0, 0.0);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            if middle(x, y) < wide / 4.0 {
                inner += f64::from(blurred[(y * WIDTH + x) as usize][1]);
                count += 1.0;
            }
        }
    }
    let plateau = inner / count;
    let half = blurred.iter().filter(|pixel| f64::from(pixel[1]) > plateau / 2.0).count();
    let found = 2.0 * (half as f64 / PI).sqrt();
    println!("      blurred {found:.2} pixels wide, the thin lens says {wide:.2}");
    say("a camera's blur circle, by the thin lens", [(found / wide) as f32; 3], [1.0; 3], 0.05);
    Ok(())
}
