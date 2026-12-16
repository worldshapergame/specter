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
right, own = read("right", "verdict"), read("picture", "verdict")
off = np.abs(own[:16] - right[:16].clip(-20))
print(f"verdict spread {right[:16].std():7.3f}  off by at most {off.max():.5f}; light {own[17]:.4f}, right {right[16]:.4f}")
