#!/usr/bin/env python3
"""One test game that keeps running while Specter changes under it: shaders through tools/live/shaders.py, settings through
tools/live/set.py, console commands through `game.py say`. Any checkout (a worktree too) may push to it.

  game.py start [--who NAME] [--map gm_construct] [--size 1366x768] [--minutes 30] [--front] [-- game arguments]
  game.py stop                 closes the game (asked first, ended after 15 s)
  game.py status               whose game it is, what build, and what the live folder holds
  game.py log [N]              the last N lines of Specter's log (kernels made anew, settings taken, errors)
  game.py say COMMAND          a console command, such as "map gm_flatgrass" or "setpos 0 0 100; setang 0 90 0"
  game.py shot NAME            the game's picture as it is, to runs/live/shots/NAME.jpg

`start` stays with the game until it ends, so run it in the background; its claim is runs/live/game.txt. Build and start
after `. runs/env.sh`, which names NVIDIA's DLSS SDK: without it there is no Ray Reconstruction, and pictures are noisy
and not comparable. It starts the GMod test copy (testbed/GarrysMod, never the installed game nor the player's copy) aside,
as tour.py does, and frees the mouse once the map is in as tours do (gui.EnableScreenClicker): behind the windows in
use, at full speed, with "TEST live" at its top left (pictures are taken without it). Keys do not move the player
there, so pictures taken one after the other show the same place; `say "setpos X Y Z; setang P Y R"` does. Specter's
DLLs are those of this checkout's target/release, or of the folder SPECTER_BUILD names. The live folder (runs/live/spv) and the copy's settings file are emptied first, so the game
begins with what its build has and its usual settings, and SPECTER_LIVE points it at that folder. However it ends, both
are emptied again (tour.py refuses to run while a settings file lies beside the DLL), and the DLLs it replaced in the
test copy are put back as they were.

It gives way: it does not start while another Garry's Mod runs, while somebody times on the card (runs/gpu-mine.txt) or
holds it (runs/net2/hold); it holds the card itself while it runs (a training steps back meanwhile), and closes as soon
as the player wants to play, after --minutes, or when the card no longer answers. Source keeps its video settings in the
registry, shared by every copy of the game: they are saved before and put back after.
"""
import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time

import psutil

sys.dont_write_bytecode = True
from common import CLAIM, GAME, HERE, LOG, MAIN, PLACE, ROOT, SETTINGS, SPIRV

sys.path.insert(0, str(ROOT / "tools/testbed"))
import aside  # noqa: E402

NVIDIA = "nvngx_dlssd.dll"
LUA = GAME / "garrysmod/lua/autorun/specter_live.lua"
TOUR_LUA = GAME / "garrysmod/lua/autorun/specter_tour.lua"
VIDEO = r"HKCU\Software\Valve\Source\garrysmod\Settings"
SAVED_VIDEO = HERE / "video-settings.reg"
SHOTS = HERE / "shots"
# What was in the test copy before, put back however the game ends
KEPT = HERE / "kept"
# Asks the keeper (`start`) to close the game
STOP = HERE / "stop"
# The card's etiquette on this machine, where it has one
TIMING = MAIN / "runs/gpu-mine.txt"
HOLD = MAIN / "runs/net2/hold"
PLAYING = MAIN / "runs/play/playing.txt"
# What Specter's log says once the card no longer answers: the game stands still from then on
LOST = "the card does not finish"
GAMES = ("gmod_win64.exe", "gmod.exe", "hl2.exe")


def games():
    """Every Garry's Mod that runs, without the helpers each starts for its web pages (those have a --type)."""
    found = []
    for process in psutil.process_iter(["name", "cmdline"]):
        try:
            if (process.info["name"] or "").lower() in GAMES and not any(
                    part.startswith("--type=") for part in process.info["cmdline"] or []):
                found.append(process.pid)
        except psutil.Error:
            pass
    return found


