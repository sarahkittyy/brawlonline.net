#!/usr/bin/env python3
"""An SD card to try a commit on a real Wii, before a release. The agent board's buttons run this.

    python tools/wii/try_card.py staging                       # main, with this PC's staging server (bench.py)
    python tools/wii/try_card.py production --ref COMMIT       # a player's build: the real servers, the player's account
    python tools/wii/try_card.py production --deliver          # and onto a card, as the buttons do

Committed work only (--ref, default main): what other sessions have open in this checkout is not in it.

The files go into a zip in run/staging/wii/cards, to unpack over Project+'s card. --deliver puts them where they belong
too: onto the card with Project+ on it in this PC, or without one over the network onto Sarah's Wii if that shows the
Homebrew Channel (bench.py put). Sessions share that Wii: an agent asks before it gives --deliver. A card without Project+
is the launcher's job (Wii > SD card) or the website's.

staging: the bench's build. A Wii that has one already needs no card: its app installs this by itself on its home screen.
production: as release.py builds it, with the published version and numbers (--test), so the next release replaces it as it
replaces any other. Signed with the release key (KEY): the app takes nothing else. It plays with real players.
"""
from __future__ import annotations

import argparse
import ctypes
import io
import json
import os
import re
import shutil
import string
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench  # noqa: E402
import release  # noqa: E402

SOURCE, CARDS = bench.DIR / "source", bench.DIR / "cards"
KEY = Path(os.environ.get("WII_SIGNING_KEY_FILE") or Path.home() / ".config" / "brawl-online" / "wii-release-key.pem")
PATHS = ("wii", "tools", "game-code", "core/include", "dolphin/Externals/mbedtls")
SUBMODULES = (*PATHS, "dolphin/Externals/enet", "dolphin/Externals/xxhash")      # the folders whose submodules come too
PLUGINS = "Project+/pf/plugins"
PLAYER, KEPT = f"{PLUGINS}/bo-player.bin", f"{release.FOLDER}/player.bin"
LAG = f"{release.FOLDER}/lag.bin"
# What the app before this one left (wii/writer/main.cpp does the same over the network).
LEFT = ("game.new", "game.tmp", "prior.bin", "prior.bwg", "bad.bin", "tried.bin", "checked.bin", "previous.dol")


def git(*args: str, cwd: Path = bench.MAIN) -> bytes:
    done = subprocess.run(["git", "-c", "core.autocrlf=false", *args], cwd=cwd, capture_output=True)
    if done.returncode:
        raise SystemExit(f"git {args[0]}: {done.stderr.decode(errors='replace').strip()}")
    return done.stdout


# ---- the sources of a commit
def unpack(tar: bytes, to: Path) -> set[Path]:
    """Writes only what differs, so that a build's make sees what changed by its time."""
    there = set()
    with tarfile.open(fileobj=io.BytesIO(tar)) as t:
        for m in t:
            if m.issym():                       # none is needed to build, and Windows may not make them
                continue
            path = to / m.name
            if not m.isfile():
                continue
            data = t.extractfile(m).read()      # type: ignore[union-attr]
            there.add(path)
            if not path.is_file() or path.read_bytes() != data:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
    return there


def tree(repo: Path, sha: str, to: Path, paths: tuple[str, ...] = (), within: tuple[str, ...] = ()) -> set[Path]:
    """A commit's files with its submodules' (BrawlHeaders has some of its own), from this checkout's repositories."""
    there = unpack(git("archive", "--format=tar", sha, "--", *paths, cwd=repo), to)
    for line in git("ls-tree", "-r", "-z", sha, "--", *within, cwd=repo).decode().split("\0"):
        if line.startswith("160000 "):
            what, sub = line.split("\t")
            if not (repo / sub / ".git").exists():
                raise SystemExit(f"{repo / sub} is not there: git submodule update --init --recursive")
            there |= tree(repo / sub, what.split()[2], to / sub)
    return there


def export(ref: str) -> str:
    sha = git("rev-parse", "--verify", f"{ref}^{{commit}}").decode().strip()
    there = tree(bench.MAIN, sha, SOURCE, PATHS, SUBMODULES)
    for f in SOURCE.rglob("*"):
        if f.is_file() and f not in there:
            f.unlink()
    return sha


# ---- a card
def drives() -> list[Path]:
    """The removable drives with Project+ for the Wii on them."""
    if sys.platform != "win32":
        return []
    found = []
    for letter in string.ascii_uppercase:
        root = Path(f"{letter}:/")
        try:
            if ctypes.windll.kernel32.GetDriveTypeW(f"{letter}:\\") == 2 and (root / PLUGINS).is_dir():
                found.append(root)
        except OSError:                         # a reader without a card
            pass
    return found


def number(data: bytes) -> int:
    return int.from_bytes(data, "big")


