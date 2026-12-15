#!/usr/bin/env bash
# Builds third_party/dxvk's d3d9.dll with Specter's patches as build/dxvk/specter_dxvk.dll (64-bit).
# Needs: meson and ninja (pip), a MinGW-w64 gcc and glslang (the Vulkan SDK) on PATH.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
src=$root/third_party/dxvk
out=$root/build/dxvk
patch=$root/patches/dxvk/0001-host.patch
if ! git -C "$src" apply --reverse --check "$patch" 2>/dev/null; then
  git -C "$src" reset -q --hard
  git -C "$src" clean -fdq src
  git -C "$src" apply "$patch"
fi
ninja_dir=$(python -c "import ninja; print(ninja.BIN_DIR)" 2>/dev/null || true)
[ -n "$ninja_dir" ] && PATH="$(cygpath -u "$ninja_dir" 2>/dev/null || echo "$ninja_dir"):$PATH"
cross=()
if [ "$(uname -s)" = Linux ]; then cross=(--cross-file "$src/build-win64.txt"); else export CC=gcc CXX=g++; fi
if [ ! -f "$out/build.ninja" ]; then
  python -m mesonbuild.mesonmain setup "${cross[@]}" --buildtype release \
    -Denable_dxgi=false -Denable_d3d8=false -Denable_d3d10=false -Denable_d3d11=false "$out" "$src"
fi
ninja -C "$out" -j "${SPECTER_JOBS:-6}" src/d3d9/d3d9.dll
cp "$out/src/d3d9/d3d9.dll" "$out/specter_dxvk.dll"
strip "$out/specter_dxvk.dll" 2>/dev/null || x86_64-w64-mingw32-strip "$out/specter_dxvk.dll"
ls -l "$out/specter_dxvk.dll"
