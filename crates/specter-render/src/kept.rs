//! Things the game draws that have stood still for a while: each is made once, into a structure of its own, and shown from
//! that for as long as the game goes on drawing it the same.

use crate::closed::{self, Closed, Key};
use crate::geometry::{GpuPart, GpuVertex, Placed, Sizes, Structure, mask};
use crate::glow::Shiner;
use crate::gpu::{Buffer, Held, Work, full_barrier};
use crate::matter::{Cache, Wish, Worn};
use crate::moving::{Around, BASES, Drawn, Makers, Moved, To, dispatch, geometry, range, sides};
use crate::store::{GpuMaterial, Maps, Store};
use crate::{Error, Result};
use ash::vk;
use gpu_allocator::MemoryLocation;
use specter_core::scene::{Camera, IN_PLACE, Layer, Transform};
use std::collections::HashMap;
use std::sync::Arc;

/// Something kept, as it is seen in one frame.
#[derive(Debug, Clone, Copy)]
pub struct Kept {
    pub number: u32,
    /// The camera the game drew it with.
    pub camera: Camera,
    /// [`Layer::World`] or [`Layer::Far`].
    pub layer: Layer,
}

impl Kept {
    /// One that is kept from this frame on.
    pub fn of(number: u32, drawn: &Drawn) -> Self {
        Kept { number, camera: drawn.camera, layer: drawn.layer }
    }
}

/// What was made in one go, and goes when the last thing in it does.
struct Batch {
    /// Vertices, indices, and how large each thing is.
    data: Buffer,
    /// What the kernels read of each thing once, then its part.
    lists: Buffer,
    /// All its structures.
    room: Buffer,
    structures: Vec<vk::AccelerationStructureKHR>,
    textures: Vec<u32>,
    materials: Vec<u32>,
}

impl Batch {
    fn retire(self, held: &mut Held) {
        held.buffers.extend([self.data, self.lists, self.room]);
        held.structures.extend(self.structures);
        held.textures.extend(self.textures);
        held.materials.extend(self.materials);
    }
}

struct Thing {
    batch: Arc<Batch>,
    placed: Placed,
    shiner: Option<Shiner>,
    material: u32,
    dress: Dress,
    /// Where it stood when it was seen last, and in which frame that was.
    stood: (u32, Transform),
    /// It was made before it was known whether it closes round a solid of clear matter: what tells it from others there.
    asked: Option<Key>,
}

/// What is known of each place on something.
#[derive(Default)]
struct Dress {
    /// A reused model only needs a write when the source maps change.
    coating: Option<(u32, Worn)>,
    /// As long as there is more to come.
    wish: Option<Box<Wish>>,
    /// These stay as long as it does.
    worn: Option<Arc<Worn>>,
}

#[derive(Default)]
pub struct Resting {
    things: HashMap<u32, Thing>,
}

/// Where something stands whose vertices are where the game's camera saw them.
fn place(kept: &Kept, around: &Around) -> Transform {
    if kept.layer != Layer::Far {
        return IN_PLACE;
    }
    let (by, from, to) = (around.far_scale, kept.camera.position, around.camera.position);
    std::array::from_fn(|row| {
        std::array::from_fn(|column| match column {
            3 => to[row] - by * from[row],
            _ if column == row => by,
            _ => 0.0,
        })
    })
}

impl Resting {
    pub fn retire(&mut self, held: &mut Held) {
        let all: Vec<u32> = self.things.keys().copied().collect();
        self.let_go(&all, held);
    }

    pub fn let_go(&mut self, numbers: &[u32], held: &mut Held) {
        for number in numbers {
            let batch = self.things.remove(number).map(|thing| thing.batch);
            if let Some(batch) = batch.and_then(Arc::into_inner) {
                batch.retire(held);
            }
        }
    }

