"""Finds how much each clue counts beside what the recogniser sees in a texture, and scores all of it.

python tools/matter/weigh.py <folder of train.py's net.pt> [--sealed] [--fresh: look at all textures again]

Clues are how the game draws a surface and how it is used, never what it is called. They are those of
crates/specter-core/src/clues.rs, in that order. How much each tells is learned from two things: the textures for tuning,
which were labelled by eye, and the thousands that state a physics type. Those types are often wrong, and wrong in the
same ways: all that people wear is flesh. So what is learned is also how often each kind of thing is said to be of each
type, and a type counts only as far as that goes. No type is asked for when a texture is recognised. What is found goes
into the folder as weights.npz, which export.py writes into the recogniser's file."""

import collections
import json
import pathlib
import sys

import numpy as np
import torch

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


# The clues in their order; what is not known of a texture is NaN, and says nothing
CLUES = [
    "through", "cut", "bumps", "mirrors by a picture", "mirrors all over", "highlights", "sharp highlights", "glows", "both sides",
    "lies on", "stands alone", "faces up", "faces down", "faces aside", "coarse", "fine", "long", "small", "large", "bends", "round",
    "boxy", "big", "little",
]  # fmt: skip
# What shaders/net.slang finds out itself where it judges: from the answers, then from how solid the texture is
SEEN = ["metal", "rough", "unevenly rough"]
SOLID = ["through and even", "through, half open", "cut, half open"]


def figure(row, key, other=0.0):
    try:
        return float(row.get(key, "").strip('"[]{} ').split()[0])
    except (ValueError, IndexError):
        return other


def worn():
    """How models wear each material, as the example `worn` of game-gmod wrote it down."""
    found = {}
    for line in open(score.DATA / "game/worn.txt", encoding="utf-8"):
        name, *parts = line.rstrip("\n").split("\t")
        found[name] = {key: float(value) for key, value in (part.split("=") for part in parts)}
    return found


def clues(rows, image, models):
    """What there is to tell one texture by besides its picture: numbers of about 0 to 1."""
    share = lambda of: sum(map(of, rows)) / len(rows)
    on = lambda key: share(lambda row: pick.on(row, key))
    has = lambda key: share(lambda row: key in row)
    through, cut = on("$translucent"), on("$alphatest")
    by_picture = max(has("$envmapmask"), on("$normalmapalphaenvmapmask"), on("$basealphaenvmapmask")) * has("$envmap")
    power = [figure(row, "$phongexponent", 5 if "$phongexponenttexture" not in row else 30) for row in rows if pick.on(row, "$phong")]
    width, height = image.size
    out = dict.fromkeys(CLUES, np.nan)
    out |= {
        "through": through, "cut": cut, "bumps": has("$bumpmap"), "mirrors by a picture": by_picture,
        "mirrors all over": has("$envmap") - by_picture, "highlights": on("$phong"),
        "sharp highlights": min(np.log2(max(power) + 1) / 8, 1) if power else 0, "glows": on("$selfillum"), "both sides": on("$nocull"),
        "lies on": on("$decal"), "stands alone": share(lambda row: row.get("shader") == "vertexlitgeneric"),
        "long": min(abs(np.log2(width / height)) / 2, 1), "small": max(width, height) <= 128, "large": max(width, height) >= 1024,
    }  # fmt: skip
    used = [row for row in rows if "area" in row and figure(row, "models") < 0.5]
    # (how wide a texture lies, in steps of two from a meter and a half)
    wide = [np.log2(max(figure(row, "repeat"), 1)) - 6 for row in used]
    if used:
        mean = lambda key: sum(figure(row, key) for row in used) / len(used)
        out |= {"faces up": mean("up"), "faces down": mean("down"), "faces aside": 1 - mean("up") - mean("down")}
    mine = [models[row["name"]] for row in rows if row["name"] in models]
    if mine:
        mean = lambda key: sum(one[key] for one in mine) / len(mine)
        wide += [one["lies"] - 6 for one in mine]
        size = mean("size") - 6.5
        out |= {"bends": share(lambda row: models.get(row["name"], {}).get("bends", 0) > 0.02), "round": min(mean("round") * 5, 1), "boxy": mean("boxy"),
                "big": min(max(size, 0) / 3, 1), "little": min(max(-size, 0) / 3, 1)}  # fmt: skip
    if wide:
        wide = sum(wide) / len(wide)
        out |= {"coarse": min(max(wide, 0) / 3, 1), "fine": min(max(-wide, 0) / 3, 1)}
    solid = np.asarray(image.getchannel("A").resize((64, 64)), np.float32) / 255
    more = [through * (solid.std() < 0.08), through * (solid < 0.5).mean(), cut * (solid < 0.5).mean()]
    return np.array(list(out.values()) + more, np.float32)


