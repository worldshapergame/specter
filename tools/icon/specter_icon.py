"""Specter's icon: a ghost of liquid glass with a dichroic coat, rendered (not drawn).

The ghost is a solid of glass (n 1.52) under a coat of titania and silica, two pairs of layers each a quarter wave thick
at a wavelength that flows across it, as dichroic glass is made; its colours are what that coat gives back and lets
through at sixteen wavelengths (Abeles' matrices, as optics.rs's `coated`), turned to colour by the CIE 1931 observer.
It is lit by a soft studio of white lights and glows faintly from within; behind it lies the icon's dark tile.

    python tools/icon/specter_icon.py OUT_FOLDER [SIZE]

writes OUT_FOLDER/specter-icon-SIZE.png (default 1024), a 256 one, and specter.ico (16 to 256). CPU only, numpy and
Pillow; about a minute at 1024.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image

# ---- Light and colour ----
WAVES = np.arange(400.0, 701.0, 20.0)  # nanometres


def _lobe(w, mu, s1, s2):
    s = np.where(w < mu, s1, s2)
    return np.exp(-0.5 * ((w - mu) / s) ** 2)


# The CIE 1931 observer, as Wyman, Sloan and Shirley's fit (2013)
XBAR = 1.056 * _lobe(WAVES, 599.8, 37.9, 31.0) + 0.362 * _lobe(WAVES, 442.0, 16.0, 26.7) - 0.065 * _lobe(WAVES, 501.1, 20.4, 26.2)
YBAR = 0.821 * _lobe(WAVES, 568.8, 46.9, 40.5) + 0.286 * _lobe(WAVES, 530.9, 16.3, 31.1)
ZBAR = 1.217 * _lobe(WAVES, 437.0, 11.8, 36.0) + 0.681 * _lobe(WAVES, 459.0, 26.0, 13.8)
TO_RGB = np.array([[3.2406, -1.5372, -0.4986], [-0.9689, 1.8758, 0.0415], [0.0557, -0.2040, 1.0570]])
_SPECTRUM_TO_RGB = (TO_RGB @ np.stack([XBAR, YBAR, ZBAR])).T  # (waves, 3)
_SPECTRUM_TO_RGB /= _SPECTRUM_TO_RGB.sum(axis=0)  # a flat spectrum of 1 is white 1


def rgb_of(spectrum):
    """Linear sRGB of spectra (..., waves)."""
    return spectrum @ _SPECTRUM_TO_RGB


def titania(w):
    return 2.29 + 0.0507 / (w / 1000.0) ** 2


def silica(w):
    return 1.450 + 0.0036 / (w / 1000.0) ** 2


GLASS_N = 1.52


def coat(upright, design, pairs=2):
    """What the dichroic coat gives back, per wavelength, of light coming at `upright` (cosines, (n,)) where each layer
    is a quarter wave at `design` nm ((n,)): (n, waves)."""
    c = np.clip(upright, 1e-4, 1.0)[:, None]
    sine2 = 1 - c * c
    w = WAVES[None, :]
    given = 0.0
    for way in (0, 1):  # s, then p
        m11 = np.ones((len(c), len(WAVES)), complex)
        m12 = np.zeros_like(m11)
        m21 = np.zeros_like(m11)
        m22 = np.ones_like(m11)
        for _ in range(pairs):
            for n_of in (titania, silica):
                n = n_of(w)
                inside = np.sqrt(1 - sine2 / (n * n))
                thick = design[:, None] / (4 * n_of(design[:, None]))
                delta = 2 * np.pi * n * inside * thick / w
                eta = n * inside if way == 0 else n / inside
                a, b = np.cos(delta), 1j * np.sin(delta) / eta
                cc, d = 1j * eta * np.sin(delta), np.cos(delta)
                m11, m12, m21, m22 = m11 * a + m12 * cc, m11 * b + m12 * d, m21 * a + m22 * cc, m21 * b + m22 * d
        under_inside = np.sqrt(1 - sine2 / GLASS_N**2)
        first = c if way == 0 else 1 / c
        last = GLASS_N * under_inside if way == 0 else GLASS_N / under_inside
        top = first * m11 + first * last * m12 - m21 - last * m22
        bottom = first * m11 + first * last * m12 + m21 + last * m22
        given = given + 0.5 * np.abs(top / bottom) ** 2
    return given


# ---- The ghost ----
def smin(a, b, k):
    h = np.clip(0.5 + 0.5 * (b - a) / k, 0, 1)
    return b + (a - b) * h - k * h * (1 - h)


def ellipsoid(p, centre, radii):
    q = (p - centre) / radii
    k0 = np.linalg.norm(q, axis=-1)
    k1 = np.linalg.norm(q / radii, axis=-1)
    return k0 * (k0 - 1) / np.maximum(k1, 1e-6)


def capsule(p, a, b, ra, rb):
    pa, ba = p - a, b - a
    h = np.clip((pa @ ba) / (ba @ ba), 0, 1)
    return np.linalg.norm(pa - h[:, None] * ba, axis=-1) - (ra + (rb - ra) * h)


EYES = [(np.array([-0.175, 0.40, 0.43]), np.array([0.085, 0.125, 0.12])),
        (np.array([0.175, 0.40, 0.43]), np.array([0.085, 0.125, 0.12])),
        (np.array([0.0, 0.17, 0.50]), np.array([0.055, 0.075, 0.09]))]


def ghost(p):
    """Signed distance to the ghost (less than 0 inside), and how near each point is to its eyes rather than its glass
    (more than 0: the eyes')."""
    x, y, z = p[:, 0], p[:, 1], p[:, 2]
    # (it sways as it floats: the lower, the further to the left, and its glass ripples a little)
    low = np.clip(0.35 - y, 0, None)
    q = np.stack([x + 0.16 * low**2 - 0.05 * np.sin(2.6 * y), y, z], axis=-1)
    qx, qy, qz = q[:, 0], q[:, 1], q[:, 2]
    head = np.linalg.norm(q - np.array([0.0, 0.33, 0.0]), axis=-1) - 0.53
    # (the sheet: wider lower down, ending in a hem of rounded tails)
    span = np.clip((0.33 - qy) / 1.05, 0, 1)
    radius = 0.53 + 0.20 * span**1.4
    # (as wide as the head where they meet, and as round, so the glass goes on from one to the other unbroken)
    sheet = np.maximum(np.hypot(qx, qz) - radius, qy - 0.33)
    turn = np.arctan2(qx, qz)
    hem = -0.58 - 0.20 * (0.5 + 0.5 * np.cos(4 * turn + 0.25)) ** 1.8
    sheet = -smin(-sheet, qy - hem, 0.06)
    body = np.minimum(head, sheet)
    # (two small arms, raised)
    arm_l = capsule(q, np.array([-0.42, 0.02, 0.05]), np.array([-0.76, 0.20, 0.10]), 0.12, 0.06)
    arm_r = capsule(q, np.array([0.42, 0.00, 0.05]), np.array([0.74, 0.12, 0.12]), 0.12, 0.06)
    body = smin(body, smin(arm_l, arm_r, 0.01), 0.12)
    body = body + 0.010 * np.sin(9 * qx + 3 * qy) * np.sin(7 * qz + 5 * qy)
    eyes = np.minimum.reduce([ellipsoid(q, c, r) for c, r in EYES])
    d = -smin(-body, eyes, 0.025)
    return d, -eyes - body


def normal(p, eps=1.5e-3):
    e = np.eye(3) * eps
    g = np.stack([ghost(p + e[i])[0] - ghost(p - e[i])[0] for i in range(3)], axis=-1)
    return g / np.maximum(np.linalg.norm(g, axis=-1, keepdims=True), 1e-9)


def march(origin, way, sign=1.0, start=0.0, steps=160, far=4.0):
    """Sphere tracing along each way (sign -1: from inside, out). Hit points' distances, and which hit."""
    t = np.full(len(origin), start)
    hit = np.zeros(len(origin), bool)
    live = np.ones(len(origin), bool)
    for _ in range(steps):
        idx = np.nonzero(live)[0]
        if len(idx) == 0:
            break
        d = sign * ghost(origin[idx] + t[idx, None] * way[idx])[0]
        done = d < 4e-4
        hit[idx[done]] = True
        t[idx] += np.maximum(d * 0.75, 6e-4 if sign < 0 else 0.0)
        gone = t[idx] > far
        live[idx[done | gone]] = False
    return t, hit


def refract(i, n, eta):
    cos = -np.sum(i * n, axis=-1, keepdims=True)
    k = 1 - eta**2 * (1 - cos**2)
    out = eta * i + (eta * cos - np.sqrt(np.maximum(k, 0))) * n
    return out, k[:, 0] >= 0


def reflect(i, n):
    return i - 2 * np.sum(i * n, axis=-1, keepdims=True) * n


# ---- The studio and the tile ----
def unit(v):
    v = np.asarray(v, float)
    return v / np.linalg.norm(v)


# Soft boxes: (where the box is, which way its long side goes, half its width and half its length in radians, how
# softly its edges fade, as much again, brightness): long strips and a broad one, with dark between, as a studio is.
BOXES = [
    (unit([-0.50, 0.70, 0.52]), unit([0.8, 0.55, 0.0]), 0.28, 0.40, 0.25, 2.4),  # key, above left
    (unit([0.78, 0.10, 0.45]), unit([0.0, 1.0, 0.0]), 0.07, 0.75, 0.10, 3.0),  # strip, right
    (unit([-0.80, -0.10, -0.25]), unit([0.0, 1.0, 0.0]), 0.06, 0.70, 0.10, 2.6),  # strip, behind left
    (unit([0.70, 0.35, -0.60]), unit([0.3, 1.0, 0.0]), 0.10, 0.45, 0.12, 3.2),  # rim, behind right
    (unit([0.10, -0.85, 0.50]), unit([1.0, 0.0, 0.0]), 0.35, 0.60, 0.30, 0.35),  # floor's bounce
    (unit([0.30, 0.55, 0.80]), unit([1.0, 0.0, 0.0]), 0.025, 0.025, 0.03, 14.0),  # a small bright one
]
TILE_Z = -1.4
TILE_HALF = 1.25
TILE_ROUND = 0.40


def lights(way):
    out = 0.012 + 0.02 * (0.5 + 0.5 * way[:, 1])
    for at, long, wide, length, soft, bright in BOXES:
        across = unit(np.cross(at, long))
        long = np.cross(across, at)
        a, b = np.arcsin(np.clip(way @ across, -1, 1)), np.arcsin(np.clip(way @ long, -1, 1))
        inside = np.clip(1 - (np.abs(a) - wide) / soft, 0, 1) * np.clip(1 - (np.abs(b) - length) / soft, 0, 1)
        inside = inside * ((way @ at) > 0)
        out = out + bright * inside * inside * (3 - 2 * inside)
    return out  # white: the same at each wavelength


def tile(xy):
    """The icon's tile where a way meets its plane: linear sRGB, and how much of it is tile."""
    x, y = xy[:, 0], xy[:, 1]
    q = np.abs(xy) - (TILE_HALF - TILE_ROUND)
    edge = np.linalg.norm(np.maximum(q, 0), axis=-1) + np.minimum(np.max(q, axis=-1), 0) - TILE_ROUND
    t = np.clip((y + 1.2) / 2.4, 0, 1)[:, None]
    deep = np.array([0.006, 0.005, 0.018]) * (1 - t) + np.array([0.030, 0.020, 0.070]) * t
    # (a soft glow behind the head, and a pool of the ghost's light below it)
    glow = np.exp(-((x - 0.0) ** 2 + (y - 0.35) ** 2) / 0.35)[:, None] * np.array([0.020, 0.030, 0.060])
    pool = np.exp(-((x + 0.08) ** 2 / 0.30 + (y + 0.98) ** 2 / 0.012))
    hue = 0.5 + 0.5 * np.cos(6.0 * x[:, None] + np.array([0.0, 2.1, 4.2]))
    color = deep + glow + pool[:, None] * (0.10 + 0.22 * hue)
    # (its rim catches a little light at the top)
    rim = np.clip(1 - np.abs(edge + 0.006) / 0.006, 0, 1) * np.clip(0.3 + y, 0, 1)
    color = color + rim[:, None] * 0.10
    return color, np.clip(0.5 - edge / 0.003, 0, 1)


def behind(origin, way):
    """What a way sees past the ghost: the studio's lights, and the tile where it goes back to it."""
    light = lights(way)[:, None] * np.ones(len(WAVES))
    back = way[:, 2] < -0.05
    if back.any():
        t = (TILE_Z - origin[back, 2]) / way[back, 2]
        color, cover = tile(origin[back, :2] + t[:, None] * way[back, :2])
        light[back] = light[back] * 0.25 + spectrum_of(color) * cover[:, None]
    return light


_PRIMARIES = np.linalg.pinv(_SPECTRUM_TO_RGB)  # rgb -> smooth-ish spectrum (3, waves)


def spectrum_of(rgb):
    return np.maximum(rgb @ _PRIMARIES, 0)


GLOW = 0.8 + 0.4 * _lobe(WAVES, 450, 30, 50)  # what the ghost glows with: near white, a little cool


GLOWS = 0.55  # how much it glows for each unit of glass the eye looks through


def design_at(p):
    """The wavelength the coat's layers are a quarter wave at: flowing bands across the glass."""
    x, y, z = p[:, 0], p[:, 1], p[:, 2]
    f = np.sin(3.1 * x + 2.3 * y + 1.7 * z + 1.6 * np.sin(2.7 * y - 1.9 * x + 0.8 * z))
    f = 0.5 * f + 0.5 * np.sin(4.3 * y - 1.2 * x + 2.0 * np.sin(1.7 * x + 2.2 * z + 1.3 * np.sin(3.1 * y)))
    return 560.0 + 150.0 * f


def shade(origin, way):
    """Spectra seen along each way (n, waves)."""
    out = np.zeros((len(origin), len(WAVES)))
    t, hit = march(origin, way, start=0.0)
    miss = ~hit
    color, cover = tile(origin[miss, :2] + ((TILE_Z - origin[miss, 2]) / way[miss, 2])[:, None] * way[miss, :2])
    out[miss] = spectrum_of(color) * cover[:, None]
    idx = np.nonzero(hit)[0]
    if len(idx) == 0:
        return out, cover
    p = origin[idx] + t[idx, None] * way[idx]
    n = normal(p)
    i = way[idx]
    eye = ghost(p)[1] > -0.01
    design = design_at(p)
    upright = -np.sum(i * n, axis=-1)
    given = coat(upright, design, 3)
    seen = given * behind(p, reflect(i, n))
    # Through the glass: in, across (glowing a little on the way), and out where it meets the coat again
    inward, _ = refract(i, n, 1 / GLASS_N)
    start = p - n * 2e-3
    t2, out_hit = march(start, inward, sign=-1.0, steps=120, far=2.5)
    q = start + t2[:, None] * inward
    n2 = normal(q)
    away, ok = refract(inward, -n2, GLASS_N)
    away = np.where(ok[:, None], away, reflect(inward, -n2))
    leaving = coat(np.abs(np.sum(away * n2, axis=-1)), design_at(q), 3)
    leaving = np.where(ok[:, None], leaving, 0.55)
    through = behind(q, away) * (1 - leaving)
    dark = ghost(q)[1] > -0.01  # (out through an eye: nothing comes)
    through[dark] = 0
    through = through + GLOW[None, :] * np.clip(t2, 0, 1.6)[:, None] * GLOWS
    seen = seen + (1 - given) * through
    # The eyes: deep and dark, their coat giving back less
    seen[eye] = given[eye] * 0.08 * behind(p[eye], reflect(i[eye], n[eye]))
    out[idx] = seen
    full = np.ones(len(origin))
    full[miss] = cover
    return out, full


def tone(rgb):
    """ACES (Narkowicz's fit), then the sRGB curve."""
    x = np.maximum(rgb, 0) * 0.65
    x = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)
    x = np.clip(x, 0, 1)
    return np.where(x <= 0.0031308, 12.92 * x, 1.055 * x ** (1 / 2.4) - 0.055)


