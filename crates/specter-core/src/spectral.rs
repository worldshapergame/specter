//! Light by wavelength. Specter follows it at eight fixed wavelengths, from the lamp to the eye, and only then makes a
//! colour of it. All light is told as a share of daylight (CIE D65) at the same wavelength, so white is eight ones.

use std::sync::OnceLock;

/// The light at each of [`WAVELENGTHS`].
pub type Bands = [f32; 8];

/// In nanometres.
pub const WAVELENGTHS: Bands = [417.5, 437.0, 463.5, 500.5, 542.5, 586.5, 620.0, 660.0];

/// Daylight (CIE D65) at each of them, as bright as 1 at 560 nm: from data/spectral/cie.csv, between its rows.
pub const D65: Bands = [0.92945, 0.9941, 1.16779, 1.09276, 1.04315, 0.91171, 0.87699, 0.80215];

/// How much of each makes red, green and blue (linear, as sRGB has them). From tools/spectral/bands.py: these eight come
/// closest to what all wavelengths together would look like, over many lamps and up to four surfaces in a row.
pub const TO_COLOR: [Bands; 3] = [
    [0.01863, 0.04345, -0.00924, -0.29259, -0.14964, 0.60742, 0.62056, 0.16141],
    [-0.01591, -0.04339, -0.01728, 0.26792, 0.66945, 0.19120, -0.03549, -0.01650],
    [0.11377, 0.34914, 0.55272, 0.11049, -0.08432, -0.03156, -0.00955, -0.00069],
];

/// How bright an eye finds light of this red, green and blue.
pub fn brightness([red, green, blue]: [f32; 3]) -> f32 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

pub fn color(light: &Bands) -> [f32; 3] {
    TO_COLOR.map(|share| share.iter().zip(light).map(|(a, b)| a * b).sum())
}

/// What a smooth spectrum with these three numbers gives back of each wavelength: Jakob and Hanika's sigmoid of a
/// parabola, "A Low-Dimensional Function Space for Efficient Spectral Upsampling", 2019.
fn smooth(c: [f32; 3]) -> (Bands, Bands) {
    let x = WAVELENGTHS.map(|nm| {
        let t = (nm - 540.0) / 120.0;
        (c[0] * t + c[1]) * t + c[2]
    });
    (x.map(|x| 0.5 + 0.5 * x / (1.0 + x * x).sqrt()), x.map(|x| 0.5 * (1.0 + x * x).powf(-1.5)))
}

/// Finds the smooth spectrum that looks like a colour, beginning from that of a colour close by.
fn fit(wanted: [f32; 3], c: &mut [f32; 3]) -> Bands {
    for _ in 0..40 {
        let (bands, steep) = smooth(*c);
        let off = color(&bands);
        let off: [f32; 3] = std::array::from_fn(|i| off[i] - wanted[i]);
        if off.iter().all(|off| off.abs() < 2e-5) {
            break;
        }
        // Gauss and Newton's step, held back a little so that it always exists
        let mut rows = [[0.0f64; 4]; 3];
        let change: [[f32; 3]; 3] = std::array::from_fn(|channel| {
            let mut sums = [0.0; 3];
            for (band, nm) in WAVELENGTHS.iter().enumerate() {
                let t = (nm - 540.0) / 120.0;
                let each = TO_COLOR[channel][band] * steep[band];
                sums[0] += each * t * t;
                sums[1] += each * t;
                sums[2] += each;
            }
            sums
        });
        for (a, row) in rows.iter_mut().enumerate() {
            for (b, value) in row.iter_mut().enumerate() {
                for channel in 0..3 {
                    let by = if b == 3 { off[channel] } else { change[channel][b] };
                    *value += f64::from(change[channel][a]) * f64::from(by);
                }
            }
            row[a] += 1e-9;
        }
        let mut step = solve(rows);
        let length = step.iter().map(|s| s * s).sum::<f64>().sqrt();
        const LONGEST: f64 = 4.0;
        if length > LONGEST {
            step = step.map(|s| s * LONGEST / length);
        }
        for (c, step) in c.iter_mut().zip(step) {
            *c = (*c - step as f32).clamp(-400.0, 400.0);
        }
    }
    smooth(*c).0
}

