//! NVIDIA's DLSS Frame Generation: frames made between two of the game's, from both and how things moved, to be shown
//! between them. It shows nothing itself: Specter's present thread shows what it makes, and when.

use crate::reconstruction::{Card, Image};
use ash::vk;
use specter_core::scene::Camera;

/// One frame to make. `frame`, `scene` and `out` are as large as the frames shown; `depth` and `motion` as the traced
/// picture. All but `out` are in the layout for reading only; `out` is in the general layout.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Between {
    /// The game's newest frame as it would be shown.
    pub frame: Image,
    /// Specter's own picture of it, before the game drew its panels over it: an image of null where there is none.
    pub scene: Image,
    /// 1 at the nearest, 0 at no end, as `1 / distance` along the camera's forward (`NEAR` the nearest).
    pub depth: Image,
    /// From where a thing is seen now to where it was seen a frame ago, in traced pixels.
    pub motion: Image,
    pub out: Image,
    pub look: Look,
    /// How many are made between the two, and which of them this is, from 1.
    pub count: u32,
    pub index: u32,
    /// Not 0: the frame before has nothing to do with this one.
    pub reset: u32,
}

/// The game's camera, as NVIDIA's library wants it. Matrices are row by row, a point a row on the left of them; the
/// picture's space is Direct3D's (up is up, 1 the nearest depth).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub to_picture: [f32; 16],
    pub from_picture: [f32; 16],
    pub to_before: [f32; 16],
    pub from_before: [f32; 16],
    pub position: [f32; 3],
    pub up: [f32; 3],
    pub right: [f32; 3],
    pub forward: [f32; 3],
    pub near: f32,
    pub far: f32,
    /// From top to bottom, in radians.
    pub fov: f32,
    pub aspect: f32,
}

/// The nearest depth Specter writes (shaders/primary.slang: `1 / max(distance, 1)`).
pub const NEAR: f32 = 1.0;
/// Its depth has no far end; NVIDIA's library still asks for one.
const FAR: f32 = 1e6;

type Matrix = [[f64; 4]; 4];

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.0; 4]; 4];
    for (row, out) in out.iter_mut().enumerate() {
        for (column, out) in out.iter_mut().enumerate() {
            *out = (0..4).map(|k| a[row][k] * b[k][column]).sum();
        }
    }
    out
}

/// The inverse, by Gauss and Jordan; `None` where there is none.
fn inverse(matrix: &Matrix) -> Option<Matrix> {
    let mut left = *matrix;
    let mut right: Matrix =
        std::array::from_fn(|row| std::array::from_fn(|column| f64::from(u8::from(row == column))));
    for column in 0..4 {
        let pivot =
            (column..4).max_by(|&a, &b| left[a][column].abs().total_cmp(&left[b][column].abs()))?;
        if left[pivot][column].abs() < 1e-12 {
            return None;
        }
        left.swap(column, pivot);
        right.swap(column, pivot);
        let scale = 1.0 / left[column][column];
        for k in 0..4 {
            left[column][k] *= scale;
            right[column][k] *= scale;
        }
        for row in 0..4 {
            if row != column {
                let by = left[row][column];
                for k in 0..4 {
                    left[row][k] -= by * left[column][k];
                    right[row][k] -= by * right[column][k];
                }
            }
        }
    }
    Some(right)
}

fn flat(matrix: &Matrix) -> [f32; 16] {
    std::array::from_fn(|at| matrix[at / 4][at % 4] as f32)
}

fn wide(vector: [f32; 3]) -> [f64; 3] {
    vector.map(f64::from)
}

/// From the world to the camera's space (right, up, forward), a point a row on the left.
fn to_camera(camera: &Camera) -> Option<Matrix> {
    let [right, up, forward, position] =
        [camera.right, camera.up, camera.forward, camera.position].map(wide);
    let from_camera: Matrix = [
        [right[0], right[1], right[2], 0.0],
        [up[0], up[1], up[2], 0.0],
        [forward[0], forward[1], forward[2], 0.0],
        [position[0], position[1], position[2], 1.0],
    ];
    inverse(&from_camera)
}

