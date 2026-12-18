//! The light of a clear sky, from the air it comes through: what the air itself scatters (Rayleigh), what the haze in
//! it scatters (Mie) and what ozone takes, as Hillaire has them ("A Scalable and Production Ready Sky and Atmosphere
//! Rendering Technique", EGSR 2020), at Specter's eight wavelengths. Light scattered once is followed along each way
//! through the sky; all that is scattered more often is a table by height and by how high the sun stands there (his
//! multiple scattering). Every optical depth is in closed form, so nothing is marched to the sun: Chapman's function
//! for the air and the haze, which thin out exponentially, and two shells for the ozone.
//!
//! The light is told for a sun outside the air whose light is 1 on a surface facing it, of the colour of the measured
//! sun there (TSIS-1); what the sky sends on is so much of it, per steradian. How bright the sun is, and so the sky,
//! is the caller's.

use std::f32::consts::PI;

use crate::spectral::{Bands, WAVELENGTHS, brightness, color};

/// Kilometres: the planet's radius, and where the air ends.
const GROUND: f32 = 6360.0;
const TOP: f32 = 6460.0;
/// And how high above the ground the sky is seen from.
const EYE: f32 = 0.2;
/// How high the air and the haze each go before they are thinner by e.
const AIR_HEIGHT: f32 = 8.0;
const HAZE_HEIGHT: f32 = 1.2;
/// What the air scatters at 550 nm at the ground, per kilometre (Hillaire's 13.558e-3); as the fourth power of the
/// wavelength at the others.
const AIR_550: f32 = 13.558e-3;
/// The haze of a clear day: an optical depth of 0.06 at 550 nm, more for the blue by the Angstrom exponent 1.3 of land's
/// aerosols; 0.9 of what it meets scattered, and the rest taken; and how much forward it scatters, g = 0.70 (AERONET's
/// continental aerosols, Dubovik et al. 2002, J. Atmos. Sci. 59, 590).
const HAZE_DEPTH: f32 = 0.06;
const ANGSTROM: f32 = 1.3;
const HAZE_ALBEDO: f32 = 0.9;
const HAZE_G: f32 = 0.70;
/// How much of what falls on the ground it gives back to the sky.
const GROUND_ALBEDO: f32 = 0.3;
/// The sine of half a degree: the Earth's shadow's edge in the sky, softened over it (the sun's disc and the air's
/// bending blur it).
const SHADOW_EDGE: f32 = 0.0087265;
/// Ozone's layer: a tent from 10 to 40 km, highest at 25 km, with 5.374e12 molecules in a cubic centimetre there (this
/// times its cross-section in cm² is what it takes per km).
const OZONE_PEAK: f32 = 5.374e17;
const OZONE_SHELLS: [f32; 4] = [GROUND + 10.0, GROUND + 17.5, GROUND + 32.5, GROUND + 40.0];

/// The sun outside the air at each wavelength, over daylight's, as bright as 1 together: the TSIS-1 Hybrid Solar
/// Reference Spectrum (Coddington et al. 2021, GRL 48, e2020GL091709), averaged over 15 nm.
pub const SUN_OUTSIDE: Bands = [0.979, 0.9523, 0.939, 0.9555, 0.9728, 1.0627, 1.0255, 1.0281];
/// The sky's own light at night, without a moon (airglow, the zodiacal light and the stars too faint to tell apart), as
/// a share of the sun's outside the air (134.6 klux): about 2e-4 cd/m², 21.6 magnitudes a square arcsecond.
pub const NIGHT_GLOW: f32 = 2e-4 / 134_640.0;

/// The ways the sky's table holds: [`ROWS`] heights, whose sines are (i / (ROWS - 1))², close together at the horizon;
/// and [`COLUMNS`] ways around from the sun's, π (j / (COLUMNS - 1))² from it, close together by the sun. Each holds
/// [`EACH`] numbers: all the light from there but that the haze scattered once, then what the haze scattered once in
/// all directions alike, which the way's angle to the sun shapes ([`haze_phase`]).
pub const ROWS: usize = 48;
pub const COLUMNS: usize = 24;
pub const EACH: usize = 16;

