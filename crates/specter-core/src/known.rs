//! Tells the parts of a still scene from everything else a game draws, in the numbers the game itself draws with.

use crate::scene::{Blend, Gloss, Glow, Layer, Says, Scene, Transform};
use std::collections::HashMap;

/// A uniform finish from the scene. The engine can send the same colour
/// both in a base texture and as model modulation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coating {
    pub tint: [f32; 3],
    pub alpha: f32,
    pub gloss: Gloss,
    /// Roughness at unit coverage when normal alpha drives the finish.
    pub polished: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    material: u32,
    base: Option<u32>,
    mean: [f32; 3],
    coating: Coating,
    pane: bool,
}

/// Where something stands on a texture, and in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct Corner {
    pub position: [f32; 3],
    pub uv: [f32; 2],
}

/// Lengths are sorted into cells this large. Corners in one cell count as one place: their own is not kept.
const CELL: f32 = 0.5;
/// What still counts as the same place. Less than half a cell.
const NEAR: f32 = 0.06;
const NEAR_UV: f32 = 0.004;
const NEAR_TURN: f32 = 0.002;

/// A still scene's corners and places, each list sorted by cell.
#[derive(Debug, Default)]
pub struct Known {
    corners: Vec<(u64, [f32; 2])>,
    /// First corner of each occupied cell. Built once with the immutable world.
    first: HashMap<u64, usize>,
    places: Vec<(u64, Transform)>,
    coatings: HashMap<(u32, u32), Vec<Sample>>,
    pub units_per_meter: f32,
}

fn cell(at: [i64; 3]) -> u64 {
    at.iter().fold(0, |key, part| key << 21 | (part & 0x1f_ffff) as u64)
}

fn cell_of(position: [f32; 3]) -> u64 {
    cell(position.map(|v| (v / CELL).floor() as i64))
}

/// Every cell that may hold something near a place: nearly always one.
fn cells_near(position: [f32; 3]) -> impl Iterator<Item = u64> {
    let low = position.map(|v| ((v - NEAR) / CELL).floor() as i64);
    let high = position.map(|v| ((v + NEAR) / CELL).floor() as i64);
    (low[0]..=high[0]).flat_map(move |x| {
        (low[1]..=high[1]).flat_map(move |y| (low[2]..=high[2]).map(move |z| cell([x, y, z])))
    })
}

fn within<T>(list: &[(u64, T)], cell: u64) -> impl Iterator<Item = &T> {
    let start = list.partition_point(|(key, _)| *key < cell);
    list[start..].iter().take_while(move |(key, _)| *key == cell).map(|(_, value)| value)
}

fn unmoved(place: &Transform) -> bool {
    (0..3).all(|row| {
        (0..4)
            .all(|column| (place[row][column] - if row == column { 1.0 } else { 0.0 }).abs() < 1e-4)
    })
}

