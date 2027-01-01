"""How many of the game's functions the plugin hooks, against the room there is for them. build.sh fails when it runs low.

    python tools/gamecode/hook_room.py --make "make CC=... TOPDIR=..." [--native] PPOnline PPOnlineLoader

Two lists of a fixed size, and the game says nothing useful when one is full: the loader's thunks (loader.cpp THUNKS; a
hook without one jumps to address 0 and the game stands still before its first menu, as the Wii did on 2026-12-31), and
the plugin's record of its hooks in modules (rel.cpp MAX), which leaves out what does not fit.

Counted in the sources as the compiler sees them, with this build's own switches: make says how it compiles each file,
and the same command with -E gives the text. A hook that only some builds of the game get counts too, so the true number
is this or a little less: the log's "[PPOnline] plugin ... hook thunks".
"""
from __future__ import annotations

import argparse
import os
import re
import shlex
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SPARE = 8                                 # fewer free places than this, and the build fails
# The plugin's own calls. Not `s_api->`: that is a wrapper passing one on (rel.cpp).
HOOK = re.compile(r"(?<![\w.])(?!s_api\b)\w+\s*->\s*(sy(Inline|Simple|ReplaceFunc)(?:Hook)?(Rel)?|moduleLoadEventSubscribe)\s*\(")
SIZE = r"\bconst\s+int\s+{}\s*=\s*(\d+)\s*;"


def count(text: str, native: bool) -> tuple[int, int]:
    """Hooks asked for in a preprocessed source: all of them (a thunk each), and those rel.cpp keeps a record of."""
    found = HOOK.findall(text)
    return len(found), sum(1 for _, kind, rel in found if rel and (native or kind == "Inline"))


def size(text: str, name: str) -> int:
    found = re.findall(SIZE.format(name), text)
    if len(found) != 1:
        raise SystemExit(f"hook_room.py: {len(found)} definitions of {name}, not one")
    return int(found[0])


def problems(name: str, used: int, room: int, where: str) -> str | None:
    left = room - used
    if left >= SPARE:
        return None
    full = f"{-left} too many" if left < 0 else f"{left} left"
    return f"{name}: {used} of {room} used, {full}; the build wants {SPARE} free. Raise {where}."


def sources(make: str, folder: Path) -> dict[str, str]:
    """Each C++ file of a module that has to do with hooks, preprocessed with the flags it is built with."""
    said = subprocess.run([*shlex.split(make), "--no-print-directory", "-n", "-B", "-C", str(folder)],
                          capture_output=True, text=True, check=True).stdout
    commands = {}
    for line in said.splitlines():
        if " -c " not in line or ".cpp " not in line:
            continue
        words = shlex.split(line)
        source = words[words.index("-c") + 1]
        if re.search(r"\bsy[A-Z]|THUNKS|moduleLoadEventSubscribe", Path(source).read_text(encoding="utf-8", errors="replace")):
            keep, skip = [], False
            for w in words:
                if skip:
                    skip = False
                elif w in ("-MF", "-o"):
                    skip = True
                elif w not in ("-MMD", "-MP", "-c"):
                    keep.append(w)
            commands[source] = [*keep, "-E", "-P"]

    def expand(command: list[str]) -> str:
        return subprocess.run(command, cwd=folder / "build", capture_output=True, text=True, encoding="utf-8",
                              errors="replace", check=True).stdout
    with ThreadPoolExecutor(min(8, os.cpu_count() or 1)) as pool:
        return dict(zip(commands, pool.map(expand, commands.values())))


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("--make", required=True)
    p.add_argument("--native", action="store_true")
    p.add_argument("--verbose", action="store_true")
    p.add_argument("plugin", type=Path)
    p.add_argument("loader", type=Path)
    a = p.parse_args()
    try:
        plugin, loader = sources(a.make, a.plugin), sources(a.make, a.loader)
    except subprocess.CalledProcessError as e:
        print(e.stderr, file=sys.stderr)
        raise SystemExit("hook_room.py: could not read the sources as they are compiled") from e
    each = {name: count(text, a.native) for name, text in plugin.items()}
    thunks, modules = (sum(n[i] for n in each.values()) for i in (0, 1))
    if not thunks or not modules:
        raise SystemExit("hook_room.py: found no hooks, so the count is broken")
    if a.verbose:
        for name, n in sorted(each.items()):
            print(f"  {n[0]:3} {n[1]:3}  {Path(name).name}")
    room = size("\n".join(loader.values()), "THUNKS")
    record = size(next(t for n, t in plugin.items() if Path(n).name == "rel.cpp"), "MAX")
    print(f"Hooks: {thunks} of {room} thunks, {modules} of {record} in modules")
    bad = [x for x in (problems("Hook thunks", thunks, room, "THUNKS in PPOnlineLoader/source/loader.cpp (16 bytes each)"),
                       problems("Hooks in modules", modules, record, "MAX in PPOnline/source/rel.cpp")) if x]
    for x in bad:
        print(f"error: {x}", file=sys.stderr)
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
