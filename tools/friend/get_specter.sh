#!/usr/bin/env bash
# Specter for Garry's Mod on Linux, through Steam's Proton (Specter is made for the game's 64-bit Windows build, which
# Proton runs; DXVK, which Specter is built into, is what Proton draws Direct3D with anyway).
#
#   bash get_specter.sh
#       Puts the newest Specter into this computer's Garry's Mod: Specter itself (replacing any Specter that is there,
#       which is kept aside), the Specter showcase map, Specter glass with its time of day, and Specter together. Then it
#       says what to put in the game's launch options in Steam.
#   specter_update.sh %command%
#       (as Garry's Mod's launch options, once) Before each start, looks whether a newer Specter is out on GitHub, takes
#       it if so, then starts the game with Specter. Where GitHub cannot be reached, the game starts with the Specter it
#       has. What it did is in bin/win64/specter_update.log.
#
# Or, without downloading this first:
#   curl -fsSL https://raw.githubusercontent.com/worldshapergame/specter/main/tools/friend/get_specter.sh | bash
set -u
REPO=worldshapergame/specter
ASSET=specter-gmod.tar.gz
UA="User-Agent: specter-installer"

PLAY=0
[ $# -gt 0 ] && PLAY=1
LOG=/dev/null
say() { if [ $PLAY = 1 ]; then echo "$(date '+%F %T')  $*" >> "$LOG"; else echo "$*"; fi; }
start_game() {
    # (Specter's d3d9.dll beside the game before Proton's own; -insecure: it stays off VAC servers)
    export WINEDLLOVERRIDES="d3d9=n,b${WINEDLLOVERRIDES:+;$WINEDLLOVERRIDES}"
    exec "$@" -insecure
}
stop_here() {
    say "$1"
    if [ $PLAY = 1 ]; then start_game "${GAME_COMMAND[@]}"; fi
    exit 1
}
GAME_COMMAND=("$@")

# Where Steam keeps Garry's Mod: Steam's own folders (also as a Flatpak or a Snap), and every library folder they list
find_garrysmod() {
    local steam lib
    local -a libs=()
    for steam in "$HOME/.steam/steam" "$HOME/.steam/root" "$HOME/.local/share/Steam" \
        "$HOME/.var/app/com.valvesoftware.Steam/.local/share/Steam" "$HOME/snap/steam/common/.local/share/Steam"; do
        [ -d "$steam" ] || continue
        libs+=("$steam")
        if [ -f "$steam/steamapps/libraryfolders.vdf" ]; then
            while IFS= read -r lib; do libs+=("$lib"); done < <(
                sed -n 's/^[[:space:]]*"path"[[:space:]]*"\(.*\)"[[:space:]]*$/\1/p' "$steam/steamapps/libraryfolders.vdf")
        fi
    done
    for lib in "${libs[@]}"; do
        if [ -d "$lib/steamapps/common/GarrysMod/garrysmod" ]; then
            echo "$lib/steamapps/common/GarrysMod"
            return
        fi
    done
}

# The game: where this copy lies (bin/win64 of it), or where Steam has it
HERE=$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd)
GAME=""
if [ -n "$HERE" ] && [ -d "$HERE/../../garrysmod" ]; then GAME=$(cd "$HERE/../.." && pwd); fi
[ -z "$GAME" ] && GAME=$(find_garrysmod)
BIN="$GAME/bin/win64"
[ $PLAY = 1 ] && [ -d "$BIN" ] && LOG="$BIN/specter_update.log"

say "Specter for Garry's Mod"
if [ -z "$GAME" ]; then
    [ $PLAY = 1 ] && stop_here "Garry's Mod was not found."
    read -r -p "Garry's Mod was not found. Paste its folder (the one with garrysmod in it): " GAME </dev/tty
    [ -d "$GAME/garrysmod" ] || stop_here "There is no garrysmod folder in $GAME."
    BIN="$GAME/bin/win64"
fi
say "Garry's Mod: $GAME"

if [ ! -f "$BIN/gmod.exe" ]; then
    stop_here "Specter needs the 64-bit Windows Garry's Mod, through Proton. In Steam: right-click Garry's Mod,
Properties: in Compatibility, tick 'Force the use of a specific Steam Play compatibility tool' and pick Proton
Experimental; in Betas, choose 'x86-64 - Chromium + 64-bit binaries'. Let it update, then run this again."
fi

for tool in curl tar sha256sum python3; do
    command -v $tool >/dev/null || stop_here "Specter's installer needs $tool."
done

# (a game already running keeps the Specter it has)
if [ $PLAY = 0 ]; then
    while pgrep -f 'GarrysMod.*gmod\.exe' >/dev/null; do
        read -r -p "Garry's Mod is running. Close it, then press Enter" _ </dev/tty
    done
fi

# The newest release that has the package (a test release too): its name, which upload, where, and its SHA-256
say "Looking for the newest Specter..."
JSON=$(curl -fsSL --max-time 15 -H "$UA" -H "Accept: application/vnd.github+json" \
    "https://api.github.com/repos/$REPO/releases?per_page=20") || JSON='[]'