impl Known {
    pub fn of(scene: &Scene) -> Self {
        let mut known = Known { units_per_meter: scene.units_per_meter, ..Known::default() };
        for (index, m) in scene.materials.iter().enumerate() {
            let pane = m.blend == Blend::Alpha;
            if !(pane || m.blend == Blend::None) || m.glow != Glow::None || m.mirror
                || m.medium.is_some() || m.opening || m.base2.is_some() || m.detail.is_some()
                || (!pane && m.gloss.reflects <= 0.04)
            {
                continue;
            }
            let Some(t) = m.base.and_then(|id| scene.textures.get(id as usize)) else { continue };
            let Some(mean) = crate::glass::mean_color(t) else { continue };
            let alpha = if pane {
                let Some(sheet) = crate::glass::all_over(Some(t), m.alpha) else { continue };
                sheet.alpha
            } else { 1.0 };
            let polished = match (m.bumps[0].as_ref(), m.polish[0].as_ref()) {
                (Some(bump), Some(p)) if !pane && p.powers.is_none()
                    && p.mask == Some((bump.texture, Says::Alpha)) => Some(p.rough),
                (None, None) => None,
                (None, Some(_)) if pane => None, // alpha is coverage
                _ => continue,
            };
            let coating = Coating { tint: m.tint, alpha, gloss: m.gloss, polished };
            let variants = known.coatings.entry((t.width, t.height)).or_default();
            if !variants.iter().any(|v| v.base == m.base && v.coating == coating && v.pane == pane) {
                variants.push(Sample { material: index as u32, base: m.base, mean, coating, pane });
            }
        }
        for instance in &scene.instances {
            let Some(mesh) = scene.meshes.get(instance.mesh as usize) else { continue };
            let mut place = instance.transform;
            if instance.layer == Layer::Far {
                // As the game has it: small, and around its middle
                for (row, middle) in place.iter_mut().zip(scene.far.middle) {
                    row.iter_mut().for_each(|value| *value /= scene.far.scale);
                    row[3] += middle;
                }
            }
            if unmoved(&place) {
                known.corners.extend(mesh.vertices.iter().map(|v| (cell_of(v.position), v.uv)));
            } else {
                known.places.push((cell_of(place.map(|row| row[3])), place));
            }
        }
        known.corners.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0).then(a.1[0].total_cmp(&b.1[0])).then(a.1[1].total_cmp(&b.1[1]))
        });
        known.corners.dedup();
        for (index, &(key, _)) in known.corners.iter().enumerate() {
            if index == 0 || known.corners[index - 1].0 != key {
                known.first.insert(key, index);
            }
        }
        known.places.sort_unstable_by_key(|(key, _)| *key);
        known
    }

    /// Whether a mesh of the still scene stands in just this place.
    pub fn place(&self, place: &Transform) -> bool {
        let close = |one: &Transform| {
            (0..3).all(|row| {
                (0..3).all(|column| (one[row][column] - place[row][column]).abs() < NEAR_TURN)
                    && (one[row][3] - place[row][3]).abs() < NEAR
            })
        };
        !unmoved(place)
            && cells_near(place.map(|row| row[3])).any(|cell| within(&self.places, cell).any(close))
    }

    /// Only resolve an unambiguous declaration. Compare the same small
    /// mip that capture read on upload, with room for compressed colour
    /// endpoints and byte-quantized entity modulation. Never key by name.
    pub fn coating(
        &self,
        size: (u32, u32),
        mean: [f32; 3],
        tint: [f32; 3],
        alpha: f32,
        pane: bool,
        normal_mask: bool,
    ) -> Option<(u32, Coating)> {
        let near = |a: [f32; 3], b: [f32; 3], eps: f32| {
            a.iter().zip(b).all(|(x, y)| (x - y).abs() <= eps)
        };
        let mut result = None;
        for sample in self.coatings.get(&size)? {
            let c = sample.coating;
            // The game can multiply a cubemap by exposure and clip the
            // result before capture. Require a reflection in both draws
            // but never use its instantaneous magnitude as an identity.
            // BC endpoints and averages can differ by half a 5-bit step.
            if pane != sample.pane || !near(sample.mean, mean, 0.5 / 31.0)
                || (c.alpha - alpha).abs() > 0.005
                || c.polished.is_some() != normal_mask
            {
                continue;
            }
            // Compare in the texture's encoded space (one 5-bit step).
            // Entity colours clamp to one. A unique scene declaration
            // can still recover a channel brighter than white.
            let repeats_base = pane && c.tint == [1.0; 3]
                && near(tint.map(|v| v.powf(1.0 / 2.2)), mean, 0.035);
            if !repeats_base && !near(c.tint.map(|v| v.min(1.0)), tint, 0.006) {
                continue;
            }
            if result.is_some() {
                return None;
            }
            result = Some((sample.material, c));
        }
        result
    }

    /// Whether one of the corners that are where the game has them is this one.
    pub fn corner(&self, corner: &Corner) -> bool {
        if !corner.position.iter().all(|v| v.abs() < 1e6) {
            return false;
        }
        let matches = |key| {
            let Some(&first) = self.first.get(&key) else { return false };
            self.corners[first..].iter().take_while(|(k, _)| *k == key).any(|(_, uv)| {
                uv.iter()
                    .zip(corner.uv)
                    .all(|(a, b)| (a - b).abs() < NEAR_UV * a.abs().max(1.0))
            })
        };
        // Most vertices are exactly on the grid, where starting at the low
        // corner of the tolerance box used to search seven other cells first.
        let here = cell_of(corner.position);
        matches(here) || cells_near(corner.position).any(|k| k != here && matches(k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Far, IN_PLACE, Instance, Mesh, Vertex};

    #[test]
    fn finds_what_stands_still() {
        let vertex = |position, uv| Vertex { position, uv, ..Vertex::default() };
        let mesh = |vertices| Mesh { vertices, ..Mesh::default() };
        let turned = [[0.0, -1.0, 0.0, 100.0], [1.0, 0.0, 0.0, -20.25], [0.0, 0.0, 1.0, 8.0]];
        let mut enlarged = IN_PLACE;
        for (row, middle) in enlarged.iter_mut().zip([10.0, 0.0, -500.0]) {
            row.iter_mut().for_each(|value| *value *= 16.0);
            row[3] = -middle * 16.0;
        }
        let scene = Scene {
            far: Far { scale: 16.0, middle: [10.0, 0.0, -500.0] },
            meshes: vec![
                mesh(vec![vertex([-128.0, 64.5, 0.0], [3.0, -12.25])]),
                mesh(vec![vertex([1.0, 2.0, 3.0], [0.0, 0.0])]),
                mesh(vec![vertex([12.0, 1.0, -490.0], [0.5, 0.5])]),
            ],
            instances: vec![
                Instance { mesh: 0, transform: IN_PLACE, layer: Layer::World },
                Instance { mesh: 1, transform: turned, layer: Layer::World },
                Instance { mesh: 2, transform: enlarged, layer: Layer::Far },
            ],
            ..Scene::default()
        };
        let known = Known::of(&scene);
        let corner = |position, uv| known.corner(&Corner { position, uv });
        assert!(corner([-128.01, 64.49, 0.01], [3.001, -12.249]));
        assert!(!corner([-128.0, 64.5, 0.0], [3.5, -12.25]), "another texture's place");
        assert!(!corner([-128.0, 65.25, 0.0], [3.0, -12.25]), "more than a cell away");
        assert!(!corner([1.0, 2.0, 3.0], [0.0, 0.0]), "a mesh that was moved");
        assert!(corner([12.0, 1.0, -490.0], [0.5, 0.5]), "far, where the game has it");
        assert!(known.place(&turned) && !known.place(&IN_PLACE));
        let mut aside = turned;
        aside[0][3] += 0.5;
        assert!(!known.place(&aside));
    }
}
