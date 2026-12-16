#!/usr/bin/env python3
"""Retunes the live game (tools/live/game.py) through its settings file, which it reads again within a quarter second.

  set.py NAME=value ...     sets knobs, such as SPECTER_CONTRAST=1.0 or SPECTER_MODEL=off
  set.py NAME= ...          takes knobs back to their usual value
  set.py                    shows what is set

The names and what each takes are in crates/specter-settings/src/knobs.rs (the menu lists the same). A knob whose change
only counts on the next map or after a restart says so there. What the game cannot take, it says in its log, which this
shows: the file keeps the line, the game its old value.
"""
import sys
import time

sys.dont_write_bytecode = True
from common import LOG, SETTINGS, put

HEAD = "# Specter's settings, as its menu (numpad 8) left them. One NAME=value a line; the environment wins.\n"


def read():
    values = {}
    if SETTINGS.exists():
        for line in SETTINGS.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                name, value = line.split("=", 1)
                values[name.strip()] = value.strip()
    return values


def main():
    values = read()
    changes = sys.argv[1:]
    if not changes:
        print("\n".join(f"{name}={value}" for name, value in sorted(values.items())) or "all usual")
        return
    for change in changes:
        if "=" not in change:
            sys.exit(f"{change!r} is no NAME=value")
        name, value = (part.strip() for part in change.split("=", 1))
        if not name.startswith("SPECTER_"):
            sys.exit(f"{name} is no knob of Specter's")
        if value:
            values[name] = value
        else:
            values.pop(name, None)
    seen = LOG.stat().st_size if LOG.exists() else 0
    put(SETTINGS, HEAD + "".join(f"{name}={value}\n" for name, value in sorted(values.items())))
    time.sleep(1)
    if LOG.exists():
        with open(LOG, "rb") as log:
            log.seek(seen)
            said = [line for line in log.read().decode("utf-8", "replace").splitlines() if "setting" in line]
        print("\n".join(said) or "the game said nothing (is a live game running?)")


if __name__ == "__main__":
    main()