def render(size, samples=2):
    """The icon at `size`, `samples` squared rays to a pixel: RGBA bytes."""
    big = size * samples
    rgb = np.zeros((big, big, 3))
    alpha = np.zeros((big, big))
    camera = np.array([0.0, 0.0, 9.0])
    span = 1.18  # half the picture's width on the plane through the ghost
    rows_at_once = max(1, 2_000_000 // big // 4)
    for top in range(0, big, rows_at_once):
        ys = np.arange(top, min(big, top + rows_at_once))
        xs = np.arange(big)
        gx, gy = np.meshgrid((xs + 0.5) / big * 2 - 1, 1 - (ys + 0.5) / big * 2)
        target = np.stack([gx.ravel() * span, gy.ravel() * span - 0.0, np.zeros(gx.size)], axis=-1)
        way = target - camera
        way /= np.linalg.norm(way, axis=-1, keepdims=True)
        origin = np.repeat(camera[None, :], len(way), axis=0)
        # (start at the sphere round the ghost)
        b = np.sum(origin * way, axis=-1)
        c = np.sum(origin * origin, axis=-1) - 1.3**2
        enter = -b - np.sqrt(np.maximum(b * b - c, 0))
        origin = origin + np.maximum(enter, 0)[:, None] * way
        spectra, cover = shade(origin, way)
        rgb[ys[0]:ys[-1] + 1] = rgb_of(spectra).reshape(len(ys), big, 3)
        alpha[ys[0]:ys[-1] + 1] = cover.reshape(len(ys), big)
        print(f"rows {top}..{ys[-1]} of {big}", flush=True)
    shown = tone(rgb)
    # (down to the size, averaging the rays: on light, alpha-weighted)
    shown = shown.reshape(size, samples, size, samples, 3).mean(axis=(1, 3))
    alpha = alpha.reshape(size, samples, size, samples).mean(axis=(1, 3))
    rgba = np.concatenate([shown, alpha[..., None]], axis=-1)
    return (np.clip(rgba, 0, 1) * 255 + 0.5).astype(np.uint8)


def main():
    out = Path(sys.argv[1])
    size = int(sys.argv[2]) if len(sys.argv) > 2 else 1024
    samples = int(sys.argv[3]) if len(sys.argv) > 3 else 2
    if sys.platform == "win32":
        # (behind everything else on the computer: a game may be timed meanwhile)
        import ctypes

        ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), 0x40)
    out.mkdir(parents=True, exist_ok=True)
    image = Image.fromarray(render(size, samples), "RGBA")
    image.save(out / f"specter-icon-{size}.png")
    small = image.resize((256, 256), Image.LANCZOS)
    small.save(out / "specter-icon-256.png")
    small.save(out / "specter.ico", sizes=[(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)])
    print(out / f"specter-icon-{size}.png")


if __name__ == "__main__":
    main()
