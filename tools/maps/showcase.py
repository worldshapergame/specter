"""Makes specter_showcase, a small Garry's Mod map that shows what Specter does with light, glass, water and sound.

It writes the map's source (a VMF) and its few own textures, then compiles it with the game's own tools and packs the
textures into the map, so the one .bsp is all that is needed.

    python tools/maps/showcase.py                 # writes runs/maps/showcase/specter_showcase.vmf and the textures
    python tools/maps/showcase.py --compile       # also compiles runs/maps/showcase/specter_showcase.bsp
    python tools/maps/showcase.py --compile --install DIR   # and copies it into DIR/garrysmod/maps

What stands where (the sun is up 45 degrees in the south-south-west, its light going north-north-east):
- North, the glass garden on light stone before a white wall: a thick glass slab and a glass cube, each before a checker
  board that shows how they bend what is behind them; a prism that throws its parted light onto the wall; a cut glass
  gem; red, green and blue panes that colour the light that falls through them; a mirror that throws the sun back onto
  the floor; glass bottles on a counter; and glass domes and tubes you can pick up and carry into the sun.
- East, a pool: shallow at the south end (light that the waves bend lands on its floor) and deep at the north end
  (dive in to see the water from below). Steps lead in at the south-east corner.
- West, a room with a red and a green wall and two white blocks, open to the sun: light that bounces takes colour.
- South, behind the start, a long concrete hall with slots of sky in its roof: walk in and shoot to hear its echo.
- North of the garden, Newton's dark room: a beam of sun through a hole in the roof, parted by a prism into a band.
- Before the garden, a bench of Specter glass (tools/gmod/specter_glass): prisms of glass that bend ever more, balls, a
  lens, cubes, to pick up and change.
- West, a burning glass: a lens 96 across, facing the sun, bringing it to a point on a stone plate; and a glass ball.
  East of it, the same of Specter glass, smooth and held still (the physics gun frees it).
- Beside the way in, six buttons that say what they do: midnight, noon, morning and evening (Specter glass's day and
  night), and a day in 1 real minute or in 1 hour.
- North-east, a pitch dark room, in by a black passage that turns three times: glass on a table, for the flashlight.
- North-east, an aquarium in the sun: water in a glass tank, stones on its floor.
- South-east, two mirrors facing each other with a glass gem between; and a room lit through a window of coloured glass.
- South-west, a dark room with two lamps: one over a glass ball, one shining through a prism onto the wall.

Every texture is made here from noise, with the brightness real surfaces have. Nothing in it is for Specter alone:
the stock game shows the same map.
"""

import argparse
import math
import shutil
import struct
import subprocess
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "runs/maps/showcase"
NAME = "specter_showcase"
GAME = ROOT / "testbed/GarrysMod"
OWN = "specter_showcase"

# The sun: up from the horizon and the way its light goes (degrees, the engine's yaw)
SUN_UP = 45
SUN_YAW = 60

# The buttons for the time of day, on the pillar by the way in, facing west at x 116: name, the words on it, its colour,
# the words' colour, what it tells the specter_daytime entity, and where its lower east corner is (y, z)
BUTTONS = [
    ("midnight", ("MIDNIGHT", "0:00"), [0.04, 0.06, 0.22], 0.85, "SetTime,midnight", (-818, 76)),
    ("noon", ("NOON", "12:00"), [0.86, 0.80, 0.52], 0.02, "SetTime,noon", (-884, 76)),
    ("morning", ("MORNING", "8:00"), [0.80, 0.42, 0.14], 0.02, "SetTime,morning", (-818, 48)),
    ("evening", ("EVENING", "17:00"), [0.50, 0.10, 0.20], 0.85, "SetTime,evening", (-884, 48)),
    ("minute", ("1 DAY =", "1 MINUTE"), [0.12, 0.30, 0.18], 0.85, "SetMinutes,1", (-818, 20)),
    ("hour", ("1 DAY =", "1 HOUR"), [0.62, 0.64, 0.66], 0.02, "SetMinutes,60", (-884, 20)),
]
BUTTON_W, BUTTON_H = 62, 24


def worded(lines, size):
    """The words of a button, white on black, as many texels as its face (4 a unit), mirrored left to right: a face
    looking west has its texture's u going to the right of one who looks at it."""
    from PIL import Image, ImageDraw, ImageFont
    w, h = size
    image = Image.new("L", (w, h), 0)
    draw = ImageDraw.Draw(image)
    font = ImageFont.truetype("C:/Windows/Fonts/arialbd.ttf", 36)
    for i, line in enumerate(lines):
        left, top, right, bottom = draw.textbbox((0, 0), line, font=font)
        draw.text(((w - (right - left)) / 2 - left, h * (0.27 + 0.48 * i) - (bottom + top) / 2), line, font=font, fill=255)
    return np.asarray(image, dtype=float)[:, ::-1] / 255


# ---------------------------------------------------------------------------------------------------------------------
# Textures


def noise(size, rough, seed):
    """Noise that tiles, with zero mean and unit spread; larger `rough` leaves fewer fine grains."""
    rng = np.random.default_rng(seed)
    white = np.fft.fft2(rng.standard_normal((size, size)))
    f = np.fft.fftfreq(size)
    k = np.sqrt(f[:, None] ** 2 + f[None, :] ** 2)
    k[0, 0] = 1.0
    field = np.real(np.fft.ifft2(white * k ** (-rough / 2)))
    field -= field.mean()
    return field / field.std()


def to_srgb(linear):
    linear = np.clip(linear, 0.0, 1.0)
    return np.where(linear <= 0.0031308, linear * 12.92, 1.055 * linear ** (1 / 2.4) - 0.055)


