#!/usr/bin/env python3
"""A preview of the launcher: CI builds the Windows installer, the macOS DMG and the Linux AppImages
(x64, arm64) of a local commit,
exactly as a release builds them (prod servers, prod update feed, signed), and publishes nothing.
Players get nothing until main is pushed.

    python tools/ci/preview.py start [--ref main]   push the commit to origin as the branch
                                                    launcher-preview and start client.yml on it
    python tools/ci/preview.py get [<run id>]       wait for that run, download the installers and
                                                    AppImages into run/preview/<version>/ and copy the DMG to the
                                                    Mac's ~/Downloads (run/staging/config.json's Mac)
    python tools/ci/preview.py status [<run id>]    the run's jobs as they stand

The run is client.yml's `preview` input: a dry run of every platform (the workflow's header).
Its version is the next release number, never published, so the next release skips one. The
installed preview is a launcher like any: it updates itself when a release newer than it comes out.

The branch launcher-preview is public, like main: whatever is on the commit can be read by anyone.
Pushing it starts nothing by itself (every workflow runs on pushes to main only).
"""
from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BRANCH = "launcher-preview"
OUT = ROOT / "run" / "preview"
ARTIFACTS = ("launcher-windows-dry-run", "launcher-mac-dry-run", "launcher-linux-dry-run", "launcher-linux-arm64-dry-run")


def run(*cmd: str, capture: bool = True) -> str:
    done = subprocess.run(cmd, cwd=ROOT, capture_output=capture, text=True, encoding="utf-8", errors="replace")
    if done.returncode != 0:
        sys.exit(f"failed ({done.returncode}): {' '.join(cmd)}\n{(done.stderr or '').strip()}")
    return (done.stdout or "").strip()


def gh_json(*args: str):
    return json.loads(run("gh", *args))


def latest_run() -> dict | None:
    runs = gh_json("run", "list", "--workflow", "client.yml", "--branch", BRANCH, "--event", "workflow_dispatch",
                   "--limit", "1", "--json", "databaseId,headSha,status,conclusion,createdAt,url")
    return runs[0] if runs else None


def start(args: argparse.Namespace) -> None:
    sha = run("git", "rev-parse", f"{args.ref}^{{commit}}")
    subject = run("git", "log", "-1", "--format=%s", sha)
    print(f"preview of {sha[:10]} ({subject[:70]})")
    before = latest_run()
    run("git", "push", "--force", "origin", f"{sha}:refs/heads/{BRANCH}", capture=False)
    run("gh", "workflow", "run", "client.yml", "--ref", BRANCH, "-f", "preview=true", capture=False)
    # The dispatched run shows up in the list after a few seconds.
    for _ in range(30):
        time.sleep(3)
        found = latest_run()
        if found and found["headSha"] == sha and (not before or found["databaseId"] != before["databaseId"]):
            print(f"run {found['databaseId']}: {found['url']}")
            print(f"when it is done (about 30-60 minutes; arm64 Linux can take longer): python tools/ci/preview.py get {found['databaseId']}")
            return
    sys.exit("the run did not show up within 90 s: look at https://github.com/sarahkittyy/brawlonline.net/actions")


def pick_run(given: str | None) -> str:
    if given:
        return given
    found = latest_run()
    if not found:
        sys.exit(f"no preview run on {BRANCH} yet: python tools/ci/preview.py start")
    return str(found["databaseId"])


def status(args: argparse.Namespace) -> None:
    run_id = pick_run(args.run)
    info = gh_json("run", "view", run_id, "--json", "status,conclusion,headSha,url,jobs")
    print(f"run {run_id} ({info['headSha'][:10]}): {info['status']} {info['conclusion'] or ''}  {info['url']}")
    for job in info["jobs"]:
        print(f"  {job['name']:<22} {job['status']:<12} {job['conclusion'] or ''}")


def mac_copy(dmg: Path) -> None:
    """The DMG into the Mac's ~/Downloads, over SSH as tools/staging reaches it. Optional."""
    config = ROOT / "run" / "staging" / "config.json"
    if not config.exists():
        return
    cfg = json.loads(config.read_text(encoding="utf-8"))
    if not cfg.get("mac_host"):
        return
    scp = cfg.get("mac_scp") or (r"C:\Program Files\Git\usr\bin\scp.exe" if sys.platform == "win32" else "scp")
    key = str(Path(cfg["mac_key"]).expanduser())
    target = f"{cfg['mac_user']}@{cfg['mac_host']}:Downloads/{dmg.name}"
    done = subprocess.run([scp, "-q", "-i", key, "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", str(dmg), target])
    if done.returncode == 0:
        print(f"copied to the Mac: ~/Downloads/{dmg.name}")
    else:
        print("the Mac did not answer: copy the DMG over yourself")


def get(args: argparse.Namespace) -> None:
    run_id = pick_run(args.run)
    print(f"waiting for run {run_id} (gh run watch)")
    subprocess.run(["gh", "run", "watch", run_id, "--interval", "60"], cwd=ROOT)
    tmp = OUT / f"run-{run_id}"
    shutil.rmtree(tmp, ignore_errors=True)
    got = []
    for name in ARTIFACTS:
        done = subprocess.run(["gh", "run", "download", run_id, "-n", name, "-D", str(tmp / name)], cwd=ROOT)
        if done.returncode == 0:
            got.append(name)
        else:
            print(f"{name}: not there (that job failed or was skipped: python tools/ci/preview.py status {run_id})")
    installers = sorted(tmp.glob("launcher-windows-dry-run/Brawl-Online-Setup-*.exe"))
    dmgs = sorted(tmp.glob("launcher-mac-dry-run/*.dmg"))
    appimages = sorted(tmp.glob("launcher-linux*-dry-run/*.AppImage"))
    if not installers and not dmgs and not appimages:
        sys.exit("nothing to install")
    any_file = (installers or dmgs or appimages)[0].name
    version = (any_file.removeprefix("Brawl-Online-Setup-").removeprefix("Brawl-Online-")
               .split("-arm64")[0].split("-x86_64")[0].removesuffix(".exe"))
    dest = OUT / version
    shutil.rmtree(dest, ignore_errors=True)
    dest.mkdir(parents=True)
    for f in installers + dmgs + appimages:
        shutil.move(str(f), dest / f.name)
    shutil.rmtree(tmp, ignore_errors=True)
    print(f"\npreview {version}:")
    for f in sorted(dest.iterdir()):
        print(f"  {f}")
    for dmg in sorted(dest.glob("*.dmg")):
        mac_copy(dmg)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("start", help="push the commit as launcher-preview and start its build")
    p.add_argument("--ref", default="main", help="the commit to preview (default: local main)")
    p.set_defaults(fn=start)
    for name, fn in (("get", get), ("status", status)):
        p = sub.add_parser(name)
        p.add_argument("run", nargs="?", help="the run id (default: the latest preview run)")
        p.set_defaults(fn=fn)
    args = parser.parse_args()
    args.fn(args)


if __name__ == "__main__":
    main()
