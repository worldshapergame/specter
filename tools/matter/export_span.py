"""Writes PBRify's SPAN upscaler (4x-PBRify_UpscalerSPANV4, CC0, by Kim2091) as shaders/net.slang runs it, and compares what
the card draws with what it should.

python tools/matter/export_span.py <4x-PBRify_UpscalerSPANV4.pth> <span.bin> [a folder for a picture and the right answer]
python tools/matter/export_span.py same <that folder, after `guess <net.bin> <folder> <span.bin>`>

SPAN (Wan, Yu et al., "Swift Parameter-free Attention Network", 2024) is 21 layers of 3 by 3 with 48 numbers for each place.
Each of its layers was taught as three that follow each other and one beside them; those come together into one here, as
they do in every program that runs it. Its last layer says 16 new pixels for each one, which shaders/net.slang reads four
numbers at a time: their colours, and a fourth that the height of each is drawn from (`HIGH`)."""

import pathlib
import struct
import sys

import numpy as np
import torch
import torch.nn.functional as F

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from export import fitted

WIDE, BLOCKS, BY = 48, 6, 4
# What learned.rs tells it of each place: colours as 2x-1, then five more that it does not look at
TOLD = 8
# As in shaders/net.slang: the height that fills the alpha of what is drawn
HIGHEST = 2
MARGIN = 32
# How high a new pixel is over what lies between the old ones, in new pixels, for each step in brightness (of 0 to 1, on
# the screen's curve) that it has over that. On 46 scans with measured heights, shrunk 4 times as games do, the fine part of
# the height follows that of the brightness hardly at all (together 0.04; with the true colours 0.07): what lies between
# the old pixels cannot be known from the colours. This is the least wrong multiple of it, which is nearly none: what is
# drawn finer is as flat as it was, and the heights of the old pixels stay as the recogniser says.
HIGH = 0.4
BRIGHT = (0.2126, 0.7152, 0.0722)


def weights(path):
    kept = torch.load(path, map_location="cpu", weights_only=True)
    for key in ("params_ema", "params"):
        kept = kept.get(key, kept)
    return {name: value.float() for name, value in kept.items()}


def joined(kept, name):
    """One 3 by 3 layer that does what its three in a row (1 by 1, 3 by 3, 1 by 1) and the one beside them (1 by 1) do."""
    w1, b1 = kept[f"{name}.conv.0.weight"][:, :, 0, 0], kept[f"{name}.conv.0.bias"]
    w2, b2 = kept[f"{name}.conv.1.weight"], kept[f"{name}.conv.1.bias"]
    w3, b3 = kept[f"{name}.conv.2.weight"][:, :, 0, 0], kept[f"{name}.conv.2.bias"]
    weight = torch.einsum("ob,bayx,ai->oiyx", w3, w2, w1)
    weight[:, :, 1, 1] += kept[f"{name}.sk.weight"][:, :, 0, 0]
    bias = w3 @ (w2.sum((2, 3)) @ b1 + b2) + b3 + kept[f"{name}.sk.bias"]
    return weight, bias


def layers(kept):
    """conv_1 as it is told 2x-1 of 8 numbers, the 18 of the blocks and conv_2, conv_cat as four that add up, and the
    last, its numbers for each new pixel together, with a fourth for the height."""
    weight, bias = joined(kept, "conv_1")
    first = (F.pad(weight / 2, (0, 0, 0, 0, 0, TOLD - 3)), bias + weight.sum((1, 2, 3)) / 2)
    inner = [joined(kept, f"block_{b}.c{i}_r") for b in range(1, BLOCKS + 1) for i in (1, 2, 3)]
    inner.append(joined(kept, "conv_2"))
    weight, bias = kept["conv_cat.weight"], kept["conv_cat.bias"]
    cat = [(weight[:, WIDE * i : WIDE * (i + 1)], bias if i == 0 else torch.zeros_like(bias)) for i in range(4)]
    weight, bias = kept["upsampler.0.weight"], kept["upsampler.0.bias"]
    # (what pixel shuffle makes of 3 times 16 numbers: colour c of new pixel s is number 16c + s)
    order = [c * BY * BY + s for s in range(BY * BY) for c in range(3)]
    bright = torch.tensor(BRIGHT)
    def last(values):
        colors = values[order].reshape(BY * BY, 3, *values.shape[1:])
        high = HIGH * torch.einsum("c,sc...->s...", bright, colors)
        return torch.cat([colors, high[:, None]], 1).flatten(0, 1)
    return first, inner, cat, (last(weight), last(bias))


