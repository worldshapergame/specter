"""Works out how clear things and metals bend, take and give back light at Specter's eight wavelengths, for
crates/specter-core/src/optics.rs.

Usage: python tools/spectral/optics.py <folder>

The folder gets what was measured, from the database of refractiveindex.info (in the public domain, CC0): how much each
material slows light (n) and how much of it it takes (k), at each wavelength. Out comes the Rust of the tables in
optics.rs, to be put there in place of the old ones. Nothing here is tuned by eye: every number is one of those
measurements, read at the eight wavelengths.

How the database gives n: a formula of the wavelength in micrometres, or rows of what was measured, between which this
reads along a straight line (k along its logarithm, which spans many powers of ten).
"""
import math
import re
import sys
import urllib.request
from pathlib import Path

BANDS = [417.5, 437, 463.5, 500.5, 542.5, 586.5, 620, 660]
FROM = "https://raw.githubusercontent.com/polyanskiy/refractiveindex.info-database/main/database/data/"

# Clear things: the page of n, and the page of k where another one measured it better. Each with its source, as the
# database names it.
CLEAR = {
    # Daimon and Masumura 2007: distilled water at 20 C. What it takes: Segelstein 1981, at 25 C, which the database has
    # every few nanometres (Hale and Querry 1973 only every 25). In blue both take more than Pope and Fry measured in
    # 1997 (not in the database): that shows only in clear water deeper than about ten metres
    "WATER": ("main/H2O/nk/Daimon-20.0C", "main/H2O/nk/Segelstein"),
    # Warren and Brandt 2008: ice
    "ICE": ("main/H2O/nk/Warren-2008", None),
    # Rubin 1985: clear soda-lime glass, as windows and bottles are; the green of its iron is in its k
    "WINDOW": ("glass/misc/soda-lime/nk/Rubin-clear", None),
    # SCHOTT's catalogue: N-BK7, the crown glass of lenses
    "CROWN": ("specs/schott/optical/N-BK7", None),
    # Malitson 1965: fused silica
    "SILICA": ("main/SiO2/nk/Malitson", None),
    # Sultanova and others 2009: acrylic (PMMA) and polycarbonate, measured from 436.8 nm on; the two shortest of the
    # eight lie up to 19 nm beyond that, where the formula goes on smoothly
    "ACRYLIC": ("organic/(C5H8O2)n - poly(methyl methacrylate)/nk/Sultanova", None),
    "POLYCARBONATE": ("organic/(C16H14O3)n - polycarbonate/nk/Sultanova", None),
    # Ghosh 1999: crystal quartz, the ordinary ray
    "QUARTZ": ("main/SiO2/nk/Ghosh-o", None),
    # Malitson 1962: sapphire, the ordinary ray
    "SAPPHIRE": ("main/Al2O3/nk/Malitson-o", None),
    # Peter 1923: diamond
    "DIAMOND": ("main/C/nk/Peter", None),
    # Siefke and others 2016: titania (TiO2) laid down as a thin film, as coatings are: what makes the colours of
    # anodised titanium and of dichroic glass
    "TITANIA": ("main/TiO2/nk/Siefke", None),
}

# Metals: n and k, as measured. Johnson and Christy 1972, but for aluminium (Rakic 1995) and brass (Querry 1987, 70% copper)
METALS = {
    "SILVER": "main/Ag/nk/Johnson",
    "GOLD": "main/Au/nk/Johnson",
    "COPPER": "main/Cu/nk/Johnson",
    "ALUMINIUM": "main/Al/nk/Rakic",
    "IRON": "main/Fe/nk/Johnson",
    "CHROME": "main/Cr/nk/Johnson",
    "TITANIUM": "main/Ti/nk/Johnson",
    "BRASS": "other/alloys/Cu-Zn/nk/Querry-Cu70Zn30",
}


def fetch(folder, page):
    file = folder / (re.sub(r"[/ ()]", "_", page) + ".yml")
    if not file.exists():
        with urllib.request.urlopen(FROM + page.replace(" ", "%20") + ".yml") as answer:
            file.write_bytes(answer.read())
    return file.read_text("utf-8")


