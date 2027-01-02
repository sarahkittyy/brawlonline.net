#!/usr/bin/env python3
"""Ships a build of our P+ Training Mode branch behind the lab button (docs/design/training-mode.md, "Shipping a
build"). The source is the `brawlonline` branch of skierrz/pplus-training-mode (checked out at
D:\\code\\pplus-training-mode, or PPO_TRAINING_REPO); launchers install what the games catalog's `training` names,
checked by size and SHA-256, so a new build needs no launcher or server release.

    python tools/games/training_release.py status [--json]   the branch, staging's pin, production's pin
    python tools/games/training_release.py build [REF]       builds REF (default: the local brawlonline branch)
    python tools/games/training_release.py staging [REF]     builds it and pins it in staging's games store
    python tools/games/training_release.py push [REF]       pushes it to origin/brawlonline (public)
    python tools/games/training_release.py prod [REF] --yes  pins the build staging has in production

A build compiles REF in a throwaway worktree (about 15 s), runs its host tests (`make check-host`), and zips
TrainingMode.rel and LICENSE into run/training/. The build is byte-identical for the same commit, so a commit is
built once (run/training/builds.json) and its version is the next `-boN` of its upstream release (v1.0.1-bo6). The
catalog entry also names the commit.

`prod` changes production: it copies the zip to the site's games folder (sudo over ssh), backs the live catalog up
to /var/backups/pp-games/ and sets its `training`, then reads both back over HTTPS. It only takes a commit that is
on origin/brawlonline (its source is public) and that staging pins (it was tested), and without --yes it only says
what it would do.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
FORK = Path(os.environ.get("PPO_TRAINING_REPO", r"D:\code\pplus-training-mode"))
BRANCH = "brawlonline"
OUT = REPO / "run" / "training"
BUILDS = OUT / "builds.json"
STAGING_CONFIG = REPO / "run" / "staging" / "config.json"
MSYS_BIN = Path(r"C:\msys64\usr\bin")
GIT_USR_BIN = Path(r"C:\Program Files\Git\usr\bin")

HOST = "debian@sarahvps2"
ROOT = "/var/www/brawlonline/downloads/games"
PUBLIC = "https://brawlonline.net/downloads/games/"
UPLOADS = "/home/debian/training-up"
MAX_ZIP = 16 * 1024 * 1024  # what launchers take (dolphin_games MAX_TRAINING_BYTES)

sys.path.insert(0, str(Path(__file__).resolve().parent))
from games import read_catalog, write_catalog  # noqa: E402


def say(line: str) -> None:
    print(f"[training] {line}", flush=True)


def fail(line: str) -> SystemExit:
    return SystemExit(f"[training] error: {line}")


def git(*args: str, cwd: Path = FORK, check: bool = True) -> str:
    run = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, encoding="utf-8")
    if check and run.returncode != 0:
        raise fail(f"git {' '.join(args)}: {run.stderr.strip()[-400:]}")
    return run.stdout.strip() if run.returncode == 0 else ""


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while piece := f.read(1 << 22):
            h.update(piece)
    return h.hexdigest()


def load_builds() -> dict:
    try:
        return json.loads(BUILDS.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {}


def save_builds(builds: dict) -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    BUILDS.write_text(json.dumps(builds, indent=2) + "\n", encoding="utf-8", newline="\n")


def staging_store() -> Path:
    try:
        folder = json.loads(STAGING_CONFIG.read_text(encoding="utf-8")).get("games_store") or ""
    except FileNotFoundError:
        folder = ""
    store = Path(folder) if folder else REPO / "run" / "staging" / "games-store"
    if not (store / "catalog.json").exists():
        raise fail(f"staging's games store has no catalog.json ({store})")
    return store


# --- the source ---------------------------------------------------------------------------------------------------


def resolve(ref: str | None) -> tuple[str, str]:
    """REF's commit and subject (fetching origin first, so origin/brawlonline is current)."""
    if not (FORK / ".git").exists():
        raise fail(f"no checkout of pplus-training-mode at {FORK} (PPO_TRAINING_REPO)")
    git("fetch", "--quiet", "origin")
    ref = ref or BRANCH
    sha = git("rev-parse", "--verify", f"{ref}^{{commit}}")
    return sha, git("log", "-1", "--format=%s", sha)


def pushed(sha: str) -> bool:
    return bool(git("rev-parse", "--verify", "--quiet", f"origin/{BRANCH}", check=False)) and subprocess.run(
        ["git", "merge-base", "--is-ancestor", sha, f"origin/{BRANCH}"], cwd=FORK).returncode == 0


