//! Cameras read back out of the matrices a game draws with.

use crate::scene::Camera;

type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn scaled(a: V3, by: f32) -> V3 {
    a.map(|v| v * by)
}

fn sum(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// The camera whose matrix this is: each row, with a place and a 1, gives one of the picture's x, y, z and w. `None`
/// where nothing gets smaller with distance, as in menus, or where the numbers are no camera's.
pub fn camera(rows: &[[f32; 4]; 4]) -> Option<Camera> {
    let axis = |row: usize| [rows[row][0], rows[row][1], rows[row][2]];
    let (x, y, w) = (axis(0), axis(1), axis(3));
    let length = dot(w, w).sqrt();
    if !length.is_finite() || length < 1e-6 {
        return None;
    }
    // Everything is divided by w in the end, so a common factor means nothing
    let forward = scaled(w, 1.0 / length);
    let across = |v: V3| {
        let v = scaled(v, 1.0 / length);
        // What is left along the view moves the whole picture: half a pixel, or a jitter
        let straight = sum(v, scaled(forward, -dot(v, forward)));
        let size = dot(straight, straight).sqrt();
        (size.is_finite() && size > 1e-6).then(|| (scaled(straight, 1.0 / size), 1.0 / size))
    };
    let ((right, width), (up, height)) = (across(x)?, across(y)?);
    // The eye is where the three planes x = 0, y = 0 and w = 0 meet
    let (xy, yw, wx) = (cross(x, y), cross(y, w), cross(w, x));
    let volume = dot(x, yw);
    if !volume.is_finite() || volume.abs() < 1e-12 {
        return None;
    }
    let position = scaled(
        sum(sum(scaled(yw, rows[0][3]), scaled(wx, rows[1][3])), scaled(xy, rows[3][3])),
        -1.0 / volume,
    );
    if !position.iter().all(|v| v.is_finite()) || !(0.001..1000.0).contains(&width) {
        return None;
    }
    Some(Camera { position, forward, right, up, tangent: [width, height] })
}

/// Whether `other` sees what `camera` would see in a mirror, wherever that stands.
pub fn mirrored(camera: &Camera, other: &Camera) -> bool {
    let apart = sum(camera.position, scaled(other.position, -1.0));
    let distance = dot(apart, apart).sqrt();
    if distance.is_nan() || distance < 0.1 {
        return false;
    }
    let across = scaled(apart, 1.0 / distance);
    let turned = sum(camera.forward, scaled(across, -2.0 * dot(camera.forward, across)));
    dot(turned, other.forward) > 0.9999
}

/// The matrix of a camera, with things from `near` to `far` away put at depths 0 to 1.
pub fn matrix(camera: &Camera, near: f32, far: f32) -> [[f32; 4]; 4] {
    let row = |axis: V3, by: f32| {
        let axis = scaled(axis, by);
        [axis[0], axis[1], axis[2], -dot(axis, camera.position)]
    };
    let w = row(camera.forward, 1.0);
    let depth = far / (far - near);
    let mut z = w.map(|v| v * depth);
    z[3] -= near * depth;
    [row(camera.right, 1.0 / camera.tangent[0]), row(camera.up, 1.0 / camera.tangent[1]), z, w]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: &[f32], b: &[f32], by: f32) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < by)
    }

    #[test]
    fn there_and_back() {
        let (s, c) = 0.6f32.sin_cos();
        let eye = Camera {
            position: [1200.0, -3400.0, 88.0],
            forward: [c, s, 0.0],
            right: [s, -c, 0.0],
            up: [0.0, 0.0, 1.0],
            tangent: [1.334, 0.75],
        };
        let mut rows = matrix(&eye, 7.0, 30000.0);
        let back = camera(&rows).unwrap();
        assert!(near(&back.position, &eye.position, 0.01), "{back:?}");
        assert!(near(&back.forward, &eye.forward, 1e-5) && near(&back.right, &eye.right, 1e-5));
        assert!(near(&back.up, &eye.up, 1e-5) && near(&back.tangent, &eye.tangent, 1e-4));
        // The picture moved by half a pixel, and everything twice as large: the same camera
        let w = rows[3];
        rows[0].iter_mut().zip(w).for_each(|(x, w)| *x += w / 1366.0);
        let back = camera(&rows.map(|row| row.map(|v| v * 2.0))).unwrap();
        assert!(near(&back.position, &eye.position, 0.01) && near(&back.right, &eye.right, 1e-5));
    }

    #[test]
    fn in_a_mirror() {
        let (s, c) = 0.3f32.sin_cos();
        let eye = Camera {
            position: [10.0, 20.0, 64.0],
            forward: [c, 0.0, -s],
            right: [0.0, -1.0, 0.0],
            up: [s, 0.0, c],
            tangent: [1.3, 0.75],
        };
        let pond = Camera { position: [10.0, 20.0, -64.0], forward: [c, 0.0, s], ..eye };
        assert!(mirrored(&eye, &pond));
        assert!(!mirrored(&eye, &eye), "the same place");
        assert!(!mirrored(&eye, &Camera { position: [10.0, 20.0, -64.0], ..eye }));
    }

    #[test]
    fn menus_have_none() {
        let flat = [
            [0.00146, 0.0, 0.0, -1.0],
            [0.0, -0.0026, 0.0, 1.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        assert_eq!(camera(&flat), None);
        assert_eq!(camera(&[[0.0; 4]; 4]), None);
    }
}
