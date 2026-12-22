//! A map turned into Specter's scene.

use crate::bsp::{self, LampKind, Map, value, vector};
use crate::files::Files;
use crate::vmt::{self, Mirrored, Vmt};
use crate::vtf::{self, Format};
use crate::{Result, mdl};
use specter_core::clues::{Clue, Clues, Shine};
use specter_core::glass;
use specter_core::levels::Usual;
use specter_core::say;
use specter_core::scene::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Source's unit is an inch by the engine's own scale for its players and doors.
pub const UNITS_PER_METER: f32 = 39.37;

/// As bright as a middle grey, on the screen's curve.
const UNKNOWN: f32 = 0.46;

/// The engine's turn from pitch, yaw and roll in degrees, then a scale and a place.
pub fn transform(angles: [f32; 3], scale: f32, origin: [f32; 3]) -> Transform {
    let [(sp, cp), (sy, cy), (sr, cr)] = angles.map(|angle| angle.to_radians().sin_cos());
    let turn = [
        [cp * cy, sr * sp * cy - cr * sy, cr * sp * cy + sr * sy],
        [cp * sy, sr * sp * sy + cr * cy, cr * sp * sy - sr * cy],
        [-sp, sr * cp, cr * cp],
    ];
    std::array::from_fn(|row| {
        let [x, y, z] = turn[row].map(|value| value * scale);
        [x, y, z, origin[row]]
    })
}

/// The view from a place, looking along pitch and yaw, as wide as the engine makes it: `fov` is meant for a 4:3 screen
/// and wider ones see more.
pub fn camera(position: [f32; 3], angles: [f32; 3], fov: f32, width: u32, height: u32) -> Camera {
    let turn = transform(angles, 1.0, [0.0; 3]);
    let column = |i: usize| [turn[0][i], turn[1][i], turn[2][i]];
    let down = (fov.to_radians() / 2.0).tan() * 3.0 / 4.0;
    Camera {
        position,
        forward: column(0),
        right: column(1).map(|value| -value),
        up: column(2),
        tangent: [down * width as f32 / height as f32, down],
    }
}

/// A texture by its name in materials: each frame of one that moves, one after another, or the one it is. The first
/// keeps the file's name, the others have their number after it.
pub fn frames(files: &Files, name: &str, color: bool) -> Vec<Texture> {
    let name = name.strip_suffix(".vtf").unwrap_or(name);
    let Some(file) = files.read(&format!("materials/{name}.vtf")) else { return Vec::new() };
    let frames = vtf::read(&file).map_or(1, |read| read.frames);
    let each = (0..frames).map_while(|frame| {
        let read = vtf::read_frame(&file, frame).ok().filter(|read| read.faces == 1)?;
        let name = if frame == 0 { name.to_owned() } else { format!("{name} {frame}") };
        Some(made(read, name, color).0)
    });
    each.collect()
}

/// And whether its colours say how much light comes from each of three sides, and whether its alpha says anything.
fn read(files: &Files, name: &str, color: bool) -> Option<(Texture, bool, bool)> {
    let name = name.strip_suffix(".vtf").unwrap_or(name);
    let file = files.read(&format!("materials/{name}.vtf"))?;
    let read = vtf::read(&file).ok().filter(|read| read.faces == 1)?;
    let translucent = read.translucent;
    let (texture, sides) = made(read, name.to_owned(), color);
    Some((texture, sides, translucent))
}

fn made(read: vtf::Vtf, name: String, color: bool) -> (Texture, bool) {
    let texture = Texture {
        name,
        width: read.width as u32,
        height: read.height as u32,
        pixels: match read.format {
            Format::Bc1 => Pixels::Bc1,
            Format::Bc2 => Pixels::Bc2,
            Format::Bc3 => Pixels::Bc3,
            Format::Rgba8 => Pixels::Rgba8,
            Format::Rgba16F => Pixels::Rgba16F,
        },
        color,
        mips: Arc::new(read.mips),
    };
    (texture, read.sides)
}

