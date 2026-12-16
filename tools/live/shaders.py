#!/usr/bin/env python3
"""Compiles shaders for the live game (tools/live/game.py), which makes them into kernels before its next frame.

  shaders.py                watches shaders/*.slang and pushes what each change touches, until stopped
  shaders.py --once [FILE]  pushes what FILE touches (each a name or path in shaders/), or every kernel without FILE
  shaders.py --clear        takes everything out of the live folder: the game goes back to what was built in
  --from DIR                the shaders of another folder (a scratch copy to try something), instead of shaders/

A change to a shader pushes each kernel whose shader imports it, however far down. Each is compiled with the very flags of
crates/specter-render/build.rs, written beside its place and then renamed, so the game never reads half a file. A shader
that does not compile is named with slangc's words, and the game keeps what it had. What the renderer can make anew is
listed in KERNELS in crates/specter-render/src/renderer.rs; the rest (matter, deepen, net, peek) needs a new game.
A change to a struct the Rust side mirrors (scene.slang's Frame and the others) needs a new build and game as well:
this warns where a changed file has one.
"""
import argparse
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

from common import ROOT, SPIRV

SHADERS = ROOT / "shaders"
RENDERER = ROOT / "crates/specter-render/src/renderer.rs"
# The structs whose layout the Rust side writes or reads itself
MIRRORED = re.compile(r"^struct (Vertex|Part|Instance|Maps|Material|Eye|Lamp|Shiner|Ember|Glare|Spark|Glow|Spot|Known|"
                      r"Gist|Cells|Count|Seen|Dented|Grain|State|Frame)\b", re.M)


def slangc():
    name = "slangc.exe" if os.name == "nt" else "slangc"
    if os.environ.get("SLANGC"):
        return os.environ["SLANGC"]
    sdk = os.environ.get("VULKAN_SDK")
    for path in [pathlib.Path(sdk) / "Bin" / name, pathlib.Path(sdk) / "bin" / name] if sdk else []:
        if path.exists():
            return str(path)
    return shutil.which(name) or name


def live_kernels():
    """The names in the renderer's KERNELS, which it can make anew while the game runs."""
    text = RENDERER.read_text(encoding="utf-8")
    table = re.search(r"const KERNELS[^=]*=\s*built_in!\[(.*?)\];", text, re.S)
    return set(re.findall(r'"(\w+)"', table[1])) if table else set()


def imports(path):
    return set(re.findall(r"^\s*import\s+([\w.]+)\s*;", path.read_text(encoding="utf-8", errors="replace"), re.M))


def entries():
    """Every shader with an entry point, as build.rs finds them."""
    return sorted(path for path in SHADERS.glob("*.slang") if '[shader("compute")]' in path.read_text(encoding="utf-8"))


def touched(changed):
    """The entry shaders that are or import (however far down) one of the `changed` shader names."""
    found = []
    for entry in entries():
        seen, todo = set(), [entry.stem]
        while todo:
            name = todo.pop()
            if name in seen:
                continue
            seen.add(name)
            file = SHADERS / f"{name}.slang"
            if file.exists():
                todo.extend(imports(file))
        if seen & changed:
            found.append(entry)
    return found


def compile_one(entry, live):
    """Compiles one shader into the live folder; None if it went well, else what slangc said."""
    SPIRV.mkdir(parents=True, exist_ok=True)
    out = SPIRV / f"{entry.stem}.spv"
    building = SPIRV / f"{entry.stem}.spv.building"
    command = [slangc(), str(entry), "-target", "spirv", "-profile", "spirv_1_5", "-entry", "main", "-stage", "compute",
               "-O2", "-fvk-use-scalar-layout", "-fvk-use-entrypoint-name", "-matrix-layout-row-major", "-I", str(SHADERS),
               "-o", str(building)]
    result = subprocess.run(command, capture_output=True, text=True, errors="replace")
    if result.returncode != 0 or not building.exists():
        building.unlink(missing_ok=True)
        return (result.stderr + result.stdout).strip() or f"slangc ended with {result.returncode}"
    if entry.stem in live:
        os.replace(building, out)
    else:
        building.unlink()
    return None


def push(changed, why):
    live = live_kernels()
    for name in sorted(changed):
        file = SHADERS / f"{name}.slang"
        if file.exists() and (mirrored := MIRRORED.findall(file.read_text(encoding="utf-8", errors="replace"))):
            print(f"  {name}.slang has structs the Rust side mirrors ({', '.join(mirrored)}): if their layout changed, "
                  f"this needs a new build and game")
    chosen = touched(changed)
    if not chosen:
        print(f"{why}: no kernel uses it")
        return True
    began = time.time()
    with ThreadPoolExecutor(max_workers=min(4, os.cpu_count() or 1)) as pool:
        said = dict(zip(chosen, pool.map(lambda entry: compile_one(entry, live), chosen)))
    pushed = [entry.stem for entry, error in said.items() if error is None and entry.stem in live]
    kept = [entry.stem for entry, error in said.items() if error is None and entry.stem not in live]
    print(f"{why}: {time.time() - began:.1f} s")
    if pushed:
        print(f"  pushed: {' '.join(pushed)}")
    if kept:
        print(f"  compiled, but these need a new game: {' '.join(kept)}")
    for entry, error in said.items():
        if error is not None:
            print(f"  {entry.name} does not compile; the game keeps what it had:\n" +
                  "\n".join("    " + line for line in error.splitlines()[:30]))
    return all(error is None for error in said.values())


def stamps():
    return {path.stem: path.stat().st_mtime_ns for path in SHADERS.glob("*.slang")}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--once", action="store_true")
    ap.add_argument("--clear", action="store_true")
    ap.add_argument("--from", dest="source", type=pathlib.Path)
    ap.add_argument("files", nargs="*")
    args = ap.parse_args()
    if args.source:
        global SHADERS
        SHADERS = args.source.resolve()
    if args.clear:
        for file in SPIRV.glob("*.spv"):
            file.unlink()
        print(f"{SPIRV} is empty: the game goes back to what was built in")
        return
    if args.once:
        names = {pathlib.Path(file).stem for file in args.files} or {entry.stem for entry in entries()}
        sys.exit(0 if push(names, ", ".join(sorted(names)) if args.files else "every kernel") else 1)
    print(f"watching {SHADERS} for {SPIRV}", flush=True)
    before = stamps()
    while True:
        time.sleep(0.3)
        now = stamps()
        changed = {name for name in now.keys() | before.keys() if now.get(name) != before.get(name)}
        if changed:
            # (an editor that writes in steps is given a moment to finish)
            time.sleep(0.2)
            now = stamps()
            push(changed, ", ".join(sorted(changed)))
            sys.stdout.flush()
        before = now


if __name__ == "__main__":
    main()
