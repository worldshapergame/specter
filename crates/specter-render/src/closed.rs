//! Which of the game's draws of clear matter close round a solid, as a glass bottle does: found once for each thing, from
//! its corners as the card turned them back into the world, read once the frame that did that is done. (A still mesh's
//! parts are found as the still scene is built, store.rs's `solids`)

use crate::geometry::GpuVertex;
use crate::gpu::{Buffer, Held, Work, full_barrier};
use crate::moving::{Drawn, sides};
use crate::{Error, Result};
use ash::vk;
use gpu_allocator::MemoryLocation;
use specter_core::scene::{Blend, Layer};
use specter_core::{say, solid};
use std::collections::{HashMap, HashSet};

/// What tells one thing the game draws from others from frame to frame: its surest name and its size, as the trail of
/// moving things has it.
// Include the optical mode. A mesh can be repainted from a sheet
// coating to a true refractor without a vertex buffer change.
pub type Key = (u64, u32, u32, bool);

pub fn key(draw: &Drawn) -> Key {
    (draw.names[0], draw.captured.vertices, draw.captured.index_count, draw.clear() || draw.finish.glass_base.is_some())
}

/// At most so many things are asked about in one frame,
const ASKED: usize = 4;
/// Of so many draws at most the log says why they are no solid.
const TOLD: usize = 32;
/// with no more corners than these and no more triangles than these, all of them together. A thing that has more is
/// taken to close round nothing.
const CORNERS: u64 = 1 << 16;
const TRIANGLES: u64 = 1 << 17;
const VERTEX: u64 = size_of::<GpuVertex>() as u64;
/// What the card copies them into, for each slot of frames: room for the most there may be.
const ROOM: u64 = CORNERS * VERTEX + TRIANGLES * 2 * 12;

/// Where a thing's corners and triangles were copied to, and how its triangles lie among its turned copies.
struct Asked {
    key: Key,
    vertices: u64,
    count: u32,
    /// The number its first corner has among all of those its triangles' corners are numbered among.
    first: u32,
    indices: u64,
    triangles: u32,
    /// Every second triangle is the turned copy of the one before: 2; else 1.
    every: u32,
}

/// What is known of each thing, and what each slot of frames on the card has asked.
#[derive(Default)]
pub struct Closed {
    /// The mean length of a line through the solid it closes round, in the world's units; `None`: it closes round none.
    known: HashMap<Key, Option<f32>>,
    /// What is on its way.
    asking: HashSet<Key>,
    /// Those see-through draws of the world that were said in the log not to be solids of clear matter, and why.
    told: HashSet<Key>,
    slots: Vec<(Vec<Asked>, Option<Buffer>)>,
}

impl Closed {
    /// Whether a draw may be the surface of a solid of clear matter: it shows what is behind it, or it is blended over
    /// that by as much all over and reflects as glass does, and it has no light of its own nor is it the face of a medium.
    /// It is in the world.
    // must be made universal: a draw whose texture says how solid it is stays a pane, for that texture's alpha cannot be
    // read here to see whether it is the same all over
    pub fn may_be(draw: &Drawn) -> bool {
        let finish = &draw.finish;
        let glass = draw.blend == Blend::Alpha
            && finish.even
            && !finish.mirror && finish.gloss.reflects > 0.0
            && finish.gloss.metal == 0.0;
        draw.layer == Layer::World
            && !draw.glare && !finish.mirror && !finish.display && !finish.wire
            && draw.medium().is_none()
            && !draw.shines()
            && (draw.clear() || glass)
    }

    /// The mean length of a line through the solid a draw closes round, in the world's units: `None` where it closes
    /// round none, or where that is not known yet.
    // must be made universal: what is known of one thing is the first of its kind's that was asked about, whatever size
    // the others of that kind are drawn at, for the CPU is told nothing of their sizes
    pub fn chord(&self, draw: &Drawn) -> Option<f32> {
        if !Self::may_be(draw) { return None }
        match self.known.get(&key(draw)) {
            // Zero distinguishes a measured open painted sheet from a pending query.
            Some(None) if draw.finish.crystal.is_some() => Some(0.0),
            found => found.copied().flatten(),
        }
    }

    /// As [`Self::chord`], by what tells it from others.
    pub fn solid(&self, key: &Key) -> Option<f32> {
        self.known.get(key).copied().flatten()
    }

    /// Forgets all that is known: another scene is shown.
    pub fn forget(&mut self) {
        self.known.clear();
    }