/// Where the multiple scattering is known: [`HEIGHTS`] heights, 100 km (i / (HEIGHTS - 1))²; and suns at so many
/// cosines of their way from the zenith there, half a degree apart around the horizon (where twilight changes it e-fold
/// in a degree) and then evenly up to the zenith. Below the first the sun lights no air that is seen.
const HEIGHTS: usize = 32;
const SUNS: usize = 80;
const DENSE: usize = 63;
const FIRST_SUN: f32 = -0.35;
const DENSE_STEP: f32 = 0.0085;
const LAST_DENSE: f32 = FIRST_SUN + DENSE_STEP * DENSE as f32;
const EVEN_STEP: f32 = (1.0 - LAST_DENSE) / (SUNS - 1 - DENSE) as f32;
/// How many directions and steps the multiple scattering is found by.
const AROUND: usize = 32;
const ALONG: usize = 16;
/// The segments each way of the sky is followed in.
const SEGMENTS: usize = 12;

/// The light of the sky for a sun so high; once made, its table of the multiple scattering is kept.
pub struct Air {
    scatter: Bands,
    haze: Bands,
    ozone: Bands,
    more: Vec<Bands>,
}

/// The sky, as a table of [`ROWS`] by [`COLUMNS`] ways, each of [`EACH`] numbers.
pub struct Sky {
    /// The sine of the sun's height it is for.
    pub height: f32,
    pub table: Vec<f32>,
    /// The brightness of what it sends down, as a surface facing up sees it: what it sends on, over π.
    pub mean: f32,
}

impl Default for Air {
    fn default() -> Self {
        Self::new()
    }
}

impl Air {
    /// Takes a few tenths of a second.
    pub fn new() -> Self {
        let (scatter, haze, ozone) = coefficients();
        let mut air = Self { scatter, haze, ozone, more: Vec::new() };
        air.more = (0..SUNS).flat_map(|row| air.more_row(sun_of_row(row))).collect();
        air
    }

    /// The sky's table for a sun whose height has this sine.
    pub fn sky(&self, height: f32) -> Sky {
        let sun = [(1.0 - height * height).max(0.0).sqrt(), height, 0.0];
        let mut table = vec![0.0; ROWS * COLUMNS * EACH];
        for row in 0..ROWS {
            let up = (row as f32 / (ROWS - 1) as f32).powi(2);
            for column in 0..COLUMNS {
                let around = PI * (column as f32 / (COLUMNS - 1) as f32).powi(2);
                let flat = (1.0 - up * up).max(0.0).sqrt();
                let way = [flat * around.cos(), up, flat * around.sin()];
                let (rest, haze) = self.along(way, sun);
                let at = (row * COLUMNS + column) * EACH;
                table[at..at + 8].copy_from_slice(&rest);
                table[at + 8..at + 16].copy_from_slice(&haze);
            }
        }
        let mean = mean(&table, height);
        Sky { height, table, mean }
    }

