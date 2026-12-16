"""Makes pictures that look like game textures out of the scans that make.py listed, all on the graphics card.

A game's texture is seldom a clean scan: light is painted into it, it is small and was packed into few colours, paint
lies on the metal, rust shows through, and a frame and its pane share one picture. Everything here works on a whole
batch at once. What is known of each pixel comes along: where it leans, how rough and how high it is, whether it is
metal, how much light was painted in, and its kind."""

import json
import math
import pathlib

import numpy as np
import torch
import torch.nn.functional as F

KINDS = "mpwsbclgfrevkaui"
SCANS = pathlib.Path("datasets/scans")
# The scans are kept on the card this wide: wider, they would leave no room for the learning
WIDE = 384
# How often each kind is the main one in a picture: about as games have them, the rare ones lifted
SHARES = dict(m=0.08, p=0.19, w=0.11, s=0.12, b=0.06, c=0.05, l=0.07, g=0.04, f=0.13, r=0.06, e=0.04, v=0.04, k=0.06,
              a=0.04, u=0.005, i=0.02)  # fmt: skip
LIGHT = torch.tensor([0.2126, 0.7152, 0.0722])


def linear(x):
    return torch.where(x <= 0.04045, x / 12.92, ((x.clamp(min=0) + 0.055) / 1.055) ** 2.4)


def screen(x):
    return torch.where(x <= 0.0031308, x * 12.92, 1.055 * x.clamp(min=1e-6) ** (1 / 2.4) - 0.055)


# How often a picture begins with what a model wears rather than with a scan, if there is one of that kind
WORN = 0.35
WORN_OF = {"k": 0.8, "f": 0.5}
# How often a picture is laid out in pieces, as the picture of a whole thing is
PIECES = dict(m=0.3, p=0.4, w=0.25, f=0.4, r=0.5, k=0.2, a=0.2, g=0.1)

# How often a picture has holes, and how often all of it lets light through
HOLES = dict(v=0.6, m=0.25, p=0.15)
CLEAR = dict(g=0.6)


def number(name):
    """Scans that show one thing in several colours share this, so that none is learned from and tested on at once."""
    name = name.split("/")[0] if not name.startswith("haven/") else name
    return name.rstrip("ABCDEFGHIJKL") if name[:1] != "h" else name


class Scans:
    def __init__(self, device, kept_back=0.1):
        self.device = device
        read = lambda name: json.loads((SCANS / name).read_text(encoding="utf-8"))
        scans, things = read("scans.json"), read("things.json")
        self.scans, self.count = len(scans), len(scans) + len(things)
        lines = scans + things
        self.levels = [torch.empty((len(lines), WIDE >> i, WIDE >> i, 9), dtype=torch.uint8, device=device) for i in range(3)]
        for first, name, count in ((0, "scans.npy", len(scans)), (len(scans), "things.npy", len(things))):
            pictures = np.load(SCANS / name, mmap_mode="r")
            for start in range(0, count, 64):
                end = min(start + 64, count)
                part = torch.from_numpy(np.array(pictures[start:end])).to(device)
                values = F.interpolate(part.permute(0, 3, 1, 2).float(), size=(WIDE, WIDE), mode="bilinear", antialias=True)
                for level in range(3):
                    values = F.avg_pool2d(values, 2) if level else values
                    self.levels[level][first + start : first + end] = values.round().byte().permute(0, 2, 3, 1)
        self.deep = torch.tensor([line["deep"] for line in lines], device=device).clamp(0, 0.2)
        # Of some nobody knows how high each place is, of some not even where it leans
        self.known = torch.tensor([[line.get("known", True), line.get("leans", True)] for line in lines], device=device)
        self.worn = torch.arange(len(lines), device=device) >= len(scans)
        # Sheets that are called metal, but are under paint all over, are painted
        bare = self.levels[2][..., 8].float().mean((1, 2)) / 255 > 0.4
        kinds_of = []
        for place, line in enumerate(lines):
            if place >= len(scans):
                kinds_of.append(line["kinds"])
            else:
                kinds = "p" if line["kinds"] == "m" and not bare[place] else line["kinds"]
                kinds_of.append([kinds, kinds])
        # What each is made of where it is metal, and where it is not
        self.kinds = torch.zeros((len(lines), 2, 16), device=device)
        for place, both in enumerate(kinds_of):
            for which, kinds in enumerate(both):
                for kind in kinds:
                    self.kinds[place, which, KINDS.index(kind)] = 1
        # Which kinds fit a place is kept as one number: a row of this list. The first 16 are the single kinds
        self.sets = torch.cat([torch.eye(16, device=device), torch.unique(self.kinds.flatten(0, 1), dim=0)])
        self.set_of = (self.kinds[:, :, None] == self.sets[None, None]).all(3).int().argmax(2).float()
        back = set()
        # (what people wear is drawn by itself, so that the others stay the same ones)
        for human in (False, True):
            groups = sorted({number(line["name"]) for line in lines if line["name"].startswith("human ") == human})
            np.random.default_rng(16).shuffle(groups)
            back |= set(groups[: int(len(groups) * kept_back)])
        held = {i for i, line in enumerate(lines) if number(line["name"]) in back}
        self.held = sorted(i for i in held if i < len(scans))
        self.held_worn = sorted(i for i in held if i >= len(scans))
        self.of, self.worn_of = {}, {}
        for place, both in enumerate(kinds_of):
            if place in held:
                continue
            if place < len(scans):
                if both[0]:
                    self.of.setdefault(both[0][0], []).append(place)
            else:
                for kind in set(both[0] + both[1]):
                    self.worn_of.setdefault(kind, []).append(place)
        self.of["rust"] = [i for i in self.of["p"] if "ust" in lines[i]["name"]]
        self.of = {kind: torch.tensor(places, device=device) for kind, places in self.of.items()}
        self.worn_of = {kind: torch.tensor(places, device=device) for kind, places in self.worn_of.items() if len(places) > 5}

    def pick(self, kind, count):
        places = self.of[kind]
        return places[torch.randint(len(places), (count,), device=self.device)]

    def take(self, which, size, zoom, turn, at):
        """`which` scans, each turned and moved; zoom is how many of a scan's pixels lie on one pixel of the result."""
        count = len(which)
        out = torch.empty((count, size, size, 9), device=self.device)
        line = torch.arange(size, device=self.device) - size / 2 + 0.5
        y, x = torch.meshgrid(line, line, indexing="ij")
        cos, sin = torch.cos(turn) * zoom, torch.sin(turn) * zoom
        u = cos[:, None, None] * x - sin[:, None, None] * y + at[:, 0, None, None] * WIDE
        v = sin[:, None, None] * x + cos[:, None, None] * y + at[:, 1, None, None] * WIDE
        level = (zoom.clamp(min=1).log2() + 0.25).floor().clamp(0, 2).long()
        for l in range(3):
            mine = (level == l).nonzero()[:, 0]
            if len(mine) == 0:
                continue
            n, all_ = WIDE >> l, self.levels[l]
            a, b = u[mine] / (1 << l) - 0.5, v[mine] / (1 << l) - 0.5
            a0, b0 = a.floor(), b.floor()
            fa, fb = (a - a0)[..., None], (b - b0)[..., None]
            a0, b0 = a0.long() % n, b0.long() % n
            a1, b1 = (a0 + 1) % n, (b0 + 1) % n
            w = which[mine][:, None, None]
            top = all_[w, b0, a0].float() * (1 - fa) + all_[w, b0, a1].float() * fa
            low = all_[w, b1, a0].float() * (1 - fa) + all_[w, b1, a1].float() * fa
            out[mine] = top * (1 - fb) + low * fb
        out = out.permute(0, 3, 1, 2) / 255
        lean = (out[:, 3:5] - 128 / 255) * 2
        c, s = torch.cos(turn)[:, None, None], torch.sin(turn)[:, None, None]
        lean = torch.stack([c * lean[:, 0] + s * lean[:, 1], -s * lean[:, 0] + c * lean[:, 1]], 1)
        slope = lean / (1 - (lean * lean).sum(1, keepdim=True)).clamp(min=0.04).sqrt()
        height = out[:, 6:7] * (self.deep[which] * WIDE / zoom)[:, None, None, None]
        return {"color": linear(out[:, :3]), "slope": slope, "rough": out[:, 5:6], "height": height, "open": out[:, 7:8],
                "metal": out[:, 8:9]}  # fmt: skip