FOUND=$(printf '%s' "$JSON" | python3 -c '
import json, sys
for release in json.load(sys.stdin):
    for asset in release.get("assets", []):
        if asset.get("name") == sys.argv[1]:
            digest = (asset.get("digest") or "").removeprefix("sha256:")
            print(release["tag_name"], asset["id"], asset["browser_download_url"], digest)
            sys.exit()
' "$ASSET" 2>/dev/null)
read -r TAG ID URL DIGEST <<< "$FOUND"
if [ -z "${URL:-}" ]; then
    # Fall back to direct release downloads on API rate limits.
    BASE="https://github.com/$REPO/releases"
    SUMS=$(curl -fsSL --max-time 15 -H "$UA" "$BASE/latest/download/SHA256SUMS.txt") || stop_here "GitHub could not be reached."
    TAG=$(printf '%s\n' "$SUMS" | sed -nE 's/^# Specter (v[0-9]+\.[0-9]+\.[0-9]+)$/\1/p')
    DIGEST=$(printf '%s\n' "$SUMS" | awk -v file="$ASSET" '$2 == file { print $1 }')
    [[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ && "$DIGEST" =~ ^[0-9a-f]{64}$ ]] || stop_here "Missing release tag or checksum."
    URL="$BASE/download/$TAG/$ASSET"
fi
VERSION="$TAG ${DIGEST:-$ID}"
HAD=$(cat "$BIN/specter_version.txt" 2>/dev/null | tr -d '\r\n')
if [ $PLAY = 1 ] && [ "$HAD" = "$VERSION" ]; then
    say "Specter $TAG is the newest."
    start_game "${GAME_COMMAND[@]}"
fi
say "Specter $TAG"

TEMP=$(mktemp -d) || stop_here "No room for the download."
trap 'rm -rf "$TEMP"' EXIT
say "Downloading..."
curl -fsSL -H "$UA" -o "$TEMP/$ASSET" "$URL" || stop_here "The download failed."
# (GitHub says what the upload's SHA-256 is; a download that differs is not used)
if [ -n "${DIGEST:-}" ]; then
    GOT=$(sha256sum "$TEMP/$ASSET" | cut -d' ' -f1)
    [ "$GOT" = "$DIGEST" ] || stop_here "The download is not what GitHub says it is."
fi
mkdir "$TEMP/unpacked"
tar -xzf "$TEMP/$ASSET" -C "$TEMP/unpacked" || stop_here "The download could not be unpacked."
U="$TEMP/unpacked"
for needed in bin/win64/d3d9.dll bin/win64/specter_dxvk.dll garrysmod/maps/specter_showcase.bsp; do
    [ -f "$U/$needed" ] || stop_here "The download is not whole ($needed is missing)."
done

# Specter: the Specter that is there now is kept aside (the last two of those), then replaced
ASIDE="$BIN/specter_before_$(date +%Y%m%d-%H%M%S)"
for name in d3d9.dll specter_dxvk.dll specter_net.bin; do
    if [ -f "$BIN/$name" ]; then mkdir -p "$ASIDE" && cp "$BIN/$name" "$ASIDE/"; fi
done
ls -1d "$BIN"/specter_before_* 2>/dev/null | sort -r | tail -n +3 | while IFS= read -r old; do rm -rf "$old"; done
cp "$U"/bin/win64/* "$BIN/"
chmod +x "$BIN/specter_update.sh" 2>/dev/null

# The recogniser of materials: Specter's settings beside it say where it lies, as the game sees it through Proton
# (drive Z: is /); other settings stay as they are
if [ -f "$BIN/specter_net.bin" ]; then
    SETTINGS="$BIN/specter_settings.txt"
    NET="Z:$(printf '%s' "$BIN/specter_net.bin" | tr '/' '\\')"
    { [ -f "$SETTINGS" ] && grep -v '^[[:space:]]*SPECTER_NET[[:space:]]*=' "$SETTINGS" | tr -d '\r'; echo "SPECTER_NET=$NET"; } \
        | sed 's/$/\r/' > "$SETTINGS.new" && mv "$SETTINGS.new" "$SETTINGS"
fi

# Only install the two Specter audio modules and their entry points.
for rel in bin/gmcl_specter_audio_win64.dll bin/gmsv_specter_audio_win64.dll autorun/client/specter_audio.lua autorun/server/specter_audio.lua; do
    [ -f "$U/garrysmod/lua/$rel" ] || continue
    dest="$GAME/garrysmod/lua/$rel"
    mkdir -p "$(dirname "$dest")" && cp "$U/garrysmod/lua/$rel" "$dest" || stop_here "Could not install $rel."
done

# The map, and the add-ons: each of these folders is replaced whole, no other is touched
mkdir -p "$GAME/garrysmod/maps" "$GAME/garrysmod/addons"
cp "$U/garrysmod/maps/specter_showcase.bsp" "$GAME/garrysmod/maps/"
for addon in specter_glass specter_together; do
    [ -d "$U/garrysmod/addons/$addon" ] || continue
    rm -rf "$GAME/garrysmod/addons/$addon"
    cp -r "$U/garrysmod/addons/$addon" "$GAME/garrysmod/addons/"
    say "  add-on $addon"
done
printf '%s' "$VERSION" > "$BIN/specter_version.txt"

if [ $PLAY = 1 ]; then
    say "Updated to Specter $TAG."
    start_game "${GAME_COMMAND[@]}"
fi
echo ""
echo "Done: Specter $TAG, the showcase map, Specter glass and Specter together."
[ -d "$ASIDE" ] && echo "The Specter that was there before is kept in $ASIDE"
echo ""
echo "Once: in Steam, right-click Garry's Mod, Properties, General, and put this in Launch Options:"
echo ""
echo "    \"$BIN/specter_update.sh\" %command%"
echo ""
echo "Then each start gets the newest Specter first. (Ray Reconstruction and DLSS are NVIDIA's: on other cards Specter"
echo "runs without them. It needs a card that traces rays, as an AMD Radeon RX 6000 or newer does.)"
