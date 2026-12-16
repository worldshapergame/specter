"""Fetches the scanned materials that the recogniser learns from: all of ambientCG's and Poly Haven's, and the textures
of Poly Haven's models, each at 1024 pixels, and the skins and clothes that MakeHuman's people wear; and a few of
ambientCG's as large as they come, for the finest grain. All of them are free of rights (CC0). About 25 GB. What is there
already is not fetched again.

    python tools/matter/fetch.py [FOLDER [ONLY THESE, as their folders are called]]        (datasets/, if not said)
"""

import concurrent.futures
import json
import pathlib
import sys
import time
import urllib.request

AMBIENT = "https://ambientcg.com/api/v2/full_json?type=Material&limit=100&offset={}&include=downloadData,tagData"
GRAIN = "https://ambientcg.com/api/v2/full_json?id={}&include=downloadData"
HAVEN = "https://api.polyhaven.com/"
# MakeHuman's packs. Others of theirs ask to be named as a source (CC BY), and stay out
HUMAN = "https://files.makehumancommunity.org/asset_packs/{0}/{0}_cc0.zip"
PACKS = [
    "makehuman_system_assets", "system_clothes_materials01", "skins01", "skins02", "skins03", "shirts01", "pants01", "suits01",
    "suits02", "shoes01", "hats01", "hats02", "gloves01", "equipment01", "dress01", "skirts01", "masks01",
]  # fmt: skip
# What tools/matter/grain.py looks at, and how large
FINE = {
    "Metal046A": "8K", "Plastic018A": "8K", "Rubber004": "8K", "Wood078": "8K", "Concrete038": "8K", "Bricks072": "16K",
    "Plaster001": "8K", "Porcelain001": "8K", "Fabric061": "8K", "Ground055S": "8K", "Leaf001": "4K", "Leather029": "8K",
    "Paper005": "8K", "Snow006": "8K",
}  # fmt: skip
# What each of Poly Haven's has, by the names it has there
PARTS = ["Diffuse", "nor_gl", "Displacement", "Rough", "Metal", "AO"]


def open_url(url):
    return urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "python-urllib"}), timeout=60)


def listed(url):
    with open_url(url) as answer:
        return json.load(answer)


def fetch(job):
    url, path, size = job
    if path.exists() and (size is None or path.stat().st_size == size):
        return 0
    path.parent.mkdir(parents=True, exist_ok=True)
    part = path.with_name(path.name + ".part")
    for attempt in range(4):
        try:
            with open_url(url) as answer, open(part, "wb") as out:
                while block := answer.read(1 << 20):
                    out.write(block)
            if size is not None and part.stat().st_size != size:
                raise OSError(f"{part.stat().st_size} bytes instead of {size}")
            part.replace(path)
            return path.stat().st_size
        except OSError as error:
            problem = error
            time.sleep(5 * (attempt + 1))
    print(f"{path.name} is left out: {problem}", flush=True)
    return 0


def downloads(found, size="1K"):
    """Every download of this size there is of one of ambientCG's, however deep it is listed."""
    if isinstance(found, dict):
        if found.get("attribute") == size + "-JPG" and "size" in found:
            yield found
        found = list(found.values())
    if isinstance(found, list):
        for one in found:
            yield from downloads(one, size)


def ambient(folder):
    about = {}
    offset = 0
    while assets := listed(AMBIENT.format(offset))["foundAssets"]:
        offset += len(assets)
        for asset in assets:
            name = asset["assetId"]
            about[name] = {"tags": asset["tags"], "kind": asset["displayCategory"], "made": asset["creationMethod"]}
            for one in downloads(asset.get("downloadFolders")):
                yield one["downloadLink"], folder / one["fileName"], one["size"]
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "about.json").write_text(json.dumps(about, indent=1), encoding="utf-8")


def haven(folder):
    about = listed(HAVEN + "assets?t=textures")
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "about.json").write_text(json.dumps(about, indent=1), encoding="utf-8")
    for name in about:
        files = listed(HAVEN + "files/" + name)
        for part in PARTS:
            one = files.get(part, {}).get("1k", {}).get("jpg")
            if one:
                yield one["url"], folder / name / f"{part}.jpg", one["size"]


def models(folder):
    """The textures of things, where wood, cloth and metal share a picture as they do in games. One thing may have
    several sets, each with a word before the names of its parts."""
    about = listed(HAVEN + "assets?t=models")
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "about.json").write_text(json.dumps(about, indent=1), encoding="utf-8")
    for name in about:
        files = listed(HAVEN + "files/" + name)
        for kind, parts in files.items():
            word, _, part = kind.rpartition("_") if not kind.endswith("nor_gl") else (kind[:-7], "", "nor_gl")
            one = parts.get("1k", {}).get("jpg") if part in ("Diffuse", "diff", "nor_gl", "arm", "Displacement", "disp") else None
            if one and "url" in one:
                part = {"Diffuse": "diff", "Displacement": "disp"}.get(part, part)
                yield one["url"], folder / name / f"{word}.{part}.jpg", one["size"]


def grain(folder):
    for name, size in FINE.items():
        for one in downloads(listed(GRAIN.format(name))["foundAssets"], size):
            yield one["downloadLink"], folder / one["fileName"], one["size"]


def human(folder):
    for name in PACKS:
        yield HUMAN.format(name), folder / f"{name}.zip", None


def main():
    root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "datasets")
    total, start = 0, time.time()
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        for name, jobs in (("ambientcg", ambient), ("polyhaven", haven), ("havenmodels", models), ("makehuman", human), ("grain", grain)):
            if len(sys.argv) > 2 and name not in sys.argv[2:]:
                continue
            for done, size in enumerate(pool.map(fetch, jobs(root / name)), 1):
                total += size
                if done % 100 == 0:
                    print(f"{name} {done}: {total / 1e9:.1f} GB in {time.time() - start:.0f} s", flush=True)


if __name__ == "__main__":
    main()
