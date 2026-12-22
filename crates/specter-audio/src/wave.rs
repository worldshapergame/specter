//! Reciprocal horizontal pressure solve. One listener impulse serves every
//! nearby source. The discrete Laplacian uses impermeable faces with a lossy
//! boundary; a graded sponge at the outer edge models escape.
use super::*;
use world::{AIR, World};
const N: usize = 49;
const SIZE: usize = N * N;
const CELL: f32 = 0.38;
const COURANT: f32 = 0.68; // below 1 / sqrt(2)
const DT: f32 = CELL * COURANT / AIR;
const HALF: usize = N / 2;
const CENTER: usize = HALF * N + HALF;
#[derive(Clone, Copy, Default)]
struct Response {
    energy: f32,
    onset: f32,
}
#[derive(Default)]
pub struct Field {
    at: V,
    tick: u64,
    reference: Vec<Response>,
    pressure: Vec<Response>,
    signature: u64,
}
impl Field {
    pub fn update(&mut self, world: &World, objects: &[Obstacle], o: V, now: u64) {
        if !self.pressure.is_empty() && now.saturating_sub(self.tick) < (RATE / 10.) as u64 {
            return;
        }
        self.tick = now;
        let mut signature = 0u64;
        for obj in objects {
            if len(sub(obj.center, o)) > 14. {
                continue;
            }
            for f in obj.center.into_iter().chain(obj.axes[0]).chain(obj.axes[2]) {
                signature = signature.wrapping_mul(16777619) ^ ((f * 20.).round() as i32 as u64);
            }
        }
        if !self.pressure.is_empty()
            && signature == self.signature
            && len(sub(self.at, o)) < CELL * 0.4
        {
            return;
        }
        self.at = o;
        self.signature = signature;
        let mut edges = vec![[1.; 2]; SIZE];
        let mut drag = vec![0.; SIZE];
        for y in 0..N {
            for x in 0..N {
                let edge = x.min(y).min(N - 1 - x).min(N - 1 - y);
                drag[y * N + x] = 0.002 + 0.38 * (1. - (edge as f32 / 6.).min(1.)).powi(2);
            }
        }
        if self.reference.is_empty() {
            self.reference = solve(&edges, &drag)
        }
        // Rasterize the intersection of real surfaces and the receiver plane.
        for axis in 0..2 {
            let mut dir = [0.; 3];
            dir[axis] = 1.;
            for row in 0..N {
                let mut a = o;
                a[0] -= HALF as f32 * CELL;
                a[1] -= HALF as f32 * CELL;
                a[1 - axis] += row as f32 * CELL;
                let ray = world.cast(objects, a, dir, (N - 1) as f32 * CELL, false);
                for h in &ray.list[..ray.n] {
                    let col = (h.d / CELL) as usize;
                    if col >= N - 1 {
                        continue;
                    }
                    let (i, step) = if axis == 0 { (row * N + col, 1) } else { (col * N + row, N) };
                    edges[i][axis] = 0.;
                    let absorb = h.surface.properties().absorption[0];
                    drag[i] += absorb * 0.5;
                    drag[i + step] += absorb * 0.5;
                }
            }
        }
        self.pressure = solve(&edges, &drag);
    }

    /// Excess delay and attenuation relative to free field on this same grid.
    pub fn around(&self, src: V) -> Option<(f32, f32)> {
        let d = sub(src, self.at);
        if d[2].abs() > 1.8 || self.pressure.is_empty() {
            return None;
        }
        let (x, y) = (d[0] / CELL + HALF as f32, d[1] / CELL + HALF as f32);
        if x < 4. || x >= N as f32 - 5. || y < 4. || y >= N as f32 - 5. {
            return None;
        }
        let mut e = 0.;
        let mut t = 0.;
        let mut w = 0.;
        for dy in 0..2 {
            for dx in 0..2 {
                let i = (y as usize + dy) * N + x as usize + dx;
                let share =
                    (1. - (x.fract() - dx as f32).abs()) * (1. - (y.fract() - dy as f32).abs());
                let h = self.pressure[i];
                let reference = self.reference[i];
                if h.energy > 1e-10 && reference.energy > 1e-10 && h.onset > 0. {
                    e += share * h.energy / reference.energy;
                    t += share * (h.onset - reference.onset).max(0.);
                    w += share;
                }
            }
        }
        (w > 1e-5 && e > 1e-7).then(|| (t / w, e.sqrt().min(1.)))
    }
}
fn solve(edges: &[[f32; 2]], drag: &[f32]) -> Vec<Response> {
    let mut field = vec![Response::default(); SIZE];
    let mut prev = vec![0.; SIZE];
    let mut now = vec![0.; SIZE];
    for step in 0..105 {
        for y in 1..N - 1 {
            for x in 1..N - 1 {
                let i = y * N + x;
                let p = now[i];
                let lap = (now[i - 1] - p) * edges[i - 1][0]
                    + (now[i + 1] - p) * edges[i][0]
                    + (now[i - N] - p) * edges[i - N][1]
                    + (now[i + N] - p) * edges[i][1];
                let u =
                    (2. * p - (1. - drag[i]) * prev[i] + COURANT * COURANT * lap) / (1. + drag[i]);
                prev[i] = u;
                // Velocity energy avoids the DC offset in a 2D pressure impulse.
                let dv = u - p;
                if field[i].onset == 0. && dv.abs() > 0.00025 {
                    field[i].onset = step as f32 * DT
                }
                if field[i].onset > 0. && step as f32 * DT < field[i].onset + 0.014 {
                    field[i].energy += dv * dv;
                }
            }
        }
        let q = (step as f32 - 6.) * 0.4;
        prev[CENTER] += q * (-q * q).exp();
        std::mem::swap(&mut now, &mut prev);
    }
    field
}
