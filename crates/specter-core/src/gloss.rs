//! How much light a surface gives back as from a mirror, by how smooth it is and how it is looked at: the numbers behind
//! shaders/surface.slang. Surfaces are taken to be made of tiny mirrors that lean as GGX has it, and stand in each
//! other's light (Walter and others, 2007; Heitz, 2014). Each gives back more the flatter light falls on it, by a sum of a
//! few curves of the cosine it is met at, each so much: Schlick's (1994), Hoffman's term (2023), and for clear things one
//! more, as [`crate::optics::fitted`] has them. So the curves can be summed over the tiny mirrors once for all surfaces.

use crate::optics::BENT;
use std::sync::OnceLock;

/// So many steps each way.
pub const STEPS: usize = 32;

/// For each roughness a row, and in it for each square root of the cosine of the angle looked from: how much comes back
/// of evenly bright surroundings for each part that the surface gives back of light falling straight on it by Schlick's
/// curve, how much besides, and how much of Hoffman's term and of [`crate::optics::besides`] (each where it is 1).
pub fn table() -> &'static [[f32; 4]] {
    static TABLE: OnceLock<Vec<[f32; 4]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let step = |at: usize| at as f64 / (STEPS - 1) as f64;
        (0..STEPS * STEPS)
            .map(|at| {
                let upright = step(at % STEPS).powi(2).max(1e-5);
                sum(upright, step(at / STEPS), curves).map(|part| part as f32)
            })
            .collect()
    })
}

/// One entry of it, of any curves `parts` of the cosine at which light meets a tiny mirror: looked at from where the
/// cosine is `upright`.
fn sum<const N: usize>(upright: f64, rough: f64, parts: impl Fn(f64) -> [f64; N]) -> [f64; N] {
    const TURNS: usize = 32;
    const DEPTHS: usize = 64;
    let a = (rough * rough).max(1e-4);
    let view = [(1.0 - upright * upright).sqrt(), 0.0, upright];
    let hidden = |cosine: f64| (a * a + (1.0 - a * a) * cosine * cosine).sqrt();
    let mut sum = [0.0; N];
    for (i, j) in (0..TURNS * DEPTHS).map(|at| (at / DEPTHS, at % DEPTHS)) {
        // Leaning as those do that can be seen from there (Dupuy and Benyoub, 2023); the other side is the same
        let turn = std::f64::consts::PI * (i as f64 + 0.5) / TURNS as f64;
        let stretched = normal([view[0] * a, 0.0, view[2]]);
        let z = (1.0 - (j as f64 + 0.5) / DEPTHS as f64) * (1.0 + stretched[2]) - stretched[2];
        let flat = (1.0 - z * z).max(0.0).sqrt();
        let half = [flat * turn.cos() + stretched[0], flat * turn.sin(), z + stretched[2]];
        let half = normal([half[0] * a, half[1] * a, half[2].max(0.0)]);
        let met: f64 = half.iter().zip(view).map(|(a, b)| a * b).sum();
        let out = 2.0 * met * half[2] - view[2];
        if out <= 0.0 || met <= 0.0 {
            continue;
        }
        // How many of them light gets to and back from, of those it gets back from
        let (there, back) = (upright * hidden(out), out * hidden(upright));
        let through = out * (upright + hidden(upright)) / (there + back);
        for (sum, part) in sum.iter_mut().zip(parts(met)) {
            *sum += through * part;
        }
    }
    sum.map(|part| part / (TURNS * DEPTHS) as f64)
}

/// The curves at the cosine `met`: what of Schlick's curve goes with what is given back straight, what not, Hoffman's
/// term and [`crate::optics::besides`].
fn curves(met: f64) -> [f64; 4] {
    let more = (1.0 - met).powi(5);
    let bent = BENT as f64;
    [
        1.0 - more,
        more,
        met * (1.0 - met).powi(6) / (bent * (1.0 - bent).powi(6)),
        met * (1.0 - met).powi(3),
    ]
}

