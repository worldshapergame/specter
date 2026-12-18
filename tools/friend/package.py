"""Packs Specter for Garry's Mod for a friend's game: one zip for get_specter.ps1 ("Get Specter.bat", Windows), and the
same as a .tar.gz beside it for get_specter.sh (Linux, through Proton).

    python tools/friend/package.py [BUILD] [--out runs/friend/specter-gmod.zip]

BUILD is the folder with d3d9.dll and specter_dxvk.dll (runs/play/landed, what passed its checks). In both, as they lie
in the game's folder: bin/win64/ with the two DLLs, the recogniser of materials (specter_net.bin) and the two that keep
Specter up to date (specter_update.ps1 and specter_update.sh, which are get_specter.ps1 and get_specter.sh),
garrysmod/maps/specter_showcase.bsp, and garrysmod/addons/ with Specter glass and Specter together.
"""

import argparse
import hashlib
import io
import pathlib
import sys
import tarfile
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/gmod"))
import install  # noqa: E402

NET = ROOT / "runs/w20k/net.bin"
MAP = ROOT / "runs/maps/showcase/specter_showcase.bsp"
FRIEND = pathlib.Path(__file__).resolve().parent


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("build", nargs="?", default=str(ROOT / "runs/play/landed"))
    ap.add_argument("--out", default=str(ROOT / "runs/friend/specter-gmod.zip"))
    args = ap.parse_args()
    build, out = pathlib.Path(args.build), pathlib.Path(args.out)
    files = {f"bin/win64/{name}": build / name for name in ("d3d9.dll", "specter_dxvk.dll")}
    files["bin/win64/specter_net.bin"] = NET
    files["garrysmod/maps/specter_showcase.bsp"] = MAP
    files["bin/win64/specter_update.ps1"] = FRIEND / "get_specter.ps1"
    files["bin/win64/specter_update.sh"] = FRIEND / "get_specter.sh"
    for place, source in files.items():
        if not source.is_file():
            sys.exit(f"{source} is not there (for {place})")
    with tempfile.TemporaryDirectory() as temp:
        game = pathlib.Path(temp) / "game"
        (game / "garrysmod/addons").mkdir(parents=True)
        sys.argv = ["install.py", str(game)]
        install.main()
        out.parent.mkdir(parents=True, exist_ok=True)
        every = dict(files)
        for source in sorted((game / "garrysmod/addons").rglob("*")):
            if source.is_file():
                every[source.relative_to(game).as_posix()] = source
        fresh = out.with_suffix(".new")
        with zipfile.ZipFile(fresh, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for place, source in every.items():
                z.write(source, place)
        fresh.replace(out)
        # (the same for Linux; the script that keeps it up to date may be run)
        tarred = out.with_name(out.name.removesuffix(".zip") + ".tar.gz")
        fresh = tarred.with_name(tarred.name + ".new")
        with tarfile.open(fresh, "w:gz", compresslevel=9) as t:
            for place, source in every.items():
                data = source.read_bytes()
                info = tarfile.TarInfo(place)
                info.size, info.mode, info.mtime = len(data), 0o755 if place.endswith(".sh") else 0o644, source.stat().st_mtime
                t.addfile(info, io.BytesIO(data))
        fresh.replace(tarred)
    for made in (out, tarred):
        digest = hashlib.sha256(made.read_bytes()).hexdigest()
        print(f"{made}: {made.stat().st_size / 2**20:.1f} MB, sha256 {digest}")
    for place, source in files.items():
        print(f"  {place}  {hashlib.md5(source.read_bytes()).hexdigest()[:8]}")


if __name__ == "__main__":
    main()