def steps(kept):
    """All weights in the order in which learned.rs goes through them."""
    first, inner, cat, up = layers(kept)
    for weight, bias in [first, *inner, *cat, up]:
        yield from fitted(weight, bias)


def said(kept, given):
    """What the last layer says of each place, for 1 by 8 by H by W numbers as learned.rs reads them, in full floats."""
    first, inner, cat, up = layers(kept)
    conv = lambda x, layer: F.conv2d(x, layer[0], layer[1], padding=layer[0].shape[-1] // 2)
    silu = F.silu
    x = feature = conv(given, first)
    for block in range(BLOCKS):
        one = conv(x, inner[3 * block])
        three = conv(silu(conv(silu(one), inner[3 * block + 1])), inner[3 * block + 2])
        x = (three + x) * (torch.sigmoid(three) - 0.5)
        first_block = x if block == 0 else first_block
    parts = [feature, conv(x, inner[-1]), first_block, silu(one)]
    return conv(sum(conv(part, layer) for part, layer in zip(parts, cat)), up)


@torch.no_grad()
def drawn(kept, picture):
    """A texture, height by width by 3 from 0 to 1 on the screen's curve, as the card draws it: colours, then how high each
    place is over what lies between the means of the old ones."""
    size = picture.shape[:2]
    given = np.zeros((*size, TOLD), np.float32)
    given[..., :3] = picture * 2 - 1
    given = np.pad(given, ((MARGIN, MARGIN), (MARGIN, MARGIN), (0, 0)), "wrap")
    out = said(kept, torch.from_numpy(given).permute(2, 0, 1)[None])
    # (four numbers for each new pixel, as the card reads them, back in the order pixel shuffle takes)
    out = F.pixel_shuffle(out.unflatten(1, (BY * BY, 4)).transpose(1, 2).flatten(1, 2), BY)
    color, high = out[:, :3], out[:, 3:]
    means = F.avg_pool2d(high, BY)
    high = high - F.interpolate(means, scale_factor=BY, mode="bilinear", align_corners=False)
    cut = slice(MARGIN * BY, -MARGIN * BY)
    both = torch.cat([color, high], 1)[0, :, cut, cut].permute(1, 2, 0).numpy()
    return both[..., :3].clip(0, 1), both[..., 3]


def same(folder):
    from PIL import Image

    right = np.load(folder / "right.npz")
    own = np.asarray(Image.open(folder / "picture.dds").convert("RGBA"), np.float32) / 255
    color, high = right["color"], (right["high"] / (2 * HIGHEST) + 0.5).clip(0, 1)
    assert own.shape[:2] == color.shape[:2], (own.shape, color.shape)
    for name, a, b in (("colour", own[..., :3], color), ("height", own[..., 3], high)):
        off = np.abs(a - b)
        print(f"{name} spread {b.std():.4f}  off by {off.mean():.5f}, at most {off.max():.4f}; together {np.corrcoef(a.ravel(), b.ravel())[0, 1]:.4f}")


def main():
    if sys.argv[1] == "same":
        return same(pathlib.Path(sys.argv[2]))
    kept = weights(sys.argv[1])
    numbers = np.concatenate([step.detach().numpy().ravel() for step in steps(kept)])
    print(len(numbers), "numbers, the largest", np.abs(numbers).max())
    to = pathlib.Path(sys.argv[2])
    to.parent.mkdir(parents=True, exist_ok=True)
    to.write_bytes(b"span 01 " + struct.pack("<2I", WIDE, BLOCKS) + numbers.astype("<f2").tobytes())
    if len(sys.argv) > 3:
        out = pathlib.Path(sys.argv[3])
        out.mkdir(parents=True, exist_ok=True)
        sys.path.insert(0, str(pathlib.Path(__file__).parent))
        import weigh

        dice = np.random.default_rng(3)
        small = np.kron(dice.integers(60, 200, (12, 16, 3)), np.ones((8, 8, 1), np.int64))
        picture = (small + dice.integers(-30, 30, (96, 128, 3))).astype(np.uint8)
        solid = np.full((96, 128, 1), 255, np.uint8)
        told = np.full(len(weigh.CLUES), np.nan, "<f4")
        (out / "picture.rgba").write_bytes(struct.pack("<2I", 128, 96) + told.tobytes() + np.dstack([picture, solid]).tobytes())
        color, high = drawn(kept, picture / 255)
        np.savez(out / "right.npz", color=color, high=high)


if __name__ == "__main__":
    main()
