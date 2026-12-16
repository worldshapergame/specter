"""Picks textures at random from the lists that `matter` wrote, for labelling by eye, and draws them on numbered sheets.

python tools/matter/pick.py <datasets/game> <out folder>

A third each comes from what the maps show, from the rest of the game and from the rest of the add-ons. The sheets show
pictures and numbers only, no names. Every third picture is for tuning, the others are sealed: their labels are opened
for scores only. The seed is fixed, so the same files give the same pick."""

import json
import pathlib
import random
import re
import sys

from PIL import Image, ImageDraw

LIT = {"lightmappedgeneric", "vertexlitgeneric", "worldvertextransition", "worldtwotextureblend", "lightmappedreflective"}
# Tools of the map editor, menus and light effects: nothing that stands in a room
NOT_THINGS = {"editor", "tools", "vgui", "sprites", "particle", "particles", "effects", "debug", "engine", "hud", "trails", "skybox"}
CELL, ACROSS, DOWN = 190, 8, 6


def rows(folder):
    for line in open(folder / "materials.txt", encoding="utf-8", errors="replace"):
        if line.startswith("from="):
            row = {}
            for part in line.rstrip("\n").split("\t"):
                key, _, value = part.partition("=")
                row.setdefault(key, value)
            yield row


def on(row, key):
    try:
        return float(row.get(key, "0").strip('"[] ').split()[0]) != 0
    except (ValueError, IndexError):
        return False


def see_through(row):
    return on(row, "$translucent") or on(row, "$alphatest")


def textures(folder):
    """What is known of each base texture, by the number made from its content."""
    found = {}
    for row in rows(folder):
        if row.get("shader") not in LIT or "base" not in row or on(row, "$additive"):
            continue
        number, size, name = row["base"].split(":", 2)
        width, height = map(int, size.split("x"))
        if min(width, height) < 32 or name.split("/")[0] in NOT_THINGS:
            continue
        found.setdefault(number, []).append(row)
    return found


def kin(rows):
    """The names of the sets that a texture is one of, as wall_03b is one of the walls: those are often nearly the same."""
    names = (row["base"].split(":", 2)[2].lower() for row in rows)
    return {re.sub(r"(_?[a-d])?$", "", re.sub(r"\d+", "", name)).rstrip("_-") for name in names}


def picture(folder, number, through):
    image = Image.open(folder / "textures" / f"{number}.dds").convert("RGBA")
    if not through:
        image.putalpha(255)
    return image


def cell(image):
    scale = (CELL - 4) / max(image.size)
    size = [max(1, round(side * scale)) for side in image.size]
    image = image.resize(size, Image.LANCZOS if scale < 1 else Image.NEAREST)
    back = Image.new("RGBA", size)
    draw = ImageDraw.Draw(back)
    for y in range(0, size[1], 12):
        for x in range(0, size[0], 12):
            draw.rectangle((x, y, x + 11, y + 11), (90, 90, 90) if (x + y) // 12 % 2 else (160, 160, 160))
    return Image.alpha_composite(back, image).convert("RGB")


def sheet(images, first):
    out = Image.new("RGB", (ACROSS * CELL, DOWN * CELL), (20, 20, 20))
    draw = ImageDraw.Draw(out)
    for place, image in enumerate(images):
        x, y = place % ACROSS * CELL, place // ACROSS * CELL
        out.paste(cell(image), (x, y))
        draw.rectangle((x, y, x + 30, y + 14), (0, 0, 0))
        draw.text((x + 3, y + 2), str(first + place), (255, 255, 0))
    return out


def draw(folder, out, found, listed, name):
    each = ACROSS * DOWN
    for start in range(0, len(listed), each):
        part = [line["texture"] for line in listed[start : start + each]]
        images = [picture(folder, number, any(map(see_through, found[number]))) for number in part]
        sheet(images, listed[start]["place"]).save(out / f"{name}{start // each:02}.png")


def main():
    folder, out = map(pathlib.Path, sys.argv[1:3])
    out.mkdir(parents=True, exist_ok=True)
    found = textures(folder)
    groups = {"maps": [], "game": [], "addons": []}
    for number, used in sorted(found.items()):
        where = "maps" if any("maps" in row for row in used) else "game" if any(row["from"] == "game" for row in used) else "addons"
        groups[where].append(number)
    print({name: len(numbers) for name, numbers in groups.items()})
    if "--more" in sys.argv:
        # More of them for tuning, behind those there are: the sealed ones stay what they were
        listed = json.loads((out / "picked.json").read_text())
        # (nor is any of them nearly the same as one of those)
        shut = set().union(*(kin(found[line["texture"]]) for line in listed if line["sealed"]))
        old, dice = {line["texture"] for line in listed}, random.Random(len(listed))
        old |= {number for number, used in found.items() if kin(used) & shut}
        count = int(sys.argv[sys.argv.index("--more") + 1]) // len(groups)
        left = {name: [number for number in numbers if number not in old] for name, numbers in groups.items()}
        picked = [(number, name) for name, numbers in left.items() for number in dice.sample(numbers, count)]
        dice.shuffle(picked)
        more = [{"place": place, "texture": number, "from": name, "sealed": False} for place, (number, name) in enumerate(picked, len(listed))]
        (out / "picked.json").write_text(json.dumps(listed + more, indent=0))
        return draw(folder, out, found, more, f"more{len(listed)}_")
    dice = random.Random(16)
    picked = [(number, name) for name, numbers in groups.items() for number in dice.sample(numbers, 200)]
    dice.shuffle(picked)
    listed = [
        {"place": place, "texture": number, "from": name, "sealed": place % 3 != 0}
        for place, (number, name) in enumerate(picked)
    ]
    (out / "picked.json").write_text(json.dumps(listed, indent=0))
    draw(folder, out, found, listed, "sheet")


if __name__ == "__main__":
    main()