    /// The light from way `way` (y up) with the sun toward `sun`: as [`Sky`]'s table has it, the light but that the haze
    /// scattered once, and that, for a phase of 1.
    fn along(&self, way: [f32; 3], sun: [f32; 3]) -> (Bands, Bands) {
        let r0 = GROUND + EYE;
        let mu0 = way[1].max(0.0);
        let b0 = r0 * mu0;
        let length = ((TOP - r0) * (TOP + r0) + b0 * b0).max(0.0).sqrt() - b0;
        let towards = dot(way, sun);
        let scatter_phase = air_phase(towards);
        let (air0, haze0) = columns(r0, mu0, 1.0, 1.0);
        let shells = OZONE_SHELLS.map(|radius| span(r0, mu0, radius));
        let ozone_to = |t: f32| {
            0.25 * (within(shells[3], t) - within(shells[0], t))
                + 0.5 * (within(shells[2], t) - within(shells[1], t))
        };
        // What is known at a place t along the way: its columns of air and haze to space along the way, the light that
        // gets from the sun there and on to the eye, the share that gets to the eye times the multiple scattering
        // there, and how much of the sun's green light gets there (to find the Earth's shadow's edge)
        struct Place {
            air: f32,
            haze: f32,
            through: Bands,
            more: Bands,
            sun: f32,
        }
        let place = |t: f32| {
            let r = (r0 * r0 + 2.0 * b0 * t + t * t).sqrt();
            let h = r - GROUND;
            let (air_here, haze_here) = ((-h / AIR_HEIGHT).exp(), (-h / HAZE_HEIGHT).exp());
            let (air, haze) =
                if t > 0.0 { columns(r, (b0 + t) / r, air_here, haze_here) } else { (air0, haze0) };
            let ozone = ozone_to(t);
            let mus = (r0 * sun[1] + t * towards) / r;
            let (sun_air, sun_haze) = columns(r, mus, air_here, haze_here);
            let sun_ozone = ozone_path(r, mus);
            let shade = shadow(r, mus);
            let more = self.more_at(h, mus);
            let mut through = [0.0; 8];
            let mut seen = [0.0; 8];
            for band in 0..8 {
                let view = self.scatter[band] * (air0 - air)
                    + self.haze[band] * (haze0 - haze)
                    + self.ozone[band] * ozone;
                let to_sun = self.scatter[band] * sun_air
                    + self.haze[band] * sun_haze
                    + self.ozone[band] * sun_ozone;
                let view = (-view).exp();
                through[band] = view * (-to_sun).exp() * shade;
                seen[band] = view * more[band];
            }
            let sun_green = (-(self.scatter[4] * sun_air
                + self.haze[4] * sun_haze
                + self.ozone[4] * sun_ozone))
                .exp()
                * shade;
            Place { air, haze, through, more: seen, sun: sun_green }
        };
        let (mut rest, mut haze_once) = ([0.0; 8], [0.0; 8]);
        // (one place's own light, for a piece `dt` long of the way: where the Earth's shadow's edge lies)
        let sample = |t: f32, dt: f32, rest: &mut Bands, haze_once: &mut Bands| {
            let r = (r0 * r0 + 2.0 * b0 * t + t * t).sqrt();
            let h = r - GROUND;
            let (air_here, haze_here) = ((-h / AIR_HEIGHT).exp(), (-h / HAZE_HEIGHT).exp());
            let here = place(t);
            for band in 0..8 {
                let scatter = self.scatter[band] * air_here;
                let haze = self.haze[band] * HAZE_ALBEDO * haze_here;
                rest[band] += (here.through[band] * scatter * scatter_phase
                    + here.more[band] * (scatter + haze))
                    * dt;
                haze_once[band] += here.through[band] * haze * dt;
            }
        };
        // The segments' ends lie closer together near the eye, where the air is: length (k / n)^2.5. Each segment is
        // taken whole: its columns exact, and the light that gets through as exponential between its ends' (their
        // logarithmic mean); where the Earth's shadow's edge lies in it, three places in it instead
        let end = |k: usize| {
            let u = k as f32 / SEGMENTS as f32;
            length * u * u * u.sqrt()
        };
        let mut before = place(0.0);
        for k in 1..=SEGMENTS {
            let next = place(end(k));
            let (most, least) = (before.sun.max(next.sun), before.sun.min(next.sun));
            if most > 1e-6 && least < 0.05 * most {
                let (from, dt) = (end(k - 1), (end(k) - end(k - 1)) / 3.0);
                for j in 0..3 {
                    sample(from + dt * (j as f32 + 0.5), dt, &mut rest, &mut haze_once);
                }
            } else {
                let air = (before.air - next.air).max(0.0);
                let haze = (before.haze - next.haze).max(0.0);
                for band in 0..8 {
                    let scatter = self.scatter[band] * air;
                    let hazy = self.haze[band] * HAZE_ALBEDO * haze;
                    let through = log_mean(before.through[band], next.through[band]);
                    let more = log_mean(before.more[band], next.more[band]);
                    rest[band] += through * scatter * scatter_phase + more * (scatter + hazy);
                    haze_once[band] += through * hazy;
                }
            }
            before = next;
        }
        for band in 0..8 {
            rest[band] *= SUN_OUTSIDE[band];
            haze_once[band] *= SUN_OUTSIDE[band];
        }
        (rest, haze_once)
    }