/// Three equations with three unknowns, by elimination.
fn solve(mut rows: [[f64; 4]; 3]) -> [f64; 3] {
    for i in 0..3 {
        let best = (i..3).max_by(|&a, &b| rows[a][i].abs().total_cmp(&rows[b][i].abs()));
        rows.swap(i, best.unwrap_or(i));
        let row = rows[i];
        for (other, changed) in rows.iter_mut().enumerate() {
            if other != i {
                let by = changed[i] / row[i];
                changed.iter_mut().zip(row).for_each(|(value, from)| *value -= by * from);
            }
        }
    }
    std::array::from_fn(|i| rows[i][3] / rows[i][i])
}

/// How many steps of red, green and blue the table has. A step is even on the square root of the light.
pub const STEPS: usize = 32;

/// What a surface of each colour gives back: red goes up fastest, then green.
pub fn table() -> &'static [Bands] {
    static TABLE: OnceLock<Vec<Bands>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let light = |step: usize| (step as f32 / (STEPS - 1) as f32).powi(2);
        let mut all = vec![[0.0; 8]; STEPS.pow(3)];
        for blue in 0..STEPS {
            for green in 0..STEPS {
                let mut c = [0.0; 3];
                for red in 0..STEPS {
                    let wanted = [red, green, blue].map(light);
                    let into = &mut all[(blue * STEPS + green) * STEPS + red];
                    *into = match wanted.iter().copied().fold(0.0, f32::max) {
                        0.0 => [0.0; 8],
                        _ => fit(wanted, &mut c),
                    };
                }
            }
        }
        // (a surface that gives back everything does so at each wavelength)
        all[STEPS.pow(3) - 1] = [1.0; 8];
        all
    })
}

/// What a surface of this colour gives back of each wavelength.
pub fn surface(color: [f32; 3]) -> Bands {
    let table = table();
    let at = color.map(|c| c.clamp(0.0, 1.0).sqrt() * (STEPS - 1) as f32);
    let first = at.map(|at| (at as usize).min(STEPS - 2));
    let mut sum = [0.0; 8];
    for corner in 0..8 {
        let up = [corner & 1, corner >> 1 & 1, corner >> 2];
        let part: f32 = (0..3)
            .map(|i| {
                let further = at[i] - first[i] as f32;
                if up[i] == 1 { further } else { 1.0 - further }
            })
            .product();
        let [red, green, blue] = [0, 1, 2].map(|i| first[i] + up[i]);
        let bands = &table[(blue * STEPS + green) * STEPS + red];
        sum.iter_mut().zip(bands).for_each(|(sum, band)| *sum += part * band);
    }
    sum
}

