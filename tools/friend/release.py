"""Puts what is landed out as a new Specter test release, which every friend's Specter then takes by itself before the
game starts (get_specter.ps1 and get_specter.sh, as specter_update.ps1 and specter_update.sh beside Specter).

    python tools/friend/release.py [BUILD] [--notes FILE] [--dry]

BUILD is what package.py packs (runs/play/landed by default). The release is made at origin/main's last commit, which
must be the one checked out (push first). Its tag is the newest release's with one more at its end (v0.1 is followed by
v0.1.1, then v0.1.2). Without --notes it says what changed since that release, by the commits' first lines. It carries
specter-gmod.zip (Windows), specter-gmod.tar.gz (Linux), and the two installers. Needs `gh`, signed in.
"""

import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
FRIEND = ROOT / "tools/friend"
REPO = "worldshapergame/specter"


def run(*args, **kw):
    return subprocess.run(args, cwd=ROOT, check=True, capture_output=True, text=True, **kw).stdout.strip()


def version(tag):
    return tuple(int(n) for n in re.findall(r"\d+", tag))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("build", nargs="?", default=str(ROOT / "runs/play/landed"))
    ap.add_argument("--notes")
    ap.add_argument("--anorix", default=os.environ.get("SPECTER_ANORIX_DIR") or str(ROOT / "runs/anorix"))
    ap.add_argument("--dry", action="store_true", help="say what it would put out, and put out nothing")
    args = ap.parse_args()

    run("git", "fetch", "-q", "--tags", "origin", "main")
    head, pushed = run("git", "rev-parse", "HEAD"), run("git", "rev-parse", "origin/main")
    if head != pushed:
        sys.exit(f"HEAD {head[:8]} is not origin/main {pushed[:8]}: push first")
    releases = json.loads(run("gh", "api", f"repos/{REPO}/releases?per_page=50"))
    last = max(releases, key=lambda r: version(r["tag_name"]), default=None)
    if last is None:
        sys.exit("no release yet: make the first by hand")
    numbers = list(version(last["tag_name"]))
    numbers = numbers + [1] if len(numbers) < 3 else numbers[:-1] + [numbers[-1] + 1]
    tag = "v" + ".".join(map(str, numbers))

    out = ROOT / "runs/friend/specter-gmod.zip"
    print(run(sys.executable, str(FRIEND / "package.py"), args.build, "--out", str(out), "--anorix", args.anorix))
    tarred = out.with_name("specter-gmod.tar.gz")

    if args.notes:
        notes = pathlib.Path(args.notes).read_text(encoding="utf-8")
    else:
        since = last["tag_name"]
        lines = run("git", "log", "--format=- %s", f"{since}..HEAD").splitlines()
        notes = "What changed since " + since + ":\n\n" + "\n".join(lines or ["- (nothing but the package)"])
    notes += (
        "\n\n**Windows:** run `Get Specter.bat` once (Garry's Mod closed), then start the game with the "
        "*Garry's Mod with Specter* shortcut on the desktop: it takes each new Specter by itself.\n\n"
        "**Linux** (Garry's Mod through Proton): "
        "`curl -fsSL https://raw.githubusercontent.com/worldshapergame/specter/main/tools/friend/get_specter.sh | bash`, "
        "then put what it says into the game's launch options once: each start takes the newest Specter first.\n\n"
        "This is a test release: Specter is still being made."
    )
    print(f"{tag} at {head[:8]}, after {last['tag_name']}\n{notes}")
    if args.dry:
        return
    with tempfile.NamedTemporaryFile("w", suffix=".md", delete=False, encoding="utf-8") as f:
        f.write(notes)
    assets = [out, tarred, FRIEND / "get_specter.sh", FRIEND / "Get Specter.bat", FRIEND / "get_specter.ps1"]
    run("gh", "release", "create", tag, *map(str, assets), "--repo", REPO, "--target", head, "--prerelease",
        "--title", f"Specter {tag[1:]}", "--notes-file", f.name)
    pathlib.Path(f.name).unlink()
    # (what friends' installers will find: each upload as GitHub says it is)
    made = json.loads(run("gh", "api", f"repos/{REPO}/releases/tags/{tag}"))
    for asset in made["assets"]:
        local = {a.name.replace(" ", "."): a for a in assets}.get(asset["name"])
        mine = hashlib.sha256(local.read_bytes()).hexdigest() if local else "?"
        same = asset.get("digest") == f"sha256:{mine}"
        print(f"  {asset['name']}: {asset['size']} bytes, {'same as here' if same else 'DIFFERS: ' + str(asset.get('digest'))}")
    print(made["html_url"])


if __name__ == "__main__":
    main()