    /// The multiple scattering at height `h` for a sun at zenith cosine `mus` there, between the table's.
    fn more_at(&self, h: f32, mus: f32) -> Bands {
        let x = (h / 100.0).clamp(0.0, 1.0).sqrt() * (HEIGHTS - 1) as f32;
        let y = if mus < LAST_DENSE {
            (mus - FIRST_SUN).max(0.0) / DENSE_STEP
        } else {
            DENSE as f32 + ((mus - LAST_DENSE) / EVEN_STEP).min((SUNS - 1 - DENSE) as f32)
        };
        let (i, j) = ((x as usize).min(HEIGHTS - 2), (y as usize).min(SUNS - 2));
        let (fx, fy) = (x - i as f32, y - j as f32);
        let fade = (1.0 + (mus - FIRST_SUN) / DENSE_STEP).clamp(0.0, 1.0);
        let at = |i: usize, j: usize| &self.more[j * HEIGHTS + i];
        std::array::from_fn(|band| {
            let low = at(i, j)[band] * (1.0 - fx) + at(i + 1, j)[band] * fx;
            let high = at(i, j + 1)[band] * (1.0 - fx) + at(i + 1, j + 1)[band] * fx;
            (low * (1.0 - fy) + high * fy) * fade
        })
    }

    /// One sun's row of the multiple scattering (Hillaire's): at each height, the light scattered twice that gets there
    /// from every direction (as if scattered alike in all directions; with what the ground gives back), times
    /// 1 / (1 - f) for all the orders after, f the share of light scattered there again.
    fn more_row(&self, mu_sun: f32) -> Vec<Bands> {
        let sun = [(1.0 - mu_sun * mu_sun).max(0.0).sqrt(), mu_sun, 0.0];
        (0..HEIGHTS)
            .map(|j| {
                let q = j as f32 / (HEIGHTS - 1) as f32;
                let r0 = GROUND + 100.0 * q * q;
                let (mut twice, mut again) = ([0.0f32; 8], [0.0f32; 8]);
                // (one side of the sun's plane, evenly: a golden-angle spiral; the other mirrors it)
                for k in 0..AROUND {
                    let z = (k as f32 + 0.5) / AROUND as f32;
                    let flat = (1.0 - z * z).sqrt();
                    let turn = k as f32 * 2.399_963_2;
                    let w = [flat * turn.cos(), flat * turn.sin(), z];
                    let b = r0 * w[1];
                    let ground_hit = b * b - (r0 - GROUND) * (r0 + GROUND);
                    let ground = w[1] < 0.0 && ground_hit >= 0.0;
                    let length = if ground {
                        -b - ground_hit.sqrt()
                    } else {
                        ((TOP - r0) * (TOP + r0) + b * b).max(0.0).sqrt() - b
                    };
                    let dt = length / ALONG as f32;
                    let towards = dot(w, sun);
                    let mut through = [1.0f32; 8];
                    for i in 0..ALONG {
                        let t = (i as f32 + 0.5) * dt;
                        let r = (r0 * r0 + 2.0 * b * t + t * t).sqrt();
                        let h = r - GROUND;
                        let mus = (r0 * sun[1] + t * towards) / r;
                        let (air, haze) = ((-h / AIR_HEIGHT).exp(), (-h / HAZE_HEIGHT).exp());
                        let lit = self.to_space(r, mus);
                        for band in 0..8 {
                            let scattered =
                                self.scatter[band] * air + self.haze[band] * HAZE_ALBEDO * haze;
                            let taken = self.scatter[band] * air
                                + self.haze[band] * haze
                                + self.ozone[band] * ozone_density(h);
                            let step = (-taken * dt).exp();
                            let inside = (1.0 - step) / taken.max(1e-12);
                            twice[band] +=
                                through[band] * scattered * inside * lit[band] / (4.0 * PI);
                            again[band] += through[band] * scattered * inside;
                            through[band] *= step;
                        }
                    }
                    if ground {
                        let mug = (r0 * sun[1] + length * towards) / GROUND;
                        let lit = self.to_space(GROUND, mug);
                        for band in 0..8 {
                            twice[band] +=
                                through[band] * lit[band] * mug.max(0.0) * GROUND_ALBEDO / PI;
                        }
                    }
                }
                std::array::from_fn(|band| {
                    let n = AROUND as f32;
                    twice[band] / n / (1.0 - (again[band] / n).min(0.999))
                })
            })
            .collect()
    }

    /// How much of the sun's light gets through the air from radius r at zenith cosine mu, with the Earth's shadow.
    fn to_space(&self, r: f32, mu: f32) -> Bands {
        let (air, haze) =
            columns(r, mu, (-(r - GROUND) / AIR_HEIGHT).exp(), (-(r - GROUND) / HAZE_HEIGHT).exp());
        let ozone = ozone_path(r, mu);
        let shade = shadow(r, mu);
        std::array::from_fn(|band| {
            (-(self.scatter[band] * air + self.haze[band] * haze + self.ozone[band] * ozone)).exp()
                * shade
        })
    }
}

