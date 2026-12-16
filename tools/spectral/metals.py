"""Works out how much of each of Specter's eight wavelengths bare metals give back, for crates/specter-core/src/metals.rs.

Usage: python tools/spectral/metals.py <folder>

The folder gets what was measured, from the database of refractiveindex.info (in the public domain, CC0): how much each
metal slows and takes of each wavelength. Light that falls straight on it is given back by
((n - 1)^2 + k^2) / ((n + 1)^2 + k^2).
"""
import re
import sys
import urllib.request
from pathlib import Path

import numpy as np

BANDS = np.array([417.5, 437, 463.5, 500.5, 542.5, 586.5, 620, 660])
TO_COLOR = np.array([[0.01863, 0.04345, -0.00924, -0.29259, -0.14964, 0.60742, 0.62056, 0.16141],
                     [-0.01591, -0.04339, -0.01728, 0.26792, 0.66945, 0.19120, -0.03549, -0.01650],
                     [0.11377, 0.34914, 0.55272, 0.11049, -0.08432, -0.03156, -0.00955, -0.00069]])
FROM = "https://raw.githubusercontent.com/polyanskiy/refractiveindex.info-database/main/database/data/"
METALS = {
    "iron": "main/Fe/nk/Johnson",
    "copper": "main/Cu/nk/Johnson",
    "gold": "main/Au/nk/Johnson",
    "aluminium": "main/Al/nk/Rakic",
    "brass": "other/alloys/Cu-Zn/nk/Querry-Cu70Zn30",
    "chrome": "main/Cr/nk/Johnson",
}

folder = Path(sys.argv[1])
folder.mkdir(parents=True, exist_ok=True)
for name, path in METALS.items():
    file = folder / f"{name}.yml"
    if not file.exists():
        with urllib.request.urlopen(FROM + path + ".yml") as answer:
            file.write_bytes(answer.read())
    rows = re.findall(r"^\s+([\d.eE+-]+) ([\d.eE+-]+) ([\d.eE+-]+)\s*$", file.read_text("utf-8"), re.M)
    um, n, k = np.array(rows, float).T
    back = ((n - 1) ** 2 + k ** 2) / ((n + 1) ** 2 + k ** 2)
    bands = np.interp(BANDS, um * 1000, back)
    color = TO_COLOR @ bands
    print(f"{name:10}", "[" + ", ".join(f"{band:.3f}" for band in bands) + "]", "looks like", color.round(3))