def next_version(sha: str, builds: dict) -> str:
    """The next -boN of the upstream release the commit is on (v1.0.1-pre4 -> v1.0.1-bo6 after bo5)."""
    tag = git("describe", "--tags", "--abbrev=0", "--match", "v*", sha, check=False) or "v0"
    base = re.sub(r"-(pre|rc|beta|alpha)\.?\d*$", "", tag)
    seen = [b["version"] for b in builds.values()]
    try:
        seen.append((read_catalog(staging_store()).get("training") or {}).get("version", ""))
    except SystemExit:
        pass
    numbers = [int(m.group(1)) for v in seen if (m := re.fullmatch(re.escape(base) + r"-bo(\d+)", v or ""))]
    return f"{base}-bo{max(numbers, default=0) + 1}"


# --- the build ----------------------------------------------------------------------------------------------------


def build(ref: str | None, tests: bool = True) -> dict:
    """REF built and zipped (once per commit): {commit, version, zip, size, sha256}."""
    sha, subject = resolve(ref)
    builds = load_builds()
    known = builds.get(sha)
    if known and (OUT / known["zip"]).exists() and sha256(OUT / known["zip"]) == known["sha256"]:
        say(f"{sha[:8]} ({subject}) was built before: {known['version']}")
        return known
    if not (MSYS_BIN / "make.exe").exists():
        raise fail(f"no msys make at {MSYS_BIN}")
    version = known["version"] if known else next_version(sha, builds)
    say(f"building {sha[:8]} ({subject}) as {version}")
    work = Path(tempfile.mkdtemp(prefix=f"tmm-{sha[:8]}-"))
    tree = work / "src"
    started = time.time()
    try:
        git("worktree", "add", "--quiet", "--detach", str(tree), sha)
        git("submodule", "update", "--init", "--recursive", "--quiet", cwd=tree)
        env = {**os.environ, "PATH": os.pathsep.join([str(MSYS_BIN), os.environ.get("PATH", "")]), "PYTHON": "python"}
        tools = FORK / "tools"
        if (tools / "MWCC4_2" / "mwcceppc.exe").exists() and (tools / "elf2rel.exe").exists():
            shutil.copytree(tools / "MWCC4_2", tree / "tools" / "MWCC4_2", dirs_exist_ok=True)
            shutil.copy2(tools / "elf2rel.exe", tree / "tools" / "elf2rel.exe")
        # Either way fetch-tools checks every file against its pinned SHA-256 (and fetches them if missing).
        # By full path: Windows looks a program up on our own PATH, not env's, and the board's has no sh.
        step([str(MSYS_BIN / "sh.exe"), "scripts/fetch-tools.sh"], tree, env)
        step([str(MSYS_BIN / "make.exe"), f"-j{os.cpu_count() or 4}"], tree, env)
        if tests:
            step([str(MSYS_BIN / "make.exe"), "check-host"], tree, env)
        rel = tree / "build" / "TrainingMode.rel"
        if not rel.exists():
            raise fail("the build made no build/TrainingMode.rel")
        OUT.mkdir(parents=True, exist_ok=True)
        name = f"TrainingMode-{version.lstrip('v')}-SD-card-files.zip"
        stamp = time.gmtime(int(git("log", "-1", "--format=%ct", sha)))[:6]
        with zipfile.ZipFile(OUT / name, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for src, dest in ((rel, "Project+/pf/plugins/TrainingMode.rel"), (tree / "LICENSE", "LICENSE")):
                info = zipfile.ZipInfo(dest, date_time=max(stamp, (1980, 1, 1, 0, 0, 0)))
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = 0o644 << 16
                z.writestr(info, src.read_bytes())
    finally:
        git("worktree", "remove", "--force", str(tree), check=False)
        git("worktree", "prune", check=False)
        shutil.rmtree(work, ignore_errors=True)
    size = (OUT / name).stat().st_size
    if size > MAX_ZIP:
        raise fail(f"{name} is {size} bytes, more than launchers take ({MAX_ZIP})")
    entry = {"commit": sha, "subject": subject, "version": version, "zip": name, "size": size,
             "sha256": sha256(OUT / name), "built": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
    builds[sha] = entry
    save_builds(builds)
    say(f"built {version} in {time.time() - started:.0f} s: {OUT / name} ({size} bytes, {entry['sha256'][:12]})")
    return entry


def step(cmd: list[str], cwd: Path, env: dict) -> None:
    say("$ " + " ".join(Path(cmd[0]).name if i == 0 else a for i, a in enumerate(cmd)))
    run = subprocess.run(cmd, cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                         encoding="utf-8", errors="replace")
    lines = (run.stdout + run.stderr).splitlines()
    for line in lines[-6:] if run.returncode == 0 else lines[-60:]:
        print("  " + line, flush=True)
    if run.returncode != 0:
        raise fail(f"{Path(cmd[0]).name} {' '.join(cmd[1:])} exited {run.returncode}")


def catalog_entry(b: dict) -> dict:
    return {"version": b["version"], "file": f"training/{b['zip']}", "size": b["size"], "sha256": b["sha256"],
            "commit": b["commit"]}


# --- staging ------------------------------------------------------------------------------------------------------


def staging(ref: str | None, tests: bool) -> None:
    b = build(ref, tests)
    store = staging_store()
    catalog = read_catalog(store)
    old = catalog.get("training")
    if old == catalog_entry(b):
        say(f"staging already pins {b['version']}")
        return
    (store / "training").mkdir(exist_ok=True)
    shutil.copyfile(OUT / b["zip"], store / "training" / b["zip"])
    backup = store / "training" / f"catalog-before-{b['version']}.json"
    if not backup.exists():
        shutil.copyfile(store / "catalog.json", backup)
    catalog["training"] = catalog_entry(b)
    write_catalog(store, catalog)
    say(f"staging pins {b['version']} ({b['commit'][:8]}), was {(old or {}).get('version', 'none')}; "
        "staging launchers update the card before their next Training Mode play")
    if not pushed(b["commit"]):
        say(f"note: {b['commit'][:8]} is not on origin/{BRANCH} yet; push it before `prod`")


# --- the push -----------------------------------------------------------------------------------------------------


def push(ref: str | None) -> None:
    """REF on origin/brawlonline, never forced: work on origin that REF lacks has to be merged first."""
    sha, subject = resolve(ref)
    if pushed(sha):
        say(f"origin/{BRANCH} already has {sha[:8]} ({subject})")
        return
    if git("rev-list", f"{sha}..origin/{BRANCH}"):
        raise fail(f"origin/{BRANCH} has commits {sha[:8]} lacks: merge them first")
    commits = git("log", "--reverse", "--format=%h %s", f"origin/{BRANCH}..{sha}").splitlines()
    for line in commits:
        say(f"  {line}")
    git("push", "--quiet", "origin", f"{sha}:refs/heads/{BRANCH}")
    git("fetch", "--quiet", "origin")
    if not pushed(sha):
        raise fail(f"pushed, but origin/{BRANCH} does not have {sha[:8]}")
    say(f"pushed {len(commits)} commit{'' if len(commits) == 1 else 's'}: origin/{BRANCH} is at {sha[:8]}")


# --- production ---------------------------------------------------------------------------------------------------


def ssh_bin(name: str) -> str:
    # Git's OpenSSH: Windows' own (System32, 9.5) can print its output and then never exit.
    found = GIT_USR_BIN / f"{name}.exe"
    return str(found) if found.exists() else name


def remote(command: str, data: bytes | None = None, timeout: int = 120) -> str:
    run = subprocess.run([ssh_bin("ssh"), "-o", "BatchMode=yes", "-o", "ConnectTimeout=15", HOST, command],
                         input=data, capture_output=True, timeout=timeout)
    if run.returncode != 0:
        raise fail(f"ssh: {command[:100]}: {run.stderr.decode(errors='replace').strip()[-400:]}")
    return run.stdout.decode("utf-8")


def fetch(url: str) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": "brawlonline-tools", "Cache-Control": "no-cache"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read()


def prod(ref: str | None, yes: bool, untested: bool) -> None:
    b = build(ref)
    if not pushed(b["commit"]):
        raise fail(f"{b['commit'][:8]} is not on origin/{BRANCH}: push it first, so the build's source is public")
    if not untested and (read_catalog(staging_store()).get("training") or {}).get("commit") != b["commit"]:
        raise fail(f"staging does not pin {b['version']} ({b['commit'][:8]}): run `staging` and test it first "
                   "(or --untested)")
    live = json.loads(remote(f"cat {ROOT}/catalog.json"))
    old = live.get("training")
    entry = catalog_entry(b)
    if old == entry:
        say(f"production already pins {b['version']}")
        return
    say(f"production: {(old or {}).get('version', 'the launchers own pin')} -> {b['version']} "
        f"({b['commit'][:8]} {b['subject']})")
    if not yes:
        say("nothing changed: add --yes to publish")
        return
    dest = f"{ROOT}/training/{b['zip']}"
    remote(f"mkdir -p {UPLOADS}")
    up = subprocess.run([ssh_bin("scp"), "-o", "BatchMode=yes", "-q", str(OUT / b["zip"]), f"{HOST}:{UPLOADS}/{b['zip']}"],
                        capture_output=True, text=True, timeout=600)
    if up.returncode != 0:
        raise fail(f"scp: {up.stderr.strip()[-400:]}")
    q = shlex.quote
    uploaded = f"{UPLOADS}/{b['zip']}"
    remote(f"sudo install -D -m 644 -o root -g root {q(uploaded)} {q(dest)} && rm -f {q(uploaded)}")
    got = remote(f"sha256sum {q(dest)}").split()[0]
    if got != b["sha256"]:
        raise fail(f"{dest} on the server has SHA-256 {got}, not {b['sha256']}")
    stamp = time.strftime("%Y%m%dT%H%M%SZ", time.gmtime())
    remote(f"sudo mkdir -p /var/backups/pp-games && sudo cp -p {ROOT}/catalog.json /var/backups/pp-games/catalog-{stamp}.json")
    # Read again just before the swap, so an edit made meanwhile is kept.
    live = json.loads(remote(f"cat {ROOT}/catalog.json"))
    live["training"] = entry
    live["updated"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    data = (json.dumps(live, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
    remote(f"sudo tee {ROOT}/.catalog.json.new > /dev/null && sudo chmod 644 {ROOT}/.catalog.json.new && "
           f"sudo mv {ROOT}/.catalog.json.new {ROOT}/catalog.json", data)
    say(f"production pins {b['version']}; the old catalog is /var/backups/pp-games/catalog-{stamp}.json")
    public = json.loads(fetch(PUBLIC + "catalog.json")).get("training")
    zipped = fetch(PUBLIC + entry["file"])
    if public != entry or hashlib.sha256(zipped).hexdigest() != b["sha256"]:
        raise fail(f"read back over HTTPS: the catalog says {public}, the zip's SHA-256 is "
                   f"{hashlib.sha256(zipped).hexdigest()}")
    say(f"checked over HTTPS: {PUBLIC}catalog.json and the zip ({len(zipped)} bytes)")


# --- status -------------------------------------------------------------------------------------------------------


def status(as_json: bool) -> None:
    out: dict = {}
    try:
        sha, subject = resolve(None)
        origin = git("rev-parse", "--verify", "--quiet", f"origin/{BRANCH}", check=False)
        out["branch"] = {"commit": sha, "subject": subject, "origin": origin or None, "pushed": pushed(sha),
                         "ahead": int(git("rev-list", "--count", f"origin/{BRANCH}..{sha}", check=False) or 0)}
    except SystemExit as e:
        out["branch"] = {"error": str(e)}
    try:
        out["staging"] = read_catalog(staging_store()).get("training")
    except SystemExit as e:
        out["staging"] = {"error": str(e)}
    try:
        out["prod"] = json.loads(remote(f"cat {ROOT}/catalog.json", timeout=40)).get("training")
    except (SystemExit, subprocess.TimeoutExpired, ValueError) as e:
        out["prod"] = {"error": str(e).replace("[training] error: ", "")}
    builds = load_builds()
    for side in ("staging", "prod"):
        pin = out[side]
        if pin and pin.get("commit") in builds:
            pin["subject"] = builds[pin["commit"]]["subject"]
    out["built"] = builds.get(out["branch"].get("commit", ""), {}).get("version")
    if as_json:
        print(json.dumps(out))
        return
    br = out["branch"]
    if "error" in br:
        print(f"branch:  {br['error']}")
    else:
        print(f"branch:  {BRANCH} {br['commit'][:8]} {br['subject']}"
              f"{'' if br['pushed'] else ' (not on origin yet)'}{' = ' + out['built'] if out['built'] else ''}")
    for side in ("staging", "prod"):
        pin = out[side]
        if not pin:
            line = "none (launchers play their own pin)"
        elif "error" in pin:
            line = pin["error"]
        else:
            line = f"{pin['version']} {str(pin.get('commit', ''))[:8] or '(no commit named)'} {pin.get('subject', '')}"
        print(f"{side + ':':8} {line}")


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0], formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    s = sub.add_parser("status", help="the branch, staging's pin and production's")
    s.add_argument("--json", action="store_true")
    for name, text in (("build", "build REF"), ("staging", "build REF and pin it in staging"), 
                       ("push", f"push REF to origin/{BRANCH}"), ("prod", "pin REF's build in production")):
        c = sub.add_parser(name, help=text)
        c.add_argument("ref", nargs="?", help=f"a branch, tag or commit of the fork (default: {BRANCH})")
        if name in ("build", "staging"):
            c.add_argument("--no-tests", action="store_true", help="skip `make check-host`")
        elif name == "prod":
            c.add_argument("--yes", action="store_true", help="publish (without it, only say what it would do)")
            c.add_argument("--untested", action="store_true", help="allow a build staging does not pin")
    a = p.parse_args()
    if a.command == "status":
        status(a.json)
    elif a.command == "build":
        build(a.ref, not a.no_tests)
    elif a.command == "staging":
        staging(a.ref, not a.no_tests)
    elif a.command == "push":
        push(a.ref)
    else:
        prod(a.ref, a.yes, a.untested)


if __name__ == "__main__":
    main()
