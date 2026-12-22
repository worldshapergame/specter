//! Reconstruct the horizontal tangent of a gently curved, tessellated wall.
//! Only the equatorial specular fan uses these differentials. Hits, surface
//! IDs, material attenuation and segment distances always come from the BVH.
use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Profile {
    center: V,
    tangent: V,
    slope: f32,
    second: f32,
}

#[derive(Default)]
pub(crate) struct Profiles {
    // Owned by the transport thread. The two sides of a surface may have
    // different neighbours. Never reuse a fit across a scene replacement.
    faces: HashMap<(u32, bool), Option<Profile>>,
}

impl Profiles {
    pub fn clear(&mut self) {
        self.faces.clear();
    }

    pub fn sample(&mut self, world: &World, hit: Hit, n: V, p: V) -> Option<(V, f32)> {
        if hit.key >= 0x40000000 || n[2].abs() > 1e-5 {
            return None;
        }
        let key = (hit.key, dot(n, hit.n) < 0.);
        let profile = self.faces.entry(key).or_insert_with(|| fit(world, hit, n)).as_ref()?;
        let x = dot(sub(p, profile.center), profile.tangent);
        let slope = profile.slope + profile.second * x;
        let normal = norm(sub(n, mul(profile.tangent, slope)));
        let square = 1. + slope * slope;
        Some((normal, profile.second / (square * square.sqrt())))
    }
}

fn fit(world: &World, hit: Hit, n: V) -> Option<Profile> {
    let tri = world.faces.get(hit.key.checked_sub(10)? as usize)?;
    let tangent = [-n[1], n[0], 0.];
    let b = dot(tri.b, tangent);
    let c = dot(tri.c, tangent);
    let span = b.max(c).max(0.) - b.min(c).min(0.);
    // Leave broad planes alone. Only smooth sub-metre facets with support
    // on BOTH sides. The short probes are a one-time cost per candidate.
    if !(0.02..=0.9).contains(&span) {
        return None;
    }
    let center = add(tri.a, mul(add(tri.b, tri.c), 1. / 3.));
    let step = (1.7 * span).clamp(0.12, 0.55);
    let mut heights = [0.; 13];
    let mut moments = [0.; 3];
    for j in 1..=6 {
        for k in [-j, j] {
            let i = k as f32;
            let o = add(add(center, mul(tangent, i * step)), mul(n, 0.32));
            let hits = world.local(&[], o, mul(n, -1.), 0.64, true);
            let h = hits.list[0];
            if hits.n == 0
                || h.surface != hit.surface
                || h.n[2].abs() > 1e-5
                || dot(n, h.n).abs() < 0.975
            {
                return None;
            }
            let y = 0.32 - h.d;
            heights[(6 + k) as usize] = y;
            moments = add(moments, [y, i * y, i * i * y]);
        }
        if j == 1 && heights[5].abs().max(heights[7].abs()) < 0.00005 {
            return None;
        }
    }
    // Least squares on -6..=6. Sum(i²) = 182, mean(i²) = 14 and
    // sum((i² - 14)²) = 2002. Recover the slope and its spatial derivative.
    let a = (moments[2] - 14. * moments[0]) / 2002.;
    let b = moments[1] / 182.;
    let c = moments[0] / 13. - 14. * a;
    let sag = 36. * a.abs();
    if sag < 0.004 || b.abs() > a.abs() + 0.001 {
        return None;
    }
    for (j, y) in heights.into_iter().enumerate() {
        let i = j as f32 - 6.;
        if ((a * i + b) * i + c - y).abs() > (0.025 * sag).max(0.0008) {
            return None; // Corner, gap, join or surface too rough for this aperture.
        }
    }
    Some(Profile { center, tangent, slope: b / step, second: 2. * a / (step * step) })
}
