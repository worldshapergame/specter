#!/usr/bin/env python3
"""Shortens a frame trace (SPECTER_TRACE, crates/capture-d3d9/src/trace.rs) to one line for each run of like draws."""
import collections
import re
import sys

RENDER_STATES = {7: "z", 14: "zwrite", 15: "atest", 19: "src", 20: "dst", 27: "blend", 168: "mask"}


def main():
    target, view, rows, states = "?", "?", {}, {}
    calls, runs = collections.Counter(), []
    vertex_constants = 0
    for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
        name, _, rest = line.strip().partition(" ")
        calls[name] += 1
        if name == "SetRenderTarget" and rest.startswith("0 "):
            target = rest[2:]
        elif name == "SetViewport":
            view = rest
        elif name == "SetRenderState":
            state, value = map(int, rest.split())
            states[state] = value
        elif name == "SetVertexShaderConstantF":
            first, count = map(int, re.match(r"c(\d+) x(\d+)", rest).groups())
            vertex_constants += count
            for i, row in enumerate(re.findall(r"\[([^\]]*)\]", rest)):
                rows[first + i] = [float(v) for v in row.split()]
        elif name.startswith("Draw"):
            w = rows.get(11, [0, 0, 0, 0])
            size = sum(v * v for v in w[:3]) ** 0.5
            kind = "flat" if size < 1e-6 else f"eye w={[round(v, 3) for v in w]}"
            what = [f"{n}={states[s]}" for s, n in RENDER_STATES.items() if s in states]
            key = (target, view, kind, " ".join(what))
            if not runs or runs[-1][0] != key:
                runs.append([key, 0, 0])
            runs[-1][1] += 1
            count = re.search(r"count (\d+)", rest)
            runs[-1][2] += int(count.group(1)) if count else 0
        elif name in ("StretchRect", "Clear", "BeginScene", "EndScene", "--", "SetDepthStencilSurface"):
            runs.append([(line.strip(),), 0, 0])
    last = (None, None)
    for key, draws, triangles in runs:
        if draws == 0:
            print(key[0])
            continue
        if key[:2] != last:
            print(f"== target {key[0]}  view {key[1]}")
            last = key[:2]
        print(f"   {draws:4} draws {triangles:7} triangles  {key[2]}  {key[3]}")
    print(dict(calls.most_common()), "vertex constants", vertex_constants)


main()
