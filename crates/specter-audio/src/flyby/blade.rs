use super::material::Material;
/// Free-free Euler-Bernoulli flexural modes for a thin, rectangular bar.
/// I/A = t²/12. Retain the first and two higher partials within the audio band.
pub(super) fn modes(l: f32, t: f32, m: Material) -> [f32; 3] {
    let factor = t / (std::f32::consts::TAU * l * l) * (m.young / (12. * m.density)).sqrt();
    let roots = [
        4.73004, 7.85320, 10.99561, 14.13717, 17.27876, 20.42035, 23.56194, 26.70354, 29.84513,
        32.98672, 36.12832, 39.26991,
    ];
    let last = roots.iter().rposition(|&x| x * x * factor <= 13000.).unwrap_or(0);
    let hi = last.min(10);
    [0, hi / 2, hi].map(|i| roots[i] * roots[i] * factor)
}