def write(card: Path, files: dict[str, bytes]) -> None:
    """Our files onto a card: all of them beside the old ones and read back, before the first is replaced. An account
    belongs to a server: the player's waits on the card while it is a staging card."""
    if not (card / PLUGINS).is_dir():
        raise SystemExit(f"{card}: no {PLUGINS}")
    files = dict(files)
    if (card / LAG).exists():
        files.pop(LAG, None)                    # the app's switch stays as it is
    fresh = {name: card / f"{name}.put" for name in files}
    try:
        for name, data in files.items():
            fresh[name].parent.mkdir(parents=True, exist_ok=True)
            with open(fresh[name], "wb") as f:
                f.write(data)
                f.flush()
                os.fsync(f.fileno())
            if fresh[name].read_bytes() != data:
                raise OSError(f"{name} does not read back as it was written")
    except OSError as e:
        for path in fresh.values():
            path.unlink(missing_ok=True)
        raise SystemExit(f"Nothing on the card was changed: {e}") from None
    mark = card / release.FOLDER / "installed.bin"
    was_staging = mark.exists() and number(mark.read_bytes()) > bench.FIRST
    staging = number(files[f"{release.FOLDER}/installed.bin"]) > bench.FIRST
    player, kept = card / PLAYER, card / KEPT
    if was_staging and not staging:
        player.unlink(missing_ok=True)
        if kept.exists():
            kept.replace(player)
        bench.say("account: " + ("the player's is back" if player.exists() else "sign in on the Wii"))
    elif staging and not was_staging and player.exists():
        if not kept.exists():
            player.replace(kept)
        bench.say("account: the player's is kept on the card, for the next production build")
    for name, path in fresh.items():
        path.replace(card / name)
    for name in LEFT:
        (card / release.FOLDER / name).unlink(missing_ok=True)


def over_network(files: dict[str, bytes]) -> str:
    """What came of sending them to the last Wii that asked this PC for updates."""
    if not bench.SEEN.exists():
        return "no card with Project+ in this PC"
    address = str(json.loads(bench.SEEN.read_text())["address"])
    folder = bench.DIR / "build" / "card"
    shutil.rmtree(folder, ignore_errors=True)
    for path, data in files.items():
        (folder / path).parent.mkdir(parents=True, exist_ok=True)
        (folder / path).write_bytes(data)
    try:
        bench.put(address, folder, wait=3)
    except SystemExit as e:
        bench.say(str(e))
        return "no card with Project+ in this PC, and the Wii didn't take it (is it in the Homebrew Channel?)"
    except OSError as e:
        bench.say(str(e))
        return "no card with Project+ in this PC, and sending it to the Wii broke off: nothing there was changed"
    return ""


def deliver(files: dict[str, bytes], name: str, onto_card: bool) -> None:
    CARDS.mkdir(parents=True, exist_ok=True)
    for old in sorted(CARDS.glob("*.zip"), key=lambda f: f.stat().st_mtime)[:-9]:
        old.unlink()
    release.write_zip(CARDS / name, files)
    bench.say(f"zip: {CARDS / name}")
    if not onto_card:
        return bench.say("DONE: unpack the zip over Project+'s card.")
    found = drives()
    if len(found) == 1:
        write(found[0], files)
        bench.say(f"DONE: on the card in {found[0]}. Eject it in Windows before you take it out.")
    elif found:
        bench.say(f"DONE: the zip only: more than one card has Project+ on it ({', '.join(map(str, found))}).")
    elif not (why := over_network(files)):
        bench.say("DONE: on the Wii's card, over the network.")
    else:
        bench.say(f"DONE: the zip only: {why}. {CARDS / name}")


# ---- the two builds
def staging(ref: str, onto_card: bool) -> None:
    sha = export(ref)
    bench.say(f"{sha[:9]} for staging")
    bench.up()
    os.environ["BENCH_WORK"] = "ref-"
    os.environ["WSLENV"] = ":".join(filter(None, [os.environ.get("WSLENV"), "BENCH_WORK"]))
    bench.ROOT = SOURCE
    bench.publish()
    now = bench.state()
    bench.STATE.write_text(json.dumps({**now, "sha": sha, "sha_game": now["game"], "sha_app": now["app"]}, indent=1))
    folder = bench.DIR / "build" / "staging-card"
    shutil.rmtree(folder, ignore_errors=True)
    bench.card(folder, "Orange")
    bench.say("A Wii that has a staging build installs this by itself on the app's home screen.")
    deliver({f.relative_to(folder).as_posix(): f.read_bytes() for f in folder.rglob("*") if f.is_file()},
            f"BrawlOnline-Wii-staging-{sha[:9]}.zip", onto_card)


def netcode(ref: str) -> str:
    text = git("show", f"{ref}:core/include/BrawlOnline/Engine.h").decode()
    return re.search(r"^constexpr u32 NETCODE_VERSION = (\d+);", text, re.M)[1]      # type: ignore[index]


def production(ref: str, onto_card: bool) -> None:
    if not KEY.is_file():
        raise SystemExit(f"No release key at {KEY}")
    if netcode(ref) != netcode("origin/main"):
        raise SystemExit("NETCODE_VERSION differs from what is live: it would meet nobody. Try it on staging.")
    sha = export(ref)
    bench.say(f"{sha[:9]} for production")
    out = bench.DIR / "build" / "player"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    bench.wsl("player", bench.wsl_path(SOURCE), bench.wsl_path(out), bench.wsl_path(KEY), bench.wsl_path(Path(release.__file__)))
    with zipfile.ZipFile(out / "BrawlOnline-Wii.zip") as z:
        files = {n: z.read(n) for n in z.namelist()}
    deliver(files, f"BrawlOnline-Wii-production-{sha[:9]}.zip", onto_card)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", choices=("staging", "production"))
    ap.add_argument("--ref", default="main")
    ap.add_argument("--deliver", action="store_true", help="onto the card in this PC, or the Wii's over the network")
    a = ap.parse_args()
    {"staging": staging, "production": production}[a.what](a.ref, a.deliver)


if __name__ == "__main__":
    main()
