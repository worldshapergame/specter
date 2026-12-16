//! Bare metals by wavelength. What a metal gives back depends on the wavelength, and it has no colour besides that. Six
//! were measured; any other colour that metal has is made of those that look most like it.

use crate::optics::{ALUMINIUM, BRASS, CHROME, COPPER, GOLD, IRON};
use crate::spectral::{Bands, color, light};
use std::sync::OnceLock;

/// What each gives back of light that falls straight on it. From tools/spectral/metals.py: iron, copper, gold, aluminium,
/// brass and chrome.
pub const MEASURED: [Bands; 6] = [
    [0.486, 0.492, 0.499, 0.509, 0.512, 0.520, 0.527, 0.533],
    [0.498, 0.525, 0.549, 0.579, 0.613, 0.748, 0.903, 0.943],
    [0.409, 0.408, 0.404, 0.483, 0.755, 0.889, 0.933, 0.963],
    [0.924, 0.923, 0.921, 0.919, 0.916, 0.913, 0.910, 0.904],
    [0.379, 0.402, 0.487, 0.655, 0.774, 0.844, 0.871, 0.891],
    [0.542, 0.551, 0.558, 0.559, 0.555, 0.551, 0.552, 0.557],
];

/// How many steps of red's and blue's share of a colour the table has.
pub const STEPS: usize = 64;

/// No entry of it is larger than this.
pub const MOST: f32 = 4.0;

/// What the same measurements say of each of those for Hoffman's term, by their n and k in crate::optics: how much less than
/// Schlick's curve they give back near 82 degrees, for each part they give back straight.
pub fn measured_drops() -> [Bands; 6] {
    [IRON, COPPER, GOLD, ALUMINIUM, BRASS, CHROME].map(|metal| metal.drop())
}

/// What is added to each entry of [`drops`], so that none is below 0.
pub const DROPS_FROM: f32 = 0.5;

/// How bright the metals of each table of [`drops`] are: their red, green and blue together. In colour the measured grey
/// metals are alike, but bright aluminium bends back from Schlick's curve far less than dark iron and chrome.
pub const BRIGHTS: [f32; 4] = [0.75, 1.5, 2.25, 3.0];

/// How much a step in brightness counts against one in colour: metals differ in the shares of their colour by tenths, in
/// brightness by whole ones.
const BRIGHT_COUNTS: f32 = 0.1;

/// For each share of blue a row, and in it for each share of red: what metal in that colour gives back, if its red, green
/// and blue are 1 together.
pub fn table() -> &'static [Bands] {
    static TABLE: OnceLock<Vec<Bands>> = OnceLock::new();
    TABLE.get_or_init(|| every(made))
}

/// The same for Hoffman's term, for each of [`BRIGHTS`] one under the other: what [`crate::optics::Metal::drop`] says of
/// metal in that colour, and [`DROPS_FROM`].
pub fn drops() -> &'static [Bands] {
    static TABLE: OnceLock<Vec<Bands>> = OnceLock::new();
    TABLE.get_or_init(|| {
        BRIGHTS
            .iter()
            .flat_map(|&all| every(|wanted| dropped(wanted, all).map(|drop| drop + DROPS_FROM)))
            .collect()
    })
}

fn every(entry: impl Fn([f32; 3]) -> Bands) -> Vec<Bands> {
    let share = |step: usize| step as f32 / (STEPS - 1) as f32;
    (0..STEPS * STEPS)
        .map(|at| {
            let (red, blue) = (share(at % STEPS), share(at / STEPS));
            // (outside of what there is: as at the edge)
            let over = (red + blue).max(1.0);
            let (red, blue) = (red / over, blue / over);
            entry([red, 1.0 - red - blue, blue])
        })
        .collect()
}

/// How much each measured metal counts for one in a colour whose parts are 1 together, and as bright as `all` says if it
/// is told; and how much each gives back for that brightness.
fn weights(wanted: [f32; 3], all: Option<f32>) -> [(f32, f32); 6] {
    MEASURED.map(|metal| {
        let looks = color(&metal);
        let bright: f32 = looks.iter().sum();
        let mut apart: f32 = looks.iter().zip(wanted).map(|(a, b)| (a / bright - b).powi(2)).sum();
        if let Some(all) = all {
            apart += ((bright - all) * BRIGHT_COUNTS).powi(2);
        }
        ((apart + 1e-5).powi(-2), bright)
    })
}