    /// Takes in what a slot asked the last time it was on the card, now that it is done there.
    pub fn read(&mut self, slot: usize) -> Result<()> {
        let Some((asked, Some(back))) = self.slots.get_mut(slot) else { return Ok(()) };
        if asked.is_empty() {
            return Ok(());
        }
        let bytes = back.bytes().ok_or_else(|| Error("memory the CPU cannot reach".into()))?;
        for one in asked.drain(..) {
            let corners =
                &bytes[one.vertices as usize..][..(u64::from(one.count) * VERTEX) as usize];
            let triangles = &bytes[one.indices as usize..][..one.triangles as usize * 12];
            self.asking.remove(&one.key);
            let found = found_in(corners, triangles, one.first, one.every);
            let refractive = one.key.3;
            if !refractive && found.thin_sheet() {
                self.known.insert(one.key, None);
                continue;
            }
            let chord = chord_of(&found);
            match chord {
                Some(chord) => say!(
                    "a draw of clear matter of {} corners closes round a solid, {chord:.1} units through",
                    one.count
                ),
                None => say!(
                    "a draw of clear matter of {} corners and {} triangles closes round no solid: {:?}, {} edges open, \
                     holding {:.1} in {:.1} of faces",
                    one.count,
                    one.triangles / one.every.max(1),
                    found.shape,
                    found.open_edges,
                    found.volume,
                    found.area
                ),
            }
            self.known.insert(one.key, chord);
        }
        Ok(())
    }

    /// Records the copying of the corners and triangles of those of `draws` that may close round a solid and that nobody
    /// has asked about yet, from where the kernels have just put them. For each: where its corners begin in `vertices`,
    /// the number of its first corner, and where its triangles begin in `indices`, all in bytes but the number. (Moving
    /// and kept things ask in the same frame: each after what was asked before it)
    pub fn ask(
        &mut self,
        work: &mut Work,
        slot: usize,
        draws: &[(&Drawn, u64, u32, u64)],
        (vertices, indices): (&Buffer, &Buffer),
    ) -> Result<()> {
        let gpu = work.gpu;
        if self.slots.len() <= slot {
            self.slots.resize_with(slot + 1, Default::default);
        }
        let before = &self.slots[slot].0;
        let mut corners: u64 = before.iter().map(|one| u64::from(one.count)).sum();
        let mut triangles: u64 = before.iter().map(|one| u64::from(one.triangles)).sum();
        let to = before.iter().map(|one| one.indices + u64::from(one.triangles) * 12).max();
        let (mut wanted, room) = (Vec::new(), ASKED.saturating_sub(before.len()));
        for &(draw, at, first, indices_at) in draws {
            let key = key(draw);
            let new = !self.known.contains_key(&key) && !self.asking.contains(&key);
            if !Self::may_be(draw)
                && draw.blend == Blend::Alpha
                && draw.layer == Layer::World
                && self.told.len() < TOLD
                && self.told.insert(key)
            {
                let finish = &draw.finish;
                say!(
                    "a see-through draw of {} corners is no solid of clear matter: as much all over {}, mirrors {}, \
                     gives back {:.3}, metal {:.2}, a medium's face {}, shines {}",
                    draw.captured.vertices,
                    finish.even,
                    finish.mirror,
                    finish.gloss.reflects,
                    finish.gloss.metal,
                    draw.medium().is_some(),
                    draw.shines()
                );
            }
            if wanted.len() >= room || !Self::may_be(draw) || !new {
                continue;
            }
            let (count, written) = (draw.captured.vertices, draw.triangles() * sides(draw));
            if u64::from(count) > CORNERS || u64::from(written) > 2 * TRIANGLES {
                say!(
                    "a draw of clear matter of {count} corners is too large to see whether it closes round a solid"
                );
                self.known.insert(key, None);
                continue;
            }
            let fits = corners + u64::from(count) <= CORNERS
                && triangles + u64::from(written) <= 2 * TRIANGLES;
            if fits && !wanted.iter().any(|one: &Asked| one.key == key) {
                corners += u64::from(count);
                triangles += u64::from(written);
                self.asking.insert(key);
                wanted.push(Asked {
                    key,
                    vertices: at,
                    count,
                    first,
                    indices: indices_at,
                    triangles: written,
                    every: sides(draw),
                });
            }
        }
        if wanted.is_empty() {
            return Ok(());
        }
        let (asked, back) = &mut self.slots[slot];
        if back.is_none() {
            let told = vk::BufferUsageFlags::TRANSFER_DST;
            *back = Some(gpu.buffer("closed or not", ROOM, told, MemoryLocation::GpuToCpu)?);
        }
        let back = back.as_ref().map_or(vk::Buffer::null(), |back| back.raw);
        let (mut from_vertices, mut from_indices) = (Vec::new(), Vec::new());
        let mut to = to.unwrap_or(0);
        for mut one in wanted {
            let size = u64::from(one.count) * VERTEX;
            from_vertices.push(vk::BufferCopy { src_offset: one.vertices, dst_offset: to, size });
            one.vertices = to;
            to += size;
            let size = u64::from(one.triangles) * 12;
            from_indices.push(vk::BufferCopy { src_offset: one.indices, dst_offset: to, size });
            one.indices = to;
            to += size;
            asked.push(one);
        }
        // (after the kernels that put them there; the frame's last barrier lets the CPU see them once it is done)
        full_barrier(&gpu.device, work.commands);
        // SAFETY: the parts lie in all three buffers, which live until the commands have run.
        unsafe {
            gpu.device.cmd_copy_buffer(work.commands, vertices.raw, back, &from_vertices);
            gpu.device.cmd_copy_buffer(work.commands, indices.raw, back, &from_indices);
        }
        Ok(())
    }