struct Builder<'a> {
    files: &'a Files,
    scene: Scene,
    textures: HashMap<(String, bool), Option<u32>>,
    /// Those that say how much light comes from each of three sides.
    sided: HashSet<u32>,
    /// Those whose alpha says nothing, as their file has it.
    opaque: HashSet<u32>,
    /// By name, and whether far away.
    materials: HashMap<(String, bool), u32>,
    /// Whether what is built now is far away: in the sky room, where what is drawn unlit is a painted backdrop.
    far: bool,
    /// Where on its textures a place is, for those that do not have it where their vertices say.
    placed: HashMap<u32, [[f32; 3]; 2]>,
    /// Those the game has nothing to show for either.
    missing: Vec<String>,
}

impl Builder<'_> {
    fn texture(&mut self, name: &str, color: bool) -> Option<u32> {
        if let Some(known) = self.textures.get(&(name.to_owned(), color)) {
            return *known;
        }
        let place = read(self.files, name, color).map(|(texture, sides, translucent)| {
            let place = self.scene.textures.len() as u32;
            self.scene.textures.push(texture);
            if sides {
                self.sided.insert(place);
            }
            if !translucent {
                self.opaque.insert(place);
            }
            place
        });
        self.textures.insert((name.to_owned(), color), place);
        place
    }

    fn material(&mut self, name: &str) -> u32 {
        if let Some(&known) = self.materials.get(&(name.to_owned(), self.far)) {
            return known;
        }
        let vmt = vmt::read(self.files, name);
        let found = vmt.is_some();
        let vmt = vmt.unwrap_or_else(|| Vmt { color: [1.0; 3], alpha: 1.0, ..Vmt::default() });
        let base = vmt.base.as_deref().and_then(|name| self.texture(name, true));
        // Of what is not there only its shape is known. Most things are about this bright, and white would blind
        let gone = !found || (vmt.base.is_some() && base.is_none());
        if gone {
            self.missing.push(name.to_owned());
        }
        let mut tint = if gone { [UNKNOWN; 3] } else { vmt.color };
        let (mut gloss, polish) = self.gloss(&vmt);
        // An environment-only coating often has an explicitly black
        // diffuse texture. Apply the same rule as the live draw path.
        // Leave masks, lamps, dark painted details and clear media alone.
        let shown = vmt.mirrored.unwrap_or_default();
        let pure = shown >= 0.5 && matches!(vmt.blend, vmt::Blend::None)
            && !vmt.unlit && !vmt.self_lit && vmt.medium.is_none()
            && vmt.mirrored_by.is_none() && vmt.base2.is_none()
            && vmt.detail.is_none() && vmt.highlight.is_none()
            && base.is_some_and(|id| {
                let texture = &self.scene.textures[id as usize];
                glass::mean_color(texture).is_some_and(|rgb| rgb.iter().all(|v| *v < 0.01))
            });
        let base = if pure {
            gloss.metal = 1.0;
            tint = [shown.powf(1.0 / 2.2); 3];
            None
        } else {
            base
        };
        // (how water moves is not for a picture to say)
        let solid = !vmt.unlit && vmt.medium.is_none();
        let mut bumps = |name: &Option<String>| {
            let texture = self.texture(name.as_deref().filter(|_| solid)?, false)?;
            let sides = vmt.sides || self.sided.contains(&texture);
            Some(Bumps { texture, kind: if sides { Leans::Sides } else { Leans::Down } })
        };
        let bumps = [bumps(&vmt.normal), bumps(&vmt.normal2)];
        let blend = match vmt.blend {
            vmt::Blend::None => Blend::None,
            vmt::Blend::Cutout(least) => Blend::Cutout(least),
            vmt::Blend::Alpha => Blend::Alpha,
            vmt::Blend::Add => Blend::AddByAlpha,
            // (the texture is read off its curve: there the middle grey is less than a half)
            vmt::Blend::Twice => Blend::Multiply(((0.5_f32 + 0.055) / 1.055).powf(-2.4)),
        };
        let shine = Shine {
            mirrored: vmt.mirrored.unwrap_or(0.0),
            by_picture: vmt.mirrored_by.is_some(),
            power: vmt.highlight.as_ref().map(|light| light.power),
        };
        let mut clues = Clues::drawn(blend, shine);
        clues.is(Clue::Bumps, vmt.normal.is_some());
        clues.is(Clue::Glows, vmt.self_lit);
        clues.is(Clue::BothSides, vmt.two_sided);
        clues.is(Clue::LiesOn, vmt.lies_on);
        let detail = vmt.detail.as_ref().filter(|_| solid).and_then(|(name, often, share)| {
            let texture = self.texture(name, false)?;
            Some(Detail { texture, often: *often, share: *share })
        });
        let material = Material {
            name: name.to_owned(),
            detail,
            base,
            base2: vmt.base2.as_deref().and_then(|name| self.texture(name, true)),
            bumps,
            heights: [None; 2],
            mixed: vmt.mixed.as_deref().and_then(|name| self.texture(name, false)),
            polish,
            blend,
            two_sided: vmt.two_sided,
            tint,
            alpha: vmt.alpha,
            opening: false,
            mirror: vmt.shader == "lightmappedreflective",
            glow: match (vmt.unlit, vmt.self_lit) {
                // (as bright as a screen, a town drawn unlit in the sky room would be black beside the sunlit world)
                (true, _) if self.far && blend == Blend::None => Glow::Backdrop,
                (true, _) => Glow::Whole,
                // (where the base texture's alpha says nothing, the engine does not let it glow: as the side of a
                // console with $selfillum on a texture that has no alpha)
                (_, true) if base.is_some_and(|base| !self.opaque.contains(&base)) => Glow::ByAlpha,
                _ => Glow::None,
            },
            medium: vmt.medium,
            gloss,
            clues,
        };
        // The Refract shader supplies transmission directly, even with no blend
        // opacity. Keep it separate from alpha textures with cut-outs.
        if vmt.shader == "refract" && !vmt.lies_on && !vmt.self_lit && vmt.medium.is_none() {
            let rgb = base.and_then(|id| glass::mean_color(&self.scene.textures[id as usize]))
                .unwrap_or([1.0; 3]);
            let index = specter_core::optics::index_of(vmt.dielectric.unwrap_or(0.04));
            let crystal = glass::Crystal {
                ior: (index * 10000.0).round() as u16,
                tint: std::array::from_fn(|i| (rgb[i] * vmt.color[i]).clamp(0.0, 1.0)),
                roughness: gloss.rough,
                ..Default::default()
            };
            self.scene.crystals.insert(self.scene.materials.len() as u32, crystal);
        }
        self.scene.materials.push(material);
        let place = self.scene.materials.len() as u32 - 1;
        if let Some(property) = vmt.surface_property {
            self.scene.acoustic_properties.insert(place, property);
        }
        self.materials.insert((name.to_owned(), self.far), place);
        if let Some(placed) = vmt.placed {
            self.placed.insert(place, placed);
        }
        place
    }

    /// How a surface mirrors, as far as the way the engine draws it tells; and where each of its two textures is smoother.
    fn gloss(&mut self, vmt: &Vmt) -> (Gloss, [Option<Polish>; 2]) {
        let shown = vmt.mirrored.unwrap_or(0.0);
        let gloss = match (&vmt.medium, vmt.blend) {
            (Some(medium), _) if medium.leaving => Gloss::default(),
            (Some(_), _) => Gloss::WATER,
            _ if vmt.unlit => Gloss::default(),
            (_, vmt::Blend::Add | vmt::Blend::Twice) => Gloss::default(),
            (_, vmt::Blend::Alpha) => return self.clear(vmt, shown),
            _ => return self.solid(vmt, shown),
        };
        (gloss, [None; 2])
    }

    /// The same of something that can be seen through. It is glass if it looks like it, whether or not the game shows
    /// surroundings in it.
    fn clear(&mut self, vmt: &Vmt, shown: f32) -> (Gloss, [Option<Polish>; 2]) {
        let base = vmt.base.as_deref().and_then(|name| self.texture(name, true));
        let texture = base.map(|at| &self.scene.textures[at as usize]);
        if vmt.lies_on || vmt.shader == "water" || vmt.shader == "lightmappedreflective"
            || (shown == 0.0 && vmt.dielectric.is_none() && !glass::is(texture, vmt.alpha))
        {
            return (Gloss::default(), [None; 2]);
        }
        // (what holds the glass is not clear)
        let dull = base.filter(|_| vmt.alpha >= 0.9).map(|base| Polish {
            mask: Some((base, Says::Through)),
            rough: Gloss::solid(0.0).rough,
            powers: None,
        });
        let mut gloss = Gloss::clear(vmt.dielectric.unwrap_or(shown));
        if let Some(light) = &vmt.highlight {
            gloss.rough = (2.0 / (light.power + 2.0)).sqrt().sqrt();
        }
        (gloss, [dull, None])
    }

    /// The same of something solid. What shows surroundings and what shows lamps are one thing here: the smoother counts.
    fn solid(&mut self, vmt: &Vmt, shown: f32) -> (Gloss, [Option<Polish>; 2]) {
        let masked = vmt.mirrored_by.as_ref().filter(|_| shown > 0.0);
        let light = vmt.highlight.as_ref();
        let (gloss, rough) = Gloss::seen(shown, masked.is_some(), light.map(|light| light.power));
        let Some(by) = masked.or(light.map(|light| &light.by)) else { return (gloss, [None; 2]) };
        let powers = light.and_then(|light| self.texture(light.powers.as_deref()?, false));
        // (the engine's own: 149 times that and 1)
        let powers = powers.map(|texture| (texture, [1.0, 150.0]));
        let polish =
            [(&vmt.base, &vmt.normal), (&vmt.base2, &vmt.normal2)].map(|(base, normal)| {
                let (place, color, says) = match by {
                    Mirrored::BaseAlpha => (base.as_deref(), true, Says::Alpha),
                    Mirrored::BaseAlphaLess => (base.as_deref(), true, Says::AlphaLess),
                    Mirrored::NormalAlpha => (normal.as_deref(), false, Says::Alpha),
                    Mirrored::Texture(own) => (Some(own.as_str()), false, Says::Color),
                };
                // (what is not there says it is so everywhere)
                let mask = place.and_then(|name| self.texture(name, color)).map(|at| (at, says));
                Polish { mask, rough, powers }
            });
        let [first, second] = polish;
        (gloss, [Some(first), vmt.base2.as_ref().map(|_| second)])
    }

    /// Adds a mesh made of pieces with one material each.
    fn mesh<'p>(
        &mut self,
        name: String,
        thing: bool,
        pieces: impl Iterator<Item = (u32, &'p [bsp::Vertex], &'p [u32])>,
    ) -> Option<u32> {
        let mut mesh = Mesh { name, thing, ..Mesh::default() };
        for (material, vertices, indices) in pieces {
            let base = mesh.vertices.len() as u32;
            mesh.parts.push(Part {
                material,
                first_index: mesh.indices.len() as u32,
                indices: indices.len() as u32,
            });
            let placed = self.placed.get(&material);
            let on = |[u, v]: [f32; 2]| match placed {
                Some(rows) => rows.map(|[a, b, c]| a * u + b * v + c),
                None => [u, v],
            };
            mesh.vertices.extend(vertices.iter().map(|v| Vertex {
                position: v.position,
                normal: v.normal,
                uv: on(v.uv),
                second: v.second,
            }));
            mesh.indices.extend(indices.iter().map(|index| index + base));
        }
        if mesh.indices.is_empty() {
            return None;
        }
        self.scene.meshes.push(mesh);
        Some(self.scene.meshes.len() as u32 - 1)
    }

    fn surfaces(&mut self, map: &Map, name: &str, parts: &[bsp::Part]) -> Option<u32> {
        let materials: Vec<u32> =
            parts.iter().map(|part| self.material(&map.materials[part.material])).collect();
        let pieces = parts.iter().zip(materials);
        self.mesh(
            name.to_owned(),
            false,
            pieces.map(|(part, material)| (material, &part.vertices[..], &part.indices[..])),
        )
    }

    fn put(&mut self, mesh: Option<u32>, transform: Transform, layer: Layer) {
        if let Some(mesh) = mesh {
            self.scene.instances.push(Instance { mesh, transform, layer });
        }
    }
}