/// The light from a way `up` high (its sine) and `around` from the sun's way (radians), at `towards` (the cosine of
/// its angle to the sun), from the sky's table: as the card reads it (shaders/rays.slang airAt), with the night's own
/// light.
pub fn look(table: &[f32], up: f32, around: f32, towards: f32) -> Bands {
    let x = up.clamp(0.0, 1.0).sqrt() * (ROWS - 1) as f32;
    let y = (around.abs().min(PI) / PI).sqrt() * (COLUMNS - 1) as f32;
    let (i, j) = ((x as usize).min(ROWS - 2), (y as usize).min(COLUMNS - 2));
    let (fx, fy) = (x - i as f32, y - j as f32);
    let at = |i: usize, j: usize, k: usize| table[(i * COLUMNS + j) * EACH + k];
    let phase = haze_phase(towards);
    std::array::from_fn(|band| {
        let one = |k: usize| {
            let low = at(i, j, k) * (1.0 - fy) + at(i, j + 1, k) * fy;
            let high = at(i + 1, j, k) * (1.0 - fy) + at(i + 1, j + 1, k) * fy;
            low * (1.0 - fx) + high * fx
        };
        one(band) + one(band + 8) * phase + NIGHT_GLOW
    })
}

/// The brightness of what the sky sends down, over π, as a surface facing up sees it.
fn mean(table: &[f32], height: f32) -> f32 {
    // (over the half on one side of the sun, twice; in the table's own measures: the height's sine u², the way around
    // π q², so its share of light on a level surface is 8 L u³ q du dq)
    const STEPS: usize = 48;
    let sun = [(1.0 - height * height).max(0.0).sqrt(), height, 0.0];
    let mut sum = 0.0;
    for i in 0..STEPS {
        let u = (i as f32 + 0.5) / STEPS as f32;
        for j in 0..STEPS {
            let q = (j as f32 + 0.5) / STEPS as f32;
            let (up, around) = (u * u, PI * q * q);
            let flat = (1.0 - up * up).max(0.0).sqrt();
            let way = [flat * around.cos(), up, flat * around.sin()];
            let light = look(table, up, around, dot(way, sun));
            sum += 8.0 * brightness(color(&light)) * u * u * u * q;
        }
    }
    sum / (STEPS * STEPS) as f32
}

/// Ozone's cross-section at this wavelength, cm² (its Chappuis band, and the end of Huggins' under it): four Gaussians
/// in wavenumber fitted to Serdyuchenko et al.'s measurements at 233 K (2014, AMT 7, 625) and Gorshelev et al.'s (2014,
/// AMT 7, 609), within 2.5% of the band's peak.
fn ozone_section(nm: f32) -> f32 {
    const HIGH: [f32; 4] = [2.324e-21, 2.293e-21, 6.263e-22, 3.511e-22];
    const AT: [f32; 4] = [1.6807, 1.7527, 1.6489, 1.7524];
    const WIDE: [f32; 4] = [0.1653, 0.2943, 0.03237, 0.02376];
    let number = 1000.0 / nm;
    let mut section = 2.762e-23 * (-(nm - 360.0) / 7.115).exp();
    for i in 0..4 {
        let x = (number - AT[i]) / WIDE[i];
        section += HIGH[i] * (-x * x).exp();
    }
    section
}

/// What the air scatters, the haze takes and ozone takes at each wavelength, per km: at the ground, and at ozone's peak.
fn coefficients() -> (Bands, Bands, Bands) {
    (
        WAVELENGTHS.map(|nm| AIR_550 * (550.0 / nm).powi(4)),
        WAVELENGTHS.map(|nm| HAZE_DEPTH / HAZE_HEIGHT * (550.0 / nm).powf(ANGSTROM)),
        WAVELENGTHS.map(|nm| OZONE_PEAK * ozone_section(nm)),
    )
}

/// What the air takes of light that comes straight down through all of it to the eye, as an optical depth at each
/// wavelength: through more air, that times the air mass.
pub fn zenith_depth() -> Bands {
    let (scatter, haze, ozone) = coefficients();
    let r = GROUND + EYE;
    let (air_column, haze_column) =
        columns(r, 1.0, (-EYE / AIR_HEIGHT).exp(), (-EYE / HAZE_HEIGHT).exp());
    let ozone_column = ozone_path(r, 1.0);
    std::array::from_fn(|band| {
        scatter[band] * air_column + haze[band] * haze_column + ozone[band] * ozone_column
    })
}