@torch.no_grad()
def seen(net, image):
    """What the network says of a texture: the logarithms of how likely each kind is for all of it, and for its parts on
    average; how much is metal, how rough that is, and how unevenly."""
    values = train.ready(image)
    each, kinds, whole = train.asked(net, values, "cuda")
    return judged(each[0].float(), kinds[0].float(), whole[0].float(), values[3].to(each.device)).cpu().numpy()


def judged(each, kinds, whole, solid):
    """The same from its answers; a place counts by as much as it is there."""
    _, rough, metal, _, _ = train.split(each[None])
    few = torch.nn.functional.avg_pool2d(solid[None], 4)[0].clamp(min=0.02)
    parts = ((torch.softmax(kinds, 0) * few).sum((1, 2)) / few.sum()).clamp(min=1e-4).log()
    solid = solid.clamp(min=0.02)
    mean = lambda values: (values[0, 0] * solid).sum() / solid.sum()
    uneven = (mean(rough**2) - mean(rough) ** 2).clamp(min=0).sqrt()
    more = torch.stack([mean(torch.sigmoid(metal)), mean(rough), uneven])
    return torch.cat([torch.log_softmax(whole, 0).clamp(min=-9), parts, more])


def gathered(found, wanted, net, models):
    kinds, rest = [], []
    for place, texture in enumerate(wanted):
        image = pick.picture(score.DATA / "game", texture, any(map(pick.see_through, found[texture])))
        rest.append(clues(found[texture], image, models))
        kinds.append(seen(net, image))
        if place % 1000 == 999:
            print(place + 1, flush=True)
    return np.stack(kinds), np.stack(rest)


class Fit:
    """`right`: the kinds that fit the first textures; `types`: what the others are said to be of, a string of kinds."""

    def __init__(self, kinds, rest, right, types):
        self.whole, self.parts = (torch.tensor(kinds[:, i : i + 16]) for i in (0, 16))
        values = torch.tensor(np.concatenate([kinds[:, 32:], rest], 1))
        self.middle = values.nanmean(0)
        self.values = (values - self.middle).nan_to_num(0)
        self.right = torch.tensor(np.array([[k in some for k in bake.KINDS] for some in right], np.float32))
        self.sure = len(right)
        names = sorted(set(types))
        self.types = torch.tensor([names.index(one) for one in types])
        # How often a thing of each kind is said to be of each type, to begin with: mostly the one that names it
        usual = torch.full((16, len(names)), 0.02)
        for which, name in enumerate(names):
            for kind in name:
                usual[bake.KINDS.index(kind), which] += 0.6 / sum(kind in other for other in names)
        self.usual = usual / usual.sum(1, keepdim=True)

    def by(self, train_on, hold=0.1, typed=0.1, steps=500):
        """The weights that make what is known likely: of the textures for tuning only `train_on` count."""
        weights = torch.zeros((self.values.shape[1], 16), requires_grad=True)
        first = torch.zeros(16, requires_grad=True)
        shares = torch.zeros(2, requires_grad=True)
        said = self.usual.log().clone().requires_grad_(True)
        best = torch.optim.Adam([weights, first, shares, said], lr=0.03)
        for _ in range(steps):
            likely = torch.log_softmax(self.tell(weights, first, shares), 1)
            sure = (likely[: self.sure][train_on] + self.right[train_on].clamp(min=1e-9).log()).logsumexp(1)
            says = torch.log_softmax(said, 1)
            rest = (likely[self.sure :] + says[:, self.types].T).logsumexp(1)
            held = hold * ((weights**2).sum() + 0.5 * (first**2).sum()) + 4 * (shares**2).sum() - 40 * (self.usual * says).sum()
            loss = held - sure.sum() - typed * rest.sum()
            best.zero_grad()
            loss.backward()
            best.step()
        return weights.detach(), first.detach(), shares.detach()

    def tell(self, weights, first, shares):
        a, b = 0.5 * shares.exp()
        return a * self.whole + b * self.parts + self.values @ weights + first


