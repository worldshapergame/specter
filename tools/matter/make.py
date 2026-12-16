"""Makes one list of pictures out of the scanned materials that fetch.py brought, for the recogniser to learn from.

python tools/matter/make.py [pixels] [--things: only those]

datasets/scans/scans.json gets a line for each scan: its name, its kinds (score.py's letters, the best first; none: it
teaches nothing about that) and how wide it is. scans.npy has all pictures, each `pixels` wide and high with nine bytes a
pixel: colour (3, on the screen's curve), lean to the right and down (2, 128 is none), roughness, height, openness
(what light gets in from outside), metal. Heights are in shares of the picture's width: `deep` says how much 0 to 255 is,
worked out from the leaning, which is measured, while the sources leave the scale of their heights open.

things.json and things.npy are the same for the pictures that Poly Haven's models wear: those do not repeat, and several
materials share one. Their kinds are two lists: what their metal may be, and what the rest. `known` says whether there
is a height."""

import concurrent.futures
import io
import json
import pathlib
import re
import sys
import zipfile

import numpy as np
from PIL import Image

DATA = pathlib.Path("datasets")
OUT = DATA / "scans"

# What ambientCG calls its scans, without the numbers. What is missing is no one thing, or nothing a game would show
AMBIENT = {
    "Tiles": "cs", "PavingStones": "s", "Bricks": "b", "Ground": "e", "Wood": "w", "Metal": "m", "Fabric": "f",
    "WoodFloor": "w", "Rock": "s", "Concrete": "s", "Planks": "w", "Leather": "f", "Asphalt": "s", "Gravel": "es",
    "Road": "s", "RoofingTiles": "c", "Marble": "s", "Rocks": "s", "Sign": "p", "Plastic": "r", "Snow": "i",
    "DiamondPlate": "m", "Terrazzo": "s", "MetalPlates": "m", "Wicker": "w", "PaintedMetal": "p", "PaintedPlaster": "l",
    "PaintedWood": "w", "Bark": "wv", "Carpet": "f", "CorrugatedSteel": "mp", "Onyx": "s", "Granite": "s",
    "MetalWalkway": "m", "Travertine": "s", "WoodSiding": "w", "Rust": "p", "Clay": "e", "ScatteredLeaves": "v",
    "Chipboard": "w", "Grass": "v", "Net": "f", "Chip": "r", "Plaster": "l", "TactilePaving": "s", "Bamboo": "w",
    "OfficeCeiling": "l", "Paper": "a", "Wallpaper": "al", "PaintedBricks": "b", "Styrofoam": "r", "TreeEnd": "w",
    "Cardboard": "a", "Chainmail": "m", "Cork": "w", "Ice": "i", "Moss": "v", "Pathway": "s", "Pipe": "m", "Rubber": "r",
    "SheetMetal": "m", "SolarPanel": "g", "ThatchedRoof": "v", "AcousticFoam": "r", "Foam": "r", "Foil": "m",
    "GlazedTerracotta": "c", "Leaf": "v", "PaymentCard": "r", "Porcelain": "c", "Rope": "f", "Sponge": "r",
    "WoodChips": "w", "Grate": "m", "Lava": "u", "Tatami": "f", "Shells": "e", "Logs": "w", "Facade": "",
}

# Poly Haven's own categories and tags, the surest first
HAVEN = [
    ("snow", "i"), ("metal", "mp"), ("corrugated", "mp"), ("rust", "p"), ("fabric", "f"), ("leather", "f"),
    ("carpet", "f"), ("brick", "b"), ("roofing", "c"), ("tiles", "cs"), ("bark", "wv"), ("wood", "w"),
    ("plaster", "l"), ("plaster-concrete", "ls"), ("asphalt", "s"), ("concrete", "s"), ("cobblestone", "s"),
    ("rock", "se"), ("sandstone", "s"), ("gravel", "es"), ("sand", "e"), ("terrain", "e"),
]


# What Poly Haven says its models are made of
MADE_OF = {
    "wood": "w", "metal": "mp", "steel": "mp", "brass": "mp", "plastic": "r", "rubber": "r", "glass": "g", "fabric": "f",
    "leather": "f", "stone": "s", "concrete": "s", "ceramic": "c", "paper": "a", "plant": "v",
}  # fmt: skip
# And what one of several pictures of a model shows, if its name says so
PARTS = {
    "lea": "v", "bark": "wv", "branch": "wv", "trunk": "wv", "twig": "wv", "glass": "g", "sail": "f", "artwork": "a", "grass": "v",
    "flower": "v", "fabric": "f", "cushion": "f", "wood": "w", "metal": "mp", "tire": "r", "pot": "cs", "soil": "e", "dirt": "e",
}  # fmt: skip


