"""Writes what the upscaler (finer.py) learned as the game needs it, and compares what the card draws with what it should.

python tools/matter/export_finer.py <folder of sharpen.py's net.pt, or -> <finer.bin> [a folder for a picture and the right answer]
python tools/matter/export_finer.py same <that folder, after `guess <net.bin> <folder> <finer.bin>`>"""

import pathlib
import struct
import sys

import numpy as np
import torch
import torch.nn.functional as F

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import finer
from export import alone, fitted

MARGIN = 32
# As in shaders/net.slang: the height that fills the alpha of what is drawn
HIGHEST = 2


def block(one):
    if isinstance(one, finer.Mix):
        yield from alone(one.around.weight, one.around.bias)
        yield from fitted(one.up.weight, one.up.bias)
    else:
        yield from fitted(one.around.weight, one.around.bias)
    yield from fitted(one.down.weight, one.down.bias)


def steps(net):
    """All weights in the order in which learned.rs goes through them."""
    yield from fitted(net.first.weight, net.first.bias)
    for level, down in enumerate(net.down):
        if level:
            smaller = net.smaller[level - 1]
            yield from fitted(smaller.weight, smaller.bias)
        for one in down:
            yield from block(one)
    for level in range(len(net.larger) - 1, -1, -1):
        yield from fitted(net.larger[level].weight, net.larger[level].bias)
        for one in net.up[level]:
            yield from block(one)
    yield from fitted(net.say.weight, net.say.bias)


def loaded(folder):
    if folder == "-":  # one that learned nothing: good enough to test with
        torch.manual_seed(5)
        net = finer.Finer()
        torch.nn.init.normal_(net.say.weight, std=0.1)
        return net.eval()
    kept = torch.load(pathlib.Path(folder) / "net.pt", map_location="cpu", weights_only=True)
    net = finer.Finer(**kept["shape"]).eval()
    net.load_state_dict(kept["net"])
    return net


def chance(size):
    """The number by chance of each pixel, as the card has it."""
    y, x = np.meshgrid(np.arange(size[0], dtype=np.uint32), np.arange(size[1], dtype=np.uint32), indexing="ij")
    n = x * np.uint32(0x9E3779B1) ^ (y + np.uint32(0x7F4A7C15)) * np.uint32(0x85EBCA77)
    n = (n ^ n >> np.uint32(15)) * np.uint32(0x2C1B3C6D)
    n = (n ^ n >> np.uint32(12)) * np.uint32(0x297A2D39)
    return ((n ^ n >> np.uint32(15)) >> np.uint32(8)).astype(np.float32) / 16777216


@torch.no_grad()
def drawn(net, picture):
    """A texture, height by width by 3 from 0 to 1 on the screen's curve, as the card draws it: colours, then how high each
    place is over what lies between the means of the old ones. Both as finer.py says it, but the last."""
    size = picture.shape[:2]
    rest = np.zeros((*size, finer.GIVEN - 3), np.float32) + 0.5
    rest[..., 3], rest[..., 4] = 1, chance(size)
    all_ = np.pad(np.dstack([picture, rest]).astype(np.float32), ((MARGIN, MARGIN), (MARGIN, MARGIN), (0, 0)), "wrap")
    x = torch.from_numpy(all_).permute(2, 0, 1)[None].to(next(net.parameters()).device)
    color, high = net(x)
    means = F.avg_pool2d(high, finer.FINER)
    high = high - F.interpolate(means, scale_factor=finer.FINER, mode="bilinear", align_corners=False)
    cut = slice(MARGIN * finer.FINER, -MARGIN * finer.FINER)
    both = torch.cat([color, high], 1)[0, :, cut, cut].float().cpu().permute(1, 2, 0).numpy()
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
    net = loaded(sys.argv[1])
    numbers = np.concatenate([step.detach().numpy().ravel() for step in steps(net)])
    print(len(numbers), "numbers, the largest", np.abs(numbers).max())
    shape = net.shape
    to = pathlib.Path(sys.argv[2])
    to.parent.mkdir(parents=True, exist_ok=True)
    to.write_bytes(b"finer 01" + struct.pack("<7I", *shape["wide"], *shape["deep"], shape["last"]) + numbers.astype("<f2").tobytes())
    if len(sys.argv) > 3:
        out = pathlib.Path(sys.argv[3])
        out.mkdir(parents=True, exist_ok=True)
        import weigh

        dice = np.random.default_rng(3)
        small = np.kron(dice.integers(60, 200, (12, 16, 3)), np.ones((8, 8, 1), np.int64))
        picture = (small + dice.integers(-30, 30, (96, 128, 3))).astype(np.uint8)
        solid = np.full((96, 128, 1), 255, np.uint8)
        told = np.full(len(weigh.CLUES), np.nan, "<f4")
        (out / "picture.rgba").write_bytes(struct.pack("<2I", 128, 96) + told.tobytes() + np.dstack([picture, solid]).tobytes())
        color, high = drawn(net, picture / 255)
        np.savez(out / "right.npz", color=color, high=high)


if __name__ == "__main__":
    main()