/// What map makers usually give the sun and the sky of a clear day, and a lamp: 0.685 on the engine's scale at the 100
/// units from it that they are stated for, the middle one of all in gm_construct.
const USUAL: Usual = {
    use std::f32::consts::PI;
    const AT: f32 = 100.0 / UNITS_PER_METER;
    Usual { sun: 0.9 * PI, sky: 0.35, lamp: 0.685 * PI * AT * AT }
};

/// Half as wide as a lamp is taken to be: about as much as a bulb.
pub const BULB: f32 = 2.0;

/// A lamp of the map's, as one whose light fades as real light does. What the engine calls 1 makes a white surface send out
/// 1 in all directions, for which as much as pi has to fall on it.
fn lamp(from: &bsp::Lamp) -> Option<Lamp> {
    let strength = from.color.map(|c| c * std::f32::consts::PI * from.strength);
    let along = from.direction;
    let beam = match from.kind {
        LampKind::Point => Beam::AllRound,
        LampKind::Spot => {
            let [inner, outer] = from.cone;
            let power = if from.power > 0.0 { from.power } else { 1.0 };
            Beam::Cone { along, inner, outer, power }
        }
        LampKind::Surface => Beam::Cone { along, inner: 1e-3, outer: 0.0, power: 1.0 },
        LampKind::Sun | LampKind::Sky => return None,
    };
    let lit = strength.iter().all(|s| s.is_finite()) && strength.iter().any(|s| *s > 0.0);
    let style = u32::try_from(from.style).unwrap_or(0);
    let position = from.origin;
    lit.then_some(Lamp {
        position,
        strength,
        radius: BULB,
        holder: HOLDER,
        style,
        beam,
        ..Lamp::DARK
    })
}

