"""Makes the fine grain that surfaces get closer up than their textures go: data/matter/grain.bin.

python tools/matter/grain.py [a folder for pictures of it]

For each kind of material there is one small piece of a scan that fetch.py brought as large as it comes: which way it
leans, how much brighter its colour is than around there, and how much rougher it is. Only what is small is in there, as
the large shapes are those of the texture that gets the grain. It goes on for ever without a seam. Where a kind has no
piece, what is made of it is smooth.

The file: `HEAD`; how many kinds, how many places wide and how many levels, as 32-bit numbers; then for each kind, as
32-bit floats, how it turns (`TURNS`), how many meters it is wide and for each level the mean square of how it leans; then for each kind its levels from the largest on: blocks of leaning (BC5, signed), and behind all of those the
same of colour and roughness (BC5)."""

import io
import pathlib
import struct
import sys
import zipfile

import numpy as np
from PIL import Image

Image.MAX_IMAGE_PIXELS = None
FOLDER = pathlib.Path("datasets/grain")
OUT = pathlib.Path("data/matter/grain.bin")
HEAD = b"grain002"
KINDS = "mpwsbclgfrevkaui"
SIZE = 512
# So wide is one piece, in millimeters; threads are small
WIDE = {"f": 32.0}
MOSTLY = 128.0
# What is larger than such a part of a piece is not in it; sand lies in ripples, which are no grain
LARGEST = {"e": 1 / 20, "v": 1 / 10}

# How a piece lies on a texture: any way, as what is drawn there runs, or as the texture itself does
TURNS = {"any": 0, "drawn": 1, "straight": 2}

# From which scan, how many millimeters wide that is (its makers measured some; the others are by eye), and how it lies.
# What runs one way runs across there
SCANS = {
    "m": ("Metal046A", 1000, "any"),
    "p": ("Plastic018A", 600, "any"),
    "w": ("Wood078", 700, "drawn"),
    "s": ("Concrete038", 600, "any"),
    "b": ("Bricks072", 1500, "any"),
    "c": ("Porcelain001", 600, "any"),
    "l": ("Plaster001", 1500, "any"),
    "f": ("Fabric061", 90, "straight"),
    "r": ("Rubber004", 750, "any"),
    "e": ("Ground055S", 1500, "any"),
    "v": ("Leaf001", 200, "any"),
    "k": ("Leather029", 450, "any"),
    "a": ("Paper005", 400, "straight"),
    "i": ("Snow006", 2500, "any"),
}
# What is cut out of several places of a scan has its name here, and how wide one such place is at most
PIECES = {"b": 52.0, "v": 24.0}
# Threads of two colours take turns there, so many pixels apart: it is to be of one
TWO_COLORS = {"Fabric061": 64}
# A skin's pores are like a leather's, but smaller and not as deep
LIKE = {"k": (0.5, 0.6)}


def pictures(name):
    """What a scan has: its colour as light, how it leans to the right and down, and how rough it is."""
    path = next(FOLDER.glob(f"{name}_*.zip"))
    with zipfile.ZipFile(path) as file:
        def read(word, mode):
            found = [one for one in file.namelist() if word in one and one.lower().endswith((".jpg", ".png"))]
            return Image.open(io.BytesIO(file.read(found[0]))).convert(mode) if found else None

        color, normal, rough, solid = read("_Color", "RGB"), read("_NormalGL", "RGB"), read("_Roughness", "L"), read("_Opacity", "L")
    if name in TWO_COLORS:
        bright = np.asarray(color, np.float32) + 1
        color = Image.fromarray(np.clip(np.sqrt(bright * np.roll(bright, TWO_COLORS[name], 1)) - 1, 0, 255).astype(np.uint8))
    return color, normal, rough, solid


def light(stored):
    return np.where(stored <= 0.04045, stored / 12.92, ((stored + 0.055) / 1.055) ** 2.4)


def cut(scan, box, size):
    """A part of a scan, `size` places wide: how bright, its two ways to lean, how rough, how solid."""
    color, normal, rough, solid = scan
    # (what is made smaller is the mean of what was there: of light, and of how it leans)
    def part(picture, work=lambda x: x):
        piece = work(np.asarray(picture.crop(box), np.float32) / 255)
        pieces = piece if piece.ndim == 3 else piece[..., None]
        made = [np.asarray(Image.fromarray(pieces[..., i]).resize((size, size), Image.Resampling.BOX)) for i in range(pieces.shape[2])]
        return np.stack(made, -1)

    bright = part(color, light) @ np.array([0.2126, 0.7152, 0.0722], np.float32)
    def leaning(stored):
        way = stored * 2 - 1
        way /= np.maximum(np.linalg.norm(way, axis=-1, keepdims=True), 1e-3)
        return np.stack([way[..., 0], -way[..., 1]], -1)

    lean = part(normal, leaning)
    rough = part(rough)[..., 0] if rough else np.full((size, size), 0.5, np.float32)
    solid = part(solid)[..., 0] if solid else np.ones((size, size), np.float32)
    return np.concatenate([bright[..., None], lean, rough[..., None], solid[..., None]], -1)


