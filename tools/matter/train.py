"""Teaches the recogniser on the scans, dressed up as game textures by bake.py.

python tools/matter/train.py <out folder> [steps] [pictures a step]

Every few thousand steps it is tried on scans it never saw and on the textures for tuning; the sealed ones stay shut.
It makes way for games: while one runs, or while there is a file `hold` in the out folder, it keeps what it has on disk
and leaves the card alone. Started again after a stop, it goes on where it was."""

import copy
import json
import math
import pathlib
import subprocess
import sys
import time

import numpy as np
import torch
import torch.nn.functional as F

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import bake
import net as nets
import pick
import score


# How a run says that it left because the card is wanted
AWAY = 3


def split(each):
    lean = torch.tanh(each[:, :2])
    return lean, torch.sigmoid(each[:, 2:3]), each[:, 3:4], each[:, 4:5], each[:, 5:6]


def right_kinds(logits, kinds):
    """Any of the kinds that fit is as good; where none is known nothing is learned."""
    known = kinds.sum(1) > 0.5
    share = (torch.log_softmax(logits.float(), 1) + torch.log(kinds.clamp(1e-6, 1))).logsumexp(1)
    return -(share * known).sum() / known.sum().clamp(min=1)


def slopes(x):
    return x[..., :, 1:] - x[..., :, :-1], x[..., 1:, :] - x[..., :-1, :]


def losses(out, made):
    each, kinds, whole = out
    each = each.float()
    lean, rough, metal, height, light = split(each)
    told = made["known"][:, 1:]
    mean = lambda off: (off.abs() * told).mean()
    # (where a patch is sharply leaning is as important as where it is flat)
    loss = {"lean": 4 * mean(lean - made["lean"]), "rough": 3 * mean(rough - made["rough"])}
    loss["metal"] = F.binary_cross_entropy_with_logits(metal, made["metal"], weight=made["there"])
    true = made["height"]
    # (a picture where nobody knows all of it teaches nothing about that)
    known = (made["known"][:, :1].amin((2, 3), keepdim=True) > 0.5).float()
    true = (true - true.mean((2, 3), keepdim=True)) / (true.std((2, 3), keepdim=True) + 0.5) * known
    mine = (height - height.mean((2, 3), keepdim=True)) * known
    loss["height"] = F.smooth_l1_loss(mine, true, beta=0.3)
    a, b = mine, true
    for _ in range(4):
        loss["height"] = loss["height"] + 0.5 * sum((p - q).abs().mean() for p, q in zip(slopes(a), slopes(b)))
        a, b = F.avg_pool2d(a, 2), F.avg_pool2d(b, 2)
    loss["light"] = mean(light - made["light"])
    loss["kinds"] = right_kinds(kinds, made["kinds"])
    loss["whole"] = right_kinds(whole, made["main"])
    return loss


def worked_on(made):
    """What the network is given: for some the lean too, as from a game's own bump map; and how solid each place is, which
    some games keep to themselves."""
    image, count = made["image"], len(made["image"])
    there = (torch.rand(count, 1, 1, 1, device=image.device) < 0.3).float()
    solid = torch.where(torch.rand(count, 1, 1, 1, device=image.device) < 0.9, made["solid"], torch.ones_like(made["solid"]))
    return given(torch.cat([image, solid], 1), made["lean"] * there, there)


def given(image, lean=0.0, there=0.0):
    """Colours and how solid it is, put together with the lean, for those where it is there."""
    rest = torch.zeros_like(image[:, :3])
    rest[:, :2], rest[:, 2:] = lean, there
    return torch.cat([image[:, :3], rest / 2 + 0.5, image[:, 3:]], 1)


def ready(image, most=512):
    """A texture as the network wants it: sides that are multiples of 32, the longer one between 256 and `most`."""
    width, height = image.size
    scale = min(most / max(width, height), max(1, 256 / max(width, height)))
    size = [max(32, round(side * scale / 32) * 32) for side in (width, height)]
    by = 1 if scale == 1 else 2 if scale > 1 else 4
    parts = [np.array(part.resize(size, by)) for part in (image.convert("RGB"), image.getchannel("A"))]
    return torch.from_numpy(np.dstack(parts)).float().permute(2, 0, 1) / 255


