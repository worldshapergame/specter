"""Writes what the recogniser learned as the game needs it, half as exact, with each step's scale and shift worked into its
weights.

python tools/matter/export.py <folder of train.py's net.pt, or -> <net.bin> [a folder for a picture and the right answers]"""

import pathlib
import struct
import sys

import numpy as np
import torch

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import net as nets
import train
import weigh

# So many numbers are behind the answer for all of a texture, and behind those for its parts
HIDDEN, PARTS = 256, 96


def joined(conv, even):
    """One step that does what two did."""
    by = even.weight / (even.running_var + even.eps).sqrt()
    bias = even.bias - even.running_mean * by
    if conv.bias is not None:
        bias = bias + conv.bias * by
    return conv.weight * by[:, None, None, None], bias


def fitted(weight, bias):
    """In the order the kernel reads them: place by place, for each number looked at all that it brings to the next, and
    what is added last. It works on four numbers at once, so there are some more that are nothing."""
    out, into = weight.shape[:2]
    weight = torch.nn.functional.pad(weight.reshape(out, into, -1), (0, 0, 0, -into % 4, 0, -out % 4))
    return weight.permute(2, 1, 0), torch.nn.functional.pad(bias, (0, -out % 4))


def alone(weight, bias):
    """The same where each number is looked at by itself."""
    return weight.flatten(1).T, bias


def block(one):
    if isinstance(one, nets.Mix):
        yield from alone(*joined(one.around, one.even))
        yield from fitted(one.up.weight, one.up.bias)
        yield from fitted(one.down.weight * one.share[0, :, None], one.down.bias * one.share[0, :, 0, 0])
    else:
        yield from fitted(*joined(one.around, one.even))
        yield from fitted(one.down.weight, one.down.bias)


def steps(net, hidden):
    """All weights in the order in which learned.rs goes through them. `hidden`: how much what is behind the answer for all
    of it counts by itself."""
    yield from fitted(*joined(net.first[0], net.first[1]))
    yield from fitted(*joined(net.fine[0], net.fine[1]))
    for smaller, down in zip(net.smaller, net.down):
        # (of two by two places the kernel takes all numbers of the first, then those of the next)
        yield from fitted(*joined(smaller[0], smaller[1]))
        for one in down:
            yield from block(one)
    # (one answer for each place: there the weights lie as what they are for does)
    yield from (net.look.weight, torch.nn.functional.pad(net.look.bias, (0, 3)))
    yield from fitted(net.whole[0].weight, net.whole[0].bias)
    last = net.whole[3]
    yield from fitted(torch.cat([last.weight, hidden.T]), torch.cat([last.bias, torch.zeros(nets.KINDS)]))
    for level in range(len(net.larger) - 1, -1, -1):
        yield from fitted(net.larger[level].weight, net.larger[level].bias)
        up = net.up[level]
        yield from (block(up) if level else fitted(*joined(up[0], up[1])))
        if level == 2:
            yield from fitted(net.kinds.weight, net.kinds.bias)
    yield from fitted(net.each.weight, net.each.bias)


def weighed(folder):
    """What weigh.py found: how much each thing that is seen speaks for each kind, then the same of each clue, and the
    means of those before that; and how much what is inside does. Without it only what the pixels say counts."""
    speaks = torch.zeros(2 * nets.KINDS + 7, nets.KINDS)
    inner = torch.zeros(HIDDEN + 2 * PARTS, nets.KINDS)
    path = folder and pathlib.Path(folder) / "weights.npz"
    if not path or not path.exists():
        for half in range(2):
            speaks[half * nets.KINDS : (half + 1) * nets.KINDS] = torch.eye(nets.KINDS) / 2
        return speaks, np.zeros((len(weigh.CLUES), 1 + nets.KINDS)), inner
    found = np.load(path)
    weights, middle = found["weights"], found["middle"]
    for half in range(2):
        speaks[half * nets.KINDS : (half + 1) * nets.KINDS] = torch.eye(nets.KINDS) * float(found["shares"][half])
    clues = range(len(weigh.SEEN), len(weigh.SEEN) + len(weigh.CLUES))
    seen = [i for i in range(len(weights)) if i not in clues]
    speaks[2 * nets.KINDS : -1] = torch.tensor(weights[seen])
    speaks[-1] = torch.tensor(found["first"] - middle[seen] @ weights[seen])
    if "inner" in found:
        inner = torch.tensor(found["inner"]).float()
    return speaks, np.concatenate([middle[clues, None], weights[clues]], 1), inner


