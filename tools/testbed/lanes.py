#!/usr/bin/env python3
"""Test lanes: several test games at once, each in a game folder of its own, as long as no timed run is on.

  lanes.py run [--timed] [--who NAME] -- COMMAND...   runs COMMAND with a lane of its own, and gives the lane back after
  lanes.py who                                        says who has which lane, and what new lanes wait for
  lanes.py make                                       brings the folder of every lane up to date with lane 0

COMMAND finds its lane's number in SPECTER_LANE and its game folder in SPECTER_LANE_GAME: tour.py runs there, and so
should anything else that puts files into the game or reads them back. tour.py takes a lane by itself, for the length of
its game, when SPECTER_LANE is not set.

Lane 0 is testbed/GarrysMod itself. Lane N is testbed/lanes/N/GarrysMod: the same game, with the files it only reads
linked to lane 0's (hard links, which take no room twice) and those it writes copied, so that no game writes into
another one's files. A lane is brought up to date with lane 0 each time it is taken. Up to LANES games run at once, and
a game more only while the card has ROOM left for it, and APART seconds after the last one started.

A timed run (--timed) has the card to itself, so that its times compare: from the moment it asks, no new test game
starts; once every lane is free it holds runs/timing.txt, which keeps new lanes (and builds) waiting until it is over.
It also waits for proof.exe, still.exe and builds to end, which use the card or the processor without a lane; they in
turn should not start while runs/timing.txt is there. The times of a test game beside others say nothing; tour.py
says when a game had company.

No lane is taken while the player plays or is about to: runs/play/playing.txt names a running play.py, or a Garry's Mod
runs that is none of the test copies. Source keeps its video settings in the registry, shared by every copy of the game:
the first lane taken saves them, the last one given back puts them back.
"""
import argparse
import contextlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time

import psutil

ROOT = pathlib.Path(__file__).resolve().parents[2]
FIRST = ROOT / "testbed" / "GarrysMod"
OTHERS = ROOT / "testbed" / "lanes"
HELD = ROOT / "runs" / "lanes"
TIMING = ROOT / "runs" / "timing.txt"
PLAYING = ROOT / "runs" / "play" / "playing.txt"
SAVED = HELD / "video-settings.reg"
# Test games start this many seconds apart: three starting at once crashed one in the game's own start-up (2026-12-18)
APART = 20
# A timed run waiting for the lanes to empty: no new test game starts meanwhile
NEXT = HELD / "timed-next.json"
SETTINGS = r"HKCU\Software\Valve\Source\garrysmod\Settings"
LANES = 3
# Room on the card, in MB, that one more test game with Specter needs beside those running
ROOM = 4500
# What the game only reads: linked into the lanes
READ = {".vpk", ".bsp", ".dll", ".exe", ".vtf", ".gma", ".vvd", ".vtx", ".mdl", ".phy", ".wav", ".mp3", ".ogg", ".pak",
        ".ttf", ".matter", ".jpg", ".png", ".ani", ".cur", ".pcf", ".dat", ".vcd", ".ico"}
# What test scripts put into the game's own folder of DLLs: never linked, so that copying over one changes only its
# lane; copied from lane 0 only where a lane has none
PLACED = ("d3d9", "specter", "nvngx", "amd_fidelityfx", "dxgi", "sl.", "trace-")
# What each run makes, or the game writes as it runs: not taken from lane 0 at all
OWN = {"garrysmod/data/specter", "garrysmod/console.log", "crashes", "bin/win64/specter.log",
       "bin/win64/gmod_win64_d3d9.log", "garrysmod/lua/autorun/specter_tour.lua",
       "garrysmod/lua/autorun/specter_film.lua", "chromium.log", "GPUCache", "bin/win64/specter_settings.txt"}
GAMES = ("gmod_win64.exe", "gmod.exe", "hl2.exe")


def game(lane):
    return FIRST if lane == 0 else OTHERS / str(lane) / "GarrysMod"


def _plain(path):
    return str(path).replace("\\", "/").lower()