/// Where the sun is, for one whose light comes from `lit`. A map says by itself where its sun is seen, and many makers did
/// not mind when that is a little elsewhere. There is only one, so its light comes from there; unless the two are so far
/// apart that it cannot have been the same that was meant.
fn sun_seen(entities: &[bsp::Entity], lit: [f32; 3]) -> [f32; 3] {
    const APART: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let named = |name: &str| {
        entities
            .iter()
            .find(|e| value(e, "targetname").is_some_and(|n| n.eq_ignore_ascii_case(name)))
    };
    let seen =
        entities.iter().filter(|e| value(e, "classname") == Some("env_sun")).find_map(|sun| {
            let way = if value(sun, "use_angles") == Some("1") {
                let [pitch, yaw, _] = vector(sun, "angles")?;
                let own = value(sun, "pitch").and_then(|text| text.parse().ok());
                let up = -own.filter(|own: &f32| *own != 0.0).unwrap_or(pitch).to_radians();
                let yaw = yaw.to_radians();
                [-yaw.cos() * up.cos(), -yaw.sin() * up.cos(), up.sin()]
            } else {
                let target = named(value(sun, "target").filter(|name| !name.is_empty())?)?;
                let (from, to) = (vector(target, "origin")?, vector(sun, "origin")?);
                std::array::from_fn(|i| to[i] - from[i])
            };
            let long = way.iter().map(|part| part * part).sum::<f32>().sqrt();
            (long > 0.0).then(|| way.map(|part| part / long))
        });
    seen.filter(|way| way.iter().zip(lit).map(|(a, b)| a * b).sum::<f32>() > APART).unwrap_or(lit)
}