/// Metal in a colour whose parts are 1 together.
fn made(wanted: [f32; 3]) -> Bands {
    let mut sum = [0.0; 8];
    let mut weights_all = 0.0;
    for (metal, (weight, all)) in MEASURED.iter().zip(weights(wanted, None)) {
        weights_all += weight;
        sum.iter_mut().zip(metal).for_each(|(sum, band)| *sum += weight * band / all);
    }
    let like = sum.map(|band| band / weights_all);
    // What it looks else than those do is a thin layer on it: of light that gets through, some is gone
    let looks = color(&like);
    let layer = light(std::array::from_fn(|i| wanted[i].max(0.0) / looks[i].max(1e-3)));
    std::array::from_fn(|i| (like[i] * layer[i]).clamp(0.0, MOST))
}

/// What [`crate::optics::Metal::drop`] says of metal in a colour whose parts are 1 together, and as bright as `all`.
fn dropped(wanted: [f32; 3], all: f32) -> Bands {
    let mut sum = [0.0; 8];
    let mut weights_all = 0.0;
    for ((weight, _), drops) in weights(wanted, Some(all)).into_iter().zip(measured_drops()) {
        weights_all += weight;
        sum.iter_mut().zip(drops).for_each(|(sum, band)| *sum += weight * band);
    }
    sum.map(|band| band / weights_all)
}

/// What metal in this colour gives back of light that falls straight on it.
pub fn metal(color: [f32; 3]) -> Bands {
    let all: f32 = color.iter().sum();
    if all <= 0.0 {
        return [0.0; 8];
    }
    made(color.map(|part| part / all)).map(|band| (band * all).min(1.0))
}

/// What [`crate::optics::Metal::drop`] says of metal in this colour, between the tables of [`drops`] as the card reads them.
pub fn drop(color: [f32; 3]) -> Bands {
    let all: f32 = color.iter().sum();
    if all <= 0.0 {
        return [0.0; 8];
    }
    let wanted = color.map(|part| part / all);
    let place = (all / BRIGHTS[0] - 1.0).clamp(0.0, (BRIGHTS.len() - 1) as f32);
    let first = (place as usize).min(BRIGHTS.len() - 2);
    let part = place - first as f32;
    let [a, b] = [first, first + 1].map(|at| dropped(wanted, BRIGHTS[at]));
    std::array::from_fn(|band| a[band] * (1.0 - part) + b[band] * part)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Between the steps of the table, as the card reads it.
    fn read(color: [f32; 3]) -> Bands {
        let all: f32 = color.iter().sum();
        let at = [color[0], color[2]].map(|part| part / all * (STEPS - 1) as f32);
        let first = at.map(|at| (at as usize).min(STEPS - 2));
        let [a, b] = [0, 1].map(|i| at[i] - first[i] as f32);
        let entry = |x: usize, y: usize| table()[(first[1] + y) * STEPS + first[0] + x];
        std::array::from_fn(|i| {
            let row = |y| entry(0, y)[i] * (1.0 - a) + entry(1, y)[i] * a;
            ((row(0) * (1.0 - b) + row(1) * b) * all).min(1.0)
        })
    }

    #[test]
    fn what_looks_like_one_is_one() {
        for measured in &MEASURED {
            let looks = color(measured);
            for found in [metal(looks), read(looks)] {
                for (a, b) in found.iter().zip(measured) {
                    assert!((a - b).abs() < 0.02, "{found:?} for {measured:?}");
                }
                let seen = color(&found);
                let off = seen.iter().zip(looks).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                assert!(off < 0.01, "{seen:?} for {looks:?}");
            }
        }
    }

    #[test]
    fn any_color_comes_back() {
        for wanted in [[0.1; 3], [0.3, 0.2, 0.1], [0.2, 0.25, 0.3], [0.5, 0.3, 0.15]] {
            let found = color(&read(wanted));
            let off = found.iter().zip(wanted).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off < 0.01, "{found:?} for {wanted:?}");
        }
        assert!(table().iter().flatten().all(|band| (0.0..MOST).contains(band)));
    }

    #[test]
    fn measured_drops_come_back() {
        assert!(drops().iter().flatten().all(|band| (0.0..MOST).contains(band)));
        for (measured, drops) in MEASURED.iter().zip(measured_drops()) {
            for (a, b) in drop(color(measured)).iter().zip(drops) {
                assert!((a - b).abs() < 0.05, "{a} for {b}");
            }
        }
    }
}
