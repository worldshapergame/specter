"""Install the two optional Lua bridges in a local Windows x64 game copy."""
import argparse
from pathlib import Path
import shutil


def install(game, release):
    here = Path(__file__).resolve().parent
    module = release / "gmcl_specter_audio_win64.dll"
    lua = game / "garrysmod/lua"
    if not (game / "garrysmod/gameinfo.txt").is_file() or not lua.is_dir():
        raise ValueError(f"{game} is not a game folder")
    for source, target in (
        (module, "bin/gmcl_specter_audio_win64.dll"),
        (module, "bin/gmsv_specter_audio_win64.dll"),
        (here.parents[1] / "tools/gmod/audio.lua", "autorun/client/specter_audio.lua"),
        (here / "server.lua", "autorun/server/specter_audio.lua"),
    ):
        dest = lua / target
        if dest.exists() and dest.read_bytes() == source.read_bytes():
            continue
        dest.parent.mkdir(parents=True, exist_ok=True)
        tmp = dest.with_suffix(dest.suffix + ".new")
        shutil.copyfile(source, tmp)
        tmp.replace(dest)
        print(dest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("--release", type=Path, default=Path(__file__).resolve().parents[2] / "target/release")
    args = parser.parse_args()
    install(args.game, args.release)