def named(likely):
    return (bake.KINDS[i] for i in likely.argmax(1))


def main():
    folder = pathlib.Path(sys.argv[1])
    found, models = pick.textures(score.DATA / "game"), worn()
    tuning, sealed = score.labels(False), score.labels(True)
    shut = {p["texture"] for p in json.loads((score.DATA / "labels/picked.json").read_text())}
    typed = {}
    for texture, rows in found.items():
        said = {TYPES.get(row.get("$surfaceprop", "").lower().strip()) for row in rows} - {None}
        if len(said) == 1 and texture not in shut:
            typed[texture] = said.pop()
    print(len(typed), "textures with a physics type", collections.Counter(k[0] for k in typed.values()).most_common())
    cache = folder / "seen.npz"
    if cache.exists() and "--fresh" not in sys.argv:
        kinds, rest = (np.load(cache)[name] for name in ("kinds", "rest"))
    else:
        net = train.learned(folder)
        kinds, rest = gathered(found, [*tuning, *typed], net, models)
        np.savez(cache, kinds=kinds, rest=rest)
    fit = Fit(kinds, rest, list(tuning.values()), list(typed.values()))
    count = len(tuning)
    alone = torch.tensor(0.5 * (kinds[:count, :16] + kinds[:count, 16:32]))
    score.score(dict(zip(tuning, named(alone))), tuning, "tuning, by the pixels alone")
    # Each eighth by what the others taught, as what is tried on what it learned from says little
    part = torch.tensor(np.random.default_rng(0).integers(0, 8, count))
    likely = torch.zeros((count, 16))
    for one in range(8):
        likely[part == one] = fit.tell(*fit.by(part != one))[:count][part == one]
    own = dict(zip(tuning, named(likely)))
    score.score(own, tuning, "tuning, weighed, each by what the others taught")
    score.by_kind(own, tuning)
    weights, first, shares = fit.by(torch.ones(count, dtype=torch.bool))
    score.score(dict(zip(tuning, named(fit.tell(weights, first, shares)[:count]))), tuning, "tuning, weighed by all of it")
    np.savez(folder / "weights.npz", weights=weights, first=first, shares=0.5 * shares.exp(), middle=fit.middle)
    if "--show" in sys.argv:
        names = SEEN + CLUES + SOLID
        for k, kind in enumerate(bake.KINDS):
            order = np.argsort(-np.abs(weights[:, k].numpy()))[:7]
            print(kind, f"{first[k]:+.2f}", ", ".join(f"{names[i]} {weights[i, k]:+.2f}" for i in order))
    if "--sealed" in sys.argv:
        kinds, rest = gathered(found, sealed, train.learned(folder), models)
        fit.whole, fit.parts = (torch.tensor(kinds[:, i : i + 16]) for i in (0, 16))
        fit.values = (torch.tensor(np.concatenate([kinds[:, 32:], rest], 1)) - fit.middle).nan_to_num(0)
        own = dict(zip(sealed, named(fit.tell(weights, first, shares))))
        score.score(own, sealed, "sealed, weighed")
        score.by_kind(own, sealed)


if __name__ == "__main__":
    main()