/// The map as it stands before anything moves. `files` gets the map's own files put in front.
pub fn build(files: &mut Files, name: &str) -> Result<(Scene, Map)> {
    let Some(file) = files.read(&format!("maps/{name}.bsp")) else {
        return crate::bytes::fail(format!("no map {name}"));
    };
    let mut map = bsp::read(&file)?;
    drop(file);
    files.set_map(std::mem::take(&mut map.files));
    let mut builder = Builder {
        files,
        scene: Scene { units_per_meter: UNITS_PER_METER, usual: USUAL, ..Scene::default() },
        textures: HashMap::new(),
        sided: HashSet::new(),
        opaque: HashSet::new(),
        materials: HashMap::new(),
        far: false,
        placed: HashMap::new(),
        missing: Vec::new(),
    };

    let the = |kind| map.lamps.iter().find(|lamp| lamp.kind == kind);
    builder.scene.sun = the(LampKind::Sun).map(|sun| Sun {
        towards: sun_seen(&map.entities, sun.direction.map(|d| -d)),
        strength: sun.color.map(|c| c * std::f32::consts::PI),
        radius: SUN_RADIUS,
        style: u32::try_from(sun.style).unwrap_or(0),
    });
    builder.scene.sky = the(LampKind::Sky).map(|sky| sky.color);

    let world = builder.surfaces(&map, "world", &map.world);
    builder.put(world, IN_PLACE, Layer::World);

    // Fixed optical brushes are world geometry. A reflected camera pass can be
    // culled by the engine even while a second mirror or a sun path needs it.
    // Leave controlled, parented and switchable brushes to live capture.
    let mut reflectors = 0;
    for entity in &map.entities {
        if value(entity, "classname") != Some("func_reflective_glass")
            || ["parentname", "targetname"].iter().any(|key| value(entity, key).is_some_and(|s| !s.is_empty()))
            || entity.iter().any(|(k, v)| k.eq_ignore_ascii_case("startdisabled") && v == "1")
        {
            continue;
        }
        let Some(parts) = value(entity, "model")
            .and_then(|s| s.strip_prefix('*'))
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|index| map.brushes.get(index))
        else {
            continue;
        };
        let mut planes = Vec::new();
        for part in parts {
            let material = builder.material(&map.materials[part.material]);
            if builder.scene.materials[material as usize].mirror {
                planes.push((material, &part.vertices[..], &part.indices[..]));
            }
        }
        if !planes.is_empty() {
            let mesh = builder.mesh("fixed optical brush".into(), false, planes.into_iter());
            let origin = vector(entity, "origin").unwrap_or_default();
            let angles = vector(entity, "angles").unwrap_or_default();
            builder.put(mesh, transform(angles, 1.0, origin), Layer::World);
            reflectors += 1;
        }
    }
    if reflectors > 0 {
        say!("{reflectors} fixed optical brushes in the world scene");
    }

    builder.scene.materials.push(Material {
        name: "opening".into(),
        tint: [1.0; 3],
        alpha: 1.0,
        opening: true,
        ..Material::default()
    });
    let opening = builder.scene.materials.len() as u32 - 1;
    let pieces = map.openings.iter().map(|part| (opening, &part.vertices[..], &part.indices[..]));
    let openings = builder.mesh("openings".into(), false, pieces);
    builder.put(openings, IN_PLACE, Layer::Opening);

    // The sky room, enlarged around its camera so that the camera stands where the world's origin is
    let (grow, middle) = map.sky_room.map_or((1.0, [0.0; 3]), |room| (room.scale, room.origin));
    builder.scene.far = Far { scale: grow, middle };
    // (so are its lamps, and their light has further to go)
    builder.scene.lamps.extend(map.lamps.iter().filter_map(|from| {
        let mut lamp = lamp(from)?;
        if from.in_sky {
            lamp.position = std::array::from_fn(|i| (lamp.position[i] - middle[i]) * grow);
            lamp.strength = lamp.strength.map(|s| s * grow * grow);
            lamp.radius *= grow;
            lamp.holder *= grow;
            lamp.far = true;
        }
        Some(lamp)
    }));
    builder.far = true;
    let sky_room = builder.surfaces(&map, "sky room", &map.sky_parts);
    builder.far = false;
    let enlarged = transform([0.0; 3], grow, middle.map(|value| -value * grow));
    builder.put(sky_room, enlarged, Layer::Far);

    let mut models = HashMap::new();
    let mut meshes = HashMap::new();
    for prop in &map.props {
        let model = models
            .entry(prop.model.as_str())
            .or_insert_with(|| mdl::read(builder.files, &prop.model).unwrap_or_default());
        builder.far = prop.in_sky;
        let mesh =
            *meshes.entry((prop.model.as_str(), prop.skin, prop.in_sky)).or_insert_with(|| {
                let skin = model.skins.get(prop.skin).or(model.skins.first())?;
                let materials: Vec<u32> = model
                    .meshes
                    .iter()
                    .map(|mesh| builder.material(skin.get(mesh.material).map_or("", |name| name)))
                    .collect();
                let pieces = model.meshes.iter().zip(materials);
                builder.mesh(
                    prop.model.clone(),
                    true,
                    pieces
                        .map(|(mesh, material)| (material, &mesh.vertices[..], &mesh.indices[..])),
                )
            });
        if prop.in_sky {
            let origin = std::array::from_fn(|i| (prop.origin[i] - middle[i]) * grow);
            builder.put(mesh, transform(prop.angles, prop.scale * grow, origin), Layer::Far);
        } else {
            builder.put(mesh, transform(prop.angles, prop.scale, prop.origin), Layer::World);
        }
    }
    builder.far = false;
    if !builder.missing.is_empty() {
        let (count, names) = (builder.missing.len(), builder.missing.join(", "));
        say!("{name}: the game has no picture for {count} of its surfaces: {names}");
    }
    crate::cubemaps::load(builder.files, name, &map.cubemaps, &mut builder.scene);
    Ok((builder.scene, map))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    #[test]
    fn one_sun() {
        let entity = |pairs: &[(&str, &str)]| -> bsp::Entity {
            pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
        };
        let mut sun = vec![("classname", "env_sun"), ("use_angles", "1"), ("pitch", "-60")];
        sun.push(("angles", "0 180 0"));
        let seen = [0.5, 0.0, 0.75f32.sqrt()];
        assert!(near(sun_seen(&[entity(&sun)], [0.28, 0.0, 0.96]), seen));
        // The other side of the sky: not the same
        assert!(near(sun_seen(&[entity(&sun)], [-0.8, 0.0, 0.6]), [-0.8, 0.0, 0.6]));
        let aimed = [("classname", "env_sun"), ("target", "Here"), ("origin", "0 0 9")];
        let here = [("targetname", "here"), ("origin", "0 0 5")];
        assert!(near(sun_seen(&[entity(&aimed), entity(&here)], [0.0, 0.6, 0.8]), [0.0, 0.0, 1.0]));
    }

    #[test]
    fn looking_around() {
        let ahead = camera([0.0; 3], [0.0; 3], 90.0, 1024, 768);
        assert!(near(ahead.forward, [1.0, 0.0, 0.0]) && near(ahead.right, [0.0, -1.0, 0.0]));
        assert!((ahead.tangent[0] - 1.0).abs() < 1e-6);
        let left = camera([0.0; 3], [0.0, 90.0, 0.0], 90.0, 1366, 768);
        assert!(near(left.forward, [0.0, 1.0, 0.0]));
        let down = camera([0.0; 3], [90.0, 0.0, 0.0], 90.0, 1366, 768);
        assert!(near(down.forward, [0.0, 0.0, -1.0]) && near(down.up, [1.0, 0.0, 0.0]));
    }
}