@torch.no_grad()
def main():
    if sys.argv[1] == "-":  # one that learned nothing: good enough to test with
        torch.manual_seed(5)
        net = nets.Matter()
        net.train()
        for _ in range(4):
            net(torch.rand(4, 7, 128, 128))
        net.eval()
    else:
        kept = torch.load(pathlib.Path(sys.argv[1]) / "net.pt", map_location="cpu")
        net = nets.Matter(kept["wide"], kept["deep"]).eval()
        net.load_state_dict(kept["net"])
    speaks, clues, inner = weighed(sys.argv[1] != "-" and sys.argv[1])
    if sys.argv[1] == "-":
        inner = torch.randn(inner.shape) * 0.02
    both = (*steps(net, inner[:HIDDEN]), speaks, inner[HIDDEN:])
    numbers = np.concatenate([step.detach().numpy().ravel() for step in both])
    print(len(numbers), "numbers, the largest", np.abs(numbers).max())
    pathlib.Path(sys.argv[2]).parent.mkdir(parents=True, exist_ok=True)
    head = b"matter 5" + struct.pack("<10I", *net.wide, *net.deep)
    pathlib.Path(sys.argv[2]).write_bytes(head + numbers.astype("<f2").tobytes() + clues.astype("<f4").tobytes())
    if len(sys.argv) > 3:
        out = pathlib.Path(sys.argv[3])
        out.mkdir(parents=True, exist_ok=True)
        # Large, so that it is looked at pixel for pixel
        dice = np.random.default_rng(3)
        small = dice.integers(0, 256, (12, 16, 3)).astype(np.uint8)
        picture = np.kron(small, np.ones((32, 32, 1), np.uint8)) // 2 + dice.integers(0, 128, (384, 512, 3)).astype(np.uint8)
        solid = np.kron(dice.integers(0, 2, (48, 64)) * 200, np.ones((8, 8), np.int64)).astype(np.uint8)
        x = torch.from_numpy(np.dstack([picture, solid])).permute(2, 0, 1).float() / 255
        inside = weigh.Inner(net)
        each, kinds, whole = train.asked(net, x, "cpu")
        told = dice.integers(0, 101, len(weigh.CLUES)) / 100
        told[5::3] = np.nan
        known = np.nan_to_num(told - clues[:, 0]) @ clues[:, 1:]
        (out / "picture.rgba").write_bytes(
            struct.pack("<2I", 512, 384) + told.astype("<f4").tobytes() + np.dstack([picture, solid]).tobytes()
        )
        # What follows from those
        # (the card looks at 64 by 64 places)
        half = float((solid[((np.arange(64) + 0.5) * 6).astype(int)] < 128).mean())
        seen = weigh.judged(each[0], kinds[0], whole[0], x[3])
        seen = torch.cat([seen, torch.tensor([0, told[0] * half, told[1] * half, 1])])
        verdict = torch.log_softmax(seen.float() @ speaks + torch.tensor(known).float() + inside.all() @ inner, 0)
        light = (each[0, 5] * x[3].clamp(min=0.02)).sum() / x[3].clamp(min=0.02).sum()
        each = torch.nn.functional.pad(each, (0, 0, 0, 0, 0, 2))
        (out / "right.verdict").write_bytes(torch.cat([verdict, light[None]]).numpy().astype("<f4").tobytes())
        for name, values in (("each", each[0].permute(1, 2, 0)), ("kinds", kinds[0].permute(1, 2, 0)), ("whole", whole[0])):
            (out / f"right.{name}").write_bytes(values.numpy().astype("<f4").tobytes())
            print(name, tuple(values.shape), f"{values.min():.3f} to {values.max():.3f}")


if __name__ == "__main__":
    main()
