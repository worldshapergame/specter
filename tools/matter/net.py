"""The recogniser: one small network that looks at a texture and answers for each of its pixels.

Beyond the picture's edge it sees nothing. A texture that repeats is given with a margin of its own repeats, `MARGIN`
pixels wide, which is cut off the answers."""

import torch
import torch.nn as nn
import torch.nn.functional as F

KINDS = 16
# lean (2), roughness, metal, height, light painted in
EACH = 6
MARGIN = 32


class Mix(nn.Module):
    """Looks round about in each channel by itself, then mixes the channels at each place."""

    def __init__(self, wide, more=3):
        super().__init__()
        self.around = nn.Conv2d(wide, wide, 7, padding=3, groups=wide, bias=False)
        self.even = nn.BatchNorm2d(wide)
        self.up, self.down = nn.Conv2d(wide, wide * more, 1), nn.Conv2d(wide * more, wide, 1)
        self.share = nn.Parameter(torch.full((1, wide, 1, 1), 0.1))

    def forward(self, x):
        return x + self.share * self.down(F.relu(self.up(self.even(self.around(x)))))


class Near(nn.Module):
    """The same for the fine levels, where looking close by is enough."""

    def __init__(self, wide):
        super().__init__()
        self.around, self.even, self.down = nn.Conv2d(wide, wide, 3, padding=1, bias=False), nn.BatchNorm2d(wide), nn.Conv2d(wide, wide, 1)

    def forward(self, x):
        return x + self.down(F.relu(self.even(self.around(x))))


def near(into, out):
    return nn.Sequential(nn.Conv2d(into, out, 3, padding=1, bias=False), nn.BatchNorm2d(out), nn.ReLU())


class Matter(nn.Module):
    """Takes pictures (colour, the game's own lean and 1 where there is one, how solid it is) whose sides are multiples of 32."""

    def __init__(self, wide=(16, 48, 96, 160, 256), deep=(1, 2, 3, 5, 3)):
        super().__init__()
        self.wide, self.deep = wide, deep
        self.first = near(7, wide[0])
        self.fine = near(wide[0], wide[0])
        self.smaller = nn.ModuleList(
            nn.Sequential(nn.Conv2d(a, b, 2, stride=2, bias=False), nn.BatchNorm2d(b)) for a, b in zip(wide, wide[1:])
        )
        self.down = nn.ModuleList(
            nn.Sequential(*(Mix(w) if level else Near(w) for _ in range(d))) for level, (w, d) in enumerate(zip(wide[1:], deep[1:]))
        )
        self.larger = nn.ModuleList(nn.Conv2d(b, a, 1) for a, b in zip(wide, wide[1:]))
        self.up = nn.ModuleList([near(wide[0], wide[0]), Near(wide[1])] + [Mix(w) for w in wide[2:-1]])
        self.each = nn.Conv2d(wide[0], EACH, 3, padding=1)
        self.kinds = nn.Conv2d(wide[2], KINDS, 1)
        self.look = nn.Conv2d(wide[-1], 1, 1)
        self.whole = nn.Sequential(nn.Linear(2 * wide[-1], 256), nn.ReLU(), nn.Dropout(0.2), nn.Linear(256, KINDS))

    def forward(self, x):
        x = self.fine(self.first(x * 2 - 1))
        seen = [x]
        for smaller, down in zip(self.smaller, self.down):
            x = down(smaller(x))
            seen.append(x)
        share = torch.softmax(self.look(x).flatten(2), 2)
        whole = self.whole(torch.cat([(x.flatten(2) * share).sum(2), x.mean((2, 3))], 1))
        for level in range(len(self.larger) - 1, -1, -1):
            x = seen[level] + F.interpolate(self.larger[level](x), scale_factor=2, mode="bilinear", align_corners=False)
            x = self.up[level](x)
            if level == 2:
                kinds = self.kinds(x)
        return self.each(x), kinds, whole


if __name__ == "__main__":
    net = Matter()
    print(sum(p.numel() for p in net.parameters()), [tuple(v.shape) for v in net(torch.rand(2, 7, 256, 256))])
