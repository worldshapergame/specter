"""Packs Specter for Garry's Mod for a friend's game: one zip for get_specter.ps1 ("Get Specter.bat", Windows), and the
same as a .tar.gz beside it for get_specter.sh (Linux, through Proton).

    python tools/friend/package.py [BUILD] [--out runs/friend/specter-gmod.zip]

BUILD is the folder with d3d9.dll and specter_dxvk.dll (runs/play/landed, what passed its checks). In both, as they lie
in the game's folder: bin/win64/ with the two DLLs, the recogniser of materials (specter_net.bin), the two that keep
Specter up to date (specter_update.ps1 and specter_update.sh, which are get_specter.ps1 and get_specter.sh), Anorix
(from the folder --anorix names, else SPECTER_ANORIX_DIR, else runs/anorix; `--anorix none`: without it) as
bin/win64/anorix/, garrysmod/maps/specter_showcase.bsp, and garrysmod/addons/ with Specter glass and Specter together. Anorix is loaded when Specter runs and is not linked into it; it is never in the repository.
"""

import argparse
import hashlib
import io
import os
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
    ap.add_argument("--anorix", default=os.environ.get("SPECTER_ANORIX_DIR") or str(ROOT / "runs/anorix"))
    ap.add_argument("--map", type=pathlib.Path, default=MAP, help="Showcase BSP prepared for distribution")
    args = ap.parse_args()
    build, out = pathlib.Path(args.build), pathlib.Path(args.out)
    files = {f"bin/win64/{name}": build / name for name in ("d3d9.dll", "specter_dxvk.dll")}
    files["bin/win64/specter_net.bin"] = NET
    files["garrysmod/maps/specter_showcase.bsp"] = args.map
    if (ROOT / "crates/gmod-audio/Cargo.toml").is_file():
        # The same v2 adapter is loaded into the client and the local listen server.
        audio = build / "gmcl_specter_audio_win64.dll"
        for side in ("gmcl", "gmsv"):
            files[f"garrysmod/lua/bin/{side}_specter_audio_win64.dll"] = audio
        files["garrysmod/lua/autorun/client/specter_audio.lua"] = ROOT / "tools/gmod/audio.lua"
        files["garrysmod/lua/autorun/server/specter_audio.lua"] = ROOT / "tools/gmod/audio_server.lua"
    files["bin/win64/specter_release.txt"] = ROOT / "VERSION"
    for name in ("LICENSE", "THIRD-PARTY.md"):
        files["bin/win64/specter_" + name] = ROOT / name
    files["bin/win64/specter_gui_OFL.txt"] = ROOT / "crates/specter-ui/fonts/OFL.txt"
    if (ROOT / "tools/maps/assets/README.md").is_file():
        files["bin/win64/specter_assets.md"] = ROOT / "tools/maps/assets/README.md"
    if (ROOT / "crates/specter-render/assets/README.md").is_file():
        files["bin/win64/specter_moon.md"] = ROOT / "crates/specter-render/assets/README.md"
    files["bin/win64/specter_update.ps1"] = FRIEND / "get_specter.ps1"
    files["bin/win64/specter_update.sh"] = FRIEND / "get_specter.sh"
    # Anorix: what Specter loads when it runs, from bin/win64/anorix beside it. (A package without it leaves the one a
    # friend has as it is)
    anorix = pathlib.Path(args.anorix)
    without = args.anorix == "none"
    for name in () if without else ("anorix_bridge.dll", "anorix_bridge_worker.dll", "specter-anorix-helper.exe",
                                    "anorixnr_runtime.dll", "nvngx_dlssnr.dll"):
        files[f"bin/win64/anorix/{name}"] = anorix / name
    for part in () if without else ("zluda", "kernels", "cache/ComputeCache"):
        folder = anorix / part
        if not folder.is_dir():
            sys.exit(f"{folder} is not there (for Anorix)")
        for source in sorted(folder.rglob("*")):
            if not source.is_file() or source.suffix.lower() in (".log", ".tmp", ".journal"):
                continue
            files[f"bin/win64/anorix/{source.relative_to(anorix).as_posix()}"] = source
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