    /// Records the making of what is kept from now on, each with the number it is known by, in a world of so many units
    /// to a metre.
    pub fn make(
        &mut self,
        work: &mut Work,
        makers: &Makers,
        store: &Store,
        (cache, closed, slot): (&mut Cache, &mut Closed, usize),
        keep: &[(u32, Drawn)],
        units_per_meter: f32,
    ) -> Result<()> {
        let gpu = work.gpu;
        let keep: Vec<(u32, Drawn)> = (keep.iter())
            .map(|(number, drawn)| (*number, Drawn { solid: closed.chord(drawn), ..*drawn }))
            .collect();
        let some: Vec<&(u32, Drawn)> =
            keep.iter().filter(|(_, drawn)| drawn.triangles() > 0).collect();
        if some.is_empty() {
            return Ok(());
        }
        let all_vertices: u32 = some.iter().map(|(_, drawn)| drawn.captured.vertices).sum();
        let all_triangles: u32 =
            some.iter().map(|(_, drawn)| drawn.triangles() * sides(drawn)).sum();
        let indices_at = u64::from(all_vertices) * size_of::<GpuVertex>() as u64;
        let sizes_at = indices_at + u64::from(all_triangles) * 12;
        let read = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
        // (and copied from, to see whether they close round a solid)
        let usage = read | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::TRANSFER_SRC;
        let size = sizes_at + some.len() as u64 * 4;
        let data = gpu.buffer("kept things", size, usage, MemoryLocation::GpuOnly)?;
        let parts_at = (some.len() * size_of::<Moved>()) as u64;
        let mut lists = gpu.buffer(
            "kept lists",
            parts_at + (some.len() * size_of::<GpuPart>()) as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            MemoryLocation::CpuToGpu,
        )?;

        let (mut records, mut parts) = (Vec::new(), Vec::new());
        let (mut textures, mut materials) = (HashMap::new(), Vec::new());
        let (mut shiners, mut wardrobe, mut asks) = (Vec::new(), Vec::new(), Vec::new());
        let (mut first_vertex, mut first_triangle) = (0, 0);
        for (at, (number, drawn)) in some.iter().enumerate() {
            let indices = data.address + indices_at + u64::from(first_triangle) * 12;
            records.push(drawn.moved(
                (&drawn.camera, drawn.camera.position, 1.0),
                &To {
                    vertices: data.address,
                    indices,
                    first_vertex,
                    nearer: 0.0,
                    size: data.address + sizes_at + at as u64 * 4,
                },
            ));
            let mut shown = [None; BASES];
            for (i, texture) in shown.iter_mut().enumerate() {
                let view = drawn.captured.textures[i];
                *texture = match (view == vk::ImageView::null(), textures.get(&view)) {
                    (true, _) => None,
                    (_, Some(known)) => Some(*known),
                    _ => {
                        let texture = store.name_view(view, drawn.captured.layouts[i])?;
                        textures.insert(view, texture);
                        Some(texture)
                    }
                };
            }
            let coating = drawn.finish.coating;
            let wish = if coating.is_none() { Wish::of(drawn) } else { None };
            if let (Some(number), Some(wish)) = (shown[0], &wish) {
                cache.shown_as(number, wish, true);
            }
            let mut dress = wish.map_or_else(Dress::default, |wish| {
                let (worn, full) = cache.ask(&wish);
                Dress { wish: (!full).then(|| Box::new(wish)), worn, coating: None }
            });
            dress.coating = coating.map(|id| (id, Worn::BARE));
            let worn = dress.worn.as_deref().unwrap_or(&Worn::BARE);
            let material = GpuMaterial::moving(shown, worn, drawn, store.levels, units_per_meter);
            wardrobe.push(dress);
            let material = store.name_material(material)?;
            materials.push(material);
            shiners.push(drawn.shines().then(|| {
                let count = (drawn.triangles(), sides(drawn));
                Shiner::new((indices, data.address), material, count, false)
            }));
            // (each lies a little otherwise than the next, so that of two in one place one and the same is always seen)
            let lies = 1.0 + 0.01 * (f64::from(*number) * 0.618_033_988_75).fract() as f32;
            parts.push(GpuPart { first_index: first_triangle * 3, material, shift: 0, lies });
            let at = u64::from(first_vertex) * size_of::<GpuVertex>() as u64;
            asks.push((drawn, at, first_vertex, indices - data.address));
            first_vertex += drawn.captured.vertices;
            first_triangle += drawn.triangles() * sides(drawn);
        }
        let list = lists.bytes().ok_or_else(|| Error("memory the CPU cannot reach".into()))?;
        let (first, second) = list.split_at_mut(parts_at as usize);
        first.copy_from_slice(bytemuck::cast_slice(&records));
        let part_bytes: &[u8] = bytemuck::cast_slice(&parts);
        second[..part_bytes.len()].copy_from_slice(part_bytes);
        // SAFETY: the sizes are the last in the buffer made above.
        unsafe {
            gpu.device.cmd_fill_buffer(work.commands, data.raw, sizes_at, some.len() as u64 * 4, 0);
        }
        full_barrier(&gpu.device, work.commands);
        dispatch(work, makers, lists.address, &records);
        closed.ask(work, slot, &asks, (&data, &data))?;

        let geometries: Vec<_> = some
            .iter()
            .map(|(_, drawn)| {
                let addresses = (data.address, data.address + indices_at);
                [geometry(drawn, addresses, all_vertices)]
            })
            .collect();
        let mut first = 0;
        let ranges: Vec<_> = records.iter().map(|record| [range(record, &mut first)]).collect();
        let infos = geometries.iter().map(|geometry| {
            vk::AccelerationStructureBuildGeometryInfoKHR::default()
                .ty(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL)
                .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE)
                .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
                .geometries(geometry)
        });
        let infos: Vec<_> = infos.collect();
        let (room, structures, scratch) = Structure::together(gpu, "kept", &infos, &ranges)?;
        let infos: Vec<_> = infos
            .iter()
            .zip(&structures)
            .map(|(info, structure)| {
                let place = vk::DeviceOrHostAddressKHR { device_address: structure.scratch };
                info.dst_acceleration_structure(structure.raw).scratch_data(place)
            })
            .collect();
        work.held.buffers.push(scratch);
        let ranges: Vec<_> = ranges.iter().map(|range| &range[..]).collect();
        // SAFETY: the infos point at lists that live until here and at buffers kept until the card has run the commands.
        unsafe {
            gpu.acceleration.cmd_build_acceleration_structures(work.commands, &infos, &ranges);
        }
        let batch = Arc::new(Batch {
            data,
            lists,
            room,
            structures: structures.iter().map(|structure| structure.raw).collect(),
            textures: textures.into_values().collect(),
            materials,
        });
        let things = some.iter().zip(&structures).zip(shiners).zip(wardrobe).enumerate();
        for (at, ((((number, drawn), structure), shiner), dress)) in things {
            let material = batch.materials[at];
            let at = at as u64;
            let own = (
                batch.data.address,
                batch.data.address + indices_at,
                batch.lists.address + parts_at + at * size_of::<GpuPart>() as u64,
            );
            let sizes = Sizes::Parts(batch.data.address + sizes_at + at * 4);
            let placed = Placed::at(structure.address, own, sizes, &IN_PLACE, mask(Layer::World));
            let (batch, stood) = (batch.clone(), (0, IN_PLACE));
            let asked =
                (Closed::may_be(drawn) && drawn.solid.is_none()).then(|| closed::key(drawn));
            let thing = Thing { batch, placed, shiner, material, dress, stood, asked };
            self.things.insert(*number, thing);
        }
        Ok(())
    }

    /// The numbers of those things that were made before it was known that they close round a solid, now that it is:
    /// for the capture to let go of them, and to catch the game's next draws of them anew.
    pub fn again(&mut self, closed: &Closed) -> Vec<u32> {
        let mut again = Vec::new();
        for (number, thing) in &mut self.things {
            let Some(key) = thing.asked else { continue };
            if closed.solid(&key).is_some() {
                again.push(*number);
                thing.asked = None;
            }
        }
        again
    }

    /// What to put into the scene of frame `frame`, and whether all of `kept` is there.
    pub fn show(
        &mut self,
        frame: u32,
        kept: &[Kept],
        around: &Around,
        placed: &mut Vec<Placed>,
        shiners: &mut Vec<Shiner>,
        (store, cache): (&Store, &mut Cache),
    ) -> bool {
        let mut all = true;
        for one in kept {
            let Some(thing) = self.things.get_mut(&one.number) else {
                all = false;
                continue;
            };
            if let Some((id, previous)) = &mut thing.dress.coating
                && let Some(next) = around.coatings.get(*id as usize)
                && *previous != *next
            {
                let [before, now] = [next.before, next.maps].map(|maps| [maps, Maps::NONE]);
                if store.wear(thing.material, before, now, next.since).is_ok() {
                    *previous = *next;
                }
            }
            if let Some(wish) = &thing.dress.wish {
                let (worn, full) = cache.ask(wish);
                if let Some(next) = &worn
                    && thing.dress.worn.as_ref().is_none_or(|old| !Arc::ptr_eq(old, next))
                {
                    let [before, now] = [next.before, next.maps].map(|maps| [maps, Maps::NONE]);
                    if store.wear(thing.material, before, now, next.since).is_ok() {
                        thing.dress.worn = worn;
                    }
                }
                if full {
                    thing.dress.wish = None;
                }
            }
            let now = place(one, around);
            let before = match thing.stood {
                (last, stood) if last == frame.wrapping_sub(1) => stood,
                _ => now,
            };
            thing.stood = (frame, now);
            placed.push(thing.placed.standing(&now, &before, mask(one.layer)));
            if one.layer == Layer::World {
                shiners.extend(thing.shiner);
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_things_stand_around_the_eye() {
        let eye = |position| Camera {
            position,
            forward: [1.0, 0.0, 0.0],
            right: [0.0, -1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            tangent: [1.0; 2],
        };
        let around =
            Around { coatings: &[], camera: eye([100.0, 200.0, 300.0]), far_scale: 16.0, units_per_meter: 40.0, exposure: 1.0 };
        let mut kept = Kept { number: 1, camera: eye([5.0, 6.0, 7.0]), layer: Layer::Far };
        let far = place(&kept, &around);
        let at = |p: [f32; 3]| -> [f32; 3] {
            std::array::from_fn(|i| (0..3).map(|k| far[i][k] * p[k]).sum::<f32>() + far[i][3])
        };
        assert_eq!(at([5.0, 6.0, 7.0]), [100.0, 200.0, 300.0]);
        assert_eq!(at([6.0, 6.0, 5.0]), [116.0, 200.0, 268.0]);
        kept.layer = Layer::World;
        assert_eq!(place(&kept, &around), IN_PLACE);
    }
}
