use super::*;
/// Exponential taper in diameter along arc length. With conserved kinetic
/// energy per unit length speed scales inversely with diameter. Integrate
/// ds/v(s) for the wave transit, including attenuation along the moving line.
#[derive(Clone, Copy, Default)]
pub(super) struct Wave {
    latched: bool,
    pub at: u64,
    pub tip: f32,
}
impl Wave {
    pub fn advance(&mut self, m: Motion, base: f32, tick: u64, _ear: &Listener) -> bool {
        if base < MIN_SPEED {
            self.latched = false;
            return false;
        }
        if !m.substance.flexible()
            || matches!(m.substance, Substance::Fabric | Substance::Flesh)
            || m.bend < 0.0001
            || m.taper <= 1.
            || m.size[0] < 0.15
        {
            return false;
        }
        let l = m.size[0];
        let k = m.taper.min(80.).ln() - m.substance.properties().loss * l;
        if k <= 0. {
            return false;
        }
        self.tip = base * k.exp();
        if self.tip < world::AIR * 0.85 {
            self.latched = false;
        }
        if self.tip <= world::AIR || self.latched {
            return false;
        }
        let s = ((world::AIR / base).ln() / k).clamp(0., 1.);
        let transit = l * (1. - (-k * s).exp()) / (base * k);
        // Timestamp emission. The shared transport supplies travel time.
        self.at = tick + (transit * RATE) as u64;
        self.latched = true;
        true
    }
}
