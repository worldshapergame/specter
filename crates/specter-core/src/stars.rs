//! The stars of the night sky, as bright and of the colour they are, where they are: the Yale Bright Star Catalogue's
//! 9096 (data/sky/stars.bin, its NOTICE), on the sky that turns about its pole as the sun goes round it.

use std::f32::consts::PI;

use crate::spectral::{Bands, D65, WAVELENGTHS, brightness, color};

/// The stars, brightest first: little-endian, "BWST", its version (2), how many, then for each its right ascension and
/// declination (radians, J2000), V and colour temperature (kelvin), as f32.
const TABLE: &[u8] = include_bytes!("../../../data/sky/stars.bin");

/// The light a star of V magnitude 0 brings, on a surface facing it outside the air, lux (Allen's Astrophysical
/// Quantities: 2.54e-6 lux).
const ZERO: f32 = 2.54e-6;
/// The tilt of the Earth's axis to its way round the sun (J2000).
const TILT: f32 = 0.409_093;

/// The sky's cells, on each face of a cube about the eye: CELLS across and down.
pub const CELLS: usize = 16;
/// How far from its middle a star's light may reach (radians): each cell lists every star that reaches into it.
pub const REACH: f32 = 0.02;

/// One star as the card reads it (`Star` in shaders/rays.slang): its way, among the stars (x toward the equinox, z
/// toward the north pole), and its light outside the air on a surface facing it, in lux.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Star {
    pub way: [f32; 3],
    pub unused: f32,
    pub light: Bands,
}

/// All of them, and for each cell where its list begins and how many it has (`start | count << 16`), then the lists.
pub struct Stars {
    pub stars: Vec<Star>,
    pub cells: Vec<u32>,
}

