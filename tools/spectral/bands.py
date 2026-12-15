"""Finds how much of red, green and blue each of Specter's eight wavelengths brings, for crates/specter-core/src/spectral.rs.

Usage: python tools/spectral/bands.py <folder with cmf.bin and d65.bin>

The tables are the CIE's 1931 colour matching functions and its illuminant D65, one value for each nanometre. The result
is only numbers fitted to what they say about many lit surfaces, each lit up to four times over.
"""
import sys
from pathlib import Path

import numpy as np

NM = np.arange(360, 831.0)
BANDS = np.array([417.5, 437, 463.5, 500.5, 542.5, 586.5, 620, 660])
XYZ_TO_RGB = np.array([[3.2404542, -1.5371385, -0.4985314], [-0.9692660, 1.8760108, 0.0415560],
                       [0.0556434, -0.2040259, 1.0572252]])

folder = Path(sys.argv[1])
cmf = np.frombuffer((folder / "cmf.bin").read_bytes()[20:], "<f4")[:1413].reshape(-1, 3).astype(float)
d65 = np.frombuffer((folder / "d65.bin").read_bytes(), "<f4")[-471:].astype(float)
seen = cmf * d65[:, None]
to_rgb = XYZ_TO_RGB @ (seen / seen[:, 1].sum()).T
to_rgb /= to_rgb.sum(1, keepdims=True)
to_xyz = np.linalg.inv(XYZ_TO_RGB)
rng = np.random.default_rng(1)


def sigmoid(c):
    """Jakob and Hanika's smooth spectra: three numbers each, as the renderer makes them out of a texture's colour."""
    t = (NM - 595) / 235
    x = c[:, :1] * t * t + c[:, 1:2] * t + c[:, 2:]
    return 0.5 + x / (2 * np.sqrt(1 + x * x)), np.stack([t * t, t, np.ones(471)]), 0.5 * (1 + x * x) ** -1.5


def smooth(count):
    """Surfaces of random colours, each with the smooth spectrum that looks that way."""
    wanted = rng.uniform(0.01, 0.97, (count, 3)) ** rng.uniform(1, 2.5, (count, 1))
    c = np.zeros((count, 3))
    for _ in range(60):
        spectra, ways, steep = sigmoid(c)
        off = spectra @ to_rgb.T - wanted
        change = np.einsum("cl,nl,wl->ncw", to_rgb, steep, ways)
        square = np.einsum("nca,ncb->nab", change, change) + 1e-7 * np.eye(3)
        step = np.linalg.solve(square, np.einsum("nca,nc->na", change, off)[..., None])[..., 0]
        c -= step * np.minimum(1, 3 / np.maximum(np.linalg.norm(step, axis=1), 1e-9))[:, None]
    return sigmoid(c)[0]


def black_body(kelvin):
    metres = NM * 1e-9
    return metres ** -5 / (np.exp(0.014387769 / (metres * kelvin)) - 1) / d65


def scenes(count):
    lights = [np.ones(471)] + [black_body(k) for k in (2400, 2900, 4000, 6500, 9000)]
    lights = np.array([light / (to_rgb[1] @ light) for light in lights] + [*(smooth(6) + 0.02)])
    surfaces = smooth(count)
    made = lights[rng.integers(len(lights), size=count)]
    for bounce in range(4):
        made = made * np.where(rng.random(count)[:, None] < 0.75 ** bounce, surfaces[rng.permutation(count)], 1)
    return made


def lab(rgb):
    t = np.maximum(to_xyz @ rgb.T, 0).T / to_xyz.sum(1)
    f = np.where(t > 216 / 24389, np.cbrt(t), (24389 / 27 * t + 16) / 116)
    return np.stack([116 * f[:, 1] - 16, 500 * (f[:, 0] - f[:, 1]), 200 * (f[:, 1] - f[:, 2])], 1)


def at_bands(spectra):
    return np.array([np.interp(BANDS, NM, s) for s in spectra])


fit, check = scenes(6000), scenes(3000)
truth, few = fit @ to_rgb.T, at_bands(fit)
weight = np.maximum(fit @ (to_xyz[1] @ to_rgb), 1e-3) ** -0.67
weights = []
for channel in range(3):
    # (a surface that gives back everything has to stay white, so the eight add up to one)
    a = (few[:, :7] - few[:, 7:]) * weight[:, None]
    b = (truth[:, channel] - few[:, 7]) * weight
    first = np.linalg.lstsq(a, b, rcond=None)[0]
    weights.append([*first, 1 - first.sum()])
weights = np.array(weights)
off = np.linalg.norm(lab(at_bands(check) @ weights.T) - lab(check @ to_rgb.T), axis=1)
print(f"CIE76: mean {off.mean():.2f}, 95% under {np.percentile(off, 95):.2f}, worst {off.max():.2f}")
for name, row in zip(("red", "green", "blue"), weights):
    print(name, ", ".join(f"{value:.5f}" for value in row))