fn normal(v: [f64; 3]) -> [f64; 3] {
    let length = v.iter().map(|part| part * part).sum::<f64>().sqrt();
    v.map(|part| part / length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optics::{DIAMOND, LEAST, WATER, WINDOW, dielectric, fitted, fitted_parts};

    /// The same, summed over all ways light can come from instead of over the tiny mirrors.
    fn slowly(upright: f64, rough: f64) -> [f64; 4] {
        const EACH: usize = 1200;
        let a = rough * rough;
        let view = [(1.0 - upright * upright).sqrt(), 0.0, upright];
        let hidden = |cosine: f64| (a * a + (1.0 - a * a) * cosine * cosine).sqrt();
        let mut sum = [0.0; 4];
        for (i, j) in (0..EACH * EACH).map(|at| (at / EACH, at % EACH)) {
            let turn = std::f64::consts::TAU * (i as f64 + 0.5) / EACH as f64;
            let out = (j as f64 + 0.5) / EACH as f64;
            let flat = (1.0 - out * out).sqrt();
            let along = [flat * turn.cos(), flat * turn.sin(), out];
            let half = normal(std::array::from_fn(|i| along[i] + view[i]));
            let met: f64 = half.iter().zip(view).map(|(a, b)| a * b).sum();
            let spread = half[2] * half[2] * (a * a - 1.0) + 1.0;
            let many = a * a / (std::f64::consts::PI * spread * spread);
            let seen = 0.5 / (out * hidden(upright) + upright * hidden(out));
            let all = many * seen * out;
            for (sum, part) in sum.iter_mut().zip(curves(met)) {
                *sum += all * part;
            }
        }
        sum.map(|part| part * std::f64::consts::TAU / (EACH * EACH) as f64)
    }

    #[test]
    fn as_summed_over_all_ways() {
        for (upright, rough) in [(1.0, 0.5), (0.5, 0.4), (0.2, 0.7), (0.9, 1.0), (0.05, 0.85)] {
            let (fast, slow) = (sum(upright, rough, curves), slowly(upright, rough));
            for (a, b) in fast.iter().zip(slow) {
                assert!((a - b).abs() < 0.004, "{upright} {rough}: {fast:?} {slow:?}");
            }
        }
    }

    #[test]
    fn never_more_than_there_was() {
        let table = table();
        assert!(table.iter().all(|[a, b, c, d]| {
            let all = a + b;
            [*a, *b, *c, *d].iter().all(|part| *part >= 0.0)
                && all <= 1.0001
                && *c <= all
                && *d <= all
        }));
        // A mirror looked at from straight above gives back just its share, and from the side all
        let smooth = &table[..STEPS];
        assert!((smooth[STEPS - 1][0] - 1.0).abs() < 1e-3 && smooth[STEPS - 1][1] < 1e-3);
        assert!(smooth[0][1] > 0.9, "{:?}", smooth[0]);
    }

    /// What the card reads from the table for a clear thing, as shaders/surface.slang's `clearBack`.
    fn read(entry: [f32; 4], straight: f32) -> f64 {
        let [h, o] = fitted_parts(straight);
        let flattest = (straight / LEAST).min(1.0);
        (straight * entry[0] + flattest * (entry[1] + h * entry[2] + o * entry[3])) as f64
    }

    #[test]
    fn what_the_card_sums_is_what_its_tiny_mirrors_give_back() {
        // However much a clear thing gives back, the table says just what its tiny mirrors give back one by one, as the
        // card follows them: else light is made or lost where it goes round
        let step = |at: usize| at as f64 / (STEPS - 1) as f64;
        for straight in [0.01f32, 0.0204, 0.0426, 0.172, 0.5, 0.8, 0.95] {
            for (row, column) in [(0, 31), (1, 20), (6, 10), (10, 3), (31, 0)] {
                let upright = step(column).powi(2).max(1e-5);
                let one = sum(upright, step(row), |met| [fitted(met as f32, straight) as f64])[0];
                let read = read(table()[row * STEPS + column], straight);
                assert!((read - one).abs() < 2e-5, "{straight} {row} {column}: {read} {one}");
            }
        }
    }

    #[test]
    fn clear_things_give_back_what_fresnel_says_also_when_rough() {
        let step = |at: usize| at as f64 / (STEPS - 1) as f64;
        for clear in [WATER, WINDOW, DIAMOND] {
            let n = clear.n[4];
            let straight = ((n - 1.0) / (n + 1.0)).powi(2);
            for (row, column) in [(0, 31), (1, 20), (6, 10), (10, 3), (20, 1), (31, 0)] {
                let upright = step(column).powi(2).max(1e-5);
                let exact = sum(upright, step(row), |met| [dielectric(met as f32, n) as f64])[0];
                let read = read(table()[row * STEPS + column], straight);
                assert!((read / exact - 1.0).abs() < 0.02, "{n} {row} {column}: {read} {exact}");
            }
        }
    }
}