/// From the camera's space to the picture's: x and y over the tangents, depth `NEAR / distance`.
fn to_picture(camera: &Camera) -> Matrix {
    let [across, high] = camera.tangent.map(|tangent| f64::from(tangent.max(1e-6)));
    [
        [1.0 / across, 0.0, 0.0, 0.0],
        [0.0, 1.0 / high, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
        [0.0, 0.0, f64::from(NEAR), 0.0],
    ]
}

impl Look {
    /// The camera of the game's newest frame, and of the one before it.
    pub fn of(now: &Camera, before: &Camera) -> Option<Look> {
        let picture = to_picture(now);
        let unpicture = inverse(&picture)?;
        let world_now = inverse(&to_camera(now)?)?;
        // the picture's space now, to the world, to the camera before, to its picture
        let to_before = product(
            &product(&product(&unpicture, &world_now), &to_camera(before)?),
            &to_picture(before),
        );
        let from_before = inverse(&to_before)?;
        let [across, high] = now.tangent;
        Some(Look {
            to_picture: flat(&picture),
            from_picture: flat(&unpicture),
            to_before: flat(&to_before),
            from_before: flat(&from_before),
            position: now.position,
            up: now.up,
            right: now.right,
            forward: now.forward,
            near: NEAR,
            far: FAR,
            fov: 2.0 * high.atan(),
            aspect: across / high.max(1e-6),
        })
    }
}

/// The device extensions NVIDIA's Frame Generation wants on this card, to be asked for when the device is made: none
/// where this build has no NGX, or NGX cannot tell.
///
/// # Safety
/// The instance and card are live.
pub unsafe fn device_extensions(
    instance: vk::Instance,
    physical: vk::PhysicalDevice,
) -> Vec<std::ffi::CString> {
    crate::ngx::generation_extensions(instance, physical)
}

#[cfg(not(ngx))]
mod inner {
    use super::*;

    pub enum Session {}
    pub enum Feature {}

    impl Session {
        pub fn start(card: &Card) -> Result<Self, String> {
            Err(crate::ngx::there(card).err().unwrap_or_default())
        }

        pub fn most(&self) -> u32 {
            match *self {}
        }

        /// # Safety
        /// None is ever there to call this on.
        pub unsafe fn make(
            &self,
            _: vk::CommandBuffer,
            _: [u32; 2],
            _: vk::Format,
        ) -> Result<Feature, String> {
            match *self {}
        }
    }

    impl Feature {
        /// # Safety
        /// None is ever there to call this on.
        pub unsafe fn run(&mut self, _: vk::CommandBuffer, _: &Between) -> Result<(), String> {
            match *self {}
        }
    }
}

#[cfg(ngx)]
mod inner {
    use super::*;
    use crate::ngx::{self, Started, check};
    use std::ffi::c_void;
    use std::sync::Arc;

    /// NGX, started on one device, with Frame Generation there.
    pub struct Session {
        started: Arc<Started>,
    }

    impl Session {
        /// Takes seconds when NGX is not started yet: for a thread of its own.
        ///
        /// The device was made with the extensions NGX wants, and outlives this.
        pub fn start(card: &Card) -> Result<Self, String> {
            let started = ngx::start(card)?;
            match started.generation {
                0 => Err("the card, its driver or nvngx_dlssg is not there for it".into()),
                _ => Ok(Session { started }),
            }
        }

        /// How many frames it makes between two of the game's at most.
        pub fn most(&self) -> u32 {
            self.started.generation
        }

        /// Makes it ready for frames of one size and format.
        ///
        /// # Safety
        /// `commands` is being recorded and is run before anything recorded with what comes back.
        pub unsafe fn make(
            &self,
            commands: vk::CommandBuffer,
            [width, height]: [u32; 2],
            format: vk::Format,
        ) -> Result<Feature, String> {
            let mut made = std::ptr::null_mut();
            // SAFETY: the session is live, and the rest is as the caller says.
            check(unsafe {
                ngx::specter_ngx_make_between(commands, width, height, format, &mut made)
            })?;
            Ok(Feature { made, _started: self.started.clone() })
        }
    }

    /// It, ready for frames of one size. The card must be done with everything recorded with it before it goes.
    pub struct Feature {
        made: *mut c_void,
        // (NGX stays while this does)
        _started: Arc<Started>,
    }

    // SAFETY: NGX asks for one caller at a time, which src/ngx.cpp's lock sees to, and not for one thread.
    unsafe impl Send for Feature {}

    impl Feature {
        /// Records the making of one frame. Nothing is bound afterwards that was before.
        ///
        /// # Safety
        /// `commands` is being recorded, and the images live until the card has run them.
        pub unsafe fn run(
            &mut self,
            commands: vk::CommandBuffer,
            between: &Between,
        ) -> Result<(), String> {
            // SAFETY: the feature is live, and the rest is as the caller says.
            check(unsafe { ngx::specter_ngx_between(commands, self.made, between) })
        }
    }

    impl Drop for Feature {
        fn drop(&mut self) {
            // SAFETY: the card is done with it, by this type's word.
            unsafe { ngx::specter_ngx_free(self.made) };
        }
    }
}

pub use inner::{Feature, Session};

#[cfg(test)]
mod tests {
    use super::*;

    /// As src/ngx.cpp has it.
    #[test]
    fn layout() {
        assert_eq!(size_of::<Look>(), 4 * 16 * 4 + 4 * 3 * 4 + 4 * 4);
        assert_eq!(size_of::<Between>(), 5 * 32 + size_of::<Look>() + 12 + 4);
    }

    fn apply(matrix: &[f32; 16], point: [f64; 4]) -> [f64; 4] {
        std::array::from_fn(|column| {
            (0..4).map(|k| point[k] * f64::from(matrix[k * 4 + column])).sum()
        })
    }

    fn camera(position: [f32; 3], yaw: f32) -> Camera {
        let (sin, cos) = yaw.sin_cos();
        Camera {
            position,
            forward: [sin, 0.0, cos],
            right: [cos, 0.0, -sin],
            up: [0.0, 1.0, 0.0],
            tangent: [0.8, 0.45],
        }
    }

    /// A point seen by the camera before, its depth as Specter writes it, lands where the matrices say.
    #[test]
    fn matrices_carry_a_point_to_the_frame_before() {
        let now = camera([1.0, 2.0, 3.0], 0.3);
        let before = camera([0.5, 2.0, 2.0], 0.2);
        let look = Look::of(&now, &before).unwrap();
        let point = [4.0f64, 3.0, 12.0];
        let picture = |camera: &Camera| {
            let away: [f64; 3] = std::array::from_fn(|k| point[k] - f64::from(camera.position[k]));
            let dot = |axis: [f32; 3]| (0..3).map(|k| away[k] * f64::from(axis[k])).sum::<f64>();
            let distance = dot(camera.forward);
            [
                dot(camera.right) / distance / f64::from(camera.tangent[0]),
                dot(camera.up) / distance / f64::from(camera.tangent[1]),
                f64::from(NEAR) / distance,
            ]
        };
        let [x, y, depth] = picture(&now);
        let carried = apply(&look.to_before, [x, y, depth, 1.0]);
        let carried = [carried[0] / carried[3], carried[1] / carried[3], carried[2] / carried[3]];
        let expected = picture(&before);
        for k in 0..3 {
            assert!((carried[k] - expected[k]).abs() < 1e-4, "{carried:?} {expected:?}");
        }
        // and back
        let back = apply(&look.from_before, [carried[0], carried[1], carried[2], 1.0]);
        assert!((back[0] / back[3] - x).abs() < 1e-4 && (back[2] / back[3] - depth).abs() < 1e-4);
        // the camera's own space and back
        let there = apply(&look.from_picture, apply(&look.to_picture, [0.3, -0.2, 7.0, 1.0]));
        assert!(
            (there[0] / there[3] - 0.3).abs() < 1e-5 && (there[2] / there[3] - 7.0).abs() < 1e-5
        );
    }
}