/// How the air scatters light by the cosine of the angle it turns (Rayleigh).
pub fn air_phase(c: f32) -> f32 {
    3.0 / (16.0 * PI) * (1.0 + c * c)
}

/// And the haze (Cornette and Shanks, 1992).
pub fn haze_phase(c: f32) -> f32 {
    let g2 = HAZE_G * HAZE_G;
    let q = 1.0 + g2 - 2.0 * HAZE_G * c;
    3.0 / (8.0 * PI) * (1.0 - g2) / (2.0 + g2) * (1.0 + c * c) / (q * q.sqrt())
}

/// Chapman's function for a ray at zenith cosine mu >= 0, from k = sqrt(r / 2H): Börjesson and Sundberg's rational form
/// of sqrt(π r / 2H) erfcx(k mu), within half a percent of the exact integral.
fn chapman(k: f32, mu: f32) -> f32 {
    k / (0.661 * k * mu + 0.339 * (k * k * mu * mu + 2.755).sqrt())
}

/// The air and the haze from radius r at zenith cosine mu out to space, in km at the ground's density; `air` and `haze`
/// their densities at r. A ray down passes its lowest point and climbs again: twice the level ray from there, less the
/// reverse ray from r. One into the ground gets a meaningless value ([`shadow`] takes it away).
fn columns(r: f32, mu: f32, air: f32, haze: f32) -> (f32, f32) {
    let k_air = (r / (2.0 * AIR_HEIGHT)).sqrt();
    let k_haze = (r / (2.0 * HAZE_HEIGHT)).sqrt();
    if mu >= 0.0 {
        return (AIR_HEIGHT * air * chapman(k_air, mu), HAZE_HEIGHT * haze * chapman(k_haze, mu));
    }
    let low = (r * (1.0 - mu * mu).max(0.0).sqrt()).max(GROUND - 2.0);
    let (k_low_air, k_low_haze) =
        ((low / (2.0 * AIR_HEIGHT)).sqrt(), (low / (2.0 * HAZE_HEIGHT)).sqrt());
    (
        AIR_HEIGHT
            * (2.0 * ((GROUND - low) / AIR_HEIGHT).exp() * chapman(k_low_air, 0.0)
                - air * chapman(k_air, -mu)),
        HAZE_HEIGHT
            * (2.0 * ((GROUND - low) / HAZE_HEIGHT).exp() * chapman(k_low_haze, 0.0)
                - haze * chapman(k_haze, -mu)),
    )
}

/// Where a ray from radius r at zenith cosine mu is inside the sphere of radius s: from and to how far along.
fn span(r: f32, mu: f32, s: f32) -> (f32, f32) {
    let b = -r * mu;
    let d2 = (s - r) * (s + r) + b * b;
    if d2 <= 0.0 {
        return (b, b);
    }
    let d = d2.sqrt();
    (b - d, b + d)
}

fn within((from, to): (f32, f32), t: f32) -> f32 {
    (to.min(t) - from.max(0.0)).max(0.0)
}

/// Ozone along a ray from r at zenith cosine mu to space, in km at its peak: its tent as two even shells, 10 to 40 km
/// at a quarter of the peak and 17.5 to 32.5 km at half more (within about 10% of the tent's own column).
fn ozone_path(r: f32, mu: f32) -> f32 {
    let far = 1e9;
    let [a, b, c, d] = OZONE_SHELLS.map(|radius| within(span(r, mu, radius), far));
    0.25 * (d - a) + 0.5 * (c - b)
}

fn ozone_density(h: f32) -> f32 {
    (1.0 - (h - 25.0).abs() / 15.0).max(0.0)
}

