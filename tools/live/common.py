"""Places shared by the live tools. The game and its live folder belong to the main checkout (testbed/ and runs/ are
there), while the shaders and the build come from the checkout the tool is run from, so any worktree can push to the
one game that runs.
"""
import os
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[2]


def main_checkout():
    """The checkout whose .git the others share: where testbed/ and runs/ are."""
    try:
        common = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=ROOT,
                                capture_output=True, text=True, check=True).stdout.strip()
        return pathlib.Path(common).parent
    except (OSError, subprocess.CalledProcessError):
        return ROOT


MAIN = main_checkout()
GAME = MAIN / "testbed" / "GarrysMod"
# The 64-bit game's own DLL folder: Specter's DLLs, log and settings are there
PLACE = GAME / "bin/win64"
HERE = MAIN / "runs" / "live"
# What tools/live/shaders.py writes and the game reads (the setting SPECTER_LIVE names it)
SPIRV = HERE / "spv"
CLAIM = HERE / "game.txt"
SETTINGS = PLACE / "specter_settings.txt"
LOG = PLACE / "specter.log"


def put(path, data):
    """Writes a file whole: elsewhere first, then renamed, so that whoever reads it never sees half of it."""
    path = pathlib.Path(path)
    new = path.with_name(path.name + ".new")
    (new.write_bytes if isinstance(data, bytes) else lambda text: new.write_text(text, encoding="utf-8", newline=""))(data)
    os.replace(new, path)
