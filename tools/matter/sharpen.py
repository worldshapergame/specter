"""Teaches the upscaler (finer.py) on the scans that tiles.py cut: shrinks them as games do, and has it find the way back.

python tools/matter/sharpen.py <out folder> [steps] [pictures a step]

What a texture does not show cannot be known, only drawn as it would be. A network that is taught to be wrong by as little
as possible draws the mean of all that could be there, and that is a blur. So a second one, the judge, learns to tell what
was drawn from what is real, and the first learns to be taken for real by it. Both see the colours and the height at once,
so that the edges of both lie in the same place. It makes way for games as train.py does, and goes on where it was."""

import copy
import json
import math
import pathlib
import subprocess
import sys
import threading
import time

import numpy as np
import torch
import torch.nn.functional as F

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import bake
import finer
from bake import linear, screen
from train import AWAY, wanted

SIZE, TILE = 384, 512
# So many tiles are on the card at once, and so many of them are others after each step
POOL, FRESH = 2400, 4
# When the judge is asked for the first time
ALONE = 4000


class Tiles:
    """Pieces of the scans; those on the card are changed for others all the time."""

    def __init__(self, device, back=False):
        self.device = device
        self.all = np.load(bake.SCANS / "tiles.npy", mmap_mode="r")
        lines = json.loads((bake.SCANS / "tiles.json").read_text(encoding="utf-8"))
        groups = sorted({bake.number(line["name"]) for line in lines})
        np.random.default_rng(4).shuffle(groups)
        held = set(groups[: len(groups) // 30])
        mine = [i for i, line in enumerate(lines) if (bake.number(line["name"]) in held) == back]
        # People's skins are many pictures of the same few people
        often = np.array([0.35 if lines[i]["name"].startswith("human") else 1.0 for i in mine])
        self.mine, self.often = np.array(mine), often / often.sum()
        self.leans = np.array([line["leans"] for line in lines], np.float32)
        self.dice = np.random.default_rng(int(time.time()) if not back else 3)
        self.held = torch.empty((POOL if not back else 96, TILE, TILE, 5), dtype=torch.uint8, device=device)
        self.known = torch.empty(len(self.held), device=device)
        self.next, self.ready = 0, None
        for _ in range(0, len(self.held), 32):
            self.load(32), self.take()

    def load(self, count):
        which, quarter = self.dice.choice(self.mine, count, p=self.often), self.dice.integers(0, 5, count)
        self.ready = np.stack([self.all[i, q] for i, q in zip(which, quarter)]), self.leans[which]

    def take(self):
        tiles, known = (torch.from_numpy(part) for part in self.ready)
        at = (torch.arange(len(tiles)) + self.next) % len(self.held)
        self.held[at], self.known[at] = tiles.to(self.device), known.to(self.device)
        self.next = (self.next + len(tiles)) % len(self.held)

    def change(self):
        """Puts in those that were read meanwhile, and lets the next ones be read."""
        if getattr(self, "reader", None):
            self.reader.join()
            self.take()
        self.reader = threading.Thread(target=self.load, args=(FRESH,))
        self.reader.start()


class Maker(bake.Baker):
    """Pictures as fine as they should be, and the textures that games would have of them."""

    def __init__(self, tiles):
        self.tiles, self.size, self.device = tiles, SIZE, tiles.device
        line = torch.arange(SIZE, device=self.device) + 0.5
        self.y, self.x = torch.meshgrid(line, line, indexing="ij")
        self.light = bake.LIGHT.to(self.device)[None, :, None, None]

    def cut(self, count, plain):
        """Pieces of the tiles, each turned by quarters and mirrored: light, and height in pixels."""
        d = self.device
        which = torch.randint(len(self.tiles.held), (count,), device=d) if not plain else torch.arange(count, device=d)
        at = torch.randint(TILE - SIZE + 1, (2, count), device=d) if not plain else torch.zeros((2, count), dtype=torch.long, device=d)
        line = torch.arange(SIZE, device=d)
        y, x = torch.meshgrid(line, line, indexing="ij")
        if not plain:
            swap, left, up = (torch.rand((3, count), device=d) < 0.5)[:, :, None, None]
            y, x = y[None].expand(count, -1, -1), x[None].expand(count, -1, -1)
            x, y = torch.where(left, SIZE - 1 - x, x), torch.where(up, SIZE - 1 - y, y)
            x, y = torch.where(swap, y, x), torch.where(swap, x, y)
        picked = self.tiles.held[which[:, None, None], at[0][:, None, None] + y, at[1][:, None, None] + x]
        color = linear(picked[..., :3].float() / 255).permute(0, 3, 1, 2)
        high = picked[..., 3].float() + picked[..., 4].float() * 256
        high = torch.where(high >= 32768, high - 65536, high) / 1024
        return color, high[:, None], self.tiles.known[which][:, None, None, None]

    @torch.no_grad()
    def made(self, count, plain=False):
        color, high, known = self.cut(count, plain)
        layer = {"color": color, "metal": torch.zeros_like(high), "rough": torch.ones_like(high)}
        if not plain:
            # Another thing beside or on it, with a sharp edge; then marks and letters: where nothing is to be made up
            share = ((self.shapes(count) * 0.7 + 0.5).clamp(0, 1) * self.chance(count, 0.3)).float()
            layer["color"] = color + (color.roll(1, 0) - color) * share
            high = high + (high.roll(1, 0) - high) * share
            known = known * known.roll(1, 0)
            flat = self.chance(count, 0.12)
            mean = layer["color"].mean((2, 3), keepdim=True)
            layer["color"] = torch.where(flat, mean.expand_as(color), layer["color"])
            high = torch.where(flat, 0 * high, high)
            paper = self.chance(count, 0)
            for others in (0.3, 0.15):
                self.drawn(layer, paper, others)
            # Light that was painted in: of the height, and wide and soft
            slope = self.slope_of(high)
            toward = torch.cat([self.any(count, -0.6, 0.6), self.any(count, -0.9, 0.4)], 1)
            shone = (1 + (slope * toward).sum(1, keepdim=True)).clamp(0.2, 2)
            light = 1 + (shone - 1) * self.any(count) * self.chance(count, 0.5)
            layer["color"] = layer["color"] * light * torch.exp(self.noise(count, 2, octaves=2) * self.any(count, 0, 0.3))
        color = layer["color"]
        fine = self.graded(color) if not plain else screen(color)
        return fine, self.shrunk(fine, plain), high, known

    def shrunk(self, fine, plain):
        """The texture a game would have: small, by whatever its makers shrank it with, and packed. The clean one too."""
        count, d, by = len(fine), self.device, finer.FINER
        clean = screen(F.avg_pool2d(linear(fine), by)).clamp(0, 1)
        if plain:
            return self.packed(clean).clamp(0, 1), clean
        # (blurred a little or sharpened before, on the screen's curve or as light)
        wide = torch.exp(self.any(count, math.log(0.5), math.log(3.2)))[:, 0]
        line = torch.arange(-8, 9, device=d)[None].float()
        bell = torch.exp(-0.5 * (line / wide[:, 0]) ** 2)
        bell = (bell / bell.sum(1, keepdim=True))[:, None].repeat_interleave(3, 0)
        soft = F.pad(fine.reshape(1, -1, SIZE, SIZE), (8, 8, 8, 8), mode="reflect")
        soft = F.conv2d(F.conv2d(soft, bell[:, :, None], groups=3 * count), bell[:, :, :, None], groups=3 * count).reshape(fine.shape)
        small = F.avg_pool2d(torch.where(self.chance(count, 0.7), soft, fine), by)
        other = F.interpolate(fine, scale_factor=1 / by, mode="bicubic", antialias=True, align_corners=False)
        small = torch.where(self.chance(count, 0.3), other, small)
        small = small + (small - F.avg_pool2d(F.pad(small, (1, 1, 1, 1), mode="replicate"), 3, 1)) * self.any(count, 0, 1) * self.chance(count, 0.3)
        small = small + torch.randn_like(small) * self.any(count, 0, 0.02) * self.chance(count, 0.3)
        small = small.clamp(0, 1)
        return torch.where(self.chance(count, 0.85), self.packed(small), small).clamp(0, 1), clean


def given(small, dice=None):
    """What the network is told of textures whose own lean nobody knows."""
    n, _, h, w = small.shape
    rest = torch.full((n, finer.GIVEN - 3, h, w), 0.5, device=small.device)
    rest[:, 2], rest[:, 3] = 0.5, 1.0
    rest[:, 4] = torch.rand((n, h, w), device=small.device, generator=dice)
    return torch.cat([small, rest], 1)


def slopes(high):
    """How a height leans, for the judge: differences between neighbours, as large as the picture."""
    pad = F.pad(high, (0, 1, 0, 1), mode="replicate")
    return torch.cat([pad[..., :-1, 1:] - high, pad[..., 1:, :-1] - high], 1)


def seen(color, high, between, known):
    """What the judge sees: colours, how it leans if that is known, and the texture itself between its pixels."""
    return torch.cat([color * 2 - 1, (slopes(high) * 1.5).clamp(-2, 2) * known, (color - between) * 4], 1)


def octaves(picture):
    """How strong what is in a picture is at each size, the finest first."""
    out = []
    for _ in range(4):
        small = F.avg_pool2d(picture, 2)
        out.append((picture - F.interpolate(small, scale_factor=2, mode="bilinear", align_corners=False)).float().std((1, 2, 3)))
        picture = small
    return torch.stack(out, 1)


@torch.no_grad()
def tried(net, maker, out, step):
    """How it does on scans it never saw; and some of them to look at: between the pixels, drawn, real."""
    dice = torch.Generator(maker.device).manual_seed(1)
    fine, (small, clean), high, known = maker.made(64, plain=True)
    color, mine = [torch.cat(parts) for parts in zip(*(net(given(part, dice)) for part in small.split(16)))]
    between = F.interpolate(small, scale_factor=4, mode="bicubic", align_corners=False)
    back = lambda x: screen(F.avg_pool2d(linear(x.clamp(0, 1)), 4))
    sharp = lambda x, y: (octaves(x) / octaves(y).clamp(min=1e-4)).median(0).values[:3].tolist()
    sure = known[:, 0, 0, 0] > 0.5
    say = lambda values: " ".join(f"{v:.2f}" for v in values)
    print(f"  {step}: strength by size {say(sharp(color, fine))} (smoothed {say(sharp(between, fine))}), of the leaning "
          f"{say(sharp(slopes(mine)[sure], slopes(high)[sure]))}; shrunk again {(back(color) - clean).abs().mean() * 255:.2f} of 255 off, "
          f"the texture {(small - clean).abs().mean() * 255:.2f}", flush=True)  # fmt: skip
    lit = lambda h: (0.6 + (slopes(h) * torch.tensor([0.7, 0.5], device=h.device)[None, :, None, None]).sum(1, keepdim=True)).clamp(0, 1).expand(-1, 3, -1, -1)
    rows = [torch.cat([between[i], color[i], fine[i], lit(mine[i : i + 1])[0], lit(high[i : i + 1])[0]], 2)[:, 64:320] for i in range(0, 60, 8)]
    picture = (torch.cat(rows, 1).clamp(0, 1) * 255).byte().permute(1, 2, 0).cpu().numpy()
    bake_image(picture).save(out / f"seen{step}.png")


def bake_image(values):
    from PIL import Image

    return Image.fromarray(values)


def main():
    """Learns in a process of its own, so that all of the card is free again as soon as a game wants it."""
    if "--go" not in sys.argv:
        out = pathlib.Path(sys.argv[1])
        out.mkdir(parents=True, exist_ok=True)
        while True:
            while wanted(out):
                time.sleep(20)
            ended = subprocess.run([sys.executable, *sys.argv, "--go"]).returncode
            if ended != AWAY:
                sys.exit(ended)
    sys.argv.remove("--go")
    learn()


def learn():
    out, steps = pathlib.Path(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else 60000
    count = int(sys.argv[3]) if len(sys.argv) > 3 else 12
    torch.backends.cudnn.benchmark = True
    device = "cuda"
    maker, test = Maker(Tiles(device)), Maker(Tiles(device, back=True))
    net, judge = finer.Finer().to(device), finer.Judge().to(device)
    slow = copy.deepcopy(net).eval()
    best = torch.optim.AdamW(net.parameters(), lr=4e-4, betas=(0.9, 0.99), weight_decay=1e-4)
    best2 = torch.optim.AdamW(judge.parameters(), lr=2e-4, betas=(0.5, 0.99), weight_decay=1e-4)
    parts_of = {"net": net, "slow": slow, "judge": judge, "best": best, "best2": best2}
    first, sums, since, began = 0, {}, 0, time.time()
    if (out / "state.pt").exists():
        state = torch.load(out / "state.pt", map_location=device)
        first = state["step"]
        for name, part in parts_of.items():
            part.load_state_dict(state[name])
        del state
    torch.manual_seed(16 + first)
    half = lambda: torch.autocast("cuda", torch.bfloat16)

    def keep():
        torch.save({name: part.state_dict() for name, part in parts_of.items()} | {"step": step}, out / "state.new")
        (out / "state.new").replace(out / "state.pt")

    for step in range(first + 1, steps + 1):
        far = min(1, step / 500) * (0.05 + 0.95 * (0.5 + 0.5 * math.cos(math.pi * step / steps)))
        for group in best.param_groups:
            group["lr"] = (4e-4 if step <= ALONE else 2e-4) * far
        for group in best2.param_groups:
            group["lr"] = 2e-4 * far
        maker.tiles.change()
        fine, (small, clean), high, known = maker.made(count)
        between = F.interpolate(small, scale_factor=4, mode="bilinear", align_corners=False)
        with half():
            color, mine = net(given(small))
        color, mine = color.float(), mine.float()
        judged = step > ALONE
        # The edges of a picture know too little of what is beyond
        inside = lambda x: x[..., 16:-16, 16:-16]
        off = lambda a, b: inside(a - b).abs().mean()
        lean = (inside(slopes(mine) - slopes(high)).abs() * known).mean()
        loss = {"color": off(color, fine), "lean": lean, "high": (inside(mine - high).abs() * known).mean()}
        # (shrunk again it is the texture, but for what packing did to that)
        shrunk = lambda by: (F.avg_pool2d(inside(color), by) - F.avg_pool2d(inside(fine), by)).abs().mean()
        loss["back"] = shrunk(4 if step % 2 else 16)
        real = fake = None
        if judged:
            real, fake = seen(fine, high, between, known), seen(color, mine, between, known)
            with half():
                says, felt = judge(fake)
                with torch.no_grad():
                    true, felt_true = judge(real)
            # (better taken for real than the real one is)
            loss["judge"] = sum(F.softplus(t.float() - s.float()).mean() for s, t in zip(says, true)) / 2
            loss["felt"] = sum((a.float() - b.float()).abs().mean() / b.float().abs().mean().clamp(min=1e-3) for a, b in zip(felt, felt_true)) / len(felt)
            weigh = {"color": 1.0, "lean": 0.4, "high": 0.2, "back": 4.0, "judge": 0.06, "felt": 0.25}
        else:
            weigh = {"color": 1.0, "lean": 0.5, "high": 0.3, "back": 1.0}
        all_ = sum(weigh[name] * value for name, value in loss.items())
        best.zero_grad(set_to_none=True)
        all_.backward()
        torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
        best.step()
        if judged or step > ALONE - 1000:
            real = seen(fine, high, between, known) if real is None else real
            fake = seen(color, mine, between, known) if fake is None else fake
            with half():
                true, false = judge(real)[0], judge(fake.detach())[0]
            wrong = sum(F.softplus(s.float() - t.float()).mean() for s, t in zip(false, true)) / 2
            best2.zero_grad(set_to_none=True)
            wrong.backward()
            best2.step()
            loss["wrong"] = wrong
        with torch.no_grad():
            share = min(0.999, step / (step + 100))
            for a, b in zip(slow.parameters(), net.parameters()):
                a.lerp_(b, 1 - share)
        for name, value in loss.items():
            sums[name] = sums.get(name, 0) + value.detach()
        since += 1
        if step % 200 == 0:
            took = (time.time() - began) / since
            print(step, " ".join(f"{name} {value.item() / since:.4f}" for name, value in sums.items()), f"{took * 1000:.0f} ms", flush=True)
            sums, since, began = {}, 0, time.time()
        if step % 2000 == 0 or step == steps:
            keep()
            torch.save({"net": slow.state_dict(), "shape": net.shape}, out / "net.pt")
            tried(slow, test, out, step)
            began = time.time()
        if step % 20 == 0 and wanted(out):
            keep()
            print(step, "making way", flush=True)
            maker.tiles.reader.join()
            sys.exit(AWAY)


if __name__ == "__main__":
    main()
