"""How often a recogniser names the right kind of material, on textures that were labelled by eye beforehand.

python tools/matter/score.py                  the simple rules, on the pictures for tuning and on the sealed ones
python tools/matter/score.py <answers.json>   a recogniser's answers: {texture: kind}; add --sealed for the sealed ones

Right is the kind that fills most of the picture, or one that fits it equally well (as noted when labelling)."""

import collections
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import pick

KINDS = {
    "m": "bare metal", "p": "painted metal", "w": "wood", "s": "stone, concrete", "b": "brick", "c": "ceramic",
    "l": "plaster", "g": "glass", "f": "cloth", "r": "plastic, rubber", "e": "earth, sand", "v": "plants", "k": "skin",
    "a": "paper", "u": "fluids", "i": "snow, ice",
}
DATA = pathlib.Path("datasets")


def labels(sealed):
    """What was seen in each texture: the kinds that are right, the main one first. The unclear ones are left out."""
    seen = {}
    for line in open(DATA / "labels/by_eye.txt"):
        if not line.startswith("#"):
            place, kinds = line.split()
            seen[int(place)] = kinds.split(",")[0].split("/")
    picked = json.loads((DATA / "labels/picked.json").read_text())
    return {p["texture"]: seen[p["place"]] for p in picked if p["sealed"] == sealed and seen.get(p["place"], ["x"]) != ["x"]}


def score(answers, right, title):
    good = sum(answers.get(texture) in kinds for texture, kinds in right.items())
    print(f"{title}: {good} of {len(right)}, {100 * good / len(right):.1f}%")
    return good / len(right)


def by_kind(answers, right):
    rows = collections.defaultdict(collections.Counter)
    for texture, kinds in right.items():
        answer = answers.get(texture)
        rows[kinds[0]]["right" if answer in kinds else answer] += 1
    for kind, counts in sorted(rows.items(), key=lambda row: -row[1].total()):
        wrong = ", ".join(f"{KINDS.get(k, '?')} {n}" for k, n in counts.most_common() if k != "right")
        print(f"  {KINDS[kind]:16} {counts['right']:3} of {counts.total():3}   {wrong}")


# What the game's own physics types and the words in its names would say
WORDS = [
    ("glass", "g"), ("window", "g"), ("brick", "b"), ("tile", "c"), ("porcelain", "c"), ("plaster", "l"), ("wood", "w"),
    ("concrete", "s"), ("rock", "s"), ("stone", "s"), ("gravel", "s"), ("carpet", "f"), ("cloth", "f"), ("flesh", "k"),
    ("grass", "v"), ("foliage", "v"), ("dirt", "e"), ("sand", "e"), ("snow", "i"), ("ice", "i"), ("water", "u"),
    ("plastic", "r"), ("rubber", "r"), ("paper", "a"), ("metal", "p"), ("chain", "p"), ("vent", "p"),
]  # fmt: skip


def worded(texts):
    return next((kind for word, kind in WORDS if any(word in text for text in texts)), None)


def main():
    if len(sys.argv) > 1:
        sealed = "--sealed" in sys.argv
        right, answers = labels(sealed), json.loads(pathlib.Path(sys.argv[1]).read_text())
        score(answers, right, "sealed" if sealed else "tuning")
        by_kind(answers, right)
        return
    found = pick.textures(DATA / "game")
    for sealed in (False, True):
        right = labels(sealed)
        title = "sealed" if sealed else "tuning"
        rule = {t: "g" if any(pick.on(row, "$translucent") for row in found[t]) else "p" for t in right}
        score(rule, right, f"{title}: see-through is glass, all else the commonest kind")
        typed = {t: worded([row.get("$surfaceprop", "").lower() for row in found[t]]) for t in right}
        score(typed, right, f"{title}: the game's physics type")
        named = {t: typed[t] or worded([row["base"].lower() for row in found[t]]) or rule[t] for t in right}
        score(named, right, f"{title}: physics type, then words in the name")


if __name__ == "__main__":
    main()