def make(lane):
    """Brings the lane's folder up to date with lane 0's; says how many files it linked and copied."""
    if lane == 0:
        return 0, 0
    into = game(lane)
    linked = copied = 0
    for root, dirs, files in os.walk(FIRST):
        here = pathlib.Path(root).relative_to(FIRST)
        dirs[:] = [d for d in dirs if (here / d).as_posix() not in OWN]
        (into / here).mkdir(parents=True, exist_ok=True)
        for name in files:
            part = (here / name).as_posix()
            if part in OWN:
                continue
            source, target = pathlib.Path(root) / name, into / here / name
            placed = here.parts[:1] == ("bin",) and name.lower().startswith(PLACED)
            try:
                if placed:
                    if not target.exists():
                        shutil.copy2(source, target)
                        copied += 1
                elif source.suffix.lower() in READ:
                    if not (target.exists() and os.path.samefile(source, target)):
                        target.unlink(missing_ok=True)
                        os.link(source, target)
                        linked += 1
                else:
                    was, now = source.stat(), target.stat() if target.exists() else None
                    if now is None or (now.st_size, int(now.st_mtime)) != (was.st_size, int(was.st_mtime)):
                        # (never through a link: what is written here stays here)
                        target.unlink(missing_ok=True)
                        shutil.copy2(source, target)
                        copied += 1
            except OSError as error:
                print(f"lane {lane}: {part}: {error}", file=sys.stderr)
    return linked, copied