def alive(pid):
    return psutil.pid_exists(pid)


def player_wants():
    """Whether the player's own launcher (runs/play/play.py) is up."""
    try:
        return "play.py" in " ".join(psutil.Process(int(PLAYING.read_text())).cmdline())
    except (OSError, ValueError, psutil.Error):
        return False


def claim():
    try:
        return json.loads(CLAIM.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def say(pid, text):
    """A console command for the game, through the message every Source game listens to."""
    import ctypes
    from ctypes import wintypes as w

    user = ctypes.windll.user32

    class Copy(ctypes.Structure):
        _fields_ = [("data", ctypes.c_size_t), ("size", w.DWORD), ("bytes", ctypes.c_char_p)]

    user.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, ctypes.POINTER(Copy), w.UINT, w.UINT,
                                         ctypes.POINTER(ctypes.c_size_t)]
    done = []

    @ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def each(window, _):
        owner, kind = w.DWORD(), ctypes.create_unicode_buffer(99)
        user.GetWindowThreadProcessId(window, ctypes.byref(owner))
        user.GetClassNameW(window, kind, 99)
        if owner.value == pid and kind.value == "Valve001":
            data, answer = text.encode() + b"\0", ctypes.c_size_t()
            copy = Copy(0, len(data), data)
            done.append(user.SendMessageTimeoutW(window, 0x4A, 0, ctypes.byref(copy), 2, 5000, ctypes.byref(answer)))
        return True

    user.EnumWindows(each, 0)
    return any(done)


def hold_card(who):
    """Waits for the card to be free, then holds it. False if it stayed taken."""
    for waited in range(240):
        taken = [f"{path.name}: {path.read_text(errors='replace').strip()}" for path in (TIMING, HOLD)
                 if path.exists() and path.read_text(errors="replace").strip() != who]
        if not taken:
            break
        if waited == 0:
            print(time.strftime("%X"), f"the card is taken ({'; '.join(taken)}); waiting", flush=True)
        time.sleep(5)
    else:
        return False
    if HOLD.parent.exists():
        HOLD.write_text(who)
        # A training that sees the hold steps back within a few seconds and says so in its log
        trainings = [log for log in MAIN.glob("runs/*/log.txt") if time.time() - log.stat().st_mtime < 600]
        for _ in range(45):
            if all("making way" in "".join(log.read_text(errors="replace").splitlines(True)[-2:]) for log in trainings):
                break
            time.sleep(2)
    return True


def let_go(who):
    try:
        if HOLD.read_text(errors="replace").strip() == who:
            HOLD.unlink()
    except OSError:
        pass


def start(args):
    if (held := claim()) and alive(held["pid"]):
        sys.exit(f"the live game of {held['who']} runs already (pid {held['pid']}); push to it, or stop it first")
    if games() or player_wants():
        sys.exit("a Garry's Mod runs, or the player is about to play; not starting")
    built = pathlib.Path(os.environ.get("SPECTER_BUILD", ROOT / "target/release"))
    ours = {"d3d9.dll": built / "d3d9.dll", "specter_dxvk.dll": built / "specter_dxvk.dll"}
    for fallback in (ROOT / "build/dxvk", MAIN / "build/dxvk"):
        if not ours["specter_dxvk.dll"].exists():
            ours["specter_dxvk.dll"] = fallback / "specter_dxvk.dll"
    missing = [str(path) for path in ours.values() if not path.exists()]
    if missing:
        sys.exit(f"not built: {', '.join(missing)}")
    if not hold_card(args.who):
        sys.exit("the card stayed taken for 20 minutes; not starting")
    try:
        run(args, ours)
    finally:
        let_go(args.who)
        tidy()


def keep(names):
    """Keeps the test copy's own DLLs aside, to be put back by `tidy`."""
    KEPT.mkdir(parents=True, exist_ok=True)
    for name in names:
        if (PLACE / name).exists() and not (KEPT / name).exists():
            shutil.copy2(PLACE / name, KEPT / name)
    (KEPT / "names.txt").write_text("\n".join(names))