def blocks(text):
    """Each of a page's ways of telling: its type, its coefficients, and its rows."""
    data = text.split("\nDATA:", 1)[1].split("\nCONDITIONS:", 1)[0].split("\nSPECS:", 1)[0]
    for block in re.split(r"\n  - type: ", "\n" + data)[1:]:
        kind = block.split("\n", 1)[0].strip()
        found = re.search(r"coefficients: (.*)", block)
        numbers = [float(x) for x in found.group(1).split()] if found else []
        rows = [[float(x) for x in line.split()] for line in re.findall(r"^\s+([\d.eE+-]+(?: [\d.eE+-]+)+)\s*$", block, re.M)]
        yield kind, numbers, rows


def formula(kind, c, um):
    """n by one of the database's formulas (its documentation, "formulas.pdf")."""
    square = um * um
    if kind == "formula 1":  # Sellmeier: n^2 - 1 = C1 + sum of C(2i) l^2 / (l^2 - C(2i+1)^2)
        return math.sqrt(1 + c[0] + sum(c[i] * square / (square - c[i + 1] ** 2) for i in range(1, len(c) - 1, 2)))
    if kind == "formula 2":  # Sellmeier-2: n^2 - 1 = C1 + sum of C(2i) l^2 / (l^2 - C(2i+1))
        return math.sqrt(1 + c[0] + sum(c[i] * square / (square - c[i + 1]) for i in range(1, len(c) - 1, 2)))
    if kind == "formula 5":  # Cauchy: n = C1 + sum of C(2i) l^C(2i+1)
        return c[0] + sum(c[i] * um ** c[i + 1] for i in range(1, len(c) - 1, 2))
    raise ValueError(kind)


def along(rows, at, column, logarithm=False):
    """What the rows say at `at`, between the two nearest."""
    rows = sorted(rows)
    if not rows[0][0] <= at <= rows[-1][0]:
        raise ValueError(f"{at} um is outside of what was measured")
    for (a, *one), (b, *two) in zip(rows, rows[1:]):
        if a <= at <= b:
            t = (at - a) / (b - a) if b > a else 0
            x, y = one[column], two[column]
            if logarithm and x > 0 and y > 0:
                return math.exp(math.log(x) + t * (math.log(y) - math.log(x)))
            return x + t * (y - x)
    raise ValueError(at)


def read(text):
    """n and k at the eight wavelengths; k is 0 where the page does not say."""
    n = k = None
    for kind, numbers, rows in blocks(text):
        ums = [nm / 1000 for nm in BANDS]
        if kind.startswith("formula"):
            n = [formula(kind, numbers, um) for um in ums]
        elif kind == "tabulated nk":
            n = [along(rows, um, 0) for um in ums]
            k = [along(rows, um, 1, True) for um in ums]
        elif kind == "tabulated n":
            n = [along(rows, um, 0) for um in ums]
        elif kind == "tabulated k":
            k = [along(rows, um, 0, True) for um in ums]
    return n, k or [0.0] * len(BANDS)


def taken(k):
    """How much of the light is taken over a metre, as e to the power of minus this: 4 pi k / wavelength."""
    return [4 * math.pi * one / (nm * 1e-9) for one, nm in zip(k, BANDS)]


def row(numbers, digits):
    # (no more figures than an f32 holds: seven)
    def one(x):
        if 0 < abs(x) < 1e-3:
            return f"{x:.{digits}e}"
        whole = len(str(int(abs(x)))) if abs(x) >= 1 else 0
        return f"{x:.{max(0, min(digits, 7 - whole))}f}"

    return "[" + ", ".join(one(x) for x in numbers) + "]"


folder = Path(sys.argv[1])
folder.mkdir(parents=True, exist_ok=True)
print("// From tools/spectral/optics.py: what was measured, at the eight wavelengths.")
for name, (page, other) in CLEAR.items():
    n, k = read(fetch(folder, page))
    if other:
        k = read(fetch(folder, other))[1]
    print(f"pub const {name}: Clear = Clear {{ n: {row(n, 5)}, takes: {row(taken(k), 4)} }};")
for name, page in METALS.items():
    n, k = read(fetch(folder, page))
    print(f"pub const {name}: Metal = Metal {{ n: {row(n, 4)}, k: {row(k, 4)} }};")