class Baker:
    def __init__(self, scans, size=256):
        self.scans, self.size, self.device = scans, size, scans.device
        line = torch.arange(size, device=self.device) + 0.5
        self.y, self.x = torch.meshgrid(line, line, indexing="ij")
        self.shares = torch.tensor([SHARES[k] for k in KINDS], device=self.device)
        self.pieced = torch.tensor([PIECES.get(k, 0) for k in KINDS], device=self.device)
        self.holed = torch.tensor([HOLES.get(k, 0.08) for k in KINDS], device=self.device)
        self.clear = torch.tensor([CLEAR.get(k, 0.04) for k in KINDS], device=self.device)
        self.light = LIGHT.to(self.device)[None, :, None, None]

    def any(self, count, low=0.0, high=1.0):
        """One random number for each picture."""
        return (torch.rand(count, device=self.device) * (high - low) + low)[:, None, None, None]

    def chance(self, count, share):
        return self.any(count) < share

    def noise(self, count, cells, channels=1, octaves=3, stretch=(1, 1)):
        """Soft hills of about -1 to 1, `cells` of them across."""
        total = torch.zeros((count, channels, self.size, self.size), device=self.device)
        for octave in range(octaves):
            grid = [max(2, round(cells * s * 2**octave)) for s in stretch]
            if min(grid) > self.size / 6:
                break
            small = torch.randn((count, channels, grid[0] + 3, grid[1] + 3), device=self.device)
            # (a cell more on each side, so that none of the edges shows)
            wide = [round(self.size * (g + 3) / g) for g in grid]
            skip = [round(self.size / g) for g in grid]
            big = F.interpolate(small, size=wide, mode="bicubic")
            total += big[..., skip[0] : skip[0] + self.size, skip[1] : skip[1] + self.size] * 0.5**octave
        return total * 0.7

    def slope_of(self, height):
        """How a height in pixels leans: towards where it falls."""
        right = (torch.roll(height, -1, 3) - torch.roll(height, 1, 3)) / 2
        down = (torch.roll(height, -1, 2) - torch.roll(height, 1, 2)) / 2
        right[..., 0], right[..., -1] = right[..., 1], right[..., -2]
        down[..., 0, :], down[..., -1, :] = down[..., 1, :], down[..., -2, :]
        return torch.cat([-right, -down], 1)

    def add_height(self, layer, more):
        layer["height"] = layer["height"] + more
        layer["slope"] = layer["slope"] + self.slope_of(more)

    def scan(self, which):
        count = len(which)
        # (what a model wears is seen as a whole, or half of it)
        worn = self.scans.worn[which]
        zoom = torch.exp(torch.rand(count, device=self.device) * torch.where(worn, math.log(3), math.log(8)) + math.log(0.5))
        quarter = torch.randint(4, (count,), device=self.device) * (math.pi / 2)
        free = ((torch.rand(count, device=self.device) < 0.15) & ~worn) * (torch.rand(count, device=self.device) - 0.5)
        layer = self.scans.take(which, self.size, zoom, quarter + free, torch.rand((count, 2), device=self.device))
        # (a scan that hangs or lies mirrored is as good)
        flip = torch.rand(count, device=self.device) < 0.5
        for name, values in layer.items():
            turned = values.flip(3)
            if name == "slope":
                turned = turned * torch.tensor([-1.0, 1.0], device=self.device)[None, :, None, None]
            layer[name] = torch.where(flip[:, None, None, None], turned, values)
        bare, rest = self.scans.set_of[which][:, :, None, None, None].unbind(1)
        layer["kind"] = torch.where(layer["metal"] > 0.5, bare, rest)
        layer["known"] = self.scans.known[which][:, :, None, None].expand(-1, -1, self.size, self.size).float()
        return layer

    def hue(self, count, vivid, bright):
        """Random colours, some gray."""
        turn = torch.rand((count, 1), device=self.device) * 6
        pure = (torch.abs((turn + torch.tensor([0, 4, 2], device=self.device)) % 6 - 3) - 1).clamp(0, 1)
        vivid, bright = vivid[:, :, 0, 0], bright[:, :, 0, 0]
        return ((1 - vivid + vivid * pure) * bright)[:, :, None, None]

    def metalwork(self, count):
        """Panels with seams, rows of rivets and slats: what is done to metal sheets, as a height in pixels."""
        s = self.size
        across = torch.rand(count, device=self.device)[:, None, None] < 0.5
        a, b = torch.where(across, self.x, self.y), torch.where(across, self.y, self.x)
        one = lambda low, high: self.any(count, low, high)[:, 0]
        step, begin = one(s * 0.2, s * 1.2), one(0, s)
        off = lambda at, start, period: ((at - start + period / 2) % period) - period / 2
        seam = off(a, begin, step)
        wide, deep = one(0.7, 3), one(0.5, 4) * torch.sign(one(-3, 1))
        height = deep * torch.exp(-((seam / wide) ** 2))
        step2, begin2 = one(s * 0.3, s * 2), one(0, s)
        cross = off(b, begin2, step2)
        height = height + deep * torch.exp(-((cross / wide) ** 2)) * (one(0, 1) < 0.6)
        big = one(1.2, 5)
        row, along = seam.abs() - big * one(1.5, 4), off(b, one(0, s), big * one(4, 14))
        rivets = (1 - (row**2 + along**2) / big**2).clamp(min=0).sqrt() * big * one(0.3, 0.9)
        height = height + rivets * (one(0, 1) < 0.5)
        period = one(6, 40)
        phase = ((a - begin) / period) % 1
        slats = torch.where(one(0, 1) < 0.5, (phase * 1.25).clamp(max=1) * (phase < 0.9), torch.sin(phase * 2 * math.pi) * 0.5)
        region = (b > one(-s, s * 0.5)) & (b < one(s * 0.5, s * 2))
        what = one(0, 1)
        height = height + slats * period * one(0.1, 0.4) * (region | (what < 0.12)) * (what < 0.35)
        return height[:, None]

    def painted(self, count, plastic):
        """A coat of paint over metal (or a thing of plastic, where `plastic`), worn or not."""
        plain = self.chance(count, 0.3)
        layer = self.scan(torch.where(torch.rand(count, device=self.device) < 0.6, self.scans.pick("m", count), self.scans.pick("p", count)))
        keep = torch.where(plain | plastic, 0.0, self.any(count, 0.2, 1))
        layer["slope"], layer["height"] = layer["slope"] * keep, layer["height"] * keep
        layer["open"] = 1 - (1 - layer["open"]) * keep
        tone = self.hue(count, self.any(count) ** 1.5, self.any(count, 0.15, 1) ** 2 * 0.8 + 0.01)
        gray = (layer["color"] * self.light).sum(1, keepdim=True)
        gray = gray / gray.mean((2, 3), keepdim=True).clamp(min=0.01)
        stain = torch.exp(self.noise(count, 4) * self.any(count, 0, 0.25) + self.noise(count, 40, octaves=1) * self.any(count, 0, 0.06))
        layer["color"] = tone * (1 + (gray - 1) * self.any(count, 0, 0.5) * keep) * stain
        layer["rough"] = (self.any(count, 0.2, 0.75) + 0.08 * self.noise(count, 5)).expand_as(layer["rough"]).clamp(0.05, 1)
        layer["metal"] = torch.zeros_like(layer["metal"])
        work = self.metalwork(count)
        soft = self.noise(count, 3, octaves=2) * self.any(count, 2, 14)
        self.add_height(layer, torch.where(plastic, torch.where(self.chance(count, 0.4), work, soft), work * self.chance(count, 0.75)))
        layer["kind"] = torch.where(plastic, float(KINDS.index("r")), float(KINDS.index("p"))).expand_as(layer["rough"])
        # Outdoors it goes dull: dirt and rust run down it, and gather round about
        rust = torch.tensor([0.16, 0.075, 0.035], device=self.device)[None, :, None, None] * torch.exp(0.5 * self.noise(count, 2, octaves=1))
        runs = self.noise(count, 5, octaves=3, stretch=(0.4, 5)) * self.any(count, 0.3, 1.2) + self.noise(count, 3, octaves=4) * self.any(count, 0, 1)
        runs = ((runs - self.any(count, -0.5, 1)) * self.any(count, 0.5, 2)).clamp(0, 1) * self.any(count, 0.2, 0.9)
        runs = runs * ~plastic * self.chance(count, 0.5)
        layer["color"] = layer["color"] + (rust * self.any(count, 0.3, 1.5) - layer["color"]) * runs
        layer["rough"] = layer["rough"] + (0.85 - layer["rough"]) * runs
        # Wear: rust or bare metal where the noise and the edges say so
        under = self.scan(torch.where(torch.rand(count, device=self.device) < 0.7, self.scans.pick("rust", count), self.scans.pick("m", count)))
        high = layer["height"] - F.avg_pool2d(layer["height"], 9, 1, 4)
        worn = self.noise(count, 6, octaves=4) + high * self.any(count, 0, 0.8) - self.any(count, 0.4, 2.4)
        worn = (worn * self.any(count, 3, 12)).clamp(0, 1) * ~plastic * self.chance(count, 0.7)
        under["kind"] = torch.where(under["metal"].mean((1, 2, 3), keepdim=True) > 0.5, float(KINDS.index("m")), layer["kind"])
        return self.blend(layer, under, worn)

    def joinery(self, count):
        """Mouldings round panels, boards beside each other and slats: how doors and furniture are made, as a height in
        pixels."""
        one = lambda low, high: self.any(count, low, high)[:, 0]
        inside, wide, deep = self.shapes(count)[:, 0], one(1.5, 7), one(1, 5) * torch.sign(one(-1, 1))
        # (a groove or a bead round each panel, and the panel itself a little lower or higher)
        height = deep * torch.exp(-((inside / wide) ** 2)) + one(-4, 4) * ((inside / wide + 1) / 2).clamp(0, 1)
        upright = torch.rand(count, device=self.device)[:, None, None] < 0.6
        along = torch.where(upright, self.x, self.y) - one(0, self.size)
        boards = one(0.08, 0.4) * self.size
        off = ((along / boards + 0.5) % 1 - 0.5) * boards
        height = height - one(1, 5) * torch.exp(-((off / one(0.8, 2.5)) ** 2)) * (one(0, 1) < 0.35)
        slats = one(7, 30)
        height = height + (along / slats % 1) * slats * one(0.1, 0.35) * (one(0, 1) < 0.12)
        return height[:, None]

    def furniture(self, count):
        """Wood that somebody worked on: stained, varnished or under paint, which may have come off here and there."""
        layer = self.scan(self.scans.pick("w", count))
        gray = (layer["color"] * self.light).sum(1, keepdim=True)
        gray = gray / gray.mean((2, 3), keepdim=True).clamp(min=0.01)
        bare = {name: values.clone() for name, values in layer.items()}
        paint = self.chance(count, 0.5)
        # Stain goes into the wood: darker, and mostly redder
        stain = torch.exp(-self.any(count, 0, 1.8) * (1 + self.any(count, 0, 0.6) * torch.tensor([-0.6, 0.1, 0.7], device=self.device)[None, :, None, None]))
        tone = self.hue(count, self.any(count) ** 1.5 * 0.8, self.any(count, 0.1, 1) ** 1.5 * 0.85 + 0.01)
        coat = tone * (1 + (gray - 1) * self.any(count, 0, 0.35)) * torch.exp(self.noise(count, 4) * self.any(count, 0, 0.2))
        layer["color"] = torch.where(paint, coat, layer["color"] * stain)
        keep = torch.where(paint, self.any(count, 0.1, 0.8), self.any(count, 0.2, 1))
        layer["slope"], layer["height"] = layer["slope"] * keep, layer["height"] * keep
        layer["open"] = 1 - (1 - layer["open"]) * keep
        smooth = self.any(count, 0.2, 0.75) + 0.06 * self.noise(count, 5)
        layer["rough"] = torch.where(self.chance(count, 0.7), smooth, layer["rough"]).clamp(0.05, 1)
        work = self.joinery(count) * self.chance(count, 0.75)
        self.add_height(layer, work), self.add_height(bare, work)
        high = layer["height"] - F.avg_pool2d(layer["height"], 9, 1, 4)
        worn = self.noise(count, 6, octaves=4, stretch=(0.5, 2)) + high * self.any(count, 0, 0.6) - self.any(count, 0.4, 2.4)
        return self.blend(layer, bare, (worn * self.any(count, 3, 12)).clamp(0, 1) * self.chance(count, 0.5))

    def skin(self, count):
        layer = {}
        tone = torch.tensor([[0.62, 0.36, 0.25]], device=self.device) ** self.any(count, 0.7, 2.2)[:, :, 0, 0]
        red = self.noise(count, 5, octaves=2) * 0.15
        layer["color"] = tone[:, :, None, None] * torch.exp(torch.cat([0.4 * red, -red, -red], 1) + 0.05 * self.noise(count, 50, octaves=1))
        layer["height"] = self.noise(count, 3, octaves=3) * self.any(count, 3, 20)
        layer["slope"] = self.slope_of(layer["height"])
        layer["rough"] = (0.45 + 0.08 * self.noise(count, 6)).clamp(0.2, 0.8)
        layer["open"], layer["metal"] = torch.ones_like(layer["rough"]), torch.zeros_like(layer["rough"])
        layer["kind"] = torch.full_like(layer["rough"], KINDS.index("k"))
        layer["known"] = torch.ones_like(layer["slope"])
        return layer

    def pane(self, count):
        """Glass as games paint it: dark or pale, with a soft picture of the sky in it."""
        layer = {}
        tone = self.hue(count, self.any(count, 0, 0.5), self.any(count, 0.03, 0.7)) * torch.tensor([0.85, 1.0, 1.1], device=self.device)[None, :, None, None]
        slant = (self.x * self.any(count, -1, 1)[:, 0] + self.y * self.any(count, -1, 1)[:, 0])[:, None] / self.size
        streak = (torch.sin(slant * self.any(count, 2, 20) + self.any(count, 0, 6)) * self.any(count, 1, 4)).clamp(0, 1)
        layer["color"] = tone * torch.exp(self.noise(count, 2, octaves=2) * self.any(count, 0.05, 0.5) + streak * self.any(count, 0, 0.6))
        one = torch.ones_like(slant)
        layer["height"], layer["slope"] = 0 * one, torch.cat([0 * one, 0 * one], 1)
        layer["rough"], layer["open"], layer["metal"] = one * self.any(count, 0.02, 0.15), one, 0 * one
        layer["kind"] = torch.full_like(layer["rough"], KINDS.index("g"))
        layer["known"] = torch.ones_like(layer["slope"])
        return layer

    def blend(self, under, over, share):
        """`over` covers so much of `under`. Of the kinds, the one that covers more than half is seen."""
        out = {}
        for name in ("color", "slope", "rough", "height", "open", "metal", "known"):
            out[name] = under[name] + (over[name] - under[name]) * share
        out["kind"] = torch.where(share > 0.5, over["kind"], under["kind"])
        return out

    def layer(self, kinds):
        """One material for each picture, of the wanted kind (a number into KINDS)."""
        count = len(kinds)
        which = torch.zeros(count, dtype=torch.long, device=self.device)
        for i, kind in enumerate(KINDS):
            mine = (kinds == i).nonzero()[:, 0]
            if len(mine) and kind in self.scans.of:
                which[mine] = self.scans.pick(kind, len(mine))
            if len(mine) and kind in self.scans.worn_of:
                places = self.scans.worn_of[kind]
                some = mine[torch.rand(len(mine), device=self.device) < WORN_OF.get(kind, WORN)]
                which[some] = places[torch.randint(len(places), (len(some),), device=self.device)]
        self.which = which
        layer = self.scan(which)
        layer["kind"] = layer["kind"].clone()
        worn = self.scans.worn[which]
        made = torch.rand(count, device=self.device) + worn * 9
        is_ = lambda kind: kinds == KINDS.index(kind)
        groups = [
            ((is_("p") | is_("r")) & (made < 0.65), lambda mine: self.painted(len(mine), is_("r")[mine][:, None, None, None])),
            (is_("w") & (made < 0.45), lambda mine: self.furniture(len(mine))),
            (is_("k") & ~worn, lambda mine: self.skin(len(mine))),
            (is_("g") & ~worn, lambda mine: self.pane(len(mine))),
        ]
        for wanted, make in groups:
            mine = wanted.nonzero()[:, 0]
            if len(mine):
                for name, values in make(mine).items():
                    layer[name][mine] = values
        # Cloth falls in folds, and metal gets worked
        folds = self.noise(count, 2, octaves=3, stretch=(1, 3)) * self.any(count, 4, 25)
        folds = torch.where(self.chance(count, 0.5), folds, self.noise(count, 3, octaves=3) * self.any(count, 4, 25))
        self.add_height(layer, folds * ((is_("f") & ~worn)[:, None, None, None] & self.chance(count, 0.5)))
        self.add_height(layer, self.metalwork(count) * ((is_("m") & ~worn)[:, None, None, None] & self.chance(count, 0.5)))
        return layer

    def shapes(self, count):
        """How far each pixel lies inside the nearest of a few rounded boxes, in pixels: bands, frames, plates, discs."""
        s, best = self.size, None
        band = torch.rand(count, device=self.device)[:, None, None]
        for each in range(3):
            one = lambda low, high: self.any(count, low, high)[:, 0]
            cx, cy, hx, hy = one(0, s), one(0, s), one(s * 0.04, s * 0.45), one(s * 0.04, s * 0.45)
            hx, hy = torch.where(band < 0.3, 9.0 * s, hx), torch.where((band > 0.3) & (band < 0.5), 9.0 * s, hy)
            even = band > 0.85
            hy = torch.where(even, hx, hy)
            round_ = torch.where(even, hx, torch.minimum(hx, hy) * one(0, 0.4))
            qx, qy = (self.x - cx).abs() - hx + round_, (self.y - cy).abs() - hy + round_
            inside = round_ - (qx.clamp(min=0) ** 2 + qy.clamp(min=0) ** 2 + 1e-6).sqrt() - torch.maximum(qx, qy).clamp(max=0)
            there = one(0, 1) < (1.0 if each == 0 else 0.5)
            inside = torch.where(there, inside, torch.full_like(inside, -9.0 * s))
            best = inside if best is None else torch.maximum(best, inside)
        return best[:, None]

    def pieces(self, layer, which):
        """Lays `which` out in pieces, as the picture of a whole thing is: plates, sleeves and lids side by side, each a
        little of its own colour and round in its own way, with nothing in between."""
        count, s = len(which), self.size
        at = torch.arange(count, device=self.device)[:, None, None]

        def cuts(*many):
            """Places from 0 to 1 that part a side in one to five, for each of `many`: its edges, in order."""
            inner = torch.rand((*many, 4), device=self.device)
            inner = torch.where(inner < torch.rand((*many, 1), device=self.device), inner * 0 + 1, torch.rand_like(inner))
            return torch.cat([torch.zeros((*many, 1), device=self.device), inner.sort(-1).values, torch.ones((*many, 1), device=self.device)], -1)

        down, over = cuts(count), cuts(count, 6)
        x, y = self.x[None] / s, self.y[None] / s
        row = ((y[..., None] >= down[:, None, None]).sum(-1) - 1).expand(count, -1, -1)
        mine = over[at, row]
        column = (x[..., None] >= mine).sum(-1) - 1
        of = lambda all_, place: all_.gather(-1, place[..., None])[..., 0]
        top, low = down[at, row], down[at, row + 1]
        left, right = of(mine, column), of(mine, column + 1)
        dice = torch.rand((count, 6, 6, 8), device=self.device)[at, row, column]
        wide, high = (right - left) * s, (low - top) * s
        u, v = (x - left) / (right - left).clamp(min=1e-3) * 2 - 1, (y - top) / (low - top).clamp(min=1e-3) * 2 - 1
        gap = self.any(count, 0.5, 8)[:, 0]
        boxed = torch.minimum((1 - u.abs()) * wide, (1 - v.abs()) * high) / 2 - gap
        disc = (1 - (u * u + v * v).sqrt()) * torch.minimum(wide, high) / 2 - gap
        # (sleeves and hoods have soft outlines)
        ragged = self.noise(count, 4, octaves=2)[:, 0] * self.any(count, 0, 12)[:, 0] * self.chance(count, 0.4)[:, 0]
        inside = torch.where(dice[..., 0] < 0.2, disc, boxed + ragged - ragged.abs().mean((1, 2), keepdim=True))[:, None]
        share = (inside + 0.5).clamp(0, 1)
        # Each is round along or across, or not at all
        hump = torch.where(dice[..., 1] < 0.35, 1 - u * u, torch.where(dice[..., 1] < 0.6, 1 - v * v, torch.zeros_like(u)))
        thick = torch.where(dice[..., 1] < 0.35, wide, high) * dice[..., 2] * 0.35
        edge = (inside / self.any(count, 1, 6)).clamp(0, 1) * self.any(count, 0, 4)
        tone = torch.exp((dice[..., 3] - 0.6)[:, None] * self.any(count, 0, 2.5) + (dice[..., 4:7].permute(0, 3, 1, 2) - 0.5) * self.any(count, 0, 1.2) * self.chance(count, 0.4))
        back = self.any(count)
        mean = layer["color"].mean((2, 3), keepdim=True)
        back = torch.where(back < 0.45, 0 * mean, torch.where(back < 0.6, 0 * mean + 0.16, torch.where(back < 0.7, 0 * mean + 0.9, mean * self.any(count, 0.1, 1))))
        laid = {"color": (layer["color"] * tone).clamp(max=1.5), "rough": layer["rough"]}
        laid = laid | {"height": layer["height"] * share, "slope": layer["slope"] * share, "open": 1 - (1 - layer["open"]) * share}
        self.add_height(laid, (hump * thick)[:, None] * share + edge)
        laid["color"] = back + (laid["color"] - back) * share
        for name, values in laid.items():
            layer[name] = torch.where(which[:, None, None, None], values, layer[name])
        # How much is known of it stays, and so does its kind: the empty places are never looked at
        layer["between"] = torch.where(which[:, None, None, None], 1 - share, torch.zeros_like(share))

    def holes(self, layer, main):
        """How much of each place is there at all: crowns of trees and bushes, gratings and fences, things cut out of their
        picture. `main`: how much each kind fits what most of it is."""
        count, s = len(main), self.size
        one = lambda low, high: self.any(count, low, high)[:, 0]
        leaves = main[:, KINDS.index("v")][:, None, None, None] > 0
        sheet = (main[:, KINDS.index("m")] + main[:, KINDS.index("p")])[:, None, None, None] > 0
        cut = torch.rand(count, device=self.device)[:, None, None, None] < (main * self.holed).amax(1)[:, None, None, None]
        # Leaves: a few round heaps, ragged where they end and with gaps in them; under them there may be a trunk
        heap = None
        for _ in range(4):
            across, down = one(0.1, 0.5) * s, one(0.1, 0.45) * s
            off = 1 - (((self.x - one(0.15, 0.85) * s) / across) ** 2 + ((self.y - one(0.2, 0.8) * s) / down) ** 2).sqrt()
            heap = off if heap is None else torch.maximum(heap, off)
        fine, gaps = self.noise(count, self.size / 5, octaves=1), self.noise(count, 14, octaves=2)
        crown = heap[:, None] * self.any(count, 1, 4) + fine * self.any(count, 0.4, 2) + gaps * self.any(count, 0.2, 1) + self.any(count, -0.4, 0.8)
        middle = one(0.3, 0.7) * s + self.noise(count, 2, octaves=2)[:, 0] * s * 0.03
        trunk = torch.minimum(one(0.008, 0.04) * s - (self.x - middle).abs(), self.y - one(0.4, 0.7) * s)[:, None]
        trunk = torch.where(self.chance(count, 0.4) & leaves & cut, trunk, -torch.ones_like(trunk))
        deep = torch.exp((fine * 0.5 + gaps * 0.6) * self.any(count, 0.2, 1) * (leaves & cut))
        brown = torch.tensor([0.11, 0.075, 0.05], device=self.device)[None, :, None, None] * self.any(count, 0.4, 2)
        layer["color"] = torch.where((trunk > 0) & (crown < 0), brown * deep, layer["color"] * deep)
        # Bars: across each other or not, upright or aslant
        turn = torch.where(one(0, 1) < 0.5, torch.zeros_like(one(0, 1)), torch.full_like(one(0, 1), math.pi / 4))
        a, b = torch.cos(turn) * self.x + torch.sin(turn) * self.y, torch.cos(turn) * self.y - torch.sin(turn) * self.x
        period, thick = one(8, 70), one(0.12, 0.5)
        bars = lambda along: (thick / 2 - (along / period % 1 - 0.5).abs()) * period
        grate = torch.where(one(0, 1) < 0.7, torch.maximum(bars(a), bars(b)), bars(a))[:, None]
        grate = torch.maximum(grate, (one(0, 0.08) * s - torch.minimum(torch.minimum(self.x, s - self.x), torch.minimum(self.y, s - self.y)))[:, None])
        ragged = (self.noise(count, 4, octaves=4) + self.any(count, 0, 1)) * 12
        shape = torch.where(self.chance(count, 0.7), self.shapes(count), ragged)
        inside = torch.where(leaves, torch.maximum(crown * 4, trunk), torch.where(sheet & self.chance(count, 0.65), grate, shape))
        solid = torch.where(cut, (inside + 0.5).clamp(0, 1), torch.ones_like(inside))
        # (a picture with hardly anything in it teaches nothing)
        return torch.where(solid.mean((1, 2, 3), keepdim=True) < 0.1, torch.ones_like(solid), solid)

    def drawn(self, layer, paper, others):
        """Stripes, plates and rows of letters in another colour, flat on what is there."""
        count = len(paper)
        inside = self.shapes(count)
        one = lambda low, high: self.any(count, low, high)[:, 0]
        slant = torch.where(one(0, 1) < 0.5, self.x + self.y, torch.where(one(0, 1) < 0.5, self.x, self.y))
        stripes = ((slant / one(6, 60)) % 1 < one(0.3, 0.7))[:, None]
        line = one(5, 24)
        row, letter = (self.y / line) % 1, torch.floor(self.x / (line * one(0.25, 0.6)))
        dice = torch.frac(torch.sin(letter * 12.9898 + torch.floor(self.y / line) * 78.233 + one(0, 99)) * 43758.5453).abs()
        part = torch.frac(torch.sin(torch.floor(self.x / (line * 0.12)) * 4.1 + torch.floor(self.y / (line * 0.15)) * 9.7 + one(0, 99)) * 9351.7).abs()
        letters = ((row > 0.2) & (row < 0.8) & (dice > 0.2) & (part > 0.35))[:, None]
        what = self.any(count)
        mark = (inside > 0) & torch.where(what < 0.4, letters, torch.where(what < 0.65, stripes, torch.ones_like(stripes)))
        mark = F.avg_pool2d(F.pad(mark.float(), (1, 1, 1, 1), mode="replicate"), 3, 1)
        share = mark * self.any(count, 0.5, 1) * torch.where(paper, self.chance(count, 0.8), self.chance(count, others))
        tone = self.hue(count, self.any(count), self.any(count, 0.02, 0.9))
        gray = (layer["color"] * self.light).sum(1, keepdim=True)
        gray = gray / gray.mean((2, 3), keepdim=True).clamp(min=0.01)
        layer["color"] = layer["color"] + (tone * (0.7 + 0.3 * gray) - layer["color"]) * share
        # (paint covers the shine of the metal under it)
        bare = layer["metal"] * share
        layer["metal"] = layer["metal"] - bare
        layer["rough"] = layer["rough"] + (0.5 - layer["rough"]) * bare

    def printed(self, layer, paper):
        """Pictures of something else, with an edge round them or not: flat on the paper they are on."""
        count, s = len(paper), self.size
        edge = self.any(count, 0, 0.15) * s * self.chance(count, 0.6)
        x, y = self.x[None, None], self.y[None, None]
        top, low = self.any(count, 0, 0.3) * s * self.chance(count, 0.5), self.any(count, 0.6, 1) * s
        inside = torch.minimum(torch.minimum(x, s - x) - edge, torch.minimum(y - top, low - y) - edge)
        share = (inside + 0.5).clamp(0, 1) * paper * self.chance(count, 0.6)
        # (what is in the pictures is what the others here are made of, and soft shapes of any colour)
        shown = layer["color"].roll(1, 0) * torch.exp(self.noise(count, 3, channels=3) * self.any(count, 0.1, 1.5))
        shown = shown / shown.mean((1, 2, 3), keepdim=True).clamp(min=0.02) * self.any(count, 0.05, 0.6)
        layer["color"] = layer["color"] + (shown.clamp(0, 1) - layer["color"]) * share

    def lit(self, layer):
        """The colours with light painted in, and how much of it, as a logarithm."""
        count = len(layer["color"])
        slope = layer["slope"]
        up = 1 / (1 + (slope * slope).sum(1, keepdim=True)).sqrt()
        # Where the light in the picture comes from: mostly from above
        turn = self.any(count, -1, 1) * self.any(count, 0, 1) * math.pi - math.pi / 2
        flat = self.any(count, 0.2, 1.2)
        toward = torch.cat([torch.cos(turn) * flat, torch.sin(turn) * flat], 1)
        shone = ((slope * toward).sum(1, keepdim=True) + 1).clamp(min=0) * up / (1 + flat * flat).sqrt() * (1 + flat * flat).sqrt()
        soft = self.any(count, 0.3, 1)
        share = torch.where(self.chance(count, 0.08), 0.0, self.any(count, 0.4, 1.1))
        # Hollows are darker: from the scan, and from the height round about
        hollow = sum(F.avg_pool2d(F.pad(layer["height"], (r, r, r, r), mode="replicate"), 2 * r + 1, 1) - layer["height"] for r in (2, 8))
        dark = layer["open"] ** self.any(count, 0.5, 2) * torch.exp(-hollow.clamp(-2, 8) * self.any(count, 0, 0.25))
        light = (soft + (1 - soft) * shone) * dark
        wide = self.noise(count, 2, octaves=2) * self.any(count, 0, 0.3) + (self.y[None, None] / self.size - 0.5) * self.any(count, -0.5, 0.5)
        light = torch.exp(light.clamp(min=0.02).log() * share + wide * share)
        # Metal shows its surroundings: a few soft lights and a horizon, blurred as rough as it is
        env = 0.35 + 0.65 * torch.sigmoid((-slope[:, 1:] + self.any(count, -0.5, 0.5)) * 3 / (layer["rough"] + 0.15))
        sheen = torch.exp(self.noise(count, 2, octaves=2, stretch=(1, 2)) * self.any(count, 0, 0.7))
        mirrored = torch.exp((env * sheen).clamp(min=0.02).log() * self.any(count, 0.3, 1.2))
        light = light * (1 + (mirrored - 1) * layer["metal"])
        spot = torch.exp(-((slope - toward / 2) ** 2).sum(1, keepdim=True) / (0.02 + layer["rough"] ** 4)) * (1 - layer["rough"]) ** 2
        color = layer["color"] * light + spot * self.any(count, 0, 0.5) * self.chance(count, 0.3)
        gray = lambda c: (c * self.light).sum(1, keepdim=True).clamp(min=2e-3)
        return color, (gray(color) / gray(layer["color"])).log().clamp(-3, 3)

    def graded(self, color):
        """The artist's hand: brightness, contrast, colour."""
        count = len(color)
        gray = (color * self.light).sum(1, keepdim=True)
        color = (gray + (color - gray) * self.any(count, 0.4, 1.4)).clamp(min=0)
        color = color * torch.exp(self.any(count, -0.6, 0.6)) * torch.exp(torch.randn((count, 3, 1, 1), device=self.device) * 0.08)
        return screen(color).clamp(0, 1) ** self.any(count, 0.75, 1.35)

    def packed(self, image):
        """Four colours for each 4x4 pixels, as games store them."""
        n, c, h, w = image.shape
        blocks = image.reshape(n, c, h // 4, 4, w // 4, 4).permute(0, 2, 4, 1, 3, 5).reshape(-1, c, 16)
        mean = blocks.mean(2, keepdim=True)
        off = blocks - mean
        axis = off[torch.arange(len(off), device=off.device), :, (off * off).sum(1).argmax(1)]
        axis = F.normalize(axis + 1e-4, dim=1)[..., None]
        along = (off * axis).sum(1, keepdim=True)
        low, high = along.amin(2, keepdim=True), along.amax(2, keepdim=True)
        few = torch.tensor([31.0, 63.0, 31.0], device=off.device)[None, :, None]
        ends = [((mean + axis * e).clamp(0, 1) * few).round() / few for e in (low, high)]
        share = (((along - low) / (high - low).clamp(min=1e-4)) * 3).round() / 3
        out = ends[0] + (ends[1] - ends[0]) * share
        return out.reshape(n, h // 4, w // 4, c, 4, 4).permute(0, 3, 1, 4, 2, 5).reshape(n, c, h, w)

    @torch.no_grad()
    def batch(self, count, kinds=None, which=None, mixed=True):
        """Pictures and what is known of them. With `which`, those scans are taken as they are, only lit and packed."""
        if which is not None:
            layer = self.scan(which)
        else:
            kinds = torch.multinomial(self.shares, count, replacement=True) if kinds is None else kinds
            layer = self.layer(kinds)
            which = self.which
        if mixed:
            other = self.layer(torch.multinomial(self.shares, count, replacement=True))
            inside = self.shapes(count)
            # Some covers are patches with ragged edges rather than shapes
            ragged = self.chance(count, 0.25)
            patches = (self.noise(count, 4, octaves=4) + layer["height"] / (layer["height"].amax((2, 3), keepdim=True) + 1) - self.any(count, 0, 1.6)) * 8
            inside = torch.where(ragged, patches, inside)
            share = (inside * 0.7 + 0.5).clamp(0, 1) * self.chance(count, 0.5)
            bevel = self.any(count, 1, 8)
            step = (inside / bevel).clamp(0, 1) * self.any(count, -8, 8) * self.chance(count, 0.7) * ~ragged
            for each in (layer, other):
                each["height"] = each["height"] - each["height"].mean((2, 3), keepdim=True)
            layer = self.blend(layer, other, share)
            self.add_height(layer, step * (share > 0))
            paper = (layer["kind"] == KINDS.index("a")).float().mean((1, 2, 3), keepdim=True) > 0.3
            # (paper has whole pictures on it)
            self.printed(layer, paper)
            for others in (0.25, 0, 0):
                self.drawn(layer, paper, others)
            fill = F.one_hot(layer["kind"][:, 0, ::8, ::8].round().long(), len(self.scans.sets)).float().mean((1, 2))
            likely = (self.scans.sets[fill.argmax(1)] * self.pieced).amax(1) * ~self.scans.worn[which]
            self.pieces(layer, torch.rand(count, device=self.device) < likely)
        fill = F.one_hot(layer["kind"][:, 0, ::8, ::8].round().long(), len(self.scans.sets)).float().mean((1, 2))
        most = self.scans.sets[fill.argmax(1)]
        solid = self.holes(layer, most) if mixed else torch.ones_like(layer["rough"])
        color, light = self.lit(layer)
        if "between" in layer:
            # (nothing is painted into what lies between the pieces)
            color, light = color + (layer["color"] - color) * layer["between"], light * (1 - layer["between"])
        image = self.graded(color)
        # What is drawn where nothing is: black, white, about the same colour, or what would be there
        back, there = self.any(count), (solid > 0.5).float()
        mean = (image * there).sum((2, 3), keepdim=True) / there.sum((2, 3), keepdim=True).clamp(min=1)
        back = torch.where(back < 0.35, 0 * image, torch.where(back < 0.45, 0 * image + 1, torch.where(back < 0.7, mean.expand_as(image), image)))
        image = back + (image - back) * solid
        # (nothing is known of what is not there, and of how high the rest is too little)
        told = layer["known"] * torch.cat([there.amin((2, 3), keepdim=True).expand_as(there), there], 1)
        clear = torch.rand(count, device=self.device) < (most * self.clear).amax(1) * mixed
        clear = torch.where(clear[:, None, None, None], (self.any(count, 0.05, 0.9) * (1 + 0.15 * self.noise(count, 3, octaves=2))).clamp(0.02, 1), 1.0)
        up = 1 / (1 + (layer["slope"] ** 2).sum(1, keepdim=True)).sqrt()
        known = [layer["slope"] * up, layer["rough"], layer["metal"], layer["height"], light, told, there, solid * clear]
        known = torch.cat(known, 1)
        # Which kinds are right for every 4x4 pixels, and how much of the picture each set of kinds fills
        sets, held = layer["kind"][:, 0, 1::4, 1::4].round().long(), there[:, 0, 1::4, 1::4, None]
        fill = (F.one_hot(sets, len(self.scans.sets)) * held).sum((1, 2)) / held.sum((1, 2)).clamp(min=1)
        main = self.scans.sets[fill.argmax(1)] * (fill.amax(1, keepdim=True) > 0.3)
        # Small pictures, drawn larger than they are, and packed ones
        few = torch.rand(count, device=self.device)
        for share, down in ((0.15, 4), (0.3, 2)):
            mine = (few < share).nonzero()[:, 0] if down == 4 else ((few >= 0.15) & (few < 0.45)).nonzero()[:, 0]
            if len(mine) == 0:
                continue
            shrink = lambda v: F.interpolate(self.maybe_packed(F.avg_pool2d(v, down)) if v is image_part else F.avg_pool2d(v, down), scale_factor=down, mode="bilinear")
            image_part = image[mine]
            image[mine] = shrink(image_part)
            known[mine] = shrink(known[mine])
        full = (few >= 0.45).nonzero()[:, 0]
        image[full] = self.maybe_packed(image[full])
        return {"image": image.clamp(0, 1), "lean": known[:, :2], "rough": known[:, 2:3], "metal": known[:, 3:4], "height": known[:, 4:5],
                "light": known[:, 5:6], "known": known[:, 6:8], "there": known[:, 8:9], "solid": known[:, 9:10],
                "kinds": (self.scans.sets[sets] * held).permute(0, 3, 1, 2), "main": main}  # fmt: skip

    def maybe_packed(self, image):
        return torch.where(self.chance(len(image), 0.7), self.packed(image), image)


if __name__ == "__main__":
    import sys

    from PIL import Image

    torch.manual_seed(int(sys.argv[2]) if len(sys.argv) > 2 else 1)
    baker = Baker(Scans(sys.argv[3] if len(sys.argv) > 3 else "cuda"))
    made = baker.batch(48)
    print("".join(KINDS[k] for k in made["main"].argmax(1).tolist()))
    for name, values in made.items():
        print(name, tuple(values.shape), f"{values.min().item():.2f} to {values.max().item():.2f}", bool(values.isfinite().all()))
    height = made["height"]
    height = (height - height.amin((2, 3), keepdim=True)) / (height.amax((2, 3), keepdim=True) - height.amin((2, 3), keepdim=True) + 1)
    lean = torch.cat([made["lean"] / 2 + 0.5, torch.ones_like(height)], 1)
    rest = torch.cat([made["rough"], made["metal"], made["solid"]], 1)
    rows = torch.cat([made["image"], lean, rest, height.expand(-1, 3, -1, -1)], 2)
    sheet = torch.cat([torch.cat(list(rows[i : i + 12]), 2) for i in (0, 12)], 1)
    sheet = F.avg_pool2d(sheet[None], 2)[0].clamp(0, 1)
    Image.fromarray((sheet.permute(1, 2, 0).cpu().numpy() * 255).astype(np.uint8)).save(sys.argv[1])
