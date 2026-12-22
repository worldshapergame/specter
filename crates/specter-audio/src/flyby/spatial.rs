//! Direction is computed at retarded emission time. Elevation multipliers
//! are frontal octave groups from the MIT compact KEMAR HRIRs, relative
//! to 0 degrees. Bill Gardner and Keith Martin, MIT Media Lab, 1994.
//! https://sound.media.mit.edu/resources/KEMAR.html
use super::*;
const KEMAR: [V; 14] = [
    [1.156, 0.932, 0.890],
    [1.187, 1.018, 0.977],
    [1.198, 1.094, 1.050],
    [1.096, 1.109, 1.108],
    [1., 1., 1.],
    [0.947, 0.969, 1.042],
    [0.949, 0.937, 1.046],
    [0.987, 0.932, 1.079],
    [0.968, 1.015, 1.818],
    [0.98, 0.974, 2.011],
    [0.964, 0.804, 1.585],
    [0.932, 0.812, 1.474],
    [0.937, 0.767, 1.336],
    [0.938, 0.695, 1.193],
];
pub(super) fn vertical(height: f32) -> V {
    let a = (4. + 0.1 * height.clamp(-1., 1.).asin().to_degrees()).clamp(0., 13.);
    let i = (a as usize).min(12);
    add(KEMAR[i], mul(sub(KEMAR[i + 1], KEMAR[i]), a - i as f32))
}