@contextlib.contextmanager
def _alone():
    """Only one process at a time looks at and changes who holds what."""
    HELD.mkdir(parents=True, exist_ok=True)
    path = HELD / "taking"
    while True:
        try:
            os.close(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
            break
        except FileExistsError:
            with contextlib.suppress(OSError):
                if time.time() - path.stat().st_mtime > 30:
                    path.unlink()
            time.sleep(0.05)
    try:
        yield
    finally:
        path.unlink(missing_ok=True)


def _me():
    me = psutil.Process()
    return {"pid": me.pid, "started": me.create_time()}


def _alive(said):
    try:
        return abs(psutil.Process(int(said["pid"])).create_time() - float(said["started"])) < 1
    except (KeyError, ValueError, TypeError, psutil.Error):
        return False


def held():
    """The lanes held now, each with who holds it; forgets those whose holder has gone."""
    found = {}
    for path in HELD.glob("lane*.json"):
        try:
            said = json.loads(path.read_text())
        except (OSError, ValueError):
            continue
        if _alive(said):
            found[int(path.stem[4:])] = said
        else:
            path.unlink(missing_ok=True)
    return found


def timing():
    """What timed run is on, if one is."""
    try:
        text = TIMING.read_text(errors="replace").strip()
        age = time.time() - TIMING.stat().st_mtime
    except OSError:
        return None
    try:
        said = json.loads(text)
    except ValueError:
        # (put up by hand, by a script of before the lanes)
        return text or "runs/timing.txt" if age < 6 * 3600 else None
    if _alive(said):
        return f"{said.get('who')} since {said.get('since')}"
    TIMING.unlink(missing_ok=True)
    return None


def waiting():
    """The timed run that waits for the card, if one does."""
    try:
        said = json.loads(NEXT.read_text())
    except (OSError, ValueError):
        return None
    if _alive(said):
        return said
    NEXT.unlink(missing_ok=True)
    return None


def player():
    """What says the player plays, or is about to, if anything."""
    with contextlib.suppress(OSError, ValueError, psutil.Error):
        if "play.py" in " ".join(psutil.Process(int(PLAYING.read_text())).cmdline()):
            return "the player's game (play.py)"
    ours = (_plain(FIRST) + "/", _plain(OTHERS) + "/")
    for process in psutil.process_iter(["name", "exe"]):
        if (process.info["name"] or "").lower() in GAMES:
            exe = _plain(process.info["exe"] or "")
            if not exe.startswith(ours):
                return f"a Garry's Mod not of the test copies ({process.info['exe'] or process.pid})"
    return None


def room():
    """MB free on the card, or None where nvidia-smi cannot say."""
    try:
        said = subprocess.run(["nvidia-smi", "--query-gpu=memory.used,memory.total", "--format=csv,noheader,nounits"],
                              capture_output=True, text=True, timeout=10).stdout.split(",")
        return int(said[1]) - int(said[0])
    except (OSError, ValueError, IndexError, subprocess.TimeoutExpired):
        return None


# What else uses the card or the processor and would change a timed run's times: a timed run waits for these to end
BUSY = ("proof.exe", "still.exe", "cargo.exe", "rustc.exe", "slangc.exe")


def busy():
    """Names of what runs of BUSY."""
    with contextlib.suppress(psutil.Error):
        return sorted({p.info["name"] for p in psutil.process_iter(["name"]) if (p.info["name"] or "").lower() in BUSY})
    return []


def _why_not(timed, now):
    if why := player():
        return f"the player first: {why}"
    if why := timing():
        return f"a timed run is on: {why}"
    next_ = waiting()
    if timed:
        if next_ and next_["pid"] != os.getpid():
            return f"another timed run is next: {next_['who']}"
        if now:
            return f"waiting for the test games to end: {', '.join(s['who'] for s in now.values())}"
        return f"waiting for {', '.join(names)} to end" if (names := busy()) else None
    if next_:
        return f"a timed run is next: {next_['who']}"
    if now and time.time() - max(s.get("at", 0) for s in now.values()) < APART:
        return f"test games start {APART} s apart"
    if len(now) >= LANES:
        return f"all {LANES} lanes in use: {', '.join(s['who'] for s in now.values())}"
    if now and (free := room()) is not None and free < ROOM:
        return f"the card has {free} MB free, a game more needs {ROOM}"
    return None


def take(who, timed=False):
    """Waits for a lane and takes it; gives back its number. A timed run takes lane 0 and the card with it."""
    said = None
    while True:
        with _alone():
            now = held()
            why = _why_not(timed, now)
            if not why:
                lane = 0 if timed else min(set(range(LANES)) - set(now))
                if not now:
                    # (one that ended without giving its lane back left the player's settings here: those first)
                    if SAVED.exists():
                        subprocess.run(["reg", "import", str(SAVED)], capture_output=True)
                    else:
                        subprocess.run(["reg", "export", SETTINGS, str(SAVED), "/y"], capture_output=True)
                mine = {**_me(), "who": who, "since": time.strftime("%X"), "at": time.time(), "timed": timed}
                (HELD / f"lane{lane}.json").write_text(json.dumps(mine))
                if timed:
                    TIMING.write_text(json.dumps(mine))
                    NEXT.unlink(missing_ok=True)
                break
            if timed and not waiting():
                NEXT.write_text(json.dumps({**_me(), "who": who, "since": time.strftime("%X")}))
        if why != said:
            print(time.strftime("%X"), f"{who}: {why}", flush=True)
            said = why
        time.sleep(2)
    if said:
        print(time.strftime("%X"), f"{who}: lane {lane}" + (", timed" if timed else ""), flush=True)
    linked, copied = make(lane)
    if linked or copied:
        print(f"lane {lane} brought up to date: {linked} files linked, {copied} copied", flush=True)
    return lane


def give(lane):
    """Gives the lane back (and the card, after a timed run); the last one out puts the player's video settings back."""
    with _alone():
        path = HELD / f"lane{lane}.json"
        with contextlib.suppress(OSError, ValueError):
            said = json.loads(path.read_text())
            if said["pid"] == os.getpid():
                path.unlink()
        for path in (TIMING, NEXT):
            with contextlib.suppress(OSError, ValueError, KeyError):
                if json.loads(path.read_text())["pid"] == os.getpid():
                    path.unlink()
        if not held() and SAVED.exists():
            subprocess.run(["reg", "import", str(SAVED)], capture_output=True)
            SAVED.unlink()


def company(lane):
    """The other lanes' holders now."""
    return [said["who"] for other, said in held().items() if other != lane]


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="what", required=True)
    run = sub.add_parser("run")
    run.add_argument("--timed", action="store_true")
    run.add_argument("--who", default=None)
    run.add_argument("command", nargs=argparse.REMAINDER)
    sub.add_parser("who")
    sub.add_parser("make")
    args = ap.parse_args()
    if args.what == "who":
        with _alone():
            now = held()
            for lane, said in sorted(now.items()):
                print(f"lane {lane}: {said['who']} since {said['since']}" + (" (timed)" if said.get("timed") else ""))
            if not now:
                print("no lane held")
            print("a new lane now:", _why_not(False, now) or "free")
        return
    if args.what == "make":
        for lane in range(1, LANES):
            print(f"lane {lane}: {'{} linked, {} copied'.format(*make(lane))}")
        return
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        sys.exit("lanes.py run: no command")
    who = args.who or " ".join(pathlib.Path(part).name for part in command[:2])
    lane = take(who, args.timed)
    try:
        env = {**os.environ, "SPECTER_LANE": str(lane), "SPECTER_LANE_GAME": str(game(lane))}
        code = subprocess.call(command, env=env)
    finally:
        give(lane)
    sys.exit(code)


if __name__ == "__main__":
    main()
