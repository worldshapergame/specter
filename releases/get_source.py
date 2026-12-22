"""Fetch the complete source published with this checkout into a new directory."""
import hashlib
import io
from pathlib import Path
import tempfile
from urllib.request import urlopen
import zipfile


def main():
    root = Path(__file__).resolve().parents[1]
    tag = "v" + (root / "VERSION").read_text(encoding="utf-8").strip()
    name = f"specter-source-{tag}.zip"
    checksums = (root / "releases" / f"{tag}.sha256").read_text(encoding="utf-8")
    expected = next(row.split()[0] for row in checksums.splitlines() if row.endswith("  " + name))
    folder = root / "runs" / "source"
    dest = folder / f"specter-{tag}"
    if dest.exists():
        raise SystemExit(f"Already present: {dest}")
    url = f"https://github.com/worldshapergame/specter/releases/download/{tag}/{name}"
    with urlopen(url, timeout=120) as response:
        payload = response.read()
    if hashlib.sha256(payload).hexdigest() != expected:
        raise SystemExit("The source download does not match the checksum in this checkout.")
    folder.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder) as temp, zipfile.ZipFile(io.BytesIO(payload)) as archive:
        archive.extractall(temp)
        source = Path(temp) / dest.name
        if (source / "VERSION").read_text(encoding="utf-8").strip() != tag[1:]:
            raise SystemExit("Unexpected source version")
        source.rename(dest)
    print(f"Verified {tag} in {dest}. See its README for the DXVK checkout and build instructions.")


if __name__ == "__main__":
    main()
