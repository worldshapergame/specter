"""Finds how much each piece of evidence counts beside what the recogniser sees in a texture, and scores all of it.

python tools/matter/weigh.py <folder of train.py's net.pt, or - for the evidence alone> [--sealed]

Evidence is how the game draws a surface and where it is used, never what it is called. How much each piece tells is
learned from the thousands of materials of the installed game that state a physics type: that is often wrong or missing,
but right often enough to count with. It is only asked here, and never when a texture is recognised. Labelled textures
are kept out of that."""

import collections
import json
import pathlib
import sys

import numpy as np
import torch
import torch.nn.functional as F

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import bake
import pick
import score
import train

# What the game's physics types say
TYPES = {
    "metal": "mp", "metal_box": "mp", "metalpanel": "mp", "metalgrate": "mp", "metalvent": "mp", "solidmetal": "mp", "metal_barrel": "p",
    "metalvehicle": "p", "chain": "m", "chainlink": "m", "weapon": "mp", "canister": "p", "popcan": "p", "metal_bouncy": "mp",
    "computer": "r", "combine_metal": "mp", "metalpanel_": "mp", "car": "p", "strider": "p", "gunship": "p", "roller": "mp",
    "wood": "w", "wood_box": "w", "wood_crate": "w", "wood_plank": "w", "wood_furniture": "w", "wood_panel": "w", "wood_solid": "w",
    "wood_lowdensity": "w", "concrete": "s", "concrete_block": "s", "rock": "s", "boulder": "s", "stone": "s", "asphalt": "s", "gravel": "es",
    "brick": "b", "tile": "c", "ceramic": "c", "porcelain": "c", "pottery": "c", "plaster": "l", "ceiling_tile": "l",
    "glass": "g", "glassbottle": "g", "combine_glass": "g", "cloth": "f", "carpet": "f", "upholstery": "f", "leather": "f", "mattress": "f",
    "flesh": "k", "bloodyflesh": "k", "zombieflesh": "k", "armorflesh": "kf", "alienflesh": "k", "player": "kf",
    "plastic": "r", "plastic_box": "r", "plastic_barrel": "r", "plastic_barrel_buoyant": "r", "rubber": "r", "rubbertire": "r", "jeeptire": "r",
    "slidingrubbertire": "r", "brakingrubbertire": "r", "dirt": "e", "sand": "e", "mud": "e", "antlionsand": "e", "quicksand": "e",
    "grass": "v", "foliage": "v", "paper": "a", "cardboard": "a", "papercup": "a", "snow": "i", "ice": "i", "water": "u", "slime": "u",
}  # fmt: skip


def figure(row, key, other=0.0):
    try:
        return float(row.get(key, "").strip('"[]{} ').split()[0])
    except (ValueError, IndexError):
        return other


def evidence(rows, image):
    """Numbers of about 0 to 1 on how one texture is drawn and used."""
    share = lambda of: sum(map(of, rows)) / len(rows)
    on = lambda key: share(lambda row: pick.on(row, key))
    has = lambda key: share(lambda row: key in row)
    alpha = np.asarray(image.getchannel("A").resize((64, 64)), np.float32) / 255 if image.mode == "RGBA" else np.ones((64, 64), np.float32)
    through, cut = on("$translucent"), on("$alphatest")
    used = [row for row in rows if "area" in row]
    mean = lambda key: sum(figure(row, key) for row in used) / len(used) if used else 0.0
    model = share(lambda row: row.get("shader") == "vertexlitgeneric")
    repeat = np.log2(max(mean("repeat"), 16) / 128) if used else 0.0
    power = [figure(row, "$phongexponent", 5 if "$phongexponenttexture" not in row else 30) for row in rows if pick.on(row, "$phong")]
    width, height = image.size
    values = {
        "model": model, "through": through, "cut": cut, "through and even": through * float(alpha.std() < 0.08),
        "through, half open": through * float((alpha < 0.5).mean()), "cut, half open": cut * float((alpha < 0.5).mean()),
        "bumps": has("$bumpmap"), "mirrors": has("$envmap"), "mirrors where a picture says": max(has("$envmapmask"), on("$normalmapalphaenvmapmask"), on("$basealphaenvmapmask")),
        "mirrors all over": has("$envmap") * (1 - max(has("$envmapmask"), on("$normalmapalphaenvmapmask"), on("$basealphaenvmapmask"))),
        "shines": on("$phong"), "shines sharply": min(np.log2(max(power) + 1) / 8, 1) if power else 0.0, "glows": on("$selfillum"),
        "both sides": on("$nocull"), "lies on": on("$decal"), "detail": has("$detail"), "used in a map": float(bool(used)),
        "floor": mean("up"), "ceiling": mean("down"), "wall": (1 - mean("up") - mean("down")) * float(bool(used)) * (1 - mean("models")),
        "wide": max(repeat, 0) / 3, "narrow": max(-repeat, 0) / 3, "long": min(abs(np.log2(width / height)) / 2, 1),
        "small": float(max(width, height) <= 128), "large": float(max(width, height) >= 1024),
    }  # fmt: skip
    return np.array(list(values.values()), np.float32), list(values)


