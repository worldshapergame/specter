#!/usr/bin/env python3
"""Runs the GMod test copy (testbed/GarrysMod, never the installed game) through a tour and collects its pictures.

  tour.py NAME [--stock] [--map gm_construct] [--stops tools/testbed/gm_construct.json]

The results go to runs/NAME: one PNG per stop, times.json, specter.log and DXVK's log. --stock takes Specter's files out
first, so the same tour shows the plain game. Source keeps its video settings in the registry, shared by every copy of
the game, so they are saved before the run and put back after it.
"""
import argparse
import json
import pathlib
import shutil
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
GAME = ROOT / "testbed" / "GarrysMod"
# Where the 64-bit game looks for d3d9.dll first: the folder of the engine's own DLLs
PLACE = GAME / "bin/win64"
OURS = {"d3d9.dll": ROOT / "target/release/d3d9.dll", "specter_dxvk.dll": ROOT / "build/dxvk/specter_dxvk.dll"}
LOGS = ["bin/win64/specter.log", "bin/win64/gmod_win64_d3d9.log", "garrysmod/console.log"]
SETTINGS = r"HKCU\Software\Valve\Source\garrysmod\Settings"


def running():
    listing = subprocess.run(["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True, errors="replace").stdout
    return [line for line in listing.splitlines() if line.lower().startswith(('"gmod', '"hl2.exe'))]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("name")
    ap.add_argument("--stock", action="store_true")
    ap.add_argument("--map", default="gm_construct")
    ap.add_argument("--stops")
    ap.add_argument("--size", default="1366x768")
    ap.add_argument("--timeout", type=float, default=240)
    ap.add_argument("extra", nargs="*", help="more of the game's own arguments, after --")
    args = ap.parse_args()

    if running():
        sys.exit("a Garry's Mod is already running; not starting a second one")
    out = ROOT / "runs" / args.name
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)

    for name, built in OURS.items():
        target = PLACE / name
        if args.stock:
            target.unlink(missing_ok=True)
        else:
            shutil.copy2(built, target)
    for log in [GAME / log for log in LOGS] + list(PLACE.glob("trace-*")):
        log.unlink(missing_ok=True)

    lua = GAME / "garrysmod/lua/autorun/specter_tour.lua"
    shutil.copy2(ROOT / "tools/testbed/specter_tour.lua", lua)
    data = GAME / "garrysmod/data/specter"
    shutil.rmtree(data, ignore_errors=True)
    data.mkdir(parents=True)
    stops = pathlib.Path(args.stops) if args.stops else ROOT / f"tools/testbed/{args.map}.json"
    plan = json.loads(stops.read_text(encoding="utf-8"))
    (data / "tour.json").write_text(json.dumps(plan), encoding="utf-8")

    width, height = args.size.split("x")
    saved = out / "video-settings.reg"
    subprocess.run(["reg", "export", SETTINGS, str(saved), "/y"], check=True, capture_output=True)
    command = [str(GAME / "gmod_win64.exe"), "-game", "garrysmod", "-insecure", "-noworkshop", "-novid", "-condebug",
               "-windowed", "-noborder", "-w", width, "-h", height, "+volume", "0", "+fps_max", "0", "+mat_vsync", "0",
               "+engine_no_focus_sleep", "0", "+cl_showhints", "0", "+sv_cheats", "1", "+maxplayers", "1", *args.extra, "+map", args.map]
    start = time.time()
    game = subprocess.Popen(command, cwd=GAME)
    done = data / "out" / "done.txt"
    verdict = "timeout"
    while time.time() - start < args.timeout:
        if done.exists():
            verdict = "done"
            break
        if game.poll() is not None:
            verdict = f"the game ended early (code {game.returncode & 0xffffffff:#x})"
            break
        time.sleep(0.5)
    if game.poll() is None:
        subprocess.run(["taskkill", "/pid", str(game.pid)], capture_output=True)  # asks its window to close
        try:
            game.wait(15)
        except subprocess.TimeoutExpired:
            game.kill()
            game.wait()
    subprocess.run(["reg", "import", str(saved)], capture_output=True)
    if (data / "out").exists():
        shutil.copytree(data / "out", out, dirs_exist_ok=True)
    for log in [GAME / log for log in LOGS] + list(PLACE.glob("trace-*")):
        if log.exists():
            shutil.copy2(log, out)
    lua.unlink(missing_ok=True)
    print(f"{args.name}: {verdict} after {time.time() - start:.0f} s")
    if (out / "times.json").exists():
        for row in json.loads((out / "times.json").read_text()):
            away = "  (its window was not in front: not a fair time)" if row.get("away") else ""
            print(f"  {row['name']:<12} {row['mean_ms']:7.2f} ms mean  {row['slowest_1pct_ms']:7.2f} ms slowest 1%{away}")
    sys.exit(0 if verdict == "done" else 1)


if __name__ == "__main__":
    main()