    pub fn retire(&mut self, held: &mut Held) {
        held.buffers.extend(self.slots.drain(..).filter_map(|(_, back)| back));
    }
}

/// The mean length of a line through the solid that triangles close round, from their `corners` as `GpuVertex`es and
/// their `triangles` as three numbers each, the first corner being number `first`; with every so many of them (`every`)
/// its own, and the others its turned copies. `None`: they close round none.
fn found_in(corners: &[u8], triangles: &[u8], first: u32, every: u32) -> solid::Found {
    let number = |four: &[u8]| u32::from_le_bytes([four[0], four[1], four[2], four[3]]);
    let positions: Vec<[f32; 3]> = corners
        .chunks_exact(VERTEX as usize)
        .map(|vertex| std::array::from_fn(|i| f32::from_bits(number(&vertex[i * 4..]))))
        .collect();
    let indices: Vec<u32> = (triangles.chunks_exact(12).step_by(every.max(1) as usize))
        .flat_map(|triangle| triangle.chunks_exact(4))
        .map(|index| number(index).wrapping_sub(first))
        .collect();
    solid::of(&positions, &indices)
}

/// How far a line goes through the solid what was found closes round, on average: `None` where it closes round none.
fn chord_of(found: &solid::Found) -> Option<f32> {
    let chord = found.chord();
    (found.shape == solid::Shape::Solid && chord > 0.0 && chord.is_finite()).then_some(chord)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from 0 to `size`, its faces turned out, counter-clockwise from outside; and without its top: open.
    fn cube(size: f32, top: bool) -> (Vec<u8>, Vec<[u32; 3]>) {
        let mut corners = Vec::new();
        for at in 0..8u32 {
            let place = [at & 1, at >> 1 & 1, at >> 2 & 1].map(|bit| bit as f32 * size);
            for value in place {
                corners.extend(value.to_le_bytes());
            }
            corners.extend([0; (VERTEX - 12) as usize]);
        }
        let mut faces = vec![
            [0, 2, 3, 1], // z = 0, seen from below
            [0, 1, 5, 4], // y = 0
            [0, 4, 6, 2], // x = 0
            [1, 3, 7, 5], // x = 1
            [2, 6, 7, 3], // y = 1
        ];
        if top {
            faces.push([4, 5, 7, 6]);
        }
        let triangles =
            faces.iter().flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]]).collect();
        (corners, triangles)
    }

    /// As the card writes them: numbered from `first`, and each followed by its turned copy where `twice`.
    fn written(triangles: &[[u32; 3]], first: u32, twice: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        for [a, b, c] in triangles {
            let mut put = |corners: [u32; 3]| {
                for corner in corners {
                    bytes.extend((corner + first).to_le_bytes());
                }
            };
            put([*a, *b, *c]);
            if twice {
                put([*a, *c, *b]);
            }
        }
        bytes
    }

    #[test]
    fn a_closed_box_is_a_solid_with_its_turned_copies_left_out() {
        let (corners, triangles) = cube(2.0, true);
        for (first, twice) in [(0, false), (1000, false), (37, true)] {
            let bytes = written(&triangles, first, twice);
            let chord = chord_of(&found_in(&corners, &bytes, first, if twice { 2 } else { 1 }));
            // (4 V / A: 4 · 8 / 24)
            assert!(chord.is_some_and(|chord| (chord - 4.0 / 3.0).abs() < 1e-4), "{chord:?}");
        }
        // Read with its copies as its own, it would be two sheets facing away
        assert_eq!(chord_of(&found_in(&corners, &written(&triangles, 0, true), 0, 1)), None);
    }

    #[test]
    fn an_open_box_is_no_solid() {
        let (corners, triangles) = cube(2.0, false);
        assert_eq!(chord_of(&found_in(&corners, &written(&triangles, 5, true), 5, 2)), None);
    }
}
