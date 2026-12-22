//! Calibrated source spectrum. Pack two real inputs in one complex FFT.
//! Pair the conjugate bins before summing power so opposite stereo phases
//! never cancel. All allocation/planning is confined to the probe worker.
use super::*;

pub const BINS: usize = 32;
pub const N: usize = 2048;
pub const HOP: u64 = 240;
pub const LAYERS: usize = 4;
#[derive(Clone, Copy, Default)]
pub struct Energy(pub [f32; BINS]);
struct Plan {
    angles: Vec<[f32; 2]>,
    perm: Vec<usize>,
    hann: Vec<f32>,
    colors: [V; BINS],
    weights: [[f32; BINS]; 3],
}
static PLAN: OnceLock<Plan> = OnceLock::new();
// One FFT line per band for the eight lowest positive bins. Above this
// approximately 3.5 bands/octave to Nyquist. The crossover is continuous.
pub fn center(i: usize) -> f32 {
    let low = RATE / N as f32;
    if i < 8 { low * (i + 1) as f32 } else { 8. * low * (2f32).powf(7. * (i as f32 - 7.) / 24.) }
}
fn index(hz: f32) -> f32 {
    let k = hz * N as f32 / RATE;
    if k <= 8. {
        (k - 1.).max(0.)
    } else {
        (7. + (k / 8.).log2() * 24. / 7.).min((BINS - 1) as f32)
    }
}
fn color(i: usize) -> V {
    // Continuous hue scale from deep red to violet.
    let x = i as f32 / (BINS - 1) as f32 * 4.75;
    [0., 4., 2.].map(|shift| 0.035 + 0.965 * (((x + shift) % 6. - 3.).abs() - 1.).clamp(0., 1.))
}
fn plan() -> &'static Plan {
    PLAN.get_or_init(|| {
        let angles = (0..N)
            .map(|k| {
                let (s, c) = (-std::f32::consts::TAU * k as f32 / N as f32).sin_cos();
                [c, s]
            })
            .collect::<Vec<_>>();
        let hann = angles.iter().map(|x| 0.5 - 0.5 * x[0]).collect();
        let perm = (0..N).map(|i| i.reverse_bits() >> (usize::BITS - N.ilog2())).collect();
        // Energy shares of the actual split used for the material response.
        let by_band: [V; BINS] = std::array::from_fn(|i| {
            let (s, c) = (std::f32::consts::TAU * center(i) / RATE).sin_cos();
            let lp = |k: f32| {
                let a = 1. - (1. - k) * c;
                let b = (1. - k) * s;
                [k * a / (a * a + b * b), -k * b / (a * a + b * b)]
            };
            let a = lp(0.0448);
            let b = lp(0.325);
            let e = [
                a[0] * a[0] + a[1] * a[1],
                (b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2),
                (1. - b[0]).powi(2) + b[1] * b[1],
            ];
            mul(e, 1. / (e[0] + e[1] + e[2]))
        });
        // Contiguous frequency lanes let the probe loop vectorise each
        // material filter across the spectrum.
        let weights = std::array::from_fn(|j| std::array::from_fn(|i| by_band[i][j]));
        Plan { angles, hann, perm, colors: std::array::from_fn(color), weights }
    })
}
impl Energy {
    pub fn analyze(mut pcm: impl FnMut(isize) -> [f32; 2], rate: f32) -> Self {
        let plan = plan();
        let mut x = [[0.; 2]; N];
        let mut rms = 0.;
        let mut n = 0;
        for i in 0..N {
            let j = i as isize - (N / 2) as isize;
            let v = pcm(j);
            if j.unsigned_abs() < (rate * 0.00125).ceil() as usize {
                rms += 0.5 * (v[0] * v[0] + v[1] * v[1]);
                n += 1;
            }
            x[plan.perm[i]] = [v[0] * plan.hann[i], v[1] * plan.hann[i]];
        }
        if rms == 0. || !rms.is_finite() {
            return Self::default();
        }
        let mut half = 1;
        while half < N {
            for chunk in x.chunks_exact_mut(half * 2) {
                for i in 0..half {
                    let [c, s] = plan.angles[i * (N / (2 * half))];
                    let [u, v] = chunk[i + half];
                    let a = u * c - v * s;
                    let b = u * s + v * c;
                    let [lo, hi] = chunk[i];
                    chunk[i] = [lo + a, hi + b];
                    chunk[i + half] = [lo - a, hi - b];
                }
            }
            half *= 2;
        }
        let mut out = Self::default();
        let mut total = 0.;
        for k in 0..=N / 2 {
            let f = k as f32 * rate / N as f32;
            if f > RATE * 0.5 {
                break;
            }
            let [a, b] = x[k];
            let [c, d] = x[(N - k) % N];
            let p = (a * a + b * b + c * c + d * d) * if k == 0 || k == N / 2 { 0.5 } else { 1. };
            let t = index(f);
            let i = t as usize;
            out.0[i] += p * (1. - t.fract());
            if i + 1 < BINS {
                out.0[i + 1] += p * t.fract();
            }
            total += p;
        }
        if total > 0. {
            out.scale(rms / (total * n as f32));
        }
        out
    }
    pub fn scale(&mut self, k: f32) {
        for v in &mut self.0 {
            *v *= k;
        }
    }
    pub fn add(&mut self, source: &Self, gain: V) {
        let basis = &plan().weights;
        for i in 0..BINS {
            let transfer = basis[0][i] * gain[0] + basis[1][i] * gain[1] + basis[2][i] * gain[2];
            self.0[i] += source.0[i] * transfer;
        }
    }
    /// Same transfer matrix as add(), transposed against the incident
    /// spectrum. The three entries weight the directional moments of a leg.
    pub fn material_power(&self) -> V {
        let basis = &plan().weights;
        std::array::from_fn(|j| {
            let mut partial = [0.; 8];
            for i in 0..BINS {
                partial[i % 8] += self.0[i] * basis[j][i];
            }
            partial.iter().sum()
        })
    }
    pub fn shift(&self, factor: f32) -> Self {
        if (factor - 1.).abs() < 0.0001 {
            return *self;
        }
        let mut out = Self::default();
        let offset = factor.log2() * 24. / 7.;
        for (i, &e) in self.0.iter().enumerate() {
            if e == 0. {
                continue;
            }
            // The upper coordinates are logarithmic. A common Doppler
            // ratio is just a translation there, with no pow/log per bin.
            let t = if i >= 7 && i as f32 + offset >= 7. {
                (i as f32 + offset).min((BINS - 1) as f32)
            } else {
                index(center(i) * factor)
            };
            let j = t as usize;
            out.0[j] += e * (1. - t.fract());
            if j + 1 < BINS {
                out.0[j + 1] += e * t.fract();
            }
        }
        out
    }
    pub fn sum(&self) -> f32 {
        self.0.iter().sum()
    }
    /// Split the measured spectral distribution into four equal-energy
    /// quantiles. Each contributes its own integrated hue in a 2x2 pixel
    /// footprint. This preserves simultaneous tones instead of assigning
    /// a single fictitious frequency to their average.
    pub fn project(&self) -> [[f32; 4]; LAYERS] {
        let mut out = [[0.; 4]; LAYERS];
        let power = self.sum();
        if power <= 0. || !power.is_finite() {
            return out;
        }
        let colors = &plan().colors;
        let size = power / LAYERS as f32;
        let (mut q, mut left) = (0, size);
        for (i, &e) in self.0.iter().enumerate() {
            let mut duration = e;
            while duration > 0. && q < LAYERS {
                let part = duration.min(left);
                for ch in 0..3 {
                    out[q][ch] += colors[i][ch] * part * LAYERS as f32;
                }
                duration -= part;
                left -= part;
                if left <= 0. {
                    q += 1;
                    left = size;
                }
            }
        }
        for word in &mut out {
            word[3] = power;
        }
        out
    }
}
