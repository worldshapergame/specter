//! How much light a surface gives back as from a mirror, by how smooth it is and how it is looked at: the numbers behind
//! shaders/surface.slang. Surfaces are taken to be made of tiny mirrors that lean as GGX has it, and stand in each
//! other's light (Walter and others, 2007; Heitz, 2014), each giving back more the flatter light falls on it (Schlick,
//! 1994).

/// So many steps each way.
pub const STEPS: usize = 32;

/// For each roughness a row, and in it for each square root of the cosine of the angle looked from: how much comes back
/// of evenly bright surroundings for each part that the surface gives back of light falling straight on it, and how much
/// besides.
pub fn table() -> Vec<[f32; 2]> {
    let step = |at: usize| at as f64 / (STEPS - 1) as f64;
    (0..STEPS * STEPS)
        .map(|at| {
            let upright = step(at % STEPS).powi(2).max(1e-5);
            split(upright, step(at / STEPS)).map(|part| part as f32)
        })
        .collect()
}

/// One entry of it: looked at from where the cosine is `upright`.
fn split(upright: f64, rough: f64) -> [f64; 2] {
    const TURNS: usize = 32;
    const DEPTHS: usize = 64;
    let a = (rough * rough).max(1e-4);
    let view = [(1.0 - upright * upright).sqrt(), 0.0, upright];
    let hidden = |cosine: f64| (a * a + (1.0 - a * a) * cosine * cosine).sqrt();
    let mut sum = [0.0; 2];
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
        let more = (1.0 - met).powi(5);
        sum = [sum[0] + through * (1.0 - more), sum[1] + through * more];
    }
    sum.map(|part| part / (TURNS * DEPTHS) as f64)
}

fn normal(v: [f64; 3]) -> [f64; 3] {
    let length = v.iter().map(|part| part * part).sum::<f64>().sqrt();
    v.map(|part| part / length)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same, summed over all ways light can come from instead of over the tiny mirrors.
    fn slowly(upright: f64, rough: f64) -> [f64; 2] {
        const EACH: usize = 1200;
        let a = rough * rough;
        let view = [(1.0 - upright * upright).sqrt(), 0.0, upright];
        let hidden = |cosine: f64| (a * a + (1.0 - a * a) * cosine * cosine).sqrt();
        let mut sum = [0.0; 2];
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
            let more = (1.0 - met).powi(5);
            let all = many * seen * out;
            sum = [sum[0] + all * (1.0 - more), sum[1] + all * more];
        }
        sum.map(|part| part * std::f64::consts::TAU / (EACH * EACH) as f64)
    }

    #[test]
    fn as_summed_over_all_ways() {
        for (upright, rough) in [(1.0, 0.5), (0.5, 0.4), (0.2, 0.7), (0.9, 1.0), (0.05, 0.85)] {
            let (fast, slow) = (split(upright, rough), slowly(upright, rough));
            for (a, b) in fast.iter().zip(slow) {
                assert!((a - b).abs() < 0.004, "{upright} {rough}: {fast:?} {slow:?}");
            }
        }
    }

    #[test]
    fn never_more_than_there_was() {
        let table = table();
        assert!(table.iter().all(|[a, b]| *a >= 0.0 && *b >= 0.0 && a + b <= 1.0001));
        // A mirror looked at from straight above gives back just its share, and from the side all
        let smooth = &table[..STEPS];
        assert!((smooth[STEPS - 1][0] - 1.0).abs() < 1e-3 && smooth[STEPS - 1][1] < 1e-3);
        assert!(smooth[0][1] > 0.9, "{:?}", smooth[0]);
    }
}
