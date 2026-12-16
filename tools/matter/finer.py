"""The upscaler: a small network that draws a texture four times as fine, and how high each of its new pixels is.

It is given what the recogniser is given (net.py), and a number by chance for each pixel, out of which comes what no
texture tells: where the single grains lie. For each pixel it says 16 times four numbers, one for each of the new ones in
its place, row by row: what is to be added to the colours as they lie between the old pixels, and the height, in new pixels.
It has only such layers as shaders/net.slang runs. Beyond the picture's edge it sees nothing, as the recogniser."""

import torch
import torch.nn as nn
import torch.nn.functional as F

FINER = 4
GIVEN = 8
# How strongly what it says counts: so that it begins with nothing
LOUD = 0.2


class Mix(nn.Module):
    def __init__(self, wide, more=3):
        super().__init__()
        self.around = nn.Conv2d(wide, wide, 7, padding=3, groups=wide)
        self.up, self.down = nn.Conv2d(wide, wide * more, 1), nn.Conv2d(wide * more, wide, 1)
        nn.init.normal_(self.down.weight, std=0.02), nn.init.zeros_(self.down.bias)

    def forward(self, x):
        return x + self.down(F.relu(self.up(self.around(x))))


class Near(nn.Module):
    def __init__(self, wide):
        super().__init__()
        self.around, self.down = nn.Conv2d(wide, wide, 3, padding=1), nn.Conv2d(wide, wide, 1)
        nn.init.normal_(self.down.weight, std=0.02), nn.init.zeros_(self.down.bias)

    def forward(self, x):
        return x + self.down(F.relu(self.around(x)))


class Finer(nn.Module):
    def __init__(self, wide=(48, 96, 160), deep=(2, 3, 6), last=5):
        super().__init__()
        self.shape = {"wide": wide, "deep": deep, "last": last}
        kind = lambda level: Mix if level else Near
        self.first = nn.Conv2d(GIVEN, wide[0], 3, padding=1)
        self.smaller = nn.ModuleList(nn.Conv2d(a, b, 2, stride=2) for a, b in zip(wide, wide[1:]))
        self.down = nn.ModuleList(nn.Sequential(*(kind(level)(w) for _ in range(d))) for level, (w, d) in enumerate(zip(wide, deep)))
        self.larger = nn.ModuleList(nn.Conv2d(b, a, 1) for a, b in zip(wide, wide[1:]))
        self.up = nn.ModuleList(nn.Sequential(*(kind(level)(w) for _ in range(d))) for level, (w, d) in enumerate(zip(wide, (last, *deep[1:-1]))))
        self.say = nn.Conv2d(wide[0], 4 * FINER**2, 3, padding=1)
        nn.init.normal_(self.say.weight, std=0.02), nn.init.zeros_(self.say.bias)

    def forward(self, given):
        """`given`: pictures from 0 to 1 as train.given makes them, then numbers by chance; their sides are even twice."""
        x = self.down[0](F.relu(self.first(given * 2 - 1)))
        seen = [x]
        for smaller, down in zip(self.smaller, self.down[1:]):
            x = down(smaller(x))
            seen.append(x)
        for level in range(len(self.larger) - 1, -1, -1):
            x = seen[level] + F.interpolate(self.larger[level](x), scale_factor=2, mode="bilinear", align_corners=False)
            x = self.up[level](x)
        n, _, h, w = x.shape
        # (all four of one new pixel beside each other, as the card reads them)
        said = self.say(x).reshape(n, FINER, FINER, 4, h, w).permute(0, 3, 4, 1, 5, 2).reshape(n, 4, h * FINER, w * FINER)
        between = F.interpolate(given[:, :3], scale_factor=FINER, mode="bilinear", align_corners=False)
        return between + LOUD * said[:, :3], said[:, 3:]


class Judge(nn.Module):
    """Tells what was drawn from what is real, for each place and at two sizes, knowing the texture it was made of."""

    def __init__(self, wide=(48, 96, 160, 224)):
        super().__init__()
        normed = nn.utils.parametrizations.spectral_norm
        self.first = normed(nn.Conv2d(8, wide[0], 3, padding=1))
        self.smaller = nn.ModuleList(normed(nn.Conv2d(a, b, 4, stride=2, padding=1)) for a, b in zip(wide, wide[1:]))
        self.look = nn.ModuleList(normed(nn.Conv2d(b, b, 3, padding=1)) for b in wide[1:])
        self.back = nn.ModuleList(normed(nn.Conv2d(b, a, 3, padding=1)) for a, b in zip(wide[1:], wide[2:]))
        self.fine, self.coarse = nn.Conv2d(wide[1], 1, 3, padding=1), nn.Conv2d(wide[-1], 1, 3, padding=1)

    def forward(self, picture):
        bend = lambda x: F.leaky_relu(x, 0.2)
        x = bend(self.first(picture))
        seen = []
        for smaller, look in zip(self.smaller, self.look):
            x = bend(smaller(x))
            x = bend(look(x)) + x
            seen.append(x)
        says = [self.coarse(x)]
        for level in range(len(self.back) - 1, -1, -1):
            x = bend(self.back[level](F.interpolate(x, scale_factor=2, mode="bilinear", align_corners=False))) + seen[level]
        return [self.fine(x), *says], seen


if __name__ == "__main__":
    net, judge = Finer(), Judge()
    count = lambda net: sum(p.numel() for p in net.parameters())
    made = net(torch.rand(2, GIVEN, 96, 96))
    print(count(net), count(judge), [tuple(x.shape) for x in made])