def blurred(picture, wide):
    """As if seen through a hole `wide` places large; it goes on on the other side."""
    size = picture.shape[0]
    every = np.fft.fftfreq(size)
    by = np.exp(-2 * (np.pi * wide / 2.355 * np.hypot(every[:, None], every[None])) ** 2)
    return np.fft.ifft2(np.fft.fft2(picture, axes=(0, 1)) * by[..., None], axes=(0, 1)).real.astype(np.float32)


def fine(piece, wide):
    """Only what is small in it: how much brighter (a logarithm), the leaning, and how much rougher."""
    # (the edges do not fit yet: it is mirrored there)
    size = piece.shape[0]
    both = np.concatenate([piece, piece[::-1]], 0)
    both = np.concatenate([both, both[:, ::-1]], 1)
    both[..., 0] = np.log(np.maximum(both[..., 0], 1e-3))
    return (both - blurred(both, wide))[:size, :size]


def whole(piece, over):
    """Goes on without a seam: what is beyond the edge fades into the other side, and is as strong there as elsewhere."""
    size = piece.shape[0] - over
    for axis in (0, 1):
        piece = np.moveaxis(piece, axis, 0)
        part = ((np.arange(over) + 0.5) / over)[(...,) + (None,) * (piece.ndim - 1)]
        piece = np.concatenate([piece[:over] * np.sqrt(part) + piece[size:] * np.sqrt(1 - part), piece[over:size]], 0)
        piece = np.moveaxis(piece, 0, axis)
    return piece.astype(np.float32)


