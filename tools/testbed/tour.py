#!/usr/bin/env python3
"""Runs the GMod test copy (testbed/GarrysMod, never the installed game) through a tour and collects its pictures.

  tour.py NAME [--stock] [--map gm_construct] [--stops tools/testbed/gm_construct.json]

The results go to runs/NAME: one PNG per stop, times.json, specter.log and DXVK's log. The game runs behind the windows
in use, at full speed, and leaves the keyboard and the mouse to them (aside.py); --front shows it instead. It runs in a
test lane of its own (lanes.py), beside other test games, or in the lane SPECTER_LANE names; --timed waits until it has
the card to itself, so that its times compare. --stock takes Specter's files out first, so the same tour shows the plain
game. Ray Reconstruction is there where SPECTER_DLSS_SDK names NVIDIA's DLSS SDK. Specter's files are those in
target/release, or in the folder that SPECTER_BUILD names.
"""
import argparse
import atexit
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time

import aside
import lanes

ROOT = pathlib.Path(__file__).resolve().parents[2]
# The lane's game folder: the test copy (testbed/GarrysMod) or one of its lanes
LANE = int(os.environ.get("SPECTER_LANE", "0"))
GAME = lanes.game(LANE)
# Where the 64-bit game looks for d3d9.dll first: the folder of the engine's own DLLs
PLACE = GAME / "bin/win64"
BUILT = ROOT / os.environ.get("SPECTER_BUILD", "target/release")
OURS = {"d3d9.dll": BUILT / "d3d9.dll", "specter_dxvk.dll": BUILT / "specter_dxvk.dll"}
if not OURS["specter_dxvk.dll"].exists():
    OURS["specter_dxvk.dll"] = ROOT / "build/dxvk/specter_dxvk.dll"
NVIDIA = "nvngx_dlssd.dll"
LOGS = ["bin/win64/specter.log", "bin/win64/gmod_win64_d3d9.log", "garrysmod/console.log"]
# What Specter's log says once the card no longer answers: the game stands still from then on
LOST = "the card does not finish"
SETTINGS = r"HKCU\Software\Valve\Source\garrysmod\Settings"
# Frames as fast as the card makes them, not capped at the screen's rate as players have them, so times compare; a tour
# that wants the cap sets these itself
FREE = {"SPECTER_VSYNC": "off", "SPECTER_FRAMECAP": "off"}


