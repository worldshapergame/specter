"""Packs Specter for Garry's Mod into one zip, for get_specter.ps1 ("Get Specter.bat") to put into a friend's game.

    python tools/friend/package.py [BUILD] [--out runs/friend/specter-gmod.zip]

BUILD is the folder with d3d9.dll and specter_dxvk.dll (runs/play/landed, what passed its checks). In the zip, as they lie
in the game's folder: bin/win64/ with the two DLLs and the recogniser of materials (specter_net.bin),
garrysmod/maps/specter_showcase.bsp, and garrysmod/addons/ with Specter glass and Specter together.
"""

import argparse
import hashlib
import pathlib
import sys
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/gmod"))
import install  # noqa: E402

NET = ROOT / "runs/w20k/net.bin"
MAP = ROOT / "runs/maps/showcase/specter_showcase.bsp"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("build", nargs="?", default=str(ROOT / "runs/play/landed"))
    ap.add_argument("--out", default=str(ROOT / "runs/friend/specter-gmod.zip"))
    args = ap.parse_args()
    build, out = pathlib.Path(args.build), pathlib.Path(args.out)
    files = {f"bin/win64/{name}": build / name for name in ("d3d9.dll", "specter_dxvk.dll")}
    files["bin/win64/specter_net.bin"] = NET
    files["garrysmod/maps/specter_showcase.bsp"] = MAP
    for place, source in files.items():
        if not source.is_file():
            sys.exit(f"{source} is not there (for {place})")
    with tempfile.TemporaryDirectory() as temp:
        game = pathlib.Path(temp) / "game"
        (game / "garrysmod/addons").mkdir(parents=True)
        sys.argv = ["install.py", str(game)]
        install.main()
        out.parent.mkdir(parents=True, exist_ok=True)
        fresh = out.with_suffix(".new")
        with zipfile.ZipFile(fresh, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for place, source in files.items():
                z.write(source, place)
            for source in sorted((game / "garrysmod/addons").rglob("*")):
                if source.is_file():
                    z.write(source, source.relative_to(game).as_posix())
        fresh.replace(out)
    digest = hashlib.sha256(out.read_bytes()).hexdigest()
    print(f"{out}: {out.stat().st_size / 2**20:.1f} MB, sha256 {digest}")
    for place, source in files.items():
        print(f"  {place}  {hashlib.md5(source.read_bytes()).hexdigest()[:8]}")


if __name__ == "__main__":
    main()