def small(picture, pixels):
    return picture.resize((pixels, pixels), Image.LANCZOS) if picture.size != (pixels, pixels) else picture


def gray(picture, pixels):
    """0 to 1, from pictures of 8 or 16 bits."""
    if picture is None:
        return None
    deep = picture.mode.startswith("I")
    values = np.asarray(small(picture.convert("F") if deep else picture.convert("L"), pixels), np.float32)
    return np.clip(values / (65535 if deep else 255), 0, 1)


def deep(height, lean, up):
    """So much of the picture's width is from the lowest to the highest, for its slopes to fit the leaning best."""
    n = len(height)
    # (at a fourth of the size: the finest is noise in one of the two)
    part = lambda all_: all_[: n // 4 * 4, : n // 4 * 4].reshape(n // 4, 4, n // 4, 4).mean((1, 3))
    height, slope = part(height), [part(-lean[..., i] / up) for i in (0, 1)]
    rises = [(np.roll(height, -1, 1) - np.roll(height, 1, 1)) * n / 8, (np.roll(height, -1, 0) - np.roll(height, 1, 0)) * n / 8]
    across = sum((a * a).sum() for a in rises)
    return float(sum((a * b).sum() for a, b in zip(rises, slope)) / across) if across > 1e-9 else 0.0


def scan(job):
    name, kinds, wide, files, pixels = job

    def open_(which):
        place = files.get(which)
        if place is None:
            return None
        if isinstance(place, tuple):
            with zipfile.ZipFile(place[0]) as all_:
                return Image.open(io.BytesIO(all_.read(place[1])))
        return Image.open(place)

    try:
        color = np.asarray(small(open_("color").convert("RGB"), pixels))
        normal = open_("normal")
        lean, up = np.zeros((pixels, pixels, 2), np.float32), np.ones((pixels, pixels), np.float32)
        if normal is not None:
            normal = np.asarray(small(normal.convert("RGB"), pixels), np.float32) / 127.5 - 1
            # (green upwards, as both sources name it GL)
            normal[..., 1] *= -1
            normal /= np.maximum(np.linalg.norm(normal, axis=-1, keepdims=True), 1e-3)
            lean, up = normal[..., :2], np.maximum(normal[..., 2], 0.05)
        rough, height = gray(open_("rough"), pixels), gray(open_("height"), pixels)
        open_to, metal = gray(open_("open"), pixels), gray(open_("metal"), pixels)
    except Exception as error:  # (a broken file leaves its scan out, and is named)
        return name, kinds, wide, 0.0, None, str(error)
    far = 0.0
    if height is None:
        height = np.full((pixels, pixels), 0.5, np.float32)
    else:
        low, high = np.percentile(height, [0.1, 99.9])
        height = np.clip((height - low) / max(high - low, 1e-4), 0, 1)
        far = deep(height, lean, up)
    ones = np.ones((pixels, pixels), np.float32)
    rest = [lean[..., 0] / 2 + 128 / 255, lean[..., 1] / 2 + 128 / 255, rough if rough is not None else 0.6 * ones, height,
            open_to if open_to is not None else ones, metal if metal is not None else 0 * ones]
    rest = np.clip(np.round(np.stack(rest, -1) * 255), 0, 255).astype(np.uint8)
    return name, kinds, wide, far, np.concatenate([color, rest], -1), None


def thing(job):
    name, word, kinds, place, pixels = job
    of = lambda part: Image.open(place / f"{word}.{part}.jpg")
    try:
        color = of("diff").convert("RGB")
        wide, high = color.size
        # (the few that are no squares are cut to their first one)
        square = lambda picture: small(picture.crop((0, 0, min(picture.size), min(picture.size))), pixels)
        color = np.asarray(square(color))
        normal = np.asarray(square(of("nor_gl").convert("RGB")), np.float32) / 127.5 - 1
        normal[..., 1] *= -1
        normal /= np.maximum(np.linalg.norm(normal, axis=-1, keepdims=True), 1e-3)
        arm = np.asarray(square(of("arm").convert("RGB")), np.float32) / 255
        known = (place / f"{word}.disp.jpg").exists()
        height = gray(square(of("disp").convert("F" if of("disp").mode.startswith("I") else "L")), pixels) if known else np.full((pixels, pixels), 0.5, np.float32)
    except Exception as error:
        return name, kinds, 0.0, False, None, str(error)
    far = 0.0
    if known:
        low, high = np.percentile(height, [0.1, 99.9])
        height = np.clip((height - low) / max(high - low, 1e-4), 0, 1)
        far = deep(height, normal[..., :2], np.maximum(normal[..., 2], 0.05))
    rest = [normal[..., 0] / 2 + 128 / 255, normal[..., 1] / 2 + 128 / 255, arm[..., 1], height, arm[..., 0], arm[..., 2]]
    rest = np.clip(np.round(np.stack(rest, -1) * 255), 0, 255).astype(np.uint8)
    return name, kinds, far, known and far > 0, np.concatenate([color, rest], -1), None


def things(pixels):
    folder = DATA / "havenmodels"
    about = json.loads((folder / "about.json").read_text(encoding="utf-8"))
    for name, what in sorted(about.items()):
        made = what.get("attributes", {}).get("material", [])
        for picture in sorted((folder / name).glob("*.diff.jpg")):
            word = picture.name.removesuffix(".diff.jpg")
            if not all((folder / name / f"{word}.{part}.jpg").exists() for part in ("nor_gl", "arm")):
                continue
            said = next((kinds for part, kinds in PARTS.items() if part in word.lower()), None)
            kinds = said or "".join(dict.fromkeys("".join(MADE_OF.get(one, "") for one in made)))
            # (what is made of something without a name here, such as food, teaches nothing about kinds)
            sure = said or all(one in MADE_OF for one in made)
            metal = "m" if "m" in kinds else ""
            rest = kinds.replace("m", "") if sure else ""
            yield f"{name}/{word}", [metal, rest], word, folder / name, pixels


def jobs(pixels):
    for place in sorted((DATA / "ambientcg").glob("*.zip")):
        name = place.stem.removesuffix("_1K-JPG")
        with zipfile.ZipFile(place) as all_:
            inside = all_.namelist()
        files = {}
        for which, ending in {"color": "_Color.", "normal": "_NormalGL.", "rough": "_Roughness.", "height": "_Displacement.",
                              "open": "_AmbientOcclusion.", "metal": "_Metalness."}.items():
            found = [one for one in inside if ending in one]
            if found:
                files[which] = (place, found[0])
        if "color" in files:
            yield name, AMBIENT.get(re.sub(r"\d.*$", "", name), ""), None, files, pixels
    about = json.loads((DATA / "polyhaven/about.json").read_text(encoding="utf-8"))
    for name, what in sorted(about.items()):
        place = DATA / "polyhaven" / name
        said = set(what.get("categories", [])) | set(what.get("tags", []))
        kinds = next((kinds for word, kinds in HAVEN if word in what.get("categories", [])), "")
        if kinds == "mp":
            kinds = "p" if said & {"painted", "paint", "rust", "rusty", "rusted"} else "m"
        files = {which: place / file for which, file in {"color": "Diffuse.jpg", "normal": "nor_gl.jpg", "rough": "Rough.jpg",
                 "height": "Displacement.jpg", "open": "AO.jpg", "metal": "Metal.jpg"}.items() if (place / file).exists()}
        if "color" in files:
            yield "haven/" + name, kinds, what["dimensions"][0] / 1000, files, pixels


def main():
    pixels = int(sys.argv[1]) if len(sys.argv) > 1 and sys.argv[1].isdigit() else 512
    OUT.mkdir(exist_ok=True)
    todo = [(name, word, kinds, place, pixels) for name, kinds, word, place, pixels in things(pixels)]
    pictures = np.lib.format.open_memmap(OUT / "things.npy", "w+", np.uint8, (len(todo), pixels, pixels, 9))
    lines = []
    with concurrent.futures.ProcessPoolExecutor(6) as pool:
        for name, kinds, far, known, picture, error in pool.map(thing, todo, chunksize=4):
            if picture is None:
                print(f"left out: {name}: {error}")
                continue
            pictures[len(lines)] = picture
            lines.append({"name": name, "kinds": kinds, "deep": far, "known": bool(known)})
    (OUT / "things.json").write_text(json.dumps(lines, indent=0), encoding="utf-8", newline="\n")
    print(len(lines), "pictures of things")
    if "--things" in sys.argv:
        return
    todo = list(jobs(pixels))
    pictures = np.lib.format.open_memmap(OUT / "scans.npy", "w+", np.uint8, (len(todo), pixels, pixels, 9))
    lines = []
    with concurrent.futures.ProcessPoolExecutor(6) as pool:
        for name, kinds, wide, far, picture, error in pool.map(scan, todo, chunksize=8):
            if picture is None:
                print(f"left out: {name}: {error}")
                continue
            pictures[len(lines)] = picture
            lines.append({"name": name, "kinds": kinds, "wide": wide, "deep": far})
            if len(lines) % 500 == 0:
                print(len(lines), flush=True)
    (OUT / "scans.json").write_text(json.dumps(lines, indent=0), encoding="utf-8", newline="\n")
    print(len(lines), "scans")


if __name__ == "__main__":
    main()