def running():
    listing = subprocess.run(["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True, errors="replace").stdout
    return [line for line in listing.splitlines() if line.lower().startswith(('"gmod', '"hl2.exe'))]


def parts(out, frames):
    """The card's mean time for each part of a frame at each stop, from what Specter's log says about every 64 frames."""
    log = (out / "specter.log").read_text(encoding="utf-8", errors="replace")
    begun = re.search(r"begun at ([\d.]+)", log)
    said = re.findall(r"^ *([\d.]+)  on the card: [\d.]+ ms over \d+ frames: (.*)$", log, re.M)
    found = {}
    for row in json.loads((out / "times.json").read_text()):
        # (its picture is saved when its frames are over)
        end = (out / f"{row['name']}.png").stat().st_mtime - float(begun[1])
        start = end - frames * row["mean_ms"] / 1000
        sums = {}
        for time_said, text in said:
            if start < float(time_said) <= end + 0.02:
                for part in text.split(", "):
                    name, ms = part.rsplit(" ", 1)
                    sums.setdefault(name, []).append(float(ms))
        found[row["name"]] = {name: sum(all_) / len(all_) for name, all_ in sums.items()}
    return found


def main():
    global GAME, PLACE, LANE
    ap = argparse.ArgumentParser()
    ap.add_argument("name")
    ap.add_argument("--stock", action="store_true")
    ap.add_argument("--front", action="store_true")
    ap.add_argument("--timed", action="store_true")
    ap.add_argument("--map", default="gm_construct")
    ap.add_argument("--stops")
    ap.add_argument("--size", default="1366x768")
    ap.add_argument("--timeout", type=float, default=240)
    ap.add_argument("extra", nargs="*", help="more of the game's own arguments, after --")
    args = ap.parse_args()

    if "SPECTER_LANE" in os.environ:
        if args.timed and not lanes.timing():
            sys.exit("--timed in a lane taken without --timed: its times would not compare")
        # (a lane held for a whole batch: the player still goes first before each game)
        said = None
        while why := lanes.player():
            if why != said:
                print(time.strftime("%X"), f"{args.name}: the player first: {why}", flush=True)
                said = why
            time.sleep(2)
    else:
        LANE = lanes.take(args.name, args.timed)
        atexit.register(lanes.give, LANE)
        GAME = lanes.game(LANE)
        PLACE = GAME / "bin/win64"
    # (what a menu kept beside the DLL would change what is measured without saying so)
    kept = PLACE / "specter_settings.txt"
    if kept.exists():
        # (one the menu saved with nothing changed, as when somebody opened it in a test game, sets nothing)
        lines = kept.read_text(errors="replace").splitlines()
        if not [line for line in lines if "=" in line and not line.startswith("#")]:
            kept.unlink()
        else:
            sys.exit(f"{kept} is there: move it away, or every picture shows what it sets")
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
    sdk = os.environ.get("SPECTER_DLSS_SDK")
    if sdk and not args.stock:
        shutil.copy2(pathlib.Path(sdk) / "lib/Windows_x86_64/rel" / NVIDIA, PLACE / NVIDIA)
    else:
        (PLACE / NVIDIA).unlink(missing_ok=True)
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
    # (-multirun: beside the games of other lanes; Source keeps to one otherwise)
    command = [str(GAME / "gmod_win64.exe"), "-multirun", "-game", "garrysmod", "-insecure", "-noworkshop", "-novid",
               "-condebug",
               # (what is set here is not to get into the settings the player has in the Steam Cloud)
               "+cl_cloud_settings", "0",
               "-windowed", "-noborder", "-w", width, "-h", height, "+volume", "0", "+fps_max", "0", "+mat_vsync", "0",
               *aside.ARGUMENTS, "+cl_showhints", "0", "+sv_cheats", "1", "+maxplayers", "1", *args.extra, "+map", args.map]
    start = time.time()
    log = GAME / LOGS[0]
    game = (subprocess.Popen if args.front else aside.start)(command, cwd=GAME, env={**FREE, **os.environ, "SPECTER_TIMES": "1"})
    done = data / "out" / "done.txt"
    verdict = "timeout"
    company = set()
    while time.time() - start < args.timeout:
        company.update(lanes.company(LANE))
        if done.exists():
            verdict = "done"
            break
        if game.poll() is not None:
            verdict = f"the game ended early (code {game.returncode & 0xffffffff:#x})"
            break
        if log.exists() and LOST in log.read_text(encoding="utf-8", errors="replace"):
            verdict = "the card was lost"
            game.kill()
            break
        time.sleep(0.5)
    if game.poll() is None:
        subprocess.run(["taskkill", "/pid", str(game.pid)], capture_output=True)  # asks its window to close
        try:
            game.wait(15)
        except subprocess.TimeoutExpired:
            game.kill()
            game.wait()
    if (data / "out").exists():
        shutil.copytree(data / "out", out, dirs_exist_ok=True)
    for log in [GAME / log for log in LOGS] + list(PLACE.glob("trace-*")):
        if log.exists():
            shutil.copy2(log, out)
    lua.unlink(missing_ok=True)
    print(f"{args.name}: {verdict} after {time.time() - start:.0f} s in lane {LANE}")
    if company:
        print(f"  (not alone on the card: {', '.join(sorted(company))}; its times do not compare, --timed for those)")
    log = out / "specter.log"
    if not args.stock and log.exists():
        said = log.read_text(encoding="utf-8", errors="replace")
        begun, ready = re.search(r"begun at ([\d.]+)", said), re.search(r"^ *([\d.]+)  renderer ready in", said, re.M)
        shots = sorted(picture.stat().st_mtime for picture in out.glob("*.png"))
        if begun and shots and (not ready or float(begun[1]) + float(ready[1]) > shots[0]):
            # (a new build makes its kernels first, for up to a minute, and the game shows itself as it is meanwhile)
            print("  (Specter was not ready before the first picture, which shows the plain game: give the tour a"
                  " longer `wait`)")
    if (out / "times.json").exists():
        card = {} if args.stock else parts(out, plan["frames"])
        for row in json.loads((out / "times.json").read_text()):
            print(f"  {row['name']:<12} {row['mean_ms']:7.2f} ms mean  {row['slowest_1pct_ms']:7.2f} ms slowest 1%")
            if of := card.get(row["name"]):
                listed = ", ".join(f"{name} {ms:.2f}" for name, ms in of.items())
                print(f"  {'':<12} {sum(of.values()):7.2f} ms on the card: {listed}")
    sys.exit(0 if verdict == "done" else 1)


if __name__ == "__main__":
    main()
