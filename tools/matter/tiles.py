"""Cuts the scans into tiles as fine as they come, for the upscaler to learn from.

python tools/matter/tiles.py [workers]

datasets/scans/tiles.npy has five tiles of each scan, 512 pixels wide and high: its four quarters at 1024 pixels, and all
of it at half of that. A pixel has five bytes: colour (3, on the screen's curve) and how high it is, as a 16 bit number, 1024
of which are as high as a pixel is wide. That is worked out by how the scan leans, which is measured more finely than its
height, and has only what is smaller than a few dozen pixels: what is larger a texture's own maps say. tiles.json says
for each scan what it is called, its kinds and whether anybody knows how it leans."""

import concurrent.futures
import json
import sys

import numpy as np

import make

WIDE, TILE = 1024, 512
# Hills this many pixels across are still mostly there, wider ones fade
LARGEST = 48


def heights(lean):
    """How high each place is, in pixels, by how it leans: the hills that fit best, of a picture that repeats."""
    up = np.sqrt(np.maximum(1 - (lean**2).sum(-1), 0.04))
    right, down = (np.fft.rfft2(-lean[..., i] / up) for i in (0, 1))
    n = len(lean)
    u, v = np.fft.rfftfreq(n)[None], np.fft.fftfreq(n)[:, None]
    # (as differences between neighbours say it, so that the finest comes out no stronger than it is)
    a, b = 1j * np.sin(2 * np.pi * u), 1j * np.sin(2 * np.pi * v)
    f2 = u * u + v * v
    both = np.abs(a) ** 2 + np.abs(b) ** 2
    hills = (np.conj(a) * right + np.conj(b) * down) / np.maximum(both, 0.02 * np.minimum(f2 * 40, 1) + 1e-9)
    hills *= 1 - np.exp(-f2 * LARGEST**2 / 2)
    hills[0, 0] = 0
    return np.fft.irfft2(hills, (n, n)).astype(np.float32)


def tiles(picture, leans):
    out = np.empty((5, TILE, TILE, 5), np.uint8)
    halves = lambda x: x.reshape(TILE, 2, TILE, 2, -1).mean((1, 3))
    color = picture[..., :3]
    lean = (picture[..., 3:5].astype(np.float32) - 128) / 127.5 if leans else np.zeros((WIDE, WIDE, 2), np.float32)
    light = linear(color)
    for place, (c, l) in enumerate([(color, lean), (screen(halves(light)), halves(lean))]):
        high = heights(l) if leans else np.zeros(l.shape[:2], np.float32)
        high = np.clip(np.round(high * 1024), -32767, 32767).astype("<i2")
        all_ = np.concatenate([c, high[..., None].view(np.uint8).reshape(*high.shape, 2)], -1)
        if place:
            out[4] = all_
        else:
            for i in range(4):
                y, x = (i // 2) * TILE, (i % 2) * TILE
                out[i] = all_[y : y + TILE, x : x + TILE]
    return out


CURVE = np.where(np.arange(256) <= 10, np.arange(256) / 255 / 12.92, ((np.arange(256) / 255 + 0.055) / 1.055) ** 2.4).astype(np.float32)


def linear(color):
    return CURVE[color]


def screen(light):
    curve = np.where(light <= 0.0031308, light * 12.92, 1.055 * np.maximum(light, 1e-6) ** (1 / 2.4) - 0.055)
    return np.clip(np.round(curve * 255), 0, 255).astype(np.uint8)


def work(job):
    which, rest = job
    made = getattr(make, which)(rest)
    name, kinds, picture = made[0], made[1], made[-2]
    if picture is None:
        return name, kinds, False, None
    leans = picture[..., 3:5].std() > 0.5
    return name, kinds, bool(leans), tiles(picture, leans)


def main():
    workers = int(sys.argv[1]) if len(sys.argv) > 1 else 6
    todo = [("scan", job) for job in make.jobs(WIDE)]
    todo += [("thing", (name, word, kinds, place, pixels)) for name, kinds, word, place, pixels in make.things(WIDE)]
    todo += [("person", job) for job in make.people(WIDE)]
    lines = []
    out = np.lib.format.open_memmap(make.OUT / "tiles.npy", "w+", np.uint8, (len(todo), 5, TILE, TILE, 5))
    with concurrent.futures.ProcessPoolExecutor(workers) as pool:
        for name, kinds, leans, made in pool.map(work, todo, chunksize=4):
            if made is None:
                continue
            out[len(lines)] = made
            lines.append({"name": name, "kinds": kinds, "leans": leans})
            if len(lines) % 250 == 0:
                out.flush()
                print(len(lines), "of", len(todo), flush=True)
    (make.OUT / "tiles.json").write_text(json.dumps(lines, indent=0), encoding="utf-8", newline="\n")
    print(len(lines), "scans")


if __name__ == "__main__":
    main()
