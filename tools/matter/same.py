"""Compares what `guess` wrote of export.py's test picture with the right answers: python tools/matter/same.py <folder>"""

import pathlib
import sys

import numpy as np

folder = pathlib.Path(sys.argv[1])
read = lambda who, name: np.fromfile(folder / f"{who}.{name}", "<f4")
for name in ("each", "kinds", "whole"):
    right, own = read("right", name), read("picture", name)
    assert right.shape == own.shape, (name, right.shape, own.shape)
    off = np.abs(own - right)
    print(f"{name:7} spread {right.std():7.3f}  off by {off.mean():.5f}, at most {off.max():.5f}")
# What follows from those, worked out once more
sure = lambda x: np.exp(x - x.max(-1, keepdims=True)) / np.exp(x - x.max(-1, keepdims=True)).sum(-1, keepdims=True)
whole, parts, own = sure(read("right", "whole")), sure(read("right", "kinds").reshape(-1, 16)).mean(0), read("picture", "verdict")
right = np.log(sure((np.log(whole) + np.log(parts)) / 2))
light = read("right", "each").reshape(-1, 8)[:, 5].mean()
print(f"verdict spread {right.std():7.3f}  at most {np.abs(own[:16] - right).max():.5f}; light {own[17]:.4f}, right {light:.4f}")
