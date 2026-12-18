"""Puts Specter's Garry's Mod add-ons into a game: Specter glass (shapes of glass to spawn and change in the game, and
the time of day) and Specter together (friends join quickly and play without lag).

    python tools/gmod/install.py testbed/GarrysMod   # DIR/garrysmod/addons/specter_glass and specter_together

Its spawn menu pictures are drawn here, from the kinds and shapes the add-on itself lists.
"""

import argparse
import re
import shutil
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
ADDON = HERE / "specter_glass"
TOGETHER = HERE / "specter_together"
SOURCE = ADDON / "lua/entities/specter_glass.lua"


def listed():
    text = SOURCE.read_text(encoding="utf-8")
    kinds = [
        (m[1], float(m[2]), tuple(float(v) for v in m[3].split(",")))
        for m in re.finditer(r'id = "(\w+)", name = "[^"]+", n = ([\d.]+),.*?tint = \{ ([^}]+) \}', text)
    ]
    shapes = re.findall(r'id = "(\w+)", noun = "', text)
    return kinds, shapes


def picture(shape, n, tint):
    size = 128
    image = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    back = Image.new("RGBA", (size, size))
    d = ImageDraw.Draw(back)
    for y in range(size):
        v = int(70 - 40 * y / size)
        d.line([(0, y), (size, y)], fill=(v - 10, v, v + 18, 255))
    image.alpha_composite(back)
    # Glass: what it lets through of the light behind, its colour over its own depth
    color = tuple(int(255 * (0.35 + 0.6 * c)) for c in tint)
    fill, edge = color + (150,), (235, 245, 255, 230)
    glass = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    g = ImageDraw.Draw(glass)
    if shape == "prism":
        g.polygon([(64, 18), (112, 102), (16, 102)], fill=fill, outline=edge, width=3)
    elif shape == "rightprism":
        g.polygon([(22, 18), (106, 102), (22, 102)], fill=fill, outline=edge, width=3)
    elif shape == "slab":
        g.polygon([(46, 14), (84, 22), (84, 112), (46, 104)], fill=fill, outline=edge, width=3)
    elif shape == "cube":
        top = [(64, 14), (108, 36), (64, 58), (20, 36)]
        g.polygon(top, fill=color + (190,), outline=edge, width=3)
        g.polygon([(20, 36), (64, 58), (64, 112), (20, 90)], fill=fill, outline=edge, width=3)
        g.polygon([(108, 36), (64, 58), (64, 112), (108, 90)], fill=color + (120,), outline=edge, width=3)
    elif shape == "ball":
        g.ellipse([18, 14, 110, 106], fill=fill, outline=edge, width=3)
        g.ellipse([40, 30, 58, 46], fill=(255, 255, 255, 170))
    elif shape == "lens":
        g.ellipse([42, 10, 86, 110], fill=fill, outline=edge, width=3)
        g.ellipse([54, 26, 62, 44], fill=(255, 255, 255, 170))
    elif shape == "rod":
        g.rounded_rectangle([10, 50, 118, 74], radius=12, fill=fill, outline=edge, width=3)
    image.alpha_composite(glass)
    d = ImageDraw.Draw(image)
    try:
        font = ImageFont.truetype("arialbd.ttf", 17)
    except OSError:
        font = ImageFont.load_default()
    d.text((size - 6, size - 6), f"n {n:.2f}", fill=(255, 255, 255, 255), font=font, anchor="rb",
           stroke_width=2, stroke_fill=(0, 0, 0, 255))
    return image


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("game", type=Path, help="the game's folder, with garrysmod/ in it")
    args = parser.parse_args()
    addons = args.game / "garrysmod/addons"
    if not addons.is_dir():
        sys.exit(f"no {addons}")
    target = addons / "specter_glass"
    # (only ever this one folder, made here)
    assert target.name == "specter_glass" and target.parent == addons
    if target.exists():
        shutil.rmtree(target)
    shutil.copytree(ADDON, target)
    kinds, shapes = listed()
    if len(kinds) < 2 or len(shapes) < 2:
        sys.exit("cannot read the kinds and shapes of the add-on")
    icons = target / "materials/entities"
    icons.mkdir(parents=True, exist_ok=True)
    for shape in shapes:
        for kind, n, tint in kinds:
            picture(shape, n, tint).save(icons / f"specter_glass_{shape}_{kind}.png")
    print(f"specter_glass: {len(shapes)} shapes of {len(kinds)} kinds into {target}")
    together = addons / "specter_together"
    # (only ever this one folder, made here)
    assert together.name == "specter_together" and together.parent == addons
    if together.exists():
        shutil.rmtree(together)
    shutil.copytree(TOGETHER, together)
    print(f"specter_together into {together}")


if __name__ == "__main__":
    main()