def tidy():
    """Leaves the test copy as it was: its own DLLs, no settings file (tour.py refuses to run while one is there)."""
    if (KEPT / "names.txt").exists():
        for name in (KEPT / "names.txt").read_text().split():
            if (KEPT / name).exists():
                shutil.copy2(KEPT / name, PLACE / name)
                (KEPT / name).unlink()
            else:
                (PLACE / name).unlink(missing_ok=True)
        (KEPT / "names.txt").unlink()
    SETTINGS.unlink(missing_ok=True)
    LUA.unlink(missing_ok=True)
    CLAIM.unlink(missing_ok=True)
    STOP.unlink(missing_ok=True)
    for file in SPIRV.glob("*.spv"):
        file.unlink()


def run(args, ours):
    HERE.mkdir(parents=True, exist_ok=True)
    SPIRV.mkdir(exist_ok=True)
    STOP.unlink(missing_ok=True)
    for file in SPIRV.glob("*.spv"):
        file.unlink()
    sdk = os.environ.get("SPECTER_DLSS_SDK")
    keep([*ours, NVIDIA] if sdk else list(ours))
    for name, path in ours.items():
        shutil.copy2(path, PLACE / name)
    if sdk:
        shutil.copy2(pathlib.Path(sdk) / "lib/Windows_x86_64/rel" / NVIDIA, PLACE / NVIDIA)
    else:
        print("SPECTER_DLSS_SDK is not set (. runs/env.sh): no Ray Reconstruction, so pictures are noisy", flush=True)
    SETTINGS.unlink(missing_ok=True)
    LOG.unlink(missing_ok=True)
    TOUR_LUA.unlink(missing_ok=True)
    shutil.copy2(ROOT / "tools/live/specter_live.lua", LUA)
    subprocess.run(["reg", "export", VIDEO, str(SAVED_VIDEO), "/y"], check=True, capture_output=True)

    width, height = args.size.split("x")
    command = [str(GAME / "gmod_win64.exe"), "-game", "garrysmod", "-insecure", "-noworkshop", "-novid", "-condebug",
               # (what is set here is not to get into the settings the player has in the Steam Cloud)
               "+cl_cloud_settings", "0",
               "-windowed", "-noborder", "-w", width, "-h", height, "+volume", "0", "+fps_max", "0", "+mat_vsync", "0",
               *aside.ARGUMENTS, "+cl_showhints", "0", "+sv_cheats", "1", "+maxplayers", "1", *args.extra, "+map", args.map]
    env = {**os.environ, "SPECTER_TIMES": "1", "SPECTER_LIVE": str(SPIRV)}
    game = (subprocess.Popen if args.front else aside.start)(command, cwd=GAME, env=env)
    began = time.time()
    CLAIM.write_text(json.dumps({"pid": game.pid, "who": args.who, "build": str(ours["d3d9.dll"].parent),
                                 "checkout": str(ROOT), "began": time.strftime("%Y-%m-%d %H:%M:%S"),
                                 "until": time.strftime("%H:%M:%S", time.localtime(began + args.minutes * 60))}))
    print(time.strftime("%X"), f"the live game runs (pid {game.pid}), for {args.minutes} minutes at most", flush=True)
    verdict = None
    while verdict is None:
        time.sleep(1)
        if game.poll() is not None:
            verdict = f"it ended (code {game.returncode & 0xffffffff:#x})"
        elif STOP.exists():
            verdict = "asked to stop"
        elif time.time() - began > args.minutes * 60:
            verdict = f"its {args.minutes} minutes are over"
        elif player_wants() or any(pid != game.pid for pid in games()):
            verdict = "the player's turn"
        elif LOG.exists() and LOST in LOG.read_text(encoding="utf-8", errors="replace"):
            verdict = "the card was lost"
            game.kill()
    if game.poll() is None:
        try:
            helpers = psutil.Process(game.pid).children(recursive=True)
        except psutil.Error:
            helpers = []
        subprocess.run(["taskkill", "/pid", str(game.pid)], capture_output=True)  # asks its window to close
        try:
            game.wait(15)
        except subprocess.TimeoutExpired:
            game.kill()
            game.wait()
        for helper in psutil.wait_procs(helpers, 2)[1]:
            helper.kill()
    subprocess.run(["reg", "import", str(SAVED_VIDEO)], capture_output=True)
    if LOG.exists():
        shutil.copy2(LOG, HERE / "specter.log")
    print(time.strftime("%X"), f"the live game is closed: {verdict}; its log is in {HERE / 'specter.log'}", flush=True)