/// The stars from the table, and the cells they are listed in.
pub fn stars() -> Stars {
    let number = |at: usize| u32::from_le_bytes(TABLE[at..at + 4].try_into().unwrap_or_default());
    let real = |at: usize| f32::from_bits(number(at));
    let count = if TABLE.len() >= 12 && &TABLE[..4] == b"BWST" && number(4) == 2 {
        number(8) as usize
    } else {
        0
    };
    let count = count.min((TABLE.len().saturating_sub(12)) / 16);
    let stars: Vec<Star> = (0..count)
        .map(|i| {
            let at = 12 + 16 * i;
            let (right, up, v, warm) = (real(at), real(at + 4), real(at + 8), real(at + 12));
            let way = [up.cos() * right.cos(), up.cos() * right.sin(), up.sin()];
            let light = ZERO * 10f32.powf(-0.4 * v);
            Star { way, unused: 0.0, light: glow(warm).map(|band| band * light) }
        })
        .collect();
    let mut lists: Vec<Vec<u32>> = vec![Vec::new(); 6 * CELLS * CELLS];
    for (i, star) in stars.iter().enumerate() {
        let way = star.way;
        let side = if way[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let a = normalize(cross(side, way));
        let b = cross(way, a);
        // (its middle, and 16 places on the rim of what it reaches: the cells are far wider than that)
        for k in 0..17 {
            let (out, turn) = if k == 0 { (0.0, 0.0) } else { (REACH, (k - 1) as f32 * PI / 8.0) };
            let place = normalize(std::array::from_fn(|j| {
                way[j] + a[j] * out * turn.cos() + b[j] * out * turn.sin()
            }));
            let list = &mut lists[cell(place)];
            if !list.contains(&(i as u32)) {
                list.push(i as u32);
            }
        }
    }
    let mut cells = vec![0u32; lists.len()];
    for (c, list) in lists.iter().enumerate() {
        let start = cells.len() - lists.len();
        cells[c] = start as u32 | (list.len() as u32) << 16;
        cells.extend_from_slice(list);
    }
    Stars { stars, cells }
}

/// The cell a way among the stars lies in: the face of the cube its largest part points through, then across and down
/// on it (as shaders/rays.slang starCell).
pub fn cell(way: [f32; 3]) -> usize {
    let size = way.map(f32::abs);
    let axis = if size[0] >= size[1] && size[0] >= size[2] {
        0
    } else if size[1] >= size[2] {
        1
    } else {
        2
    };
    let face = axis * 2 + usize::from(way[axis] < 0.0);
    let (u, v) = (way[(axis + 1) % 3] / size[axis], way[(axis + 2) % 3] / size[axis]);
    let at = |x: f32| (((x + 1.0) * 0.5 * CELLS as f32) as usize).min(CELLS - 1);
    (face * CELLS + at(v)) * CELLS + at(u)
}

/// The light of a star this hot at each wavelength (Planck's law), over daylight's, as bright as 1 together.
fn glow(warm: f32) -> Bands {
    let planck = WAVELENGTHS.map(|nm| {
        let metres = nm * 1e-9;
        1.0 / (metres.powi(5) * ((1.438_777e-2 / (metres * warm.max(1000.0))).exp() - 1.0))
    });
    let light: Bands = std::array::from_fn(|band| planck[band] / D65[band]);
    let bright = brightness(color(&light)).max(1e-30);
    light.map(|band| band / bright)
}

/// Where the stars are seen: three ways in the world, toward the equinox (right ascension 0 on the celestial equator),
/// toward right ascension 6 hours on it, and toward the north celestial pole. From the way the sky turns (`axis`, which
/// it turns about by the right hand, as the sun goes round it: the pole is the other way) and where the sun is: its
/// declination is where it is between the poles, and that tells where on its year's way it is (taken in spring and
/// summer, from the March equinox to the June solstice and back to the equator), so how far its right ascension is
/// from the equinox.
pub fn among(axis: [f32; 3], sun: [f32; 3]) -> [[f32; 3]; 3] {
    let pole = normalize(axis.map(|x| -x));
    let high = dot(sun, pole).clamp(-1.0, 1.0);
    let along = (high / TILT.sin()).clamp(-1.0, 1.0).asin();
    let right = (TILT.cos() * along.sin()).atan2(along.cos());
    let flat = normalize(std::array::from_fn(|i| sun[i] - high * pole[i]));
    let across = cross(pole, flat);
    let (sin, cos) = right.sin_cos();
    let equinox: [f32; 3] = std::array::from_fn(|i| cos * flat[i] - sin * across[i]);
    [equinox, cross(pole, equinox), pole]
}

/// What the air takes of starlight coming from straight up, as an optical depth at each wavelength: the air, the haze
/// and ozone of [`crate::air`]. Through more air it is that times the air mass.
pub fn zenith_depth() -> Bands {
    crate::air::zenith_depth()
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalize(a: [f32; 3]) -> [f32; 3] {
    let length = dot(a, a).sqrt().max(1e-30);
    a.map(|x| x / length)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_holds_the_stars_everyone_knows() {
        let all = stars();
        assert_eq!(all.stars.len(), 9096);
        // Sirius first: V -1.46, so about 9.7e-6 lux; and white-blue
        let sirius = &all.stars[0];
        let lux = brightness(color(&sirius.light));
        assert!((lux / 9.73e-6 - 1.0).abs() < 0.02, "{lux}");
        let [red, _, blue] = color(&sirius.light);
        assert!(blue > red);
        // Every star is in the cell of its own way
        for (i, star) in all.stars.iter().enumerate() {
            let c = all.cells[cell(star.way)];
            let (start, count) = ((c & 0xFFFF) as usize, (c >> 16) as usize);
            let list = &all.cells[6 * CELLS * CELLS + start..][..count];
            assert!(list.contains(&(i as u32)), "{i}");
        }
    }

    #[test]
    fn the_sky_turns_about_the_pole_with_the_sun_where_it_is() {
        // At the equinox, 40 degrees north, the pole 40 degrees up toward the north (y), the sun in the south at noon
        let lat = 40f32.to_radians();
        let pole = [0.0, lat.cos(), lat.sin()];
        let sun = [0.0, -lat.sin(), lat.cos()];
        let axes = among(pole.map(|x| -x), sun);
        // The sun is on the celestial equator at right ascension 0: on the equinox's way
        assert!(dot(axes[0], sun) > 0.999, "{:?}", axes[0]);
        assert!(dot(axes[2], pole) > 0.999);
        // At midsummer the sun stands 23.4 degrees above the equator, at 6 hours: toward the second way
        let high = TILT;
        let flat = [0.0, -lat.sin(), lat.cos()];
        let summer: [f32; 3] = std::array::from_fn(|i| flat[i] * high.cos() + pole[i] * high.sin());
        let axes = among(pole.map(|x| -x), summer);
        let seen = [dot(summer, axes[0]), dot(summer, axes[1]), dot(summer, axes[2])];
        assert!(
            seen[0].abs() < 0.01 && seen[1] > 0.9 && (seen[2] - high.sin()).abs() < 0.01,
            "{seen:?}"
        );
    }
}