def fitted(piece):
    """What has a pattern that comes again and again is made so large that it fits itself on the other side."""
    over, spare = SIZE // 16, SIZE // 16
    ends = []
    for axis in (0, 1):
        one = np.moveaxis(piece, axis, 0)
        here = one[:over]
        likes = [(here * one[SIZE - spare + i : SIZE - spare + i + over]).sum() for i in range(2 * spare)]
        ends.append(SIZE - spare + int(np.argmax(likes)))
    print(f"  comes again after {ends[0]} and {ends[1]} of {SIZE}")
    part = piece[: ends[0] + over * ends[0] // SIZE, : ends[1] + over * ends[1] // SIZE]
    size = SIZE + over
    resized = [np.asarray(Image.fromarray(part[..., i]).resize((size, size), Image.Resampling.BICUBIC)) for i in range(part.shape[2])]
    return np.stack(resized, -1)


def quilted(places, random):
    """One large piece out of several small ones that lie over each other."""
    small = places[0].shape[0]
    soft = np.sin((np.arange(small) + 0.5) / small * np.pi) ** 2
    soft = (soft[:, None] * soft[None])[..., None]
    sums, squares = np.zeros((SIZE, SIZE, places[0].shape[2]), np.float32), np.zeros((SIZE, SIZE, 1), np.float32)
    count = int(np.ceil(SIZE / small * 3))
    for y in range(count):
        for x in range(count):
            at = [int((i + random.uniform(-0.2, 0.2)) * SIZE / count) for i in (y, x)]
            rows, columns = [(a + np.arange(small)) % SIZE for a in at]
            one = places[random.integers(len(places))]
            sums[rows[:, None], columns[None]] += one * soft
            squares[rows[:, None], columns[None]] += soft**2
    return sums / np.sqrt(np.maximum(squares, 1e-6))


def made(kind, random):
    name, wide, lies = SCANS[kind]
    larger, stronger = LIKE.get(kind, (1, 1))
    scan, largest = pictures(name), LARGEST.get(kind, 1 / 5) * SIZE
    across, mine = scan[0].width, WIDE.get(kind, MOSTLY)
    # How many pixels of the scan one place takes
    each = mine / SIZE / larger * across / wide
    if kind in PIECES:
        small = int(PIECES[kind] / mine * SIZE)
        tried = pieces(scan, small, each, random, 160)
        return quilted([fine(one[..., :4], largest) for one in tried[:12]], random) * [stronger, stronger, stronger, 1]
    over = SIZE // 4
    best = fine(pieces(scan, SIZE + over, each, random, 24)[0][..., :4], largest)
    if lies == "straight":
        best, over = fitted(best), SIZE // 16
    return whole(best, over) * [stronger, stronger, stronger, 1]


def pieces(scan, size, each, random, count):
    """Parts of a scan, those first that are much the same all over, and solid."""
    across, down = scan[0].size
    wide = int(size * each)
    if wide > min(across, down):
        raise SystemExit(f"a piece of {wide} is larger than the scan, {across} by {down}")
    found = []
    for _ in range(count):
        x, y = int(random.integers(across - wide + 1)), int(random.integers(down - wide + 1))
        piece = cut(scan, (x, y, x + wide, y + wide), size)
        # (by how much its parts differ from each other, in what they are and in how strong it is)
        rows = piece[: size // 8 * 8, : size // 8 * 8].reshape(8, size // 8, 8, size // 8, -1)
        mean, spread = rows.mean((1, 3)), rows.std((1, 3))
        uneven = (mean.std((0, 1)) / 0.02)[:4].sum() + (spread.max((0, 1)) / np.maximum(np.median(spread, (0, 1)), 1e-3))[1:3].sum()
        found.append((uneven + 1e3 * (piece[..., 4] < 0.99).mean(), len(found), piece))
    return [piece for *_, piece in sorted(found)]


def levels(picture):
    while True:
        yield picture
        if picture.shape[0] == 1:
            return
        picture = (picture[::2, ::2] + picture[1::2, ::2] + picture[::2, 1::2] + picture[1::2, 1::2]) / 4


def eighths(values, signed):
    """Blocks of 4 by 4 numbers, from -1 or 0 to 1, as the card reads them."""
    size = values.shape[0]
    if size < 4:
        values = np.tile(values, (4 // size, 4 // size))
        size = 4
    most = 127 if signed else 255
    blocks = np.clip(np.round(values * most), -most if signed else 0, most)
    blocks = blocks.reshape(size // 4, 4, size // 4, 4).swapaxes(1, 2).reshape(-1, 16)
    exact = np.clip(values * most, -most if signed else 0, most).reshape(size // 4, 4, size // 4, 4).swapaxes(1, 2).reshape(-1, 16)
    high, low = blocks.max(1), blocks.min(1)
    step = np.maximum(high - low, 1)[:, None]
    down = np.clip(np.round((high[:, None] - exact) / step * 7), 0, 7).astype(np.uint64)
    pick = np.where(down == 0, 0, np.where(down == 7, 1, down + 1)).astype(np.uint64)
    pick[high == low] = 0
    out = (high.astype(np.int64) & 0xFF).astype(np.uint64) | (low.astype(np.int64) & 0xFF).astype(np.uint64) << np.uint64(8)
    for i in range(16):
        out |= pick[:, i] << np.uint64(16 + 3 * i)
    return out


def packed(pair, signed):
    return np.stack([eighths(pair[..., i], signed) for i in (0, 1)], -1).astype("<u8").tobytes()


# How much more or less bright and rough the ends of what can be said are
BRIGHT = 1.0
ROUGH = 0.5


def main():
    random = np.random.default_rng(16)
    table, leans, others, show = [], [], [], []
    count = SIZE.bit_length()
    for kind in KINDS:
        if kind in SCANS:
            piece = made(kind, random)
            piece -= piece.mean((0, 1))
        else:
            piece = np.zeros((SIZE, SIZE, 4), np.float32)
        piece[..., 1:3] = np.clip(piece[..., 1:3], -0.95, 0.95)
        # (who drew the texture knew which colours there are)
        piece[..., 0] *= min(1, 0.15 / max(piece[..., 0].std(), 1e-6))
        piece[..., 0] = np.clip(piece[..., 0], -BRIGHT, BRIGHT)
        piece[..., 3] = np.clip(piece[..., 3], -ROUGH, ROUGH)
        spread = []
        for level in levels(piece):
            spread.append(float((level[..., 1:3] ** 2).sum(-1).mean()))
            leans.append(packed(level[..., 1:3], True))
            others.append(packed(level[..., [0, 3]] / [2 * BRIGHT, 2 * ROUGH] + 0.5, False))
        table += [float(TURNS[SCANS[kind][2]] if kind in SCANS else -1), WIDE.get(kind, MOSTLY) / 1000, *spread]
        print(kind, SCANS.get(kind, ("smooth",))[0], "leans", " ".join(f"{one**0.5:.3f}" for one in spread[:7]),
              f"bright {piece[..., 0].std():.3f} rough {piece[..., 3].std():.3f}", flush=True)  # fmt: skip
        show.append(np.concatenate([np.clip(0.5 + piece[..., 0] / 2, 0, 1), np.clip(0.5 + 0.7 * (piece[..., 1] + piece[..., 2]) * 1.5, 0, 1),
                                    np.clip(0.5 + piece[..., 3], 0, 1)], 0))  # fmt: skip
    head = HEAD + struct.pack("<3I", len(KINDS), SIZE, count)
    # (each kind's leaning, all of its levels, lies behind that of the one before; then the same of the rest)
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_bytes(head + np.array(table, "<f4").tobytes() + b"".join(leans) + b"".join(others))
    print(f"{OUT}: {OUT.stat().st_size / 1e6:.1f} MB")
    if len(sys.argv) > 1:
        folder = pathlib.Path(sys.argv[1])
        folder.mkdir(parents=True, exist_ok=True)
        rows = [np.concatenate(show[i : i + 8], 1) for i in (0, 8)]
        Image.fromarray((np.concatenate(rows, 0) * 255).astype(np.uint8)).save(folder / "grain.png")


if __name__ == "__main__":
    main()