def stop():
    held = claim()
    if not held or not alive(held["pid"]):
        tidy()
        print("no live game runs")
        return
    STOP.write_text(time.strftime("%X"))
    for _ in range(40):
        if not alive(held["pid"]):
            print(f"the live game of {held['who']} is closed")
            return
        time.sleep(1)
    # (no keeper left to do it)
    try:
        game = psutil.Process(held["pid"])
        for process in [*game.children(recursive=True), game]:
            process.kill()
    except psutil.Error:
        pass
    tidy()
    print(f"the live game of {held['who']} had no keeper; it was ended")


def status():
    held = claim()
    if not held or not alive(held["pid"]):
        print("no live game runs")
    else:
        print("\n".join(f"{key}: {value}" for key, value in held.items()))
    pushed = sorted(path.stem for path in SPIRV.glob("*.spv"))
    print(f"live kernels: {' '.join(pushed) if pushed else 'none (all as built)'}")
    if SETTINGS.exists():
        lines = [line for line in SETTINGS.read_text(encoding="utf-8").splitlines() if line and not line.startswith("#")]
        print(f"settings: {', '.join(lines) if lines else 'usual'}")


def log(lines):
    text = LOG.read_text(encoding="utf-8", errors="replace") if LOG.exists() else ""
    print("\n".join(text.splitlines()[-lines:]))


def running_pid():
    held = claim()
    if not held or not alive(held["pid"]):
        sys.exit("no live game runs")
    return held["pid"]


def shot(name):
    pid = running_pid()
    folder = GAME / "garrysmod/screenshots"
    before = set(folder.glob("*.jpg")) if folder.exists() else set()
    say(pid, "specter_live_sign 0")
    time.sleep(0.3)
    say(pid, "jpeg_quality 95; jpeg")
    for _ in range(40):
        time.sleep(0.25)
        new = set(folder.glob("*.jpg")) - before if folder.exists() else set()
        if new:
            time.sleep(0.5)
            SHOTS.mkdir(parents=True, exist_ok=True)
            out = SHOTS / f"{name}.jpg"
            shutil.move(max(new, key=lambda path: path.stat().st_mtime), out)
            print(out)
            break
    else:
        print("no picture came")
    say(pid, "specter_live_sign 1")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("what", choices=["start", "stop", "status", "log", "say", "shot"])
    ap.add_argument("rest", nargs="*")
    ap.add_argument("--who", default=os.environ.get("SPECTER_WHO", "live"))
    ap.add_argument("--map", default="gm_construct")
    ap.add_argument("--size", default="1366x768")
    ap.add_argument("--minutes", type=float, default=30)
    ap.add_argument("--front", action="store_true")
    args = ap.parse_args()
    args.extra = args.rest
    match args.what:
        case "start":
            start(args)
        case "stop":
            stop()
        case "status":
            status()
        case "log":
            log(int(args.rest[0]) if args.rest else 30)
        case "say":
            print("said" if say(running_pid(), " ".join(args.rest)) else "the game did not take it")
        case "shot":
            shot(args.rest[0] if args.rest else time.strftime("%H%M%S"))


if __name__ == "__main__":
    main()