def gathered(found, wanted, net):
    """What the network sees and what else there is for each of these textures."""
    seen, rest, names = [], [], None
    for place, texture in enumerate(wanted):
        through = any(map(pick.see_through, found[texture]))
        image = pick.picture(score.DATA / "game", texture, through)
        values, names = evidence(found[texture], image)
        rest.append(values)
        if net is not None:
            each, kinds, whole = train.asked(net, train.ready(image), "cuda")
            _, rough, metal, _, _ = train.split(each.float())
            dense = torch.softmax(kinds[0].float(), 0).mean((1, 2)).clamp(min=1e-4).log()
            more = torch.stack([torch.sigmoid(metal).mean(), rough.mean(), rough.std()])
            seen.append(torch.cat([torch.log_softmax(whole[0].float(), 0).clamp(min=-9), dense, more]).cpu().numpy())
        if place % 1000 == 999:
            print(place + 1, flush=True)
    rest = np.stack(rest)
    return np.concatenate([np.stack(seen), rest], 1) if seen else rest, names


def fit(x, right, weight, steps=1500, hold=0.02):
    """Weights for chances of each kind: those that fit are to be likely together."""
    x, right, weight = (torch.tensor(v, dtype=torch.float32) for v in (x, right, weight))
    w = torch.zeros((x.shape[1], 16), requires_grad=True)
    b = torch.zeros(16, requires_grad=True)
    best = torch.optim.Adam([w, b], lr=0.02)
    for _ in range(steps):
        chances = torch.log_softmax(x @ w + b, 1)
        loss = -((chances + right.clamp(min=1e-9).log()).logsumexp(1) * weight).sum() / weight.sum() + hold * (w * w).mean(0).sum()
        best.zero_grad()
        loss.backward()
        best.step()
    return w.detach().numpy(), b.detach().numpy()


@torch.no_grad()
def seen_by(folder):
    import net as nets

    kept = torch.load(pathlib.Path(folder) / "net.pt", map_location="cuda")
    net = nets.Matter(kept["wide"], kept["deep"]).cuda().eval()
    net.load_state_dict(kept["net"])
    return net


def main():
    net = None if sys.argv[1] == "-" else seen_by(sys.argv[1])
    found = pick.textures(score.DATA / "game")
    tuning, sealed = score.labels(False), score.labels(True)
    shut = {p["texture"] for p in json.loads((score.DATA / "labels/picked.json").read_text())}
    typed = {}
    for texture, rows in found.items():
        said = {TYPES.get(row.get("$surfaceprop", "").lower().strip()) for row in rows} - {None}
        if len(said) == 1 and texture not in shut:
            typed[texture] = list(said.pop())
    print(len(typed), "textures with a physics type", collections.Counter(k[0] for k in typed.values()).most_common())
    with torch.no_grad():
        x, names = gathered(found, typed, net)
        t, _ = gathered(found, tuning, net)
    middle, wide = x.mean(0), x.std(0) + 1e-3
    hot = lambda all_: np.array([[k in kinds for k in bake.KINDS] for kinds in all_], np.float32)
    # (the many of one kind are not to drown the others, but how common each is counts too)
    common = collections.Counter(k[0] for k in typed.values())
    weight = np.array([common[k[0]] ** -0.5 for k in typed.values()], np.float32)
    w, b = fit((x - middle) / wide, hot(typed.values()), weight)
    tell = lambda values: ((values - middle) / wide) @ w + b
    own = dict(zip(tuning, (bake.KINDS[i] for i in tell(t).argmax(1))))
    score.score(own, tuning, "tuning, weighed")
    score.by_kind(own, tuning)
    if net is not None:
        score.score(dict(zip(tuning, (bake.KINDS[i] for i in np.logaddexp(t[:, :16], t[:, 16:32]).argmax(1)))), tuning, "tuning, by the pixels alone")
    if "--sealed" in sys.argv:
        with torch.no_grad():
            s, _ = gathered(found, sealed, net)
        own = dict(zip(sealed, (bake.KINDS[i] for i in tell(s).argmax(1))))
        score.score(own, sealed, "sealed, weighed")
    if net is None:
        for k, kind in enumerate(bake.KINDS):
            order = np.argsort(-np.abs(w[:, k]))[:5]
            print(kind, ", ".join(f"{names[i]} {w[i, k]:+.2f}" for i in order))


if __name__ == "__main__":
    main()
