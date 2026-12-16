//! What the game draws behind everything: a sky, however it makes it. Its own draws are made once more each, with a
//! camera that looks along one of six directions, into a picture that rays which leave the scene look things up in.
//! Behind its sky, or where it draws none, is what it wiped the picture of its world with: that is seen where nothing
//! is drawn, as the empty white of a world that is only shapes.

use crate::camera::with_world;
use crate::catch::Call;
use crate::com::{Com, Viewport};
use crate::trace;
use specter_core::scene::Camera;
use specter_core::view;

/// How wide each of the six pictures is.
const SIDE: u32 = 1024;
const FACES: u32 = 6;
const ALL: u32 = (1 << FACES) - 1;

/// Direct3D 9's render states, by number, and what they have to be.
const STATES: [(u32, u32); 4] = [
    (7, 0),   // depth test
    (22, 1),  // no triangles are left out for the way they face
    (152, 0), // clip planes
    (174, 0), // scissors
];
/// And those for wiping the pictures.
const WIPING: [(u32, u32); 3] = [
    (168, 15), // all colours written
    (174, 0),  // scissors
    (194, 0),  // the colour as it is
];
/// Frames without a sky drawn after which the game has none, and what it wipes its picture with is all there is.
/// (Some leave theirs out while it cannot be seen.)
const WITHOUT: u32 = 600;

pub struct Sky {
    device: Com,
    made: Option<(Com, Com)>,
    /// Those that show something, a bit for each.
    done: u32,
    /// Those to draw in this frame.
    now: u32,
    frame: u32,
    /// What the game wiped the picture of its world with in this frame, before drawing it.
    wiped: Option<u32>,
    /// Frames since it last drew its sky.
    without: u32,
    /// The colour the pictures are all of, while it draws none.
    plain: Option<u32>,
}

/// The camera of one of the pictures; `skyAt` in shaders/scene.slang reads them the same way.
fn camera(face: u32, position: [f32; 3]) -> Camera {
    let axis = |number: u32| -> [f32; 3] {
        std::array::from_fn(|i| if i == number as usize % 3 { 1.0 } else { 0.0 })
    };
    let away = if face < 3 { 1.0 } else { -1.0 };
    // A texel to spare all round, for smooth edges
    let tangent = SIDE as f32 / (SIDE - 2) as f32;
    Camera {
        position,
        forward: axis(face).map(|v| v * away),
        right: axis(face + 1),
        up: axis(face + 2),
        tangent: [tangent; 2],
    }
}

/// Its matrix, for Direct3D 9: that has the middle of a picture's first pixel at the picture's very corner.
fn matrix(camera: &Camera) -> [[f32; 4]; 4] {
    let [x, y, _, w] = view::matrix(camera, 1.0, 1e6);
    let half = 1.0 / SIDE as f32;
    let aside = |row: [f32; 4], by: f32| std::array::from_fn(|i| row[i] + w[i] * by);
    // Halfway between near and far, whatever the distance
    [aside(x, -half), aside(y, half), w.map(|n| n * 0.5), w]
}

impl Sky {
    pub fn new(device: Com) -> Self {
        Sky {
            device,
            made: None,
            done: 0,
            now: ALL,
            frame: 0,
            wiped: None,
            without: WITHOUT,
            plain: None,
        }
    }

    /// The references it keeps the device alive with.
    pub fn references(&self) -> u32 {
        self.made.is_some().into()
    }

    /// Lets go of everything made on the device.
    pub fn release(&mut self) {
        if let Some((texture, _)) = self.made.take() {
            // SAFETY: made here, and its one reference kept.
            unsafe { texture.release() };
        }
        self.forget();
    }

    /// The place has another sky, or none.
    pub fn forget(&mut self) {
        (self.done, self.now) = (0, ALL);
        (self.without, self.plain) = (WITHOUT, None);
    }

    /// A new frame begins: one picture in each, once all are there.
    pub fn next(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.now = if self.done == ALL { 1 << (self.frame % FACES) } else { ALL };
        self.wiped = None;
        self.without = self.without.saturating_add(1);
    }