/// The light of something that shines in this colour, however brightly.
pub fn light(color: [f32; 3]) -> Bands {
    // (half as bright as a white surface, where spectra are smoothest)
    let strength = color.iter().copied().fold(0.0, f32::max) * 2.0;
    if strength <= 0.0 {
        return [0.0; 8];
    }
    surface(color.map(|c| c / strength)).map(|band| band * strength)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn off(a: [f32; 3], b: [f32; 3]) -> f32 {
        a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn white_is_white() {
        assert!(off(color(&[1.0; 8]), [1.0; 3]) < 2e-5);
        assert_eq!(surface([1.0; 3]), [1.0; 8]);
        assert_eq!(surface([0.0; 3]), [0.0; 8]);
        assert!(light([3.0; 3]).iter().all(|band| (band - 3.0).abs() < 1e-3));
    }

    #[test]
    fn colours_come_back() {
        let mut worst = 0.0f32;
        for i in 0..4913 {
            let wanted = [i % 17, i / 17 % 17, i / 289].map(|i| 0.02 + i as f32 / 16.0 * 0.85);
            let bands = surface(wanted);
            assert!(bands.iter().all(|band| (0.0..=1.0).contains(band)));
            // (the strongest colours there are no surface can have)
            let (least, most) = (
                wanted.iter().copied().fold(1.0, f32::min),
                wanted.iter().copied().fold(0.0, f32::max),
            );
            if least > most * 0.2 {
                worst = worst.max(off(color(&bands), wanted));
            }
        }
        assert!(worst < 0.01, "{worst}");
    }

    /// Lamps of several kinds on one surface after another, beside the same with a wavelength every 5 nm.
    #[test]
    fn eight_are_enough() {
        let file = include_str!("../../../data/spectral/cie.csv");
        let rows: Vec<[f64; 5]> = file
            .lines()
            .skip(1)
            .map(|line| {
                let mut numbers = line.split(',').map(|number| number.parse().unwrap());
                std::array::from_fn(|_| numbers.next().unwrap())
            })
            .collect();
        let sum = |part: usize, light: &dyn Fn(f64) -> f64| -> f64 {
            rows.iter().map(|row| row[part] * row[4] * light(row[0])).sum()
        };
        let whole = sum(2, &|_| 1.0);
        let see = |light: &dyn Fn(f64) -> f64| [1, 2, 3].map(|part| sum(part, light) / whole);
        let lab = |xyz: [f64; 3]| {
            let white = see(&|_| 1.0);
            let f: [f64; 3] = std::array::from_fn(|i| {
                let t = (xyz[i] / white[i]).max(0.0);
                if t > 216.0 / 24389.0 { t.cbrt() } else { (24389.0 / 27.0 * t + 16.0) / 116.0 }
            });
            [116.0 * f[1] - 16.0, 500.0 * (f[0] - f[1]), 200.0 * (f[1] - f[2])]
        };
        let to_xyz = |rgb: [f32; 3]| {
            let [r, g, b] = rgb.map(f64::from);
            [
                0.4124564 * r + 0.3575761 * g + 0.1804375 * b,
                0.2126729 * r + 0.7151522 * g + 0.0721750 * b,
                0.0193339 * r + 0.1191920 * g + 0.9503041 * b,
            ]
        };
        let shape = |c: [f32; 3], nm: f64| {
            let t = (nm - 540.0) / 120.0;
            let x = (f64::from(c[0]) * t + f64::from(c[1])) * t + f64::from(c[2]);
            0.5 + 0.5 * x / (1.0 + x * x).sqrt()
        };
        let body = |kelvin: f64, nm: f64| {
            let wave = |nm: f64| nm.powi(-5) / ((1.4387769e7 / (nm * kelvin)).exp() - 1.0);
            let daylight = rows[(((nm - 380.0) / 5.0).round() as usize).min(80)][4];
            wave(nm) / wave(560.0) / daylight
        };
        let colors = [
            [0.5, 0.2, 0.1],
            [0.15, 0.4, 0.12],
            [0.1, 0.2, 0.5],
            [0.6, 0.55, 0.4],
            [0.3, 0.08, 0.3],
        ];
        let surfaces = colors.map(|wanted| {
            let mut c = [0.0; 3];
            fit(wanted, &mut c);
            c
        });
        let (mut total, mut count) = (0.0, 0);
        for kelvin in [0.0, 2700.0, 4000.0, 9000.0] {
            let lamp = |nm| if kelvin == 0.0 { 1.0 } else { body(kelvin, nm) };
            for (i, &a) in surfaces.iter().enumerate() {
                for &b in &surfaces[i..] {
                    let light = |nm: f64| lamp(nm) * shape(a, nm) * shape(b, nm);
                    let few = WAVELENGTHS.map(|nm| light(f64::from(nm)) as f32);
                    let (all, few) = (lab(see(&light)), lab(to_xyz(color(&few))));
                    total += all.iter().zip(few).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
                    count += 1;
                }
            }
        }
        // (an eye sees a difference of about 2)
        let mean = total / f64::from(count);
        assert!(mean < 0.6, "{mean}");
    }
}