def half(image):
    h, w = image.shape[:2]
    if h == 1 and w == 1:
        return image
    h2, w2 = max(h // 2, 1), max(w // 2, 1)
    image = image[: h2 * 2 if h > 1 else 1, : w2 * 2 if w > 1 else 1]
    return image.reshape(h2, -1, w2, image.shape[1] // w2, *image.shape[2:]).mean(axis=(1, 3))


def blocks(image):
    """4x4 blocks, row by row: (count, 16, channels)."""
    h, w = image.shape[:2]
    ph, pw = (-h) % 4, (-w) % 4
    if ph or pw:
        image = np.pad(image, ((0, ph), (0, pw), (0, 0)), mode="edge")
    h, w, c = image.shape
    return image.reshape(h // 4, 4, w // 4, 4, c).transpose(0, 2, 1, 3, 4).reshape(-1, 16, c)


def color_blocks(px):
    """DXT1 colour blocks for (count, 16, 3) values from 0 to 255."""
    lo, hi = px.min(axis=1), px.max(axis=1)

    def packed(v):
        r = np.round(v[:, 0] * 31 / 255).astype(np.uint32)
        g = np.round(v[:, 1] * 63 / 255).astype(np.uint32)
        b = np.round(v[:, 2] * 31 / 255).astype(np.uint32)
        return (r << 11) | (g << 5) | b

    def unpacked(c):
        return np.stack([(c >> 11) * 255 / 31, ((c >> 5) & 63) * 255 / 63, (c & 31) * 255 / 31], axis=-1)

    c0, c1 = packed(hi), packed(lo)
    p0, p1 = unpacked(c0), unpacked(c1)
    palette = np.stack([p0, p1, (2 * p0 + p1) / 3, (p0 + 2 * p1) / 3], axis=1)
    index = ((px[:, :, None, :] - palette[:, None, :, :]) ** 2).sum(-1).argmin(-1).astype(np.uint32)
    index[c0 == c1] = 0
    bits = (index << (2 * np.arange(16, dtype=np.uint32))).sum(axis=1, dtype=np.uint64).astype(np.uint32)
    out = np.zeros(len(px), dtype=[("c0", "<u2"), ("c1", "<u2"), ("bits", "<u4")])
    out["c0"], out["c1"], out["bits"] = c0, c1, bits
    return out


def alpha_blocks(a):
    """DXT5 alpha blocks for (count, 16) values from 0 to 255."""
    a0 = a.max(axis=1).round().astype(np.int64)
    a1 = a.min(axis=1).round().astype(np.int64)
    palette = np.empty((len(a), 8))
    palette[:, 0], palette[:, 1] = a0, a1
    for i in range(1, 7):
        palette[:, i + 1] = ((7 - i) * a0 + i * a1) / 7
    index = np.abs(a[:, :, None] - palette[:, None, :]).argmin(-1).astype(np.uint64)
    index[a0 == a1] = 0
    bits = (index << (3 * np.arange(16, dtype=np.uint64))).sum(axis=1, dtype=np.uint64)
    out = np.zeros((len(a), 8), dtype=np.uint8)
    out[:, 0], out[:, 1] = a0, a1
    for i in range(6):
        out[:, 2 + i] = (bits >> np.uint64(8 * i)) & np.uint64(255)
    return out


def write_vtf(path, linear, alpha=None):
    """A VTF 7.2 with all its levels: DXT1, or DXT5 when it has alpha. `linear` is (n, n, 3) from 0 to 1."""
    levels, image, a = [], linear, alpha
    while True:
        levels.append((image, a))
        if image.shape[0] == 1 and image.shape[1] == 1:
            break
        image = half(image)
        a = None if a is None else half(a[:, :, None])[:, :, 0]
    data = b""
    for image, a in reversed(levels):
        px = blocks(to_srgb(image) * 255)
        color = color_blocks(px).tobytes()
        if alpha is None:
            data += color
        else:
            al = alpha_blocks(blocks(a[:, :, None] * 255)[:, :, 0])
            data += np.concatenate([al, np.frombuffer(color, np.uint8).reshape(-1, 8)], axis=1).tobytes()
    h, w = linear.shape[:2]
    reflectivity = [float(v) for v in linear.reshape(-1, 3).mean(axis=0)]
    fmt, flags = (13, 0) if alpha is None else (15, 0x2000)
    head = struct.pack(
        "<4sIIIHHIHH4s3f4sfIBIBBH",
        b"VTF\0", 7, 2, 80, w, h, flags, 1, 0, b"\0" * 4, *reflectivity, b"\0" * 4, 1.0, fmt, len(levels),
        0xFFFFFFFF, 0, 0, 1,
    )
    path.write_bytes(head.ljust(80, b"\0") + data)


def textures():
    """Name: (linear colour, alpha or None). Brightness as measured for such surfaces."""
    n = 512
    out = {}
    fine, coarse = noise(n, 1.2, 1), noise(n, 3.0, 2)
    tint = np.array([1.0, 0.975, 0.94])
    out["concrete"] = (np.clip(0.36 * (1 + 0.07 * fine + 0.10 * coarse), 0, 1)[:, :, None] * tint, None)

    # Light limestone slabs, 128 texels (32 units) each, with thin joints
    y, x = np.mgrid[0:n, 0:n]
    joint = ((x % 128) < 2) | ((y % 128) < 2)
    slab = noise(n, 2.2, 3)
    stone = 0.58 * (1 + 0.05 * noise(n, 1.0, 4) + 0.04 * slab)
    stone = np.where(joint, 0.30, stone)
    out["stone"] = (np.clip(stone, 0, 1)[:, :, None] * np.array([1.0, 0.97, 0.91]), None)

    plaster = 0.80 * (1 + 0.025 * noise(n, 1.5, 5) + 0.02 * noise(n, 3.0, 6))
    out["plaster"] = (np.clip(plaster, 0, 1)[:, :, None] * np.array([1.0, 0.99, 0.97]), None)

    m = 256
    paint = 1 + 0.02 * noise(m, 1.5, 7)
    # The red and green of the Cornell box, as measured
    out["red"] = (paint[:, :, None] * np.array([0.63, 0.065, 0.05]), None)
    out["green"] = (paint[:, :, None] * np.array([0.14, 0.45, 0.091]), None)

    # Pool tiles: 32 texels each (16 units, a hand and a half), light blue, with grey grout
    y, x = np.mgrid[0:m, 0:m]
    grout = ((x % 32) < 2) | ((y % 32) < 2)
    tile = np.array([0.52, 0.66, 0.72]) * (1 + 0.03 * noise(m, 1.0, 8))[:, :, None]
    out["pooltile"] = (np.where(grout[:, :, None], np.array([0.32, 0.32, 0.30]), tile), None)

    # A checker board of 64 texels (16 units) a square, white and dark grey
    check = ((x // 64) + (y // 64)) % 2 == 0
    out["checker"] = (np.where(check[:, :, None], np.array([0.78, 0.78, 0.76]), np.array([0.06, 0.06, 0.06])), None)

    # Black paint, as dark as paint gets
    out["black"] = (paint[:, :, None] * np.array([0.025, 0.025, 0.025]), None)

    # The buttons for the time of day, each with its words where its face lies on the texture (u = 4 y, v = -4 z)
    for name, lines, color, ink, _, (y0, z0) in BUTTONS:
        words = worded(lines, (4 * BUTTON_W, 4 * BUTTON_H))
        k = paint.shape[0]
        at = np.zeros((k, k))
        rows = (np.arange(words.shape[0]) - 4 * (z0 + BUTTON_H)) % k
        cols = (np.arange(words.shape[1]) + 4 * y0) % k
        at[np.ix_(rows, cols)] = words
        base = paint[:, :, None] * np.array(color)
        out["button_" + name] = (base + at[:, :, None] * (ink - base), None)

    # A silvered mirror: what is not mirrored is dark
    out["mirror"] = (np.full((64, 64, 3), 0.03), None)

    # Glass: clear and tinted. The colour is what it lets through; alpha is how much the stock game covers with it
    g = 64
    glass = {
        "glass": ([0.93, 0.97, 0.96], 0.12),
        "glass_red": ([0.85, 0.10, 0.08], 0.40),
        "glass_green": ([0.12, 0.70, 0.18], 0.40),
        "glass_blue": ([0.10, 0.28, 0.85], 0.40),
        "glass_amber": ([0.90, 0.55, 0.12], 0.40),
    }
    for name, (color, alpha) in glass.items():
        out[name] = (np.full((g, g, 3), color), np.full((g, g), alpha))
    return out


def materials():
    """Name: VMT text."""
    brush = lambda tex, prop: f'"LightmappedGeneric"\n{{\n\t"$basetexture" "{OWN}/{tex}"\n\t"$surfaceprop" "{prop}"\n}}\n'
    glass = lambda tex: (
        f'"LightmappedGeneric"\n{{\n\t"$basetexture" "{OWN}/{tex}"\n\t"$surfaceprop" "glass"\n'
        f'\t"$translucent" "1"\n\t"$envmap" "env_cubemap"\n\t"$envmaptint" "[.25 .25 .25]"\n}}\n'
    )
    out = {
        "concrete": brush("concrete", "concrete"),
        "stone": brush("stone", "concrete"),
        "plaster": brush("plaster", "plaster"),
        "red": brush("red", "plaster"),
        "green": brush("green", "plaster"),
        "pooltile": brush("pooltile", "tile"),
        "checker": brush("checker", "plaster"),
        **{f"button_{name}": brush(f"button_{name}", "metal")
           for name, *_ in BUTTONS},
        "black": brush("black", "plaster"),
        # (silvered glass as the game makes it, as HL2's reflective glass: a picture of what a mirrored camera sees,
        # nothing let through)
        "mirror": f'"LightmappedReflective"\n{{\n\t"%tooltexture" "{OWN}/mirror"\n\t"$normalmap" "dev/flat_normal"\n'
        f'\t"$reflecttexture" "_rt_WaterReflection"\n\t"$reflectamount" "0"\n\t"$reflecttint" "[.92 .92 .92]"\n'
        f'\t"$refracttexture" "_rt_WaterRefraction"\n\t"$refractamount" "0"\n\t"$refracttint" "[0 0 0]"\n'
        f'\t"$fresnelpower" "0"\n\t"$minreflectivity" "1"\n\t"$maxreflectivity" "1"\n'
        f'\t"$surfaceprop" "glass"\n\t"$bumpframe" "0"\n}}\n',
        "glass": glass("glass"),
        "glass_red": glass("glass_red"),
        "glass_green": glass("glass_green"),
        "glass_blue": glass("glass_blue"),
        "glass_amber": glass("glass_amber"),
    }
    # Clear pool water; the fog is what the water lets through over its depth
    water = f"""\t"%tooltexture" "dev/water_normal"
\t"%compilewater" 1
\t"$forceexpensive" 1
\t"$refracttexture" "_rt_WaterRefraction"
\t"$refractamount" "0.6"
\t"$reflectamount" "0.8"
\t"$scale" "[1 1]"
\t"$bumpmap" "dev/water_dudv"
\t"$normalmap" "dev/water_normal"
\t"$surfaceprop" "water"
\t"$bumpframe" "0"
\t"$fogenable" 1
\t"$fogcolor" "{{40 92 104}}"
\t"$fogstart" 0
\t"$fogend" 1800
\t"Proxies"
\t{{
\t\t"AnimatedTexture"
\t\t{{
\t\t\t"animatedtexturevar" "$normalmap"
\t\t\t"animatedtextureframenumvar" "$bumpframe"
\t\t\t"animatedtextureframerate" 30.00
\t\t}}
\t\t"TextureScroll"
\t\t{{
\t\t\t"texturescrollvar" "$bumptransform"
\t\t\t"texturescrollrate" .05
\t\t\t"texturescrollangle" 45.00
\t\t}}
\t\t"WaterLOD"
\t\t{{
\t\t\t"dummy" 0
\t\t}}
\t}}
"""
    out["water"] = (
        '"Water"\n{\n\t"Water_DX60"\n\t{\n\t\t"$fallbackmaterial" "nature/water_dx70"\n\t}\n'
        f'\t"$abovewater" 1\n\t"$envmap" "env_cubemap"\n\t"$reflecttexture" "_rt_WaterReflection"\n'
        f'\t"$reflectentities" 1\n\t"$bottommaterial" "{OWN}/water_beneath"\n{water}}}\n'
    )
    out["water_beneath"] = (
        '"Water"\n{\n\t"Water_DX60"\n\t{\n\t\t"$fallbackmaterial" "nature/water_dx70_beneath"\n\t}\n'
        f'\t"$abovewater" 0\n{water}}}\n'
    )
    return out


# ---------------------------------------------------------------------------------------------------------------------
# The map


class Vmf:
    def __init__(self):
        self.next = 1
        self.world = []
        self.entities = []

    def id(self):
        self.next += 1
        return self.next

    def solid(self, faces, material):
        """A convex solid from its faces (each a list of corners); `material` is one name or a function of the face's
        outward normal."""
        corners = np.array([p for face in faces for p in face], dtype=float)
        middle = corners.mean(axis=0)
        sides = []
        for face in faces:
            a, b, c = (np.array(p, dtype=float) for p in face[:3])
            normal = np.cross(a - b, c - b)
            if np.dot(normal, a - middle) < 0:
                a, c = c, a
                normal = -normal
            normal /= np.linalg.norm(normal)
            name = material(normal) if callable(material) else material
            ax = int(np.argmax(np.abs(normal)))
            u, v = {2: ("1 0 0", "0 -1 0"), 0: ("0 1 0", "0 0 -1"), 1: ("1 0 0", "0 0 -1")}[ax]
            scale = 0.5 if name.endswith("pooltile") else 0.25
            light = 8 if name.startswith(OWN) and not name.endswith(("concrete", "pooltile")) else 16
            point = lambda p: "(" + " ".join(f"{x:g}" for x in np.round(p, 3)) + ")"
            sides.append(
                f'\tside\n\t{{\n\t\t"id" "{self.id()}"\n\t\t"plane" "{point(a)} {point(b)} {point(c)}"\n'
                f'\t\t"material" "{name.upper()}"\n\t\t"uaxis" "[{u} 0] {scale}"\n\t\t"vaxis" "[{v} 0] {scale}"\n'
                f'\t\t"rotation" "0"\n\t\t"lightmapscale" "{light}"\n\t\t"smoothing_groups" "0"\n\t}}\n'
            )
        return f'solid\n{{\n\t"id" "{self.id()}"\n' + "".join(sides) + "}\n"

    def entity(self, keys, solids=(), outputs=()):
        """`outputs`: (output, "target,input,value,delay,times") each."""
        body = "".join(f'\t"{k}" "{v}"\n' for k, v in keys.items())
        if outputs:
            body += "\tconnections\n\t{\n" + "".join(f'\t\t"{k}" "{v}"\n' for k, v in outputs) + "\t}\n"
        inner = "".join("\t" + s.replace("\n", "\n\t").rstrip("\t") for s in solids)
        self.entities.append(f'entity\n{{\n\t"id" "{self.id()}"\n{body}{inner}}}\n')

    def text(self, world_keys):
        keys = "".join(f'\t"{k}" "{v}"\n' for k, v in world_keys.items())
        world = "".join("\t" + s.replace("\n", "\n\t").rstrip("\t") for s in self.world)
        return (
            'versioninfo\n{\n\t"editorversion" "400"\n\t"editorbuild" "8000"\n\t"mapversion" "1"\n'
            '\t"formatversion" "100"\n\t"prefab" "0"\n}\n'
            f'world\n{{\n\t"id" "1"\n{keys}{world}}}\n' + "".join(self.entities)
        )


def box(x0, y0, z0, x1, y1, z1):
    return [
        [(x0, y1, z1), (x1, y1, z1), (x1, y0, z1), (x0, y0, z1)],  # top
        [(x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0)],  # bottom
        [(x0, y0, z0), (x0, y1, z0), (x0, y1, z1), (x0, y0, z1)],  # west
        [(x1, y0, z0), (x1, y0, z1), (x1, y1, z1), (x1, y1, z0)],  # east
        [(x0, y0, z0), (x0, y0, z1), (x1, y0, z1), (x1, y0, z0)],  # south
        [(x0, y1, z0), (x1, y1, z0), (x1, y1, z1), (x0, y1, z1)],  # north
    ]


def prism(x0, x1, corners):
    """A prism along x whose cut is the triangle `corners` (y, z)."""
    (ay, az), (by, bz), (cy, cz) = corners
    a0, b0, c0 = (x0, ay, az), (x0, by, bz), (x0, cy, cz)
    a1, b1, c1 = (x1, ay, az), (x1, by, bz), (x1, cy, cz)
    return [[a0, b0, c0], [a1, c1, b1], [a0, a1, b1, b0], [b0, b1, c1, c0], [c0, c1, a1, a0]]


def octahedron(cx, cy, cz, across, high):
    top, bottom = (cx, cy, cz + high), (cx, cy, cz - high)
    ring = [(cx + across, cy, cz), (cx, cy + across, cz), (cx - across, cy, cz), (cx, cy - across, cz)]
    faces = []
    for i in range(4):
        a, b = ring[i], ring[(i + 1) % 4]
        faces += [[top, a, b], [bottom, b, a]]
    return faces


def upright_prism(cx, cy, side, z0, z1, apex_yaw):
    """A prism standing on end: its cut an even triangle about (cx, cy), one corner towards `apex_yaw` (degrees)."""
    r = side / math.sqrt(3)
    corners = [(cx + r * math.cos(math.radians(apex_yaw + 120 * i)), cy + r * math.sin(math.radians(apex_yaw + 120 * i)))
               for i in range(3)]
    low, high = [(x, y, z0) for x, y in corners], [(x, y, z1) for x, y in corners]
    return [low, high] + [[low[i], low[(i + 1) % 3], high[(i + 1) % 3], high[i]] for i in range(3)]


def ball(cx, cy, cz, r):
    """A ball of 80 flat faces (an icosahedron, each face cut in four, on the sphere)."""
    t = (1 + math.sqrt(5)) / 2
    points = [np.array(p, dtype=float) for p in [(-1, t, 0), (1, t, 0), (-1, -t, 0), (1, -t, 0), (0, -1, t), (0, 1, t),
                                                 (0, -1, -t), (0, 1, -t), (t, 0, -1), (t, 0, 1), (-t, 0, -1), (-t, 0, 1)]]
    points = [p / np.linalg.norm(p) for p in points]
    tris = [(0, 11, 5), (0, 5, 1), (0, 1, 7), (0, 7, 10), (0, 10, 11), (1, 5, 9), (5, 11, 4), (11, 10, 2), (10, 7, 6),
            (7, 1, 8), (3, 9, 4), (3, 4, 2), (3, 2, 6), (3, 6, 8), (3, 8, 9), (4, 9, 5), (2, 4, 11), (6, 2, 10),
            (8, 6, 7), (9, 8, 1)]
    faces = []
    middle = lambda a, b: (a + b) / np.linalg.norm(a + b)
    for i, j, k in tris:
        a, b, c = points[i], points[j], points[k]
        ab, bc, ca = middle(a, b), middle(b, c), middle(c, a)
        for f in [(a, ab, ca), (b, bc, ab), (c, ca, bc), (ab, bc, ca)]:
            faces.append([tuple(np.round(np.array([cx, cy, cz]) + r * p, 3)) for p in f])
    return faces


def lens(centre, axis, radius, focal, n=1.5, rim=2.0):
    """A lens of two equal spherical faces, each made of flat facets that touch its sphere: about `centre`, looking
    along `axis`, `radius` across, bringing light to a point `focal` away (thin, of index `n`)."""
    c, u = np.array(centre, dtype=float), np.array(axis, dtype=float) / np.linalg.norm(axis)
    e1 = np.cross(u, [0.0, 0.0, 1.0])
    e1 /= np.linalg.norm(e1)
    e2 = np.cross(u, e1)
    R = 2 * (n - 1) * focal
    sag = R - math.sqrt(R * R - radius * radius)
    widest = math.asin(radius / R)
    faces = []

    def plane(point, normal):
        t1 = np.cross(normal, e1 if abs(np.dot(normal, e1)) < 0.9 else e2)
        t1 /= np.linalg.norm(t1)
        t2 = np.cross(normal, t1)
        faces.append([tuple(np.round(p, 3)) for p in (point, point + 8 * t1, point + 8 * t2)])

    for side in (-1, 1):
        sphere = c - side * (R - sag - rim / 2) * u
        for share, count in [(0, 1), (0.33, 8), (0.66, 14), (0.95, 20)]:
            theta = widest * share
            for k in range(count):
                phi = 2 * math.pi * (k + 0.5 * (share > 0.5)) / count
                w = side * math.cos(theta) * u + math.sin(theta) * (math.cos(phi) * e1 + math.sin(phi) * e2)
                plane(sphere + R * w, w)
    for k in range(16):
        phi = 2 * math.pi * k / 16
        w = math.cos(phi) * e1 + math.sin(phi) * e2
        plane(c + radius * w, w)
    return faces, e1


def faced(**by_side):
    """A material for each way a face looks: up, down, west, east, south, north; `other` for the rest."""
    other = by_side.get("other", "tools/toolsnodraw")

    def pick(n):
        ax = int(np.argmax(np.abs(n)))
        side = [("west", "east"), ("south", "north"), ("down", "up")][ax][int(n[ax] > 0)]
        return by_side.get(side, other)

    return pick


def own(name):
    return f"{OWN}/{name}"


def build():
    m = Vmf()
    W = m.world.append
    sky, nodraw = "tools/toolsskybox", "tools/toolsnodraw"

    # The sky around all, and the ground beneath, with the pool cut out of it
    E, TOP, LOW = 1536, 1024, -256
    for b in [
        (-E - 16, -E - 16, LOW - 16, -E, E + 16, TOP + 16),
        (E, -E - 16, LOW - 16, E + 16, E + 16, TOP + 16),
        (-E, -E - 16, LOW - 16, E, -E, TOP + 16),
        (-E, E, LOW - 16, E, E + 16, TOP + 16),
        (-E, -E, TOP, E, E, TOP + 16),
    ]:
        W(m.solid(box(*b), sky))
    W(m.solid(box(-E, -E, LOW - 16, E, E, LOW), nodraw))
    ground = faced(up=own("concrete"), down=nodraw, other=own("pooltile"))
    PX0, PX1, PY0, PYS, PY1 = 768, 1280, -256, 256, 640
    for b in [
        (-E, -E, LOW, PX0, E, 0),
        (PX1, -E, LOW, E, E, 0),
        (PX0, -E, LOW, PX1, PY0, 0),
        (PX0, PY1, LOW, PX1, E, 0),
    ]:
        W(m.solid(box(*b), ground))

    # The pool: shallow to the south (32 units of water), deep to the north (160), steps in at the south-east
    tiles = faced(down=nodraw, other=own("pooltile"))
    W(m.solid(box(PX0, PY0, LOW, PX1, PYS, -40), tiles))
    W(m.solid(box(PX0, PYS, LOW, PX1, PY1, -168), tiles))
    for y1, z1 in [(-160, -28), (-192, -16), (-224, -4)]:
        W(m.solid(box(PX1 - 128, PY0, -40, PX1, y1, z1), tiles))
    water = faced(up=own("water"), other=nodraw)
    W(m.solid(box(PX0, PY0, -40, PX1, PYS, -8), water))
    W(m.solid(box(PX0, PYS, -168, PX1, PY1, -8), water))

    # The glass garden: light stone, a white wall behind
    plaster, stone = own("plaster"), own("stone")
    W(m.solid(box(-640, 0, 0, 640, 672, 4), faced(up=stone, down=nodraw, other=plaster)))
    W(m.solid(box(-640, 672, 0, 640, 704, 288), plaster))

    # (as part of the world, still: so the whole of each piece is in the map as the engine reads it, not only the faces
    # the game draws from where the eye is. Each stands clear of what holds it, for a face that touches another brush
    # is cut away)
    def glass(faces, name="glass"):
        m.entity({"classname": "func_detail"}, [m.solid(faces, own(name))])

    checker = faced(south=own("checker"), other=plaster)
    # A thick slab of glass before a checker board
    glass(box(-520, 200, 5, -392, 216, 116))
    W(m.solid(box(-560, 340, 4, -352, 348, 196), checker))
    # A glass cube on a white stand before a checker board
    W(m.solid(box(-260, 196, 4, -180, 276, 35), plaster))
    glass(box(-256, 200, 36, -184, 272, 108))
    W(m.solid(box(-300, 380, 4, -140, 388, 164), checker))
    # A prism, edge down, turned so that the sun goes through it the least bent way; its light lands on the wall
    tilt = math.radians(30.5)
    along, apexward = (math.cos(tilt), -math.sin(tilt)), (-math.sin(tilt), -math.cos(tilt))
    side, cy, cz = 64, 252, 150
    a = (cy - along[0] * side / 2, cz - along[1] * side / 2)
    b = (cy + along[0] * side / 2, cz + along[1] * side / 2)
    apex = (cy + apexward[0] * side * math.sqrt(3) / 2, cz + apexward[1] * side * math.sqrt(3) / 2)
    glass(prism(0, 128, [a, b, apex]))
    W(m.solid(box(56, apex[0] - 8, 4, 72, apex[0] + 8, math.floor(apex[1]) - 1), plaster))
    # A cut glass gem on a stand
    W(m.solid(box(260, 220, 4, 340, 300, 35), plaster))
    glass(octahedron(300, 260, 84, 40, 48))
    # Red, green and blue panes
    for i, name in enumerate(["glass_red", "glass_green", "glass_blue"]):
        x0 = -400 + 80 * i
        glass(box(x0, 80, 5, x0 + 64, 88, 100), name)
    # A mirror facing the sun, in a plaster frame: it throws the sun back onto the floor before it
    W(m.solid(box(412, 472, 4, 588, 480, 172), plaster))
    keys = {"classname": "func_reflective_glass", "rendermode": "0", "renderamt": "255", "rendercolor": "255 255 255",
            "disableshadows": "0", "StartDisabled": "0", "Solidity": "2", "solidbsp": "0"}
    m.entity(keys, [m.solid(box(420, 470, 4, 580, 472, 164), faced(south=own("mirror"), other=nodraw))])
    # A counter for the bottles
    W(m.solid(box(420, 60, 4, 580, 140, 40), plaster))

    # The room with coloured walls, open to the south
    RX0, RX1, RY0, RY1, RH = -1280, -896, -128, 256, 256
    W(m.solid(box(RX0 + 16, RY0, 0, RX1 - 16, RY1 - 16, 4), faced(up=plaster, down=nodraw, other=plaster)))
    W(m.solid(box(RX0, RY0, 0, RX0 + 16, RY1, RH), faced(east=own("red"), other=plaster)))
    W(m.solid(box(RX1 - 16, RY0, 0, RX1, RY1, RH), faced(west=own("green"), other=plaster)))
    W(m.solid(box(RX0 + 16, RY1 - 16, 0, RX1 - 16, RY1, RH), plaster))
    W(m.solid(box(RX0, RY0, RH, RX1, RY1, RH + 16), plaster))
    W(m.solid(box(-1200, 120, 4, -1112, 208, 180), plaster))
    W(m.solid(box(-1040, 20, 4, -952, 108, 92), plaster))

    # The echo hall, with slots of sky in its roof
    concrete = own("concrete")
    HX0, HX1, HY0, HY1, HH = -1024, 512, -1400, -1208, 192
    W(m.solid(box(HX0, HY0 - 16, 0, HX1, HY0, HH), concrete))
    W(m.solid(box(HX0, HY1, 0, HX1, HY1 + 16, HH), concrete))
    x = HX0
    while x < HX1:
        W(m.solid(box(x, HY0 - 16, HH, min(x + 224, HX1), HY1 + 16, HH + 16), concrete))
        x += 256

    # Newton's room, north of the garden: dark but for a small hole in its roof. The sun's beam comes in, a prism bends it
    # up near level, and over the room's length its colours part into a band on the far wall. In by a door in the
    # shaded east wall, round a wall that keeps the sky's light out.
    NX0, NX1, NY0, NY1, NH = -600, 200, 760, 1480, 288
    W(m.solid(box(NX0 - 16, NY0 - 16, 0, NX1 + 16, NY0, NH), plaster))
    W(m.solid(box(NX0 - 16, NY1, 0, NX1 + 16, NY1 + 16, NH), plaster))
    W(m.solid(box(NX0 - 16, NY0, 0, NX0, NY1, NH), plaster))
    W(m.solid(box(NX1, NY0, 0, NX1 + 16, 776, NH), plaster))
    W(m.solid(box(NX1, 840, 0, NX1 + 16, NY1, NH), plaster))
    W(m.solid(box(NX1, 776, 112, NX1 + 16, 840, NH), plaster))
    W(m.solid(box(136, NY0, 0, 152, 904, 160), plaster))
    # Where the beam comes to the prism: from the hole, down the sun's slant
    sun_s = (math.cos(math.radians(SUN_YAW)), math.sin(math.radians(SUN_YAW)))
    meet = (-500.0, 860.0, 200.0)
    back = NH - meet[2]
    hx, hy = round(meet[0] - sun_s[0] * back), round(meet[1] - sun_s[1] * back)
    # (the roof is thick, so the sun's slant would not get through so small a hole in it: the hole is in a thin plate
    # in a wider opening)
    roof = faced(down=plaster, other=plaster)

    def around_hole(half, z0, z1):
        for b in [
            (NX0 - 16, NY0 - 16, z0, NX1 + 16, hy - half, z1),
            (NX0 - 16, hy + half, z0, NX1 + 16, NY1 + 16, z1),
            (NX0 - 16, hy - half, z0, hx - half, hy + half, z1),
            (hx + half, hy - half, z0, NX1 + 16, hy + half, z1),
        ]:
            yield b

    for b in around_hole(32, NH, NH + 16):
        W(m.solid(box(*b), roof))
    hole = 8
    for b in [
        (hx - 32, hy - 32, NH, hx + 32, hy - hole, NH + 2),
        (hx - 32, hy + hole, NH, hx + 32, hy + 32, NH + 2),
        (hx - 32, hy - hole, NH, hx - hole, hy + hole, NH + 2),
        (hx + hole, hy - hole, NH, hx + 32, hy + hole, NH + 2),
    ]:
        W(m.solid(box(*b), roof))
    # The prism, its edge level and across the beam, apex down, turned so that the beam goes through it the least bent
    # way (parallel to its base inside), which bends it up by 37 degrees for glass of 1.5
    n, apex, side = 1.5, math.radians(60), 48
    bend = 2 * math.asin(n * math.sin(apex / 2)) - apex
    inside = -math.radians(SUN_UP) + bend / 2
    t = (math.cos(inside), math.sin(inside))
    up = (-t[1], t[0])
    # (in the plane of the beam: along the sun's way level, and up; the middle of the face it comes in by is `meet`)
    tall = side * math.sqrt(3) / 2
    base_mid = (0.0, 0.0)
    b1 = (base_mid[0] + t[0] * side / 2, base_mid[1] + t[1] * side / 2)
    b2 = (base_mid[0] - t[0] * side / 2, base_mid[1] - t[1] * side / 2)
    tip = (base_mid[0] - up[0] * tall, base_mid[1] - up[1] * tall)
    mid_in = ((b2[0] + tip[0]) / 2, (b2[1] + tip[1]) / 2)
    across = (-sun_s[1], sun_s[0])

    def at(p, w):
        s_, z_ = p[0] - mid_in[0], p[1] - mid_in[1]
        return (round(meet[0] + sun_s[0] * s_ + across[0] * w, 3), round(meet[1] + sun_s[1] * s_ + across[1] * w, 3),
                round(meet[2] + z_, 3))

    ends = [[at(p, w) for p in (b1, b2, tip)] for w in (-40, 40)]
    (a0, b0, c0), (a1, b1_, c1) = ends
    glass([[a0, b0, c0], [a1, c1, b1_], [a0, a1, b1_, b0], [b0, b1_, c1, c0], [c0, c1, a1, a0]])
    low = at(tip, 0)
    W(m.solid(box(low[0] - 4, low[1] - 4, 0, low[0] + 4, low[1] + 4, low[2] - 2), plaster))

    # The way the sun's light goes
    sun_way = (math.cos(math.radians(SUN_UP)) * sun_s[0], math.cos(math.radians(SUN_UP)) * sun_s[1],
               -math.sin(math.radians(SUN_UP)))

    # West, a burning glass: a lens 96 across, facing the sun, between two posts, that brings it to a point on a stone
    # plate; and a glass ball low on a stand, whose focus lies on the ground beside it
    focal = 180.0
    plate = 2
    lx, ly = -1100.0, 700.0
    lz = plate - focal * sun_way[2]
    faces, across_lens = lens((lx, ly, lz), sun_way, 48, focal)
    glass(faces)
    for s in (-1, 1):
        px, py = lx + s * 57 * across_lens[0], ly + s * 57 * across_lens[1]
        W(m.solid(box(round(px) - 4, round(py) - 4, 0, round(px) + 4, round(py) + 4, round(lz) + 6), plaster))
    fx, fy = round(lx + focal * sun_way[0]), round(ly + focal * sun_way[1])
    W(m.solid(box(fx - 48, fy - 48, 0, fx + 48, fy + 48, plate), faced(up=stone, other=plaster)))
    W(m.solid(box(-1308, 1042, 0, -1292, 1058, 7), plaster))
    glass(ball(-1300, 1050, 40, 32))

    # North-east, an aquarium in the sun: water in a glass tank on a white base, stones on its floor. Every pane
    # stands a unit clear of the next and of the water, so that each is whole
    W(m.solid(box(404, 984, 0, 628, 1112, 32), plaster))
    for b in [(420, 1000, 33, 422, 1096, 129), (610, 1000, 33, 612, 1096, 129), (423, 1000, 33, 609, 1002, 129),
              (423, 1094, 33, 609, 1096, 129), (423, 1003, 33, 609, 1093, 35)]:
        glass(box(*b))
    W(m.solid(box(423, 1003, 36, 609, 1093, 117), water))
    for b in [(450, 1020, 36, 490, 1060, 52), (530, 1040, 36, 556, 1070, 64), (575, 1015, 36, 600, 1035, 46)]:
        m.entity({"classname": "func_detail"}, [m.solid(box(*b), stone)])

    # South-east, two mirrors face each other: the sun, thrown back and forth between them, and a glass gem between
    def mirror(x0, x1, facing):
        keys = {"classname": "func_reflective_glass", "rendermode": "0", "renderamt": "255",
                "rendercolor": "255 255 255", "disableshadows": "0", "StartDisabled": "0", "Solidity": "2",
                "solidbsp": "0"}
        m.entity(keys, [m.solid(box(x0, -572, 8, x1, -428, 168), faced(**{facing: own("mirror")}, other=nodraw))])

    W(m.solid(box(784, -580, 0, 800, -420, 176), plaster))
    mirror(800, 802, "east")
    W(m.solid(box(1000, -580, 0, 1016, -420, 176), plaster))
    mirror(998, 1000, "west")
    W(m.solid(box(892, -508, 0, 908, -492, 40), plaster))
    glass(octahedron(900, -500, 72, 24, 30))

    # South-east, a room lit through a window of coloured glass in its sunny south wall; in by a door to the north
    CX0, CX1, CY0, CY1, CH = 800, 1250, -1300, -850, 224
    W(m.solid(box(CX0 + 16, CY0 + 16, 0, CX1 - 16, CY1 - 16, 2), faced(up=plaster, other=plaster)))
    W(m.solid(box(CX0, CY0, 0, CX0 + 16, CY1, CH), plaster))
    W(m.solid(box(CX1 - 16, CY0, 0, CX1, CY1, CH), plaster))
    W(m.solid(box(CX0 + 16, CY1 - 16, 0, 1000, CY1, CH), plaster))
    W(m.solid(box(1064, CY1 - 16, 0, CX1 - 16, CY1, CH), plaster))
    W(m.solid(box(1000, CY1 - 16, 112, 1064, CY1, CH), plaster))
    W(m.solid(box(CX0, CY0, CH, CX1, CY1, CH + 16), plaster))
    columns, rows = [880 + 80 * i for i in range(4)], [48, 128]
    for z0, z1 in [(0, 48), (112, 128), (192, CH)]:
        W(m.solid(box(CX0 + 16, CY0, z0, CX1 - 16, CY0 + 16, z1), plaster))
    for z0 in rows:
        edges = [CX0 + 16] + [x for c in columns for x in (c, c + 64)] + [CX1 - 16]
        for x0, x1 in zip(edges[::2], edges[1::2]):
            W(m.solid(box(x0, CY0, z0, x1, CY0 + 16, z0 + 64), plaster))
    panes = [["glass_red", "glass_amber", "glass_green", "glass_blue"], ["glass_blue", "glass", "glass_amber", "glass_red"]]
    for row, z0 in enumerate(rows[::-1]):
        for col, x0 in enumerate(columns):
            glass(box(x0 + 1, CY0 + 7, z0 + 1, x0 + 63, CY0 + 9, z0 + 63), panes[row][col])

    # South-west, a dark room lit by two lamps: one hangs over a glass ball, one shines through a prism standing on end
    # onto the east wall. In by a door in the north wall, behind a wall that keeps the sky out
    LX0, LX1, LY0, LY1, LH = -1450, -1100, -1000, -600, 192
    W(m.solid(box(LX0 + 16, LY0 + 16, 0, LX1 - 16, LY1 - 16, 2), faced(up=plaster, other=plaster)))
    W(m.solid(box(LX0, LY0, 0, LX0 + 16, LY1, LH), plaster))
    W(m.solid(box(LX1 - 16, LY0, 0, LX1, LY1, LH), plaster))
    W(m.solid(box(LX0 + 16, LY0, 0, LX1 - 16, LY0 + 16, LH), plaster))
    W(m.solid(box(LX0 + 16, LY1 - 16, 0, -1200, LY1, LH), plaster))
    W(m.solid(box(-1140, LY1 - 16, 0, LX1 - 16, LY1, LH), plaster))
    W(m.solid(box(-1200, LY1 - 16, 112, -1140, LY1, LH), plaster))
    W(m.solid(box(LX0, LY0, LH, LX1, LY1, LH + 16), plaster))
    W(m.solid(box(-1260, -560, 0, -1040, -544, 160), plaster))
    W(m.solid(box(-1340, -840, 2, -1260, -760, 40), plaster))
    glass(ball(-1300, -800, 61, 20))
    m.entity({"classname": "light", "origin": "-1300 -800 170", "_light": "255 214 170 260",
              "_lightHDR": "-1 -1 -1 1", "_lightscaleHDR": "1", "_quadratic_attn": "1"})
    glass(upright_prism(-1250, -690, 48, 3, 99, 90))
    m.entity({"classname": "light_spot", "origin": "-1420 -690 51", "angles": "0 0 0", "pitch": "0",
              "_light": "255 250 240 1400", "_lightHDR": "-1 -1 -1 1", "_lightscaleHDR": "1", "_inner_cone": "5",
              "_cone": "9", "_exponent": "1", "_quadratic_attn": "1"})

    # Before the garden, a bench of Specter glass (the add-on's shapes): prisms of glass that bend more and more,
    # balls, a lens, cubes; to pick up and change (hold C, right-click one, Edit Properties). They stand still where
    # they are (a lens on its edge would roll away) until the physics gun takes one
    W(m.solid(box(-460, -330, 0, 460, -290, 32), plaster))
    bench = [("prism", "crown"), ("prism", "flint"), ("prism", "denseflint"), ("prism", "diamond"), ("ball", "crown"),
             ("ball", "diamond"), ("lens", "crown"), ("cube", "sapphire"), ("rightprism", "crown"), ("rod", "acrylic"),
             ("cube", "blue"), ("cube", "amber")]
    shapes = ["prism", "rightprism", "slab", "cube", "ball", "lens", "rod"]
    kinds = ["crown", "flint", "denseflint", "acrylic", "quartz", "sapphire", "diamond", "ice", "blue", "amber", "ruby",
             "green"]
    rest = {"prism": 6, "rightprism": 6, "slab": 16, "cube": 8, "ball": 8, "lens": 16, "rod": 3}
    for i, (shape, kind) in enumerate(bench):
        m.entity({"classname": "specter_glass", "origin": f"{-418 + 76 * i} -310 {32 + rest[shape] + 2}",
                  "angles": f"0 {SUN_YAW if shape == 'lens' else SUN_YAW + 90} 0", "kind": str(kinds.index(kind) + 1),
                  "shape": str(shapes.index(shape) + 1), "frozen": "1"})

    # East of the burning glass, another of Specter glass: smooth, as no brush can be, held still where it stands (the
    # physics gun frees it). Crown glass, 96 across: its focus is 134.6 units from its middle, on a stone plate
    sun_s3 = (sun_s[0], sun_s[1], 0.0)
    gx, gy, g_focus = -800.0, 520.0, 134.6
    gz = plate - g_focus * sun_way[2]
    m.entity({"classname": "specter_glass", "origin": f"{gx:g} {gy:g} {gz:.1f}", "angles": f"{SUN_UP} {SUN_YAW} 0",
              "kind": "1", "shape": "6", "size": "3", "frozen": "1"})
    for s in (-1, 1):
        px, py = gx + s * 57 * -sun_s3[1], gy + s * 57 * sun_s3[0]
        W(m.solid(box(round(px) - 4, round(py) - 4, 0, round(px) + 4, round(py) + 4, round(gz) + 2), plaster))
    fx, fy = round(gx + g_focus * sun_way[0]), round(gy + g_focus * sun_way[1])
    W(m.solid(box(fx - 48, fy - 48, 0, fx + 48, fy + 48, plate), faced(up=stone, other=plaster)))

    # Beside the way in, the time of day: buttons that say what they do (Specter glass's day goes round; they tell its
    # specter_daytime the time, or the real minutes a day takes)
    m.entity({"classname": "specter_daytime", "targetname": "daytime", "origin": "128 -820 120"})
    W(m.solid(box(120, -884, 0, 136, -756, 104), plaster))
    keys = {"classname": "func_button", "spawnflags": "1025", "speed": "5", "wait": "1", "lip": "0",
            "movedir": "0 0 0", "sounds": "0", "rendercolor": "255 255 255", "renderamt": "255"}
    for name, _, _, _, said, (y0, z0) in BUTTONS:
        m.entity(dict(keys), [m.solid(box(116, y0, z0, 120, y0 + BUTTON_W, z0 + BUTTON_H), own("button_" + name))],
                 [("OnPressed", f"daytime,{said},0,-1")])

    # North-east, a pitch dark room: no lamp, no window, white inside; in by a passage painted black that turns three
    # times, so no light from outside gets in (what does is under a hundred-thousandth of it). Glass on a table in the
    # middle, to light with the flashlight
    black = own("black")
    DX0, DX1, DY0, DY1, DH = 816, 1232, 1024, 1392, 192
    W(m.solid(box(DX0 + 16, DY0 + 16, 0, DX1 - 16, DY1 - 16, 2), plaster))
    W(m.solid(box(DX0, DY0, 0, DX0 + 16, DY1, DH), plaster))
    W(m.solid(box(DX1 - 16, DY0, 0, DX1, DY1, DH), plaster))
    W(m.solid(box(DX0 + 16, DY1 - 16, 0, DX1 - 16, DY1, DH), plaster))
    W(m.solid(box(DX0, DY0, DH, DX1, DY1, DH + 16), plaster))
    # (its south wall, with the door at the west end of the passage)
    W(m.solid(box(DX0 + 16, DY0, 0, 1016, DY0 + 16, DH), faced(south=black, other=plaster)))
    W(m.solid(box(1080, DY0, 0, DX1 - 16, DY0 + 16, DH), faced(south=black, other=plaster)))
    W(m.solid(box(1016, DY0, 112, 1080, DY0 + 16, DH), faced(south=black, other=plaster)))
    # The passage: in at its south-west, east along the south, north at the east end, west along the north, to the door
    PY0, PH = 864, 128
    W(m.solid(box(1000, PY0 + 16, 0, DX1 - 16, DY0, 2), black))
    W(m.solid(box(1000, PY0, 0, 1016, DY0, PH), faced(east=black, other=plaster)))
    W(m.solid(box(DX1 - 16, PY0, 0, DX1, DY0, PH), faced(west=black, other=plaster)))
    W(m.solid(box(1080, PY0, 0, DX1 - 16, PY0 + 16, PH), faced(north=black, other=plaster)))
    W(m.solid(box(1016, 944, 0, 1152, 960, PH), black))
    W(m.solid(box(1000, PY0, PH, DX1, DY0, PH + 16), faced(down=black, other=plaster)))
    # The table, and on it a prism, a ball of diamond, a lens and a slab of dense flint
    W(m.solid(box(984, 1168, 2, 1064, 1248, 36), plaster))
    for (x, y, shape, kind, yaw) in [(1000, 1190, 1, 1, 0), (1026, 1226, 5, 7, 0), (1048, 1186, 6, 1, 90),
                                     (1010, 1232, 3, 3, 30)]:
        rest = {1: 6, 3: 16, 5: 8, 6: 16}[shape]
        m.entity({"classname": "specter_glass", "origin": f"{x} {y} {36 + rest + 2}", "angles": f"0 {yaw} 0",
                  "kind": str(kind), "shape": str(shape), "frozen": "1"})

    # Light: the sun and the sky, told the same way to every part of the engine
    m.entity({"classname": "light_environment", "origin": "0 0 640", "angles": f"0 {SUN_YAW} 0",
              "pitch": str(-SUN_UP), "_light": "255 246 232 420", "_ambient": "138 172 230 70",
              "_lightHDR": "-1 -1 -1 1", "_lightscaleHDR": "1", "_ambientHDR": "-1 -1 -1 1",
              "_AmbientScaleHDR": "1", "SunSpreadAngle": "0.5"})
    m.entity({"classname": "env_sun", "origin": "0 0 660", "angles": f"{-SUN_UP} {SUN_YAW} 0", "pitch": str(-SUN_UP),
              "use_angles": "1", "rendercolor": "255 242 220", "size": "16", "overlaysize": "-1",
              "material": "sprites/light_glow02_add_noz", "overlaymaterial": "sprites/light_glow02_add_noz",
              "HDRColorScale": "1.0"})
    m.entity({"classname": "shadow_control", "origin": "0 0 680", "angles": f"{SUN_UP} {SUN_YAW} 0",
              "color": "110 110 110", "distance": "120", "disableallshadows": "0"})
    for where in ["0 -700 64", "0 330 64", "1024 0 48", "1024 448 48", "-1088 64 128", "-256 -1304 96",
                  "500 400 80", "-200 1200 128", "1024 1300 96"]:
        m.entity({"classname": "env_cubemap", "origin": where, "cubemapsize": "0"})
    m.entity({"classname": "info_player_start", "origin": "0 -820 8", "angles": f"0 90 0"})

    # Things to pick up: glass domes and tubes, bottles on the counter
    props = [
        ("models/props_phx/construct/glass/glass_dome360.mdl", "-520 540 56"),
        ("models/props_phx/construct/glass/glass_dome180.mdl", "-380 560 56"),
        ("models/props_phx/construct/glass/glass_curve360x2.mdl", "-200 560 80"),
        ("models/props_phx/construct/glass/glass_curve180x1.mdl", "-40 560 56"),
        ("models/props_junk/glassbottle01a.mdl", "440 100 56"),
        ("models/props_junk/garbage_glassbottle001a.mdl", "470 86 56"),
        ("models/props_junk/garbage_glassbottle002a.mdl", "500 112 56"),
        ("models/props_junk/garbage_glassbottle003a.mdl", "530 92 56"),
        ("models/props_junk/glassjug01.mdl", "560 108 60"),
    ]
    for model, where in props:
        m.entity({"classname": "prop_physics", "model": model, "origin": where, "angles": "0 0 0",
                  "spawnflags": "0", "skin": "0", "fademindist": "-1", "fadescale": "1", "inertiaScale": "1.0",
                  "physdamagescale": "0.1", "minhealthdmg": "0"})

    return m.text({"mapversion": "1", "classname": "worldspawn", "skyname": "sky_day01_01",
                   "maxpropscreenwidth": "-1", "detailvbsp": "detail.vbsp", "detailmaterial": "detail/detailsprites"})


# ---------------------------------------------------------------------------------------------------------------------


def run(tool, *args):
    exe = GAME / "bin" / tool
    print(">", tool, *args, flush=True)
    low = [] if tool == "bspzip.exe" else ["-low"]
    done = subprocess.run([str(exe), *low, "-game", str(GAME / "garrysmod"), *args], cwd=str(GAME / "bin"))
    if done.returncode != 0:
        sys.exit(f"{tool} failed ({done.returncode})")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--compile", action="store_true", help="compile with the game's vbsp, vvis and vrad")
    parser.add_argument("--threads", type=int, default=2, help="threads for vvis and vrad (default 2)")
    parser.add_argument("--install", type=Path, help="a game folder (with garrysmod/ in it) to copy the map into")
    args = parser.parse_args()

    OUT.mkdir(parents=True, exist_ok=True)
    stage = OUT / "materials" / OWN
    stage.mkdir(parents=True, exist_ok=True)
    for name, (color, alpha) in textures().items():
        write_vtf(stage / f"{name}.vtf", color, alpha)
    for name, text in materials().items():
        (stage / f"{name}.vmt").write_text(text, newline="\n")
    vmf = OUT / f"{NAME}.vmf"
    vmf.write_text(build(), newline="\n")
    print("wrote", vmf)
    if not args.compile:
        return

    # The tools find materials only in the game, so they are put there while it compiles
    seen = GAME / "garrysmod/materials" / OWN
    if seen.exists():
        shutil.rmtree(seen)
    shutil.copytree(stage, seen)
    threads = str(args.threads)
    run("vbsp.exe", str(vmf))
    run("vvis.exe", "-threads", threads, str(vmf.with_suffix("")))
    run("vrad.exe", "-both", "-final", "-threads", threads, str(vmf.with_suffix("")))
    listing = OUT / "pack.txt"
    with open(listing, "w", newline="\n") as f:
        for file in sorted(stage.iterdir()):
            f.write(f"materials/{OWN}/{file.name}\n{file}\n")
    bsp, packed = vmf.with_suffix(".bsp"), OUT / f"{NAME}_packed.bsp"
    run("bspzip.exe", "-addlist", str(bsp), str(listing), str(packed))
    packed.replace(bsp)
    print("compiled", bsp)
    if args.install:
        maps = args.install / "garrysmod/maps"
        shutil.copy2(bsp, maps / bsp.name)
        print("installed", maps / bsp.name)


if __name__ == "__main__":
    main()