    /// The game wiped the picture its world is drawn into with `color`, before drawing the world.
    pub fn wiped(&mut self, color: u32) {
        self.wiped = Some(color);
    }

    /// The world is drawn: where the game has no sky, all there is behind it is what it wiped its picture with.
    ///
    /// # Safety
    /// This is the game's thread, at one of its calls, and `target` the address of the live surface it draws into.
    pub unsafe fn backdrop(&mut self, target: usize) -> Result<(), String> {
        let Some(color) = self.wiped.filter(|_| self.without >= WITHOUT) else { return Ok(()) };
        if self.plain == Some(color) && self.done == ALL {
            return Ok(());
        }
        // SAFETY: by the caller's word.
        unsafe { self.wipe(target, color)? };
        (self.done, self.plain) = (ALL, Some(color));
        trace::note(|| format!("no sky: all behind it is {color:#010x}"));
        Ok(())
    }

    /// Fills all six pictures with `color`.
    ///
    /// # Safety
    /// As for [`Sky::backdrop`].
    unsafe fn wipe(&mut self, target: usize, color: u32) -> Result<(), String> {
        let device = self.device;
        // SAFETY: by the caller's word; everything set here is put back as it was.
        unsafe {
            let (_, surface) = match self.made {
                Some(made) => made,
                None => *self.made.insert(device.painting(3 * SIDE, 2 * SIDE)?),
            };
            let (depth, viewport) = (device.depth(), device.viewport());
            let states = WIPING.map(|(state, _)| (state, device.state(state)));
            device.set_target(surface.0 as usize);
            device.set_depth(std::ptr::null_mut());
            for (state, value) in WIPING {
                device.set_state(state, value);
            }
            device.set_viewport(&Viewport { area: [0, 0, 3 * SIDE, 2 * SIDE], depth: [0.0, 1.0] });
            device.clear(color);
            for (state, value) in states {
                device.set_state(state, value);
            }
            device.set_target(target);
            device.set_depth(depth.map_or(std::ptr::null_mut(), |depth| depth.0));
            if let Some(depth) = depth {
                depth.release();
            }
            device.set_viewport(&viewport);
        }
        Ok(())
    }

    /// The texture with the pictures, if they show anything.
    pub fn texture(&self) -> Option<Com> {
        self.made.filter(|_| self.done == ALL).map(|(texture, _)| texture)
    }

