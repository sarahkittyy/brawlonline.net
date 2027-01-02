"""What finished runs leave on the disk, cleared by the next run.

An instance is ~2 GB, nearly all of it its copy of the SD card (``Wii/sd.raw``); the logs, settings,
replays and dumps somebody may still want to read are ~60 MB. So:

* a failed instance keeps everything but the card (``DolphinInstance.cleanup``);
* one kept whole (``--keep``, ``PPHARNESS_KEEP=1``) or left by a killed run loses its card once its
  Dolphin is gone and nothing in it changed for ``CARD_IDLE_S``;
* in ``run/instances`` the rest goes after ``DIR_IDLE_S``, as do dead backends in ``run/backends``.

Never touched: a running instance, ``kept-*`` dirs, and a dir with a file named ``KEEP`` in it.

``DolphinInstance.create`` calls ``sweep_sometimes``. Instance roots outside ``run/instances``
(``PPHARNESS_INSTANCES``, a tool's output folder) are remembered in ``run/instance-roots.txt`` and
swept too, but only for cards of dirs the harness made.
"""

from __future__ import annotations

import contextlib
import json
import logging
import os
import threading
import time
from pathlib import Path
from typing import Any

from . import _platform, paths

log = logging.getLogger("ppharness.sweep")

CARD_IDLE_S = 6 * 3600.0
DIR_IDLE_S = 3 * 86400.0
#: Runs start instances all the time; one sweep per this long is enough.
EVERY_S = 1800.0
#: Roots whose cards are smaller (the unit tests' fake template) aren't worth remembering.
REMEMBER_CARD_BYTES = 256 * 1024 * 1024


def is_card_backup(name: str) -> bool:
    """A card beside the template's own (``sd.raw.v3.2.0``): nothing reads it in an instance."""
    return name.lower().startswith("sd.raw.")


def default_root() -> Path:
    return paths.workspace_root() / "run" / "instances"


def _roots_file() -> Path:
    return paths.workspace_root() / "run" / "instance-roots.txt"


def remember_root(root: Path, template: Path) -> None:
    root = root.resolve()
    if root == default_root().resolve():
        return
    with contextlib.suppress(OSError):
        if (template / "Wii" / "sd.raw").stat().st_size < REMEMBER_CARD_BYTES:
            return
        if str(root) not in _read_roots():
            with open(_roots_file(), "a", encoding="utf-8") as f:
                f.write(f"{root}\n")


def _read_roots() -> list[str]:
    try:
        return [ln for ln in _roots_file().read_text(encoding="utf-8").splitlines() if ln.strip()]
    except OSError:
        return []


def read_meta(d: Path) -> dict[str, Any]:
    with contextlib.suppress(OSError, ValueError):
        meta = json.loads((d / "harness-instance.json").read_text())
        if isinstance(meta, dict):
            return meta
    return {}


def owner_alive(d: Path, meta: dict[str, Any]) -> bool:
    """Is the instance's own Dolphin running? Windows hands a dead one's pid to other programs, so
    a process that started after the pid was written down is not it."""
    pid = meta.get("pid")
    if not pid or not _platform.pid_alive(int(pid)):
        return False
    started = _platform.process_started(int(pid))
    if started is None:
        return True
    try:
        return started <= (d / "harness-instance.json").stat().st_mtime + 5.0
    except OSError:
        return True


def _idle_s(d: Path) -> float:
    newest = 0.0
    for p in (d, d / "harness-instance.json", d / "harness-stdout.txt", d / "Logs" / "dolphin.log",
              d / "Wii", d / "Wii" / "sd.raw"):
        with contextlib.suppress(OSError):
            newest = max(newest, p.stat().st_mtime)
    return time.time() - newest


