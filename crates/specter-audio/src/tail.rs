//! Common material crossover coefficients. Diffusion is traced by the transport worker.
use super::RATE;

pub fn filters(rate: f32) -> [f32; 2] {
    let poles = [0.0448, 0.325];
    if rate == RATE { poles } else { poles.map(|k| 1. - (1.0_f32 - k).powf(RATE / rate)) }
}
