//! Cross-flow length and area from a body's oriented box. Shape factors
//! describe relative radiation efficiency, not measured absolute SPL.
use super::*;
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Sphere,
    Rod,
    Beam,
    Flexible,
    Plate,
    Rotor,
    Irregular,
    #[default]
    Box,
}
#[derive(Default, Clone, Copy)]
pub(super) struct Spectrum {
    pub kind: Kind,
    pub area: f32,
    pub diameter: f32,
    pub hz: V,
    pub level: V,
    pub rumble: f32,
    pub edge: f32,
    pub low: f32,
    pub high: f32,
}
pub(super) fn spectrum(m: Motion, speed: f32, spin: f32, bend: f32) -> Spectrum {
    use Kind::*;
    let [l, w, h] = m.size.map(|x| x.max(0.001));
    let dir = norm(m.pose.velocity);
    let [a, b, c] = m.axes.map(|v| dot(v, dir).abs());
    let face = (a * w * h + b * l * h + c * l * w).max(w * h * 0.25);
    let area = if spin > speed * 0.6 { l * w * 0.5 } else { face };
    let aspect = l / w;
    let thin = w / h;
    let revolutions = len(m.angular) / std::f32::consts::TAU;
    let kind = if revolutions > 0.8 && spin >= MIN_SPEED && (m.blades > 1 || thin > 3.5) {
        Rotor
    } else if aspect > 3. && (m.substance.flexible() || bend > 0.18 || m.taper > 1.) {
        Flexible
    } else if aspect > 3. && thin >= 2. && l / h > 12. {
        Beam
    } else if aspect > 3.4 {
        Rod
    } else if m.fill > 0. && m.fill < 0.24 && thin < 3. {
        Irregular
    } else if thin >= 3. {
        Plate
    } else if l / h < 1.17 && (0.36..0.69).contains(&m.fill) {
        Sphere
    } else if m.fill > 0. && m.fill < 0.68 {
        Irregular
    } else {
        Box
    };
    // Cross-flow diameter. Edge-on plates expose thickness rather than chord.
    let diameter = match kind {
        Rod | Flexible | Beam | Plate => (h + (w - h) * c).max(h),
        Rotor => (0.5 * w).max(h),
        _ => (w * h).sqrt(),
    };
    let f = 0.2 * speed / diameter;
    let bpf = revolutions * m.blades as f32;
    // Three narrow components at most. A rotor without a measured blade
    // count has only aerodynamic broadband energy.
    let (hz, level, rumble, edge, scale) = match kind {
        Sphere => ([f, 0., 0.], [0.20, 0., 0.], 0.57, 0.07, 0.7854),
        Rod => ([f, 2. * f, 0.], [0.26, 0.042, 0.], 0.87, 0.26, 0.85),
        Flexible => ([f, 0., 0.], [0.035, 0., 0.], 0.95, 0.41, 0.75),
        Beam => ([0.; 3], [0.; 3], 0.64, 0.54, 0.94),
        Plate => ([f, 0., 0.], [0.05, 0., 0.], 1.09, 0.76, 1.),
        Rotor => {
            ([bpf, 2. * bpf, 3. * bpf], [0.29, 0.16, 0.096], 0.78, 0.41, m.fill.clamp(0.12, 0.8))
        }
        Irregular => {
            ([f, 1.12 * f, 0.84 * f], [0.085, 0.07, 0.06], 1.07, 0.47, m.fill.clamp(0.22, 0.75))
        }
        Box => ([f, 2. * f, 0.], [0.16, 0.055, 0.], 1.55, 0.31, 1.),
    };
    Spectrum {
        kind,
        area: area * scale,
        diameter,
        hz,
        level,
        rumble,
        edge,
        low: (3. * f).clamp(115., 5200.),
        high: (4. * speed / h).clamp(850., 15500.),
    }
}