def drop_cards(d: Path, *, dry_run: bool = False) -> int:
    """Delete an instance's SD card copies. Returns the bytes freed; one still open stays."""
    freed = 0
    cards = [d / "recomp" / "UserData" / "sd.raw"]     # (a hard link to Wii/sd.raw)
    with contextlib.suppress(OSError):
        cards += [Path(e.path) for e in os.scandir(d / "Wii")
                  if e.name.lower() == "sd.raw" or is_card_backup(e.name)]
    for p in cards:
        with contextlib.suppress(OSError):
            st = p.lstat()
            if not dry_run:
                p.unlink()
            if st.st_nlink <= 1 or p.parent.name == "Wii":
                freed += st.st_size
    return freed


def _removed(d: Path, linked: list[str]) -> bool:
    """Renamed first: that fails on Windows while anything in it is open, so nothing is half-deleted."""
    from .instance import InstanceError, remove_tree
    tomb = d if d.name.endswith(".deleting") else d.with_name(d.name + ".deleting")
    try:
        if tomb != d:
            os.rename(d, tomb)
        remove_tree(tomb, linked, attempts=3)
        return True
    except (OSError, InstanceError):
        return False


def _instance_dirs(root: Path) -> list[Path]:
    try:
        return [Path(e.path) for e in os.scandir(root) if e.is_dir(follow_symlinks=False)
                and not e.is_junction() and not e.name.startswith("kept-")]
    except OSError:
        return []


def sweep_cards(*, dry_run: bool = False) -> list[tuple[Path, int]]:
    """The cards of finished instances, in every known root. [(dir, bytes freed)]"""
    done = []
    home = default_root()
    for root in [home, *(Path(r) for r in _read_roots())]:
        for d in _instance_dirs(root):
            meta = read_meta(d)
            if (d / "KEEP").exists() or (not meta and root != home):
                continue
            if owner_alive(d, meta) or _idle_s(d) < CARD_IDLE_S:
                continue
            freed = drop_cards(d, dry_run=dry_run)
            if freed:
                done.append((d, freed))
    return done


def sweep_dirs(*, dry_run: bool = False) -> list[Path]:
    """Old instance dirs in ``run/instances`` and old dead backends in ``run/backends``."""
    done = []
    for d in _instance_dirs(default_root()):
        meta = read_meta(d)
        if (d / "KEEP").exists() or owner_alive(d, meta) or _idle_s(d) < DIR_IDLE_S:
            continue
        # (Not an instance but a folder of them: somebody's PPHARNESS_INSTANCES.)
        if not meta and not (d / "Config").is_dir() and not d.name.endswith(".deleting"):
            continue
        if dry_run or _removed(d, meta.get("linked_dirs", ["Load"])):
            done.append(d)
    for d in _instance_dirs(default_root().with_name("backends")):
        if not d.name.startswith("be-") or (d / "KEEP").exists() or _idle_s(d) < DIR_IDLE_S:
            continue
        with contextlib.suppress(OSError, ValueError, IndexError):
            pid = int((d / "pgdata" / "postmaster.pid").read_text().split()[0])
            if _platform.pid_alive(pid):
                continue
        if dry_run or _removed(d, []):
            done.append(d)
    return done


def sweep_sometimes() -> None:
    """A sweep if the last was a while ago: cards now (quick, and the new instance may need the
    room), whole dirs in the background."""
    stamp = default_root().with_name("instances-swept")
    try:
        if time.time() - stamp.stat().st_mtime < EVERY_S:
            return
    except OSError:
        pass
    try:
        stamp.parent.mkdir(parents=True, exist_ok=True)
        stamp.write_text("")                # first, so parallel runs don't all sweep
        freed = sweep_cards()
        if freed:
            log.info("removed the SD cards of %d finished instances (%.1f GB)", len(freed),
                     sum(n for _, n in freed) / 2**30)
        threading.Thread(target=_sweep_dirs_quietly, name="ppharness-sweep", daemon=True).start()
    except OSError as e:
        log.warning("sweep: %s", e)


def _sweep_dirs_quietly() -> None:
    with contextlib.suppress(Exception):
        sweep_dirs()
