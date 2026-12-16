"""Scores what the game itself would say of the labelled textures: the same kernels, the same file, the same clues.

python tools/matter/through.py <net.bin> <guess.exe> <a folder for the textures> [--sealed]

The textures are written there with what weigh.py knows of how they are used, `guess` looks at them as the renderer does,
and what it says is scored as score.py has it."""

import pathlib
import struct
import subprocess
import sys

import numpy as np

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import bake
import pick
import score
import weigh


def main():
    net, guess, folder = sys.argv[1:4]
    folder, sealed = pathlib.Path(folder), "--sealed" in sys.argv
    found, models, right = pick.textures(score.DATA / "game"), weigh.worn(), score.labels(sealed)
    folder.mkdir(parents=True, exist_ok=True)
    for old in (*folder.glob("*.rgba"), *folder.glob("*.verdict")):
        old.unlink()
    for number in right:
        image = pick.picture(score.DATA / "game", number, any(map(pick.see_through, found[number])))
        told = weigh.clues(found[number], image, models)[: len(weigh.CLUES)]
        data = struct.pack("<2I", *image.size) + told.astype("<f4").tobytes() + np.asarray(image).tobytes()
        (folder / f"{number}.rgba").write_bytes(data)
    subprocess.run([pathlib.Path(guess).resolve(), net, folder, "judged"], check=True)
    said = {number: np.fromfile(folder / f"{number}.verdict", "<f4")[:16] for number in right}
    own = {number: bake.KINDS[likely.argmax()] for number, likely in said.items()}
    what = "sealed" if sealed else "tuning"
    score.score(own, right, f"{what}, as the game says")
    score.by_kind(own, right)


if __name__ == "__main__":
    main()