/// How much of the sun a place at radius r sees past the Earth's edge, the sun at zenith cosine mu.
fn shadow(r: f32, mu: f32) -> f32 {
    let edge = -((r - GROUND) * (r + GROUND)).max(0.0).sqrt() / r;
    let t = ((mu - (edge - SHADOW_EDGE)) / (2.0 * SHADOW_EDGE)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sun_of_row(row: usize) -> f32 {
    if row <= DENSE {
        FIRST_SUN + DENSE_STEP * row as f32
    } else {
        LAST_DENSE + EVEN_STEP * (row - DENSE) as f32
    }
}

fn log_mean(a: f32, b: f32) -> f32 {
    if a > 1e-30 && b > 1e-30 && (a - b).abs() > 1e-4 * a.max(b) {
        (a - b) / (a / b).ln()
    } else {
        0.5 * (a + b)
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    fn air() -> &'static Air {
        static AIR: OnceLock<Air> = OnceLock::new();
        AIR.get_or_init(Air::new)
    }

    /// The light from a way so many degrees high and around from the sun, for a sun so many degrees high.
    fn seen(sun: f32, high: f32, around: f32) -> Bands {
        let sky = air().sky(sun.to_radians().sin());
        let (up, around) = (high.to_radians().sin(), around.to_radians());
        let flat = (1.0 - up * up).sqrt();
        let way = [flat * around.cos(), up, flat * around.sin()];
        let s = sun.to_radians();
        look(&sky.table, up, around, dot(way, [s.cos(), s.sin(), 0.0]))
    }

    fn blue_over_red(light: &Bands) -> f32 {
        let [red, _, blue] = color(light);
        blue / red
    }

    #[test]
    fn the_day_sky_is_blue_and_bright_by_the_horizon() {
        let zenith = seen(45.0, 90.0, 0.0);
        let horizon = seen(45.0, 2.0, 90.0);
        assert!(blue_over_red(&zenith) > 1.5, "zenith {:?}", color(&zenith));
        // (the horizon is paler and brighter than the zenith: more air along it)
        assert!(blue_over_red(&horizon) < blue_over_red(&zenith));
        assert!(brightness(color(&horizon)) > brightness(color(&zenith)));
    }

    #[test]
    fn the_sky_is_as_bright_as_a_clear_one_is() {
        // A clear sky with the sun 45 degrees up sends about 13 klux on level ground (the clear sky of
        // shaders' levels, 0.8 + 15.5 sqrt(sin 45) klux) of the sun's 134.6 klux outside the air: a share of 0.1
        let sky = air().sky(45f32.to_radians().sin());
        let share = sky.mean * PI;
        assert!((0.06..0.14).contains(&share), "{share}");
        // (and the zenith's luminance is some thousands of cd/m²: 134640 times what it sends per steradian)
        let zenith = brightness(color(&seen(45.0, 90.0, 0.0))) * 134_640.0;
        assert!((1500.0..9000.0).contains(&zenith), "{zenith}");
    }

    #[test]
    fn at_sunset_the_sky_by_the_sun_is_red_and_dusk_is_blue() {
        let by_sun = seen(0.5, 3.0, 5.0);
        let zenith = seen(0.5, 90.0, 0.0);
        assert!(blue_over_red(&by_sun) < 0.9, "by the sun {:?}", color(&by_sun));
        assert!(blue_over_red(&zenith) > 1.2, "zenith {:?}", color(&zenith));
        // Under the horizon the sky goes dark, by many times from civil to nautical twilight
        let civil = brightness(color(&seen(-6.0, 90.0, 0.0)));
        let nautical = brightness(color(&seen(-12.0, 90.0, 0.0)));
        let day = brightness(color(&seen(30.0, 90.0, 0.0)));
        assert!(civil < day / 100.0 && nautical < civil / 20.0, "{day} {civil} {nautical}");
        // and at night only its own light is left
        let night = brightness(color(&seen(-30.0, 90.0, 0.0)));
        assert!((night / NIGHT_GLOW - 1.0).abs() < 0.05, "{night}");
    }

    #[test]
    fn the_sky_is_smooth_between_the_table_s_ways() {
        let sky = air().sky(20f32.to_radians().sin());
        let s = 20f32.to_radians();
        let sun = [s.cos(), s.sin(), 0.0];
        let mut last: Option<f32> = None;
        for i in 0..=180 {
            let around = (i as f32).to_radians();
            let up = 10f32.to_radians().sin();
            let flat = (1.0 - up * up).sqrt();
            let way = [flat * around.cos(), up, flat * around.sin()];
            let now = brightness(color(&look(&sky.table, up, around, dot(way, sun))));
            if let Some(last) = last {
                assert!(now / last < 1.15 && last / now < 1.15, "{i}: {last} to {now}");
            }
            last = Some(now);
        }
    }
}
