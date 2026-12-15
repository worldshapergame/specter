"""Compares the light of two sets of pictures that `still` wrote with SPECTER_SUM=1.

Usage: python tools/testbed/same_light.py <folder to be right> <folder to check> [picture.png]

For each place: how bright the checked one is beside the other as a whole, then the worst and the usual difference among
areas a sixteenth as wide and high as the picture, and the mean difference in colour. With a third name, a picture of
both and of where they differ.
"""
import sys
from pathlib import Path

import numpy as np


def read(path):
    data = path.read_bytes()
    width, height = np.frombuffer(data[:8], "<u4")
    return np.frombuffer(data[8:], "<f4").reshape(height, width, 3).astype(float)


def areas(light):
    rows = np.array_split(np.arange(light.shape[0]), 16)
    columns = np.array_split(np.arange(light.shape[1]), 16)
    return np.array([[light[r[0]:r[-1] + 1, c[0]:c[-1] + 1].mean((0, 1)) for c in columns] for r in rows])


right, check = Path(sys.argv[1]), Path(sys.argv[2])
see = np.array([0.2126, 0.7152, 0.0722])
rows = []
for path in sorted(right.glob("*.light")):
    if not (check / path.name).exists():
        continue
    a, b = read(path), read(check / path.name)
    bad = int((~np.isfinite(a)).sum() + (~np.isfinite(b)).sum())
    x, y = areas(a), areas(b)
    dark = (x @ see).mean() * 0.02
    off = (y @ see + dark) / (x @ see + dark) - 1
    hue = np.abs(y / np.maximum(y @ see, 1e-9)[..., None] - x / np.maximum(x @ see, 1e-9)[..., None]).mean()
    print(f"{path.stem:10} mean {(a @ see).mean():8.4f}  checked {((b @ see).mean() / (a @ see).mean() - 1) * 100:+6.2f}%  "
          f"areas: worst {off.flat[np.abs(off).argmax()] * 100:+6.1f}%  usual {np.abs(off).mean() * 100:5.2f}%  "
          f"colour {hue:.4f}" + (f"  {bad} broken" if bad else ""))
    if len(sys.argv) > 3 and a.shape == b.shape:
        level = np.percentile(a @ see, 90) + 1e-9
        show = lambda v: np.clip(v / level * 0.7, 0, 1) ** (1 / 2.2)
        smooth = lambda v: np.kron(areas(v) @ see, np.ones((a.shape[0] // 16, a.shape[1] // 16)))
        d = smooth(b) / np.maximum(smooth(a), dark) - 1
        map_ = np.stack([np.clip(d * 5, 0, 1), np.clip(-d * 5, 0, 1) * 0.6, np.clip(-d * 5, 0, 1)], -1)
        map_ = np.pad(map_, ((0, a.shape[0] - map_.shape[0]), (0, a.shape[1] - map_.shape[1]), (0, 0)))
        rows.append(np.concatenate([show(a), show(b), map_], 1)[::2, ::2])
if rows:
    from PIL import Image

    Image.fromarray((np.concatenate(rows) * 255).astype(np.uint8)).save(sys.argv[3])