def game_textures(sealed):
    found = pick.textures(score.DATA / "game")
    right = score.labels(sealed)
    return right, {t: ready(pick.picture(score.DATA / "game", t, any(map(pick.see_through, found[t])))) for t in right}


def learned(folder, device="cuda"):
    """The network that was taught there."""
    kept = torch.load(pathlib.Path(folder) / "net.pt", map_location=device)
    net = nets.Matter(kept["wide"], kept["deep"]).to(device).eval()
    net.load_state_dict(kept["net"])
    return net


def asked(net, values, device):
    """The answers for one texture, which is taken to repeat."""
    m = nets.MARGIN
    x = F.pad(values[None].to(device), (m, m, m, m), mode="circular")
    each, kinds, whole = net(given(x))
    return each[..., m:-m, m:-m], kinds[..., m // 4 : -m // 4, m // 4 : -m // 4], whole


@torch.no_grad()
def named(net, textures, device):
    """The kind of each texture, as chances."""
    net.eval()
    answers = {}
    for texture, values in textures.items():
        _, kinds, whole = asked(net, values, device)
        answers[texture] = (0.5 * torch.softmax(whole[0].float(), 0) + 0.5 * torch.softmax(kinds[0].float(), 0).mean((1, 2))).cpu()
    return answers


@torch.no_grad()
def unseen(net, baker, held):
    """How it does on scans it never saw: each alone, with light painted in."""
    net.eval()
    state = torch.get_rng_state(), torch.cuda.get_rng_state()
    torch.manual_seed(5)
    sums, kinds_right, kinds_all = {}, 0, 0
    for start in range(0, len(held), 32):
        which = torch.tensor(held[start : start + 32], device=baker.device)
        made = baker.batch(len(which), which=which, mixed=False)
        each, _, whole = net(given(torch.cat([made["image"], made["solid"]], 1)))
        lean, rough, metal, height, _ = split(each.float())
        normal = lambda l: torch.cat([l, (1 - (l * l).sum(1, keepdim=True)).clamp(min=0.04).sqrt()], 1)
        cos = F.cosine_similarity(normal(lean), normal(made["lean"])).clamp(-1, 1)
        flat = lambda h: F.normalize((h - h.mean((2, 3), keepdim=True)).flatten(1), dim=1)
        agree = (flat(height) * flat(made["height"])).sum(1)
        some, told = (made["height"].std((1, 2, 3)) > 0.3) & (made["known"][:, 0].amin((1, 2)) > 0.5), made["known"][:, 1].amin((1, 2)) > 0.5
        values = {
            "rough": (rough - made["rough"]).abs().mean((1, 2, 3)), "angle": torch.rad2deg(torch.arccos(cos)).mean((1, 2)),
            "flat angle": torch.rad2deg(torch.arccos(normal(made["lean"])[:, 2].clamp(-1, 1))).mean((1, 2)),
            "metal": ((metal > 0) == (made["metal"] > 0.5)).float().mean((1, 2, 3)),
        }  # fmt: skip
        for name, value in values.items():
            sums.setdefault(name, []).append(value[told])
        sums.setdefault("height", []).append(agree[some])
        sure = baker.scans.kinds[which].amax(1)
        has = sure.sum(1) > 0
        kinds_right += (sure[torch.arange(len(which)), whole.argmax(1)] > 0)[has].sum().item()
        kinds_all += has.sum().item()
    torch.set_rng_state(state[0]), torch.cuda.set_rng_state(state[1])
    out = {name: torch.cat(value).mean().item() for name, value in sums.items()}
    return out | {"kind": kinds_right / kinds_all}


def wanted(out):
    """Whether something else needs the card."""
    if (out / "hold").exists():
        return True
    running = subprocess.run(["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True).stdout.lower()
    return any(game in running for game in ("gmod_win64.exe", "gmod.exe", "hl2.exe", "javaw.exe"))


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
    out, steps = pathlib.Path(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else 40000
    count = int(sys.argv[3]) if len(sys.argv) > 3 else 48
    torch.manual_seed(16)
    torch.backends.cudnn.benchmark = True
    device = "cuda"
    baker = bake.Baker(bake.Scans(device))
    torch.cuda.empty_cache()
    right, textures = game_textures(sealed=False)
    net = nets.Matter().to(device)
    print(f"{sum(p.numel() for p in net.parameters()) / 1e6:.2f} million numbers, {len(baker.scans.held)} scans kept back", flush=True)
    slow = copy.deepcopy(net).eval()
    strong = [p for p in net.parameters() if p.dim() > 1]
    weak = [p for p in net.parameters() if p.dim() <= 1]
    best = torch.optim.AdamW([{"params": strong, "weight_decay": 0.05}, {"params": weak, "weight_decay": 0}], lr=2e-3)
    pace = torch.optim.lr_scheduler.LambdaLR(best, lambda s: min(1, (s + 1) / 1000) * (0.01 + 0.99 * (0.5 + 0.5 * math.cos(math.pi * s / steps))))
    scaler, sums, since, began, first = torch.amp.GradScaler(), {}, 0, time.time(), 0
    parts_of = {"net": net, "slow": slow, "best": best, "pace": pace, "scaler": scaler}
    if (out / "state.pt").exists():
        state = torch.load(out / "state.pt", map_location=device)
        first = state["step"]
        for name, part in parts_of.items():
            part.load_state_dict(state[name])
        torch.manual_seed(16 + first)
        del state

    def keep_state():
        torch.save({name: part.state_dict() for name, part in parts_of.items()} | {"step": step}, out / "state.new")
        (out / "state.new").replace(out / "state.pt")

    for step in range(first + 1, steps + 1):
        net.train()
        made = baker.batch(count)
        with torch.autocast("cuda", torch.float16):
            result = net(worked_on(made))
        parts = losses(result, made)
        best.zero_grad(set_to_none=True)
        scaler.scale(sum(parts.values())).backward()
        scaler.unscale_(best)
        torch.nn.utils.clip_grad_norm_(net.parameters(), 2)
        scaler.step(best), scaler.update(), pace.step()
        with torch.no_grad():
            keep = min(0.9995, step / (step + 100))
            for a, b in zip(slow.state_dict().values(), net.state_dict().values()):
                a.lerp_(b, 1 - keep) if a.is_floating_point() else a.copy_(b)
        for name, value in parts.items():
            sums[name] = sums.get(name, 0) + value.detach()
        since += 1
        if step % 1000 == 0:
            print(step, f"{(time.time() - began) / (step - first) * 1000:.0f} ms", " ".join(f"{k} {v.item() / since:.3f}" for k, v in sums.items()), f"{torch.cuda.max_memory_reserved() / 2**30:.1f} GB", flush=True)
            sums, since = {}, 0
            keep_state()
        if step % 40 == 0 and wanted(out):
            keep_state()
            print(step, "making way", flush=True)
            sys.exit(AWAY)
        if step % 5000 == 0 or step == steps:
            answers = {t: bake.KINDS[int(a.argmax())] for t, a in named(slow, textures, device).items()}
            good = sum(answers[t] in kinds for t, kinds in right.items()) / len(right)
            for name, held in (("scans", baker.scans.held), ("things", baker.scans.held_worn)):
                print(f"  unseen {name}:", " ".join(f"{k} {v:.3f}" for k, v in unseen(slow, baker, held).items()), flush=True)
            print(f"  tuning textures {good:.3f}", flush=True)
            torch.save({"net": slow.state_dict(), "wide": net.wide, "deep": net.deep, "step": step}, out / "net.pt")
    (out / "answers.json").write_text(json.dumps(answers))
    score.by_kind(answers, right)


if __name__ == "__main__":
    main()