    /// Draws what the game is about to draw into the pictures of this frame. `target` is what the game draws into,
    /// `constants` those of its vertex shader, and `seen` the matrix that takes the world to the picture: among them,
    /// or where `combined` is there, only as one with the thing's place in the world, at that place, with the rows of
    /// the world's matrix. `levels` are constants of the pixel shader to make 1 meanwhile, by number and part.
    ///
    /// # Safety
    /// This is one of the game's draws, on its thread, and `target` the address of the live surface it goes to.
    pub unsafe fn draw(
        &mut self,
        call: &Call,
        target: usize,
        constants: &[[f32; 4]],
        seen: &[[f32; 4]; 4],
        combined: Option<(usize, &[[f32; 4]])>,
        levels: &[(usize, usize)],
    ) -> Result<(), String> {
        let Some(from) = view::camera(seen) else { return Ok(()) };
        // A sky begins anew: on what the game wiped its picture with, all of it in this frame
        if self.without >= WITHOUT || self.plain.is_some() {
            if let Some(color) = self.wiped {
                // SAFETY: by the caller's word.
                unsafe { self.wipe(target, color)? };
            }
            self.now = ALL;
        }
        (self.without, self.plain) = (0, None);
        let device = self.device;
        let rows_at = |at: usize| {
            constants.get(at..at + 4).and_then(|rows| <[[f32; 4]; 4]>::try_from(rows).ok())
        };
        let (places, world) = match combined {
            Some((at, world)) => {
                (rows_at(at).map(|rows| (at, rows)).into_iter().collect(), Some(world))
            }
            // The same numbers may be there more than once, as what takes a model that is not moved to the picture
            None => {
                let places = constants.windows(4).enumerate().filter(|(_, rows)| rows == seen);
                (places.map(|(at, _)| (at, *seen)).collect::<Vec<_>>(), None)
            }
        };
        // SAFETY: by the caller's word; everything set here is put back as it was.
        unsafe {
            let (_, surface) = match self.made {
                Some(made) => made,
                None => *self.made.insert(device.painting(3 * SIDE, 2 * SIDE)?),
            };
            let (depth, viewport) = (device.depth(), device.viewport());
            let states = STATES.map(|(state, _)| (state, device.state(state)));
            let mut numbers: Vec<usize> = levels.iter().map(|(number, _)| *number).collect();
            numbers.dedup();
            let kept: Vec<_> =
                numbers.into_iter().map(|number| (number, device.pixel_constant(number))).collect();
            for (number, row) in &kept {
                let mut row = *row;
                for (_, part) in levels.iter().filter(|(one, _)| one == number) {
                    row[*part] = 1.0;
                }
                device.set_pixel_constants(*number, &[row]);
            }
            device.set_target(surface.0 as usize);
            device.set_depth(std::ptr::null_mut());
            for (state, value) in STATES {
                device.set_state(state, value);
            }
            for face in (0..FACES).filter(|face| self.now >> face & 1 != 0) {
                let area = [face % 3 * SIDE, face / 3 * SIDE, SIDE, SIDE];
                device.set_viewport(&Viewport { area, depth: [0.0, 1.0] });
                let rows = matrix(&camera(face, from.position));
                let rows = world.map_or(rows, |world| with_world(&rows, world));
                for (at, _) in &places {
                    device.set_vertex_constants(*at, &rows);
                }
                call.make(device);
            }
            for (at, rows) in &places {
                device.set_vertex_constants(*at, rows);
            }
            for (state, value) in states {
                device.set_state(state, value);
            }
            for (number, row) in &kept {
                device.set_pixel_constants(*number, &[*row]);
            }
            device.set_target(target);
            device.set_depth(depth.map_or(std::ptr::null_mut(), |depth| depth.0));
            if let Some(depth) = depth {
                depth.release();
            }
            device.set_viewport(&viewport);
        }
        self.done |= self.now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a direction falls in the pictures, as `skyAt` has it.
    fn place(along: [f32; 3]) -> (u32, [f32; 2]) {
        let size = along.map(f32::abs);
        let axis = (0..3).fold(0, |best, i| if size[i] > size[best] { i } else { best });
        let inner = 1.0 - 2.0 / SIDE as f32;
        let part = |v: f32| v / size[axis] * inner * 0.5 + 0.5;
        let face = axis as u32 + if along[axis] < 0.0 { 3 } else { 0 };
        (face, [part(along[(axis + 1) % 3]), part(-along[(axis + 2) % 3])])
    }

    #[test]
    fn the_same_place() {
        for along in [[1.0, 0.3, -0.6], [-0.2, -1.0, 0.9], [0.1, 0.4, -2.0], [0.5, 0.2, 3.0]] {
            let (face, at) = place(along);
            let eye = [10.0, -20.0, 30.0];
            let rows = matrix(&camera(face, eye));
            let point: [f32; 3] = std::array::from_fn(|i| eye[i] + along[i] * 50.0);
            let clip = rows.map(|r| r[0] * point[0] + r[1] * point[1] + r[2] * point[2] + r[3]);
            assert!(clip[3] > 0.0 && clip[2] > 0.0 && clip[2] < clip[3]);
            // Direct3D 9's pixels, from the corner that is the middle of the first
            let pixel = [(clip[0] / clip[3] + 1.0) * 0.5, (1.0 - clip[1] / clip[3]) * 0.5]
                .map(|v| v * SIDE as f32);
            for i in 0..2 {
                assert!((pixel[i] + 0.5 - at[i] * SIDE as f32).abs() < 1e-2, "{along:?}");
            }
        }
    }
}
