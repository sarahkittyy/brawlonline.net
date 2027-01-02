#!/usr/bin/env python3
"""A local staging environment: a persistent staging server on this PC, and packaged Windows and
macOS clients built from one commit, set up like fresh installs that talk only to that server.

    python tools/staging/staging.py server up            # Postgres + accounts + mm (LAN-reachable)
    python tools/staging/staging.py win build [--ref main]
    python tools/staging/staging.py win run --fresh      # a fresh install's first start
    python tools/staging/staging.py mac build [--ref main]
    python tools/staging/staging.py mac run --fresh
    python tools/staging/staging.py server mail          # sign-up verification links
    python tools/staging/staging.py down                 # stop everything (the database stays)
    python tools/staging/staging.py test                 # CI's tests on main: Linux (WSL), then Windows

A second staging beside the first, for a branch whose server the first's database cannot go back
from (a new migration): `--stage NAME` before the command, or STAGING_STAGE=NAME. It has its own
folder (run/staging-NAME: database, server binaries, client build, profiles), its own ports (the
first's + 100) and its own Mac folder, and shares only P+'s release zip and the downloaded games.

EmissaryRecomp on a stage (docs/staging.md "EmissaryRecomp"): `emissary build` builds the recomp
with the core of the stage's `win build` and keeps it as a release the stage's launchers install;
`win run --engine emissary` plays Project+ with it. `--controls pad|keyboard` on `win run` and
`mac run` puts port 1 on the controller or the keyboard.

    python tools/staging/staging.py --stage emissary win build --ref emissary-recomp
    python tools/staging/staging.py --stage emissary emissary build
    python tools/staging/staging.py --stage emissary win run --profile a --engine emissary --controls pad

A second staging beside the first, for a branch whose server the first's database cannot go back
from (a new migration): `--stage NAME` before the command, or STAGING_STAGE=NAME. It has its own
folder (run/staging-NAME: database, server binaries, client build, profiles), its own ports (the
first's + 100) and its own Mac folder, and shares only P+'s release zip. `win build
--reuse-dolphin` gives it the first stage's Dolphin and game plugin instead of building them again,
for a branch that changes neither (docs/staging.md).

    python tools/staging/staging.py --stage tournaments win build --reuse-dolphin
    python tools/staging/staging.py --stage tournaments server seed-tournaments
    python tools/staging/staging.py --stage tournaments win run --profile a

Everything lives in run/staging/ on this PC (gitignored) and on the Mac in
~/code/brawlonline.net/brawl-staging/:

    run/staging/config.json   ports, the LAN address, the database password and play-key secret
    run/staging/pgdata/       the staging database (kept until `server reset-db --yes`)
    run/staging/logs/         postgres, accounts, mm, build logs
    run/staging/mail.jsonl    mail the accounts server "sent" (MAILER=file)
    run/staging/src/          a git worktree of the commit being built (own Dolphin build)
    run/staging/cargo-target/ the staging server binaries, built from that commit
    run/staging/win/app/      the packaged Windows launcher (packaging/win's win-unpacked folder)
    run/staging/win/profiles/ launcher profiles (PPO_USER_DATA_DIR): settings, logins, Dolphin
    run/staging/pplus/        P+'s release zip, downloaded once for every profile
    run/staging-shared/games/ the downloaded games and mods of every profile of every stage
    ~/code/brawlonline.net/brawl-staging/  on the Mac: repo.git, src/, cache/, app/, profiles/, pplus/
    ~/code/brawlonline.net/brawl-staging-shared/games/  the Mac's shared games

A client is the packaged app, started in the launcher's test mode (PPO_TEST_MODE=1) with its own
profile folder, so it never reads or writes the real install's settings, logins or Dolphin.
`--fresh` deletes that profile first: the next start is a first run (ISO, P+ install, sign-up).
A profile without P+ (new, or --fresh) gets the P+ release zip kept in run/staging/pplus (the
Mac's pplus/) linked into its download folder, so the launcher installs P+ from it instead of
downloading 1.9 GB again: only the first profile ever downloads it. The games and mods a launcher
downloads (its `netplay/games`) are one folder for every profile of every stage (run/staging-shared/,
the Mac's brawl-staging-shared/), so each is downloaded once.
The launcher talks to the staging accounts server (PPO_ACCOUNTS_URL), and its Dolphin gets the
staging matchmaking server and accounts URL as -C overrides (PPO_DOLPHIN_EXTRA_ARGS). The update
feed points at the staging server, so a staging build never updates itself to a release.

Nothing here touches production, the shared dolphin/build, or the real installs. Windows asks
once whether accounts.exe, mm.exe and Dolphin.exe may accept connections: allow them on private
networks, or the Mac cannot reach the server (docs/staging.md).
"""

from __future__ import annotations

import argparse
import base64
import ctypes
import hashlib
import json
import os
import re
import secrets
import shlex
import shutil
import socket
import struct
import subprocess
import sys
import tarfile
import time
import urllib.error
import urllib.request
import uuid
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def _stage_name() -> str:
    """`--stage NAME` (taken out of the arguments here, before anything is named after it), else
    STAGING_STAGE; empty: the first staging, run/staging."""
    name = os.environ.get("STAGING_STAGE", "")
    if "--stage" in sys.argv:
        at = sys.argv.index("--stage")
        if at + 1 >= len(sys.argv):
            sys.exit("--stage needs a name")
        name = sys.argv[at + 1]
        del sys.argv[at:at + 2]
    if name and not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,30}", name):
        sys.exit("a stage's name is lower-case letters, digits and dashes")
    if name == "shared":
        sys.exit("`shared` is the folder every stage keeps its downloaded games in: pick another name")
    return name


STAGE_NAME = _stage_name()
# The first staging: where a named stage finds P+'s zip and, with --reuse-dolphin, a built Dolphin.
FIRST_STAGE = ROOT / "run" / "staging"
STAGE = FIRST_STAGE if not STAGE_NAME else ROOT / "run" / f"staging-{STAGE_NAME}"
CONFIG = STAGE / "config.json"
LOGS = STAGE / "logs"
PIDS = STAGE / "pids.json"
FAKE_STATE = STAGE / "fake-state.json"
# The stand-in for start.gg and parry.gg (fake_platforms.py): what it answers, and its process.
FAKE_PLATFORMS = STAGE / "fake-platforms.json"
# The launcher's "Switch account" list (write_test_accounts).
TEST_ACCOUNTS = STAGE / "tournament-accounts.json"
FAKE_PLATFORMS_PID = STAGE / "fake-platforms.pid"
SRC = STAGE / "src"
CARGO_TARGET = STAGE / "cargo-target"
WIN = STAGE / "win"
PPLUS_CACHE = FIRST_STAGE / "pplus"
# The games a launcher downloads (Other Games and the mods: `<netplay>/games/<id>`), kept once for every
# profile of every stage: each profile's `netplay/games` is a junction to it (share_games_win). Outside
# every stage's folder, so `destroy` keeps it.
SHARED_GAMES = ROOT / "run" / "staging-shared" / "games"
# EmissaryRecomp built for this stage (`emissary build`): its worktree, its build, and the release
# feed the stage's launchers install from (PPO_EMISSARY_RELEASES).
EMISSARY = STAGE / "emissary"
EMISSARY_RELEASES = EMISSARY / "releases"
# The launcher's pinned P+ release (`pplus_release()`), in the commit a build is made from.
PPLUS_RELEASE_RS = Path("launcher") / "src-tauri" / "crates" / "dolphin_install" / "src" / "pplus_release.rs"
PG_BIN = ROOT / "run" / "postgres-portable" / "pgsql" / "bin"
IS_WINDOWS = os.name == "nt"
EXE = ".exe" if IS_WINDOWS else ""

DEFAULTS = {
    "accounts_port": 18080,   # not production's ports, so a staging client can't be mistaken
    "mm_port": 43213,         # for a production one (8080 / 43113)
    "mm_status_port": 43281,
    "pg_port": 54339,
    "fake_platforms_port": 18090,  # the stand-in for start.gg and parry.gg (fake_platforms.py)
    "latest_version": "0.1.0",  # the tree's own version (Online::APP_VERSION, release/app)
    "mac_host": "192.168.0.147",
    "mac_user": "sarahkitty",
    "mac_key": "~/.ssh/brawlmac",
    # The Qt build-dolphin-macos.sh builds with (its QT_VERSION): 6.6.3, the last whose frameworks
    # run on macOS 11; its bundle check refuses 6.8.3's (macOS 12).
    "mac_qt": "~/code/brawlonline.net/brawl-dev/qt/6.6.3/macos",
    "mac_ssh": "",  # the ssh to use; scp is the one next to it. Empty: Git's on Windows, else PATH's
    # `emissary build`: the EmissaryRecomp checkout (its toolchain/ is used as it is), the branch
    # built, and the extracted disc it translates.
    "emissary_repo": "E:/emissary/src",
    "emissary_ref": "brawlonline/windows-build",
    "emissary_game": "D:/code/pm_rollback/game/rev1-extract/DATA",
    # `emissary build --mac`: the Mac's extracted disc (shared by every stage), made from the disc
    # image beside it when it isn't there yet.
    "mac_emissary_game": "$HOME/code/brawlonline.net/emissary-game/DATA",
    "mac_emissary_disc": "$HOME/Games/SSBB_NTSC.iso",
    # Other Games' built-in games (docs/staging.md "Built-in games"): a store folder made by
    # tools/games/games.py publish, served to the clients as their catalog. Empty: the stage's own
    # games-store folder, if it has one.
    "games_store": "",
    "games_port": 18095,
    "site_port": 18097,  # the website (site.py)
}
if STAGE_NAME:
    # A named stage's own ports, so both servers run at once: the first's + 100.
    for _port in ("accounts_port", "mm_port", "mm_status_port", "pg_port", "games_port", "site_port",
                  "fake_platforms_port"):
        DEFAULTS[_port] += 100
# The Mac's staging folder, from its home (scp and git paths) and inside double quotes there ("~"
# would not expand).
MAC_DIR = "code/brawlonline.net/brawl-staging" + (f"-{STAGE_NAME}" if STAGE_NAME else "")
MAC_HOME = f"$HOME/{MAC_DIR}"
# The ccache shim from `mac setup`, one for every stage.
MAC_BIN = "$HOME/code/brawlonline.net/brawl-staging/bin"
# Its own folder name; the bundle ID stays the real one. What keeps a Dock or Finder start on
# staging is the staging-env.json inside the app.
MAC_APP = f"{MAC_HOME}/app/Brawl Online Staging.app"
# EmissaryRecomp built on the Mac for this stage (`emissary build --mac`): its checkout, build and the
# release feed the Mac's launchers install from (PPO_EMISSARY_RELEASES), as EMISSARY on Windows.
MAC_EMISSARY = f"{MAC_HOME}/emissary"
MAC_EMISSARY_DIR = f"{MAC_DIR}/emissary"
# pgrep/pkill pattern for the staging app and the Dolphin a staging profile installed. The
# bracket keeps it from matching the command line of the shell that runs it (or a build).
MAC_PROC = "brawl-stagin[g]" + (f"-{STAGE_NAME}" if STAGE_NAME else "") + "/(app|profiles)/"


# --------------------------------------------------------------------------- helpers


def say(msg: str) -> None:
    print(f"[staging] {msg}", flush=True)


def die(msg: str) -> None:
    print(f"[staging] error: {msg}", file=sys.stderr, flush=True)
    sys.exit(1)


def run(cmd: list[str] | str, *, cwd: Path | None = None, env: dict[str, str] | None = None,
        log: Path | None = None, check: bool = True, shell: bool = False, label: str | None = None) -> int:
    """Runs a command; its output goes to `log` (appended) when given, else to the console."""
    shown = label or (cmd if isinstance(cmd, str) else " ".join(shlex.quote(str(c)) for c in cmd))
    say(f"$ {shown}" + (f"   (log: {log.relative_to(ROOT)})" if log else ""))
    if log:
        log.parent.mkdir(parents=True, exist_ok=True)
        with open(log, "ab") as f:
            f.write(f"\n$ {shown}\n".encode())
            f.flush()
            rc = subprocess.call(cmd, cwd=cwd, env=env, stdout=f, stderr=subprocess.STDOUT, shell=shell)
    else:
        rc = subprocess.call(cmd, cwd=cwd, env=env, shell=shell)
    if check and rc != 0:
        tail = ""
        if log and log.exists():
            tail = "\n".join(log.read_text(errors="replace").splitlines()[-40:])
        die(f"command failed ({rc}): {shown}\n{tail}")
    return rc


# Earlier defaults of mac_qt. 6.8.3 needs macOS 12, and build-dolphin-macos.sh supports 11 since
# 304c49630 (bug report #497): its bundle check failed every `mac build` with 6.8.3's frameworks.
OLD_MAC_QT = ("~/code/brawlonline.net/brawl-dev/qt/6.8.3/macos",)


def load_config() -> dict:
    cfg = dict(DEFAULTS)
    first = FIRST_STAGE / "config.json"
    if STAGE_NAME and not CONFIG.exists() and first.exists():
        # A new named stage starts from the first stage's Mac and LAN settings, never its ports or secrets.
        theirs = json.loads(first.read_text())
        cfg.update({k: v for k, v in theirs.items()
                    if k.startswith("mac_") or k in ("lan_ip", "latest_version", "games_store")})
    if CONFIG.exists():
        cfg.update(json.loads(CONFIG.read_text()))
    changed = False
    if cfg.get("mac_qt") in OLD_MAC_QT:
        # Saved from an older default (every config keeps every setting): follow the new one.
        cfg["mac_qt"] = DEFAULTS["mac_qt"]
        changed = True
    if "pg_password" not in cfg:
        cfg["pg_password"] = secrets.token_hex(16)
        changed = True
    if "play_key_secret" not in cfg:
        cfg["play_key_secret"] = secrets.token_hex(32)
        changed = True
    if "lan_ip" not in cfg:
        cfg["lan_ip"] = detect_lan_ip(cfg["mac_host"])
        changed = True
    if changed or not CONFIG.exists():
        save_config(cfg)
    return cfg


def save_config(cfg: dict) -> None:
    STAGE.mkdir(parents=True, exist_ok=True)
    CONFIG.write_text(json.dumps(cfg, indent=2) + "\n")


def detect_lan_ip(towards: str) -> str:
    """The address of the interface that reaches `towards` (the Mac), no packet sent."""
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        s.connect((towards, 9))
        return s.getsockname()[0]
    except OSError:
        return "127.0.0.1"
    finally:
        s.close()


def urls(cfg: dict) -> dict[str, str]:
    accounts = f"http://{cfg['lan_ip']}:{cfg['accounts_port']}"
    return {
        "accounts": accounts,
        "site": f"http://{cfg['lan_ip']}:{cfg['site_port']}",
        "mm_host": cfg["lan_ip"],
        "mm_port": str(cfg["mm_port"]),
        # A feed that answers 404: the staging launcher finds no update instead of a release.
        "updates": f"{accounts}/staging-no-updates",
        # Other Games' catalog, from the games store `server up` serves ("" with no store).
        "games": f"http://{cfg['lan_ip']}:{cfg['games_port']}/catalog.json" if games_store(cfg) else "",
    }


def games_store(cfg: dict) -> Path | None:
    """The folder of Other Games' built-in games this stage serves (a store made by
    tools/games/games.py publish): config.json's "games_store", else the stage's games-store."""
    for folder in (cfg.get("games_store") or "", STAGE / "games-store"):
        if folder and (Path(folder) / "catalog.json").is_file():
            return Path(folder)
    return None


def pid_alive(pid: int) -> bool:
    if IS_WINDOWS:
        k32 = ctypes.WinDLL("kernel32", use_last_error=True)
        h = k32.OpenProcess(0x1000, False, pid)  # QUERY_LIMITED_INFORMATION
        if not h:
            # Access denied: it runs, started from an administrator window (an elevated token's
            # processes only let administrators open them), so it can't be stopped from this one.
            return ctypes.get_last_error() == 5
        code = ctypes.c_ulong()
        ok = k32.GetExitCodeProcess(h, ctypes.byref(code))
        k32.CloseHandle(h)
        return bool(ok) and code.value == 259  # STILL_ACTIVE
    try:
        os.kill(pid, 0)
        return True
    except OSError:
        return False


def kill_tree(pid: int) -> None:
    if IS_WINDOWS:
        subprocess.call(["taskkill", "/PID", str(pid), "/T", "/F"], stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL)
    else:
        try:
            os.kill(pid, 15)
        except OSError:
            pass


def below_normal_priority() -> None:
    """Builds run at below-normal priority (children inherit it): other work stays responsive."""
    if IS_WINDOWS:
        ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), 0x4000)
    else:
        os.nice(10)


def bash() -> str:
    """Git for Windows' bash (a plain "bash" can be WSL's, which can't run the Windows toolchains)."""
    if not IS_WINDOWS:
        return "bash"
    g = shutil.which("git")
    if g:
        for cand in (Path(g).parent.parent / "bin" / "bash.exe", Path(g).parent.parent.parent / "bin" / "bash.exe"):
            if cand.exists():
                return str(cand)
    die("Git for Windows' bash.exe was not found")
    raise AssertionError


def git(*args: str, cwd: Path = ROOT) -> str:
    return subprocess.check_output(["git", *args], cwd=cwd, text=True).strip()


# --------------------------------------------------------------------------- server


def server_bin(name: str) -> Path:
    staged = CARGO_TARGET / "debug" / f"{name}{EXE}"
    return staged if staged.exists() else ROOT / "server" / "target" / "debug" / f"{name}{EXE}"


def server_env(cfg: dict) -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if not k.startswith(("MM_", "ACCOUNTS_", "MAIL", "RESEND_",
                                                                    "BREVO_", "SMTP_"))}
    u = urls(cfg)
    env.update({
        "DATABASE_URL": f"postgres://pp:{cfg['pg_password']}@127.0.0.1:{cfg['pg_port']}/brawl_staging",
        "PLAY_KEY_SECRET": cfg["play_key_secret"],
        "LATEST_VERSION": cfg["latest_version"],
        "RUST_LOG": "info,sqlx=warn",
        "PUBLIC_BASE_URL": u["accounts"],
        "MAILER": "file",
        "MAIL_FILE": str(STAGE / "mail.jsonl"),
        "MM_STATUS_URL": f"http://127.0.0.1:{cfg['mm_status_port']}/status",
        # Where mm passes a real Wii's account calls on to (Ranked, docs/wii.md).
        "MM_ACCOUNTS_URL": f"http://127.0.0.1:{cfg['accounts_port']}",
        # Spectating's kill switch (docs/spectate-protocol.md): on in staging unless config.json's
        # "spectate" says otherwise (off, witness).
        "MM_SPECTATE": cfg.get("spectate", "on"),
        # No rematch hold in staging: two test accounts who just played each other are paired again
        # at once, not after 60 s (5 min after two in a row). 0 turns both off; config.json
        # "rematch_hold_secs" sets prod's 60 back.
        "MM_REMATCH_HOLD_SECS": str(cfg.get("rematch_hold_secs", 0)),
        # accounts serves the profile pages' stylesheet, flags, rank badges and font itself
        # (docs/design/profiles.md §9); the whole website is site.py's.
        "WEBSITE_DIR": str(SRC / "website"),
        # The fake players' live state (rooms, live games, who is online), which accounts adds to
        # mm's while the file is there: `server seed-fake` writes it, `--remove` deletes it.
        "STAGING_FAKE_STATE": str(FAKE_STATE),
    })
    # Discord connect through real Discord: the application's keys in config.json (docs/staging.md,
    # "Discord connect"). Without them accounts connects a made-up Discord account.
    if cfg.get("discord_client_id") and cfg.get("discord_client_secret"):
        env["DISCORD_CLIENT_ID"] = str(cfg["discord_client_id"])
        env["DISCORD_CLIENT_SECRET"] = cfg["discord_client_secret"]
    # start.gg and parry.gg are a stand-in on this PC (fake_platforms.py, which `server up` starts):
    # linking an account and a tournament played from one of them work with nobody's real account
    # (docs/staging.md "Connections"). The secret is any fixed one: the stored links are sealed
    # under it.
    if real_platforms(cfg):
        # `server platforms real`: the REAL start.gg and parry.gg, with a personal start.gg
        # token and the Brawl Online parry.gg key from run/secrets (never printed), writing to the
        # two test tournaments only (docs/staging.md "Linked brackets on the real test
        # tournaments"). Linking a start.gg account is off: the OAuth app sends people back to
        # prod only, so players are matched to accounts by hand.
        secret = lambda name: (ROOT / "run" / "secrets" / name).read_text(encoding="utf-8").strip()
        env.update({
            "STARTGG_TOKEN": secret("startgg-token.txt"),
            "PARRY_API_KEY": secret("parry-key.txt"),
            "PLATFORM_WRITES_ONLY": REAL_PLATFORM_TESTS,
        })
        return env
    fake = fake_platforms_url(cfg)
    env.update({
        "PARRY_URL": fake,
        "PARRY_API_KEY": "staging",
        "STARTGG_CLIENT_ID": "staging",
        "STARTGG_CLIENT_SECRET": cfg["play_key_secret"],
        "STARTGG_AUTHORIZE_URL": f"{fake}/oauth/authorize",
        "STARTGG_TOKEN_URL": f"{fake}/oauth/access_token",
        "STARTGG_REFRESH_URL": f"{fake}/oauth/refresh",
        "STARTGG_API_URL": f"{fake}/gql/alpha",
    })
    return env


# The only tournaments a stage on the real platforms writes to (the server checks it too).
REAL_PLATFORM_TESTS = "startgg:test-9197,parry:test-01a1f586"


def real_platforms(cfg: dict) -> bool:
    return cfg.get("platforms") == "real"


def fake_platforms_url(cfg: dict) -> str:
    return f"http://127.0.0.1:{cfg['fake_platforms_port']}"


def fake_platforms_pid() -> int | None:
    try:
        pid = int(FAKE_PLATFORMS_PID.read_text().strip())
    except (OSError, ValueError):
        return None
    return pid if pid_alive(pid) else None


def fake_platforms_up(cfg: dict) -> None:
    if real_platforms(cfg):
        return
    """Starts the stand-in for start.gg and parry.gg, unless it runs."""
    if fake_platforms_pid():
        return
    LOGS.mkdir(parents=True, exist_ok=True)
    out = open(LOGS / "fake-platforms.log", "ab")  # noqa: SIM115 - inherited by the detached process
    flags = 0x00000008 | 0x00000200 | 0x08000000 if IS_WINDOWS else 0  # detached, own group, no window
    say(f"starting the stand-in for start.gg and parry.gg ({fake_platforms_url(cfg)})")
    proc = subprocess.Popen([sys.executable, str(ROOT / "tools" / "staging" / "fake_platforms.py"),
                             "--port", str(cfg["fake_platforms_port"]), "--state", str(FAKE_PLATFORMS)],
                            cwd=STAGE, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                            creationflags=flags, start_new_session=not IS_WINDOWS)
    FAKE_PLATFORMS_PID.write_text(str(proc.pid))


def pg_ctl(*args: str, check: bool = True) -> int:
    return run([str(PG_BIN / f"pg_ctl{EXE}"), "-D", str(STAGE / "pgdata"), *args],
               log=LOGS / "pg_ctl.log", check=check)


def pg_running() -> bool:
    return subprocess.call([str(PG_BIN / f"pg_ctl{EXE}"), "-D", str(STAGE / "pgdata"), "status"],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) == 0


def start_postgres(cfg: dict) -> None:
    if not (PG_BIN / f"pg_ctl{EXE}").exists():
        die(f"no portable Postgres in {PG_BIN} (server/README.md: extract EDB's binaries zip there)")
    pgdata = STAGE / "pgdata"
    fresh = not (pgdata / "PG_VERSION").exists()
    if fresh:
        say("creating the staging database cluster (first run)")
        pw = STAGE / "pgpass.tmp"
        pw.write_text(cfg["pg_password"])
        try:
            run([str(PG_BIN / f"initdb{EXE}"), "-D", str(pgdata), "-U", "pp", "-A", "scram-sha-256",
                 f"--pwfile={pw}", "-E", "UTF8", "--locale=C"], log=LOGS / "initdb.log")
        finally:
            pw.unlink(missing_ok=True)
    if not pg_running():
        # Only on loopback: the servers are the only clients.
        pg_ctl("-l", str(LOGS / "postgres.log"), "-o",
               f"-p {cfg['pg_port']} -c listen_addresses=127.0.0.1", "-w", "start")
    ensure_database(cfg)


def ensure_database(cfg: dict) -> None:
    """Creates brawl_staging if it is missing. The first connections to a cluster that just started
    are sometimes dropped on a loaded machine (the harness retries the same way)."""
    env = dict(os.environ, PGPASSWORD=cfg["pg_password"], PGCONNECT_TIMEOUT="10")
    conn = ["-h", "127.0.0.1", "-p", str(cfg["pg_port"]), "-U", "pp"]
    for attempt in range(10):
        q = subprocess.run([str(PG_BIN / f"psql{EXE}"), *conn, "-d", "postgres", "-Atc",
                            "select 1 from pg_database where datname = 'brawl_staging'"],
                           env=env, capture_output=True, text=True)
        if q.returncode == 0 and q.stdout.strip() == "1":
            return
        if q.returncode == 0 and run([str(PG_BIN / f"createdb{EXE}"), *conn, "brawl_staging"], env=env,
                                     log=LOGS / "initdb.log", check=False) == 0:
            return
        time.sleep(1 + attempt)
    die(f"could not create the staging database; see {LOGS / 'postgres.log'}")


def process_name(pid: int) -> str | None:
    """A running process's image name (Windows), also of one this window may not open."""
    out = subprocess.run(["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
                         capture_output=True, text=True).stdout.strip()
    m = re.match(r'"([^"]+)","(\d+)"', out)
    return m.group(1) if m and int(m.group(2)) == pid else None


def port_owners() -> dict[tuple[str, int], int]:
    """(TCP|UDP, port) -> the pid listening on it (Windows; netstat shows every user's)."""
    out = subprocess.run(["netstat", "-ano"], capture_output=True, text=True).stdout
    owners: dict[tuple[str, int], int] = {}
    for parts in (line.split() for line in out.splitlines()):
        if len(parts) < 4 or parts[0] not in ("TCP", "UDP") or not parts[-1].isdigit():
            continue
        if parts[0] == "TCP" and parts[3] != "LISTENING":
            continue
        port = parts[1].rsplit(":", 1)[-1]
        if port.isdigit():
            owners.setdefault((parts[0], int(port)), int(parts[-1]))
    return owners


def load_pids() -> dict[str, int]:
    """The staging server's accounts and mm. On Windows, when pids.json has lost a running one (it
    was started from another window, or a start that failed on its port wrote its own pid over
    it), the accounts.exe / mm.exe holding the staging port: a build stops it, `server up` keeps
    it instead of starting a second one that can't bind."""
    pids = json.loads(PIDS.read_text()) if PIDS.exists() else {}
    if not IS_WINDOWS or not CONFIG.exists():
        return pids
    cfg = load_config()
    found = dict(pids)
    owners = None
    for name, proto, port in (("accounts", "TCP", cfg["accounts_port"]), ("mm", "UDP", cfg["mm_port"])):
        pid = pids.get(name)
        if pid and pid_alive(pid) and process_name(pid) == f"{name}.exe":
            continue
        owners = port_owners() if owners is None else owners
        held = owners.get((proto, int(port)))
        if held and process_name(held) == f"{name}.exe":
            found[name] = held
        else:
            found.pop(name, None)
    if found != pids:
        PIDS.write_text(json.dumps(found))
    return found


def spawn_service(name: str, env: dict[str, str]) -> int:
    LOGS.mkdir(parents=True, exist_ok=True)
    out = open(LOGS / f"{name}.log", "ab")  # noqa: SIM115 - inherited by the detached process
    flags = 0x00000008 | 0x00000200 | 0x08000000 if IS_WINDOWS else 0  # detached, own group, no window
    proc = subprocess.Popen([str(server_bin(name))], cwd=STAGE, env=env, stdout=out,
                            stderr=subprocess.STDOUT, creationflags=flags,
                            start_new_session=not IS_WINDOWS)
    pids = load_pids()
    pids[name] = proc.pid
    PIDS.write_text(json.dumps(pids))
    return proc.pid


def accounts_healthy(cfg: dict) -> bool:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{cfg['accounts_port']}/healthz", timeout=2) as r:
            return r.read().decode().strip() == "ok"
    except OSError:
        return False


# A start.gg OAuth app of staging's own (docs/staging.md "start.gg OAuth on staging"): its id and
# secret, and the address its redirect URI names. Ignored by git, as everything in run/ is.
STARTGG_DEV_ENV = ROOT / "run" / "secrets" / "startgg-dev.env"
STARTGG_REAL = {
    "STARTGG_AUTHORIZE_URL": "https://start.gg/oauth/authorize",
    "STARTGG_TOKEN_URL": "https://api.start.gg/oauth/access_token",
    "STARTGG_REFRESH_URL": "https://api.start.gg/oauth/refresh",
    "STARTGG_API_URL": "https://api.start.gg/gql/alpha",
}


def read_env_file(path: Path) -> dict[str, str]:
    """KEY=value lines (# comments, blank lines and quotes around a value allowed)."""
    values: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8-sig").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        key = key.strip()
        if key.startswith("export "):
            key = key[len("export "):].strip()
        values[key] = value.strip().strip('"').strip("'")
    return values


def startgg_dev_env(cfg: dict) -> dict[str, str]:
    """accounts' environment for the start.gg app in run/secrets/startgg-dev.env, when it is there:
    STARTGG_CLIENT_ID and STARTGG_CLIENT_SECRET (required), STARTGG_CALLBACK_BASE (the address the
    app's redirect URI names, without /v1/link/startgg/callback; default http://localhost:<this
    stage's accounts port>) and STARTGG_STAGE (the stage folder it is for, e.g. staging; default:
    every stage). Accounts then talks to start.gg itself. Empty when there is no such file."""
    if not STARTGG_DEV_ENV.exists():
        return {}
    values = read_env_file(STARTGG_DEV_ENV)
    shown = STARTGG_DEV_ENV.relative_to(ROOT)
    stage = values.get("STARTGG_STAGE", "").strip()
    if stage and stage != STAGE.name:
        return {}
    if not values.get("STARTGG_CLIENT_ID") or not values.get("STARTGG_CLIENT_SECRET"):
        say(f"{shown} needs STARTGG_CLIENT_ID and STARTGG_CLIENT_SECRET; start.gg linking is left as it was")
        return {}
    base = (values.get("STARTGG_CALLBACK_BASE") or f"http://localhost:{cfg['accounts_port']}").rstrip("/")
    if not re.match(r"^https?://[^/\s]+$", base):
        say(f"{shown}: STARTGG_CALLBACK_BASE must be like http://localhost:{cfg['accounts_port']} "
            f"(no path); start.gg linking is left as it was")
        return {}
    return {
        **STARTGG_REAL,
        "STARTGG_CLIENT_ID": values["STARTGG_CLIENT_ID"],
        "STARTGG_CLIENT_SECRET": values["STARTGG_CLIENT_SECRET"],
        "STARTGG_CALLBACK_BASE": base,
        # A TO linked here grants writing to every tournament they run on start.gg: only the test one is written to.
        "PLATFORM_WRITES_ONLY": REAL_PLATFORM_TESTS,
    }
def games_healthy(cfg: dict) -> bool:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{cfg['games_port']}/catalog.json", timeout=2) as r:
            return isinstance(json.loads(r.read()).get("games"), list)
    except (OSError, ValueError, AttributeError):
        return False


def games_up(cfg: dict) -> None:
    """The games store's files over HTTP (tools/games/games.py serve), for the clients' catalog
    and downloads. Nothing to do without a store; a store that will not start is only a warning."""
    store = games_store(cfg)
    if not store or games_healthy(cfg):
        return
    LOGS.mkdir(parents=True, exist_ok=True)
    out = open(LOGS / "games.log", "ab")  # noqa: SIM115 - inherited by the detached process
    flags = 0x00000008 | 0x00000200 | 0x08000000 if IS_WINDOWS else 0  # detached, own group, no window
    say(f"starting the games store ({store})")
    proc = subprocess.Popen([sys.executable, "-I", str(ROOT / "tools" / "games" / "games.py"), "serve",
                             "--store", str(store), "--port", str(cfg["games_port"]), "--host", "0.0.0.0"],
                            cwd=STAGE, stdout=out, stderr=subprocess.STDOUT, creationflags=flags,
                            start_new_session=not IS_WINDOWS)
    pids = load_pids()
    pids["games"] = proc.pid
    PIDS.write_text(json.dumps(pids))
    deadline = time.monotonic() + 15
    while not games_healthy(cfg):
        if proc.poll() is not None or time.monotonic() > deadline:
            say(f"warning: the games store did not start; see {LOGS / 'games.log'}")
            return
        time.sleep(0.3)


def python_down(name: str, what: str) -> None:
    """Stops the Python that serves `<name>_port`: the games store or the website."""
    pids = load_pids()
    pid = pids.pop(name, None)
    if IS_WINDOWS and CONFIG.exists():
        # Whoever holds the port, if it is a Python: the pid kept in pids.json can be lost, or be some
        # other program's by now (it does not outlive the session that started it).
        held = port_owners().get(("TCP", int(load_config()[f"{name}_port"])))
        pid = held if held and (process_name(held) or "").lower().startswith("python") else None
    if pid and pid_alive(pid):
        say(f"stopping {what} ({pid})")
        kill_tree(pid)
    if STAGE.exists():
        PIDS.write_text(json.dumps(pids))


def site_healthy(cfg: dict) -> bool:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{cfg['site_port']}/robots.txt", timeout=2) as r:
            return r.status == 200
    except OSError:
        return False


def site_up(cfg: dict) -> None:
    """The website (site.py): this checkout's website/, accounts' pages, the bench's builds for a Wii."""
    if site_healthy(cfg):
        return
    LOGS.mkdir(parents=True, exist_ok=True)
    out = open(LOGS / "site.log", "ab")  # noqa: SIM115 - inherited by the detached process
    flags = 0x00000008 | 0x00000200 | 0x08000000 if IS_WINDOWS else 0  # detached, own group, no window
    say("starting the website")
    proc = subprocess.Popen([sys.executable, "-I", str(ROOT / "tools" / "staging" / "site.py"),
                             "--port", str(cfg["site_port"]), "--accounts-port", str(cfg["accounts_port"]),
                             "--website", str(ROOT / "website"), "--wii", str(FIRST_STAGE / "wii" / "feed")],
                            cwd=STAGE, stdout=out, stderr=subprocess.STDOUT, creationflags=flags,
                            start_new_session=not IS_WINDOWS)
    pids = load_pids()
    pids["site"] = proc.pid
    PIDS.write_text(json.dumps(pids))
    deadline = time.monotonic() + 15
    while not site_healthy(cfg):
        if proc.poll() is not None or time.monotonic() > deadline:
            say(f"warning: the website did not start; see {LOGS / 'site.log'}")
            return
        time.sleep(0.3)


# The fake players (seed_fake.py, seed_ranked.py), who stay plain players: the launcher offers Mute and Ban on no
# admin's account, so there must be someone to try them on.
FAKE_ACCOUNTS = "(email LIKE 'fake-%@staging.test' OR email LIKE 'seed-%@staging.test')"


def make_admins(cfg: dict) -> None:
    """Every staging account is an admin: those there are, and (a trigger of this database alone) each one made later."""
    psql(cfg, f"""
CREATE OR REPLACE FUNCTION staging_admin() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.role := 'admin';
    RETURN NEW;
END $$;
CREATE OR REPLACE TRIGGER staging_admin BEFORE INSERT ON users FOR EACH ROW
    WHEN (NOT {FAKE_ACCOUNTS.replace('email', 'NEW.email')})
    EXECUTE FUNCTION staging_admin();
UPDATE users SET role = 'admin' WHERE role <> 'admin' AND NOT {FAKE_ACCOUNTS};""")


def server_up(args: argparse.Namespace) -> None:
    cfg = load_config()
    for name in ("accounts", "mm", "admin"):
        if not server_bin(name).exists():
            die(f"{server_bin(name)} is missing: run `win build` (or `cargo build --workspace` in server/)")
    start_postgres(cfg)
    fake_platforms_up(cfg)
    pids = load_pids()
    env = server_env(cfg)
    # The real start.gg with staging's own app, over anything server_env points it at.
    env.update(startgg_dev_env(cfg))
    if env.get("STARTGG_CALLBACK_BASE"):
        say(f"start.gg: the app in {STARTGG_DEV_ENV.relative_to(ROOT)}, redirect URI "
            f"{env['STARTGG_CALLBACK_BASE']}/v1/link/startgg/callback")
    if not (pids.get("accounts") and pid_alive(pids["accounts"])):
        aenv = dict(env, ACCOUNTS_LISTEN=f"0.0.0.0:{cfg['accounts_port']}")
        say(f"starting accounts ({server_bin('accounts').relative_to(ROOT)})")
        spawn_service("accounts", aenv)
        deadline = time.monotonic() + 60
        while not accounts_healthy(cfg):
            if time.monotonic() > deadline:
                die(f"accounts did not answer; see {LOGS / 'accounts.log'}")
            time.sleep(0.3)
    try:
        make_admins(cfg)
    except (RuntimeError, subprocess.TimeoutExpired) as e:  # this PC's loopback connects stall at times
        say(f"warning: could not make the accounts admins ({e}); `server up` again does")
    if not (pids.get("mm") and pid_alive(pids["mm"])):
        menv = dict(env, MM_LISTEN=f"0.0.0.0:{cfg['mm_port']}",
                    MM_STATUS_LISTEN=f"127.0.0.1:{cfg['mm_status_port']}")
        say(f"starting mm ({server_bin('mm').relative_to(ROOT)})")
        mm_log = LOGS / "mm.log"
        start_size = mm_log.stat().st_size if mm_log.exists() else 0
        pid = spawn_service("mm", menv)
        deadline = time.monotonic() + 30
        while "mm listening" not in mm_log.read_bytes()[start_size:].decode(errors="replace"):
            if not pid_alive(pid) or time.monotonic() > deadline:
                die(f"mm did not start; see {mm_log}")
            time.sleep(0.2)
    games_up(cfg)
    site_up(cfg)
    write_test_accounts(cfg)
    server_status(args)


def server_down(_args: argparse.Namespace | None = None) -> None:
    python_down("games", "the games store")
    python_down("site", "the website")
    pids = load_pids()
    for name in ("mm", "accounts"):
        pid = pids.pop(name, None)
        if pid and pid_alive(pid):
            say(f"stopping {name} ({pid})")
            kill_tree(pid)
            deadline = time.monotonic() + 5
            while pid_alive(pid) and time.monotonic() < deadline:
                time.sleep(0.2)
            if pid_alive(pid):
                die(f"could not stop {name} (pid {pid}): it was started from an administrator "
                    "window (an elevated board or shell) and this one isn't. Stop it from an "
                    f"administrator PowerShell (Stop-Process -Id {pid} -Force), or run this "
                    "from the same kind of window that started it.")
    if STAGE.exists():
        PIDS.write_text(json.dumps(pids))
    fake = fake_platforms_pid()
    if fake:
        say(f"stopping the stand-in for start.gg and parry.gg ({fake})")
        kill_tree(fake)
        FAKE_PLATFORMS_PID.unlink(missing_ok=True)
    if (STAGE / "pgdata").exists() and pg_running():
        pg_ctl("-m", "fast", "-w", "stop", check=False)


def server_status(_args: argparse.Namespace) -> None:
    cfg = load_config()
    pids = load_pids()
    u = urls(cfg)
    pg = (STAGE / "pgdata").exists() and pg_running()
    print(f"  postgres  {'running' if pg else 'stopped'}  127.0.0.1:{cfg['pg_port']}  ({STAGE / 'pgdata'})")
    for name in ("accounts", "mm"):
        pid = pids.get(name)
        state = f"running (pid {pid})" if pid and pid_alive(pid) else "stopped"
        print(f"  {name:<9} {state}")
    print(f"  accounts  {u['accounts']}   healthz: {'ok' if accounts_healthy(cfg) else '-'}")
    print(f"  mm        udp {u['mm_host']}:{u['mm_port']}")
    print(f"  website   {u['site']}   {'ok' if site_healthy(cfg) else 'stopped'}")
    store = games_store(cfg)
    if store:
        print(f"  games     {u['games']}   {'ok' if games_healthy(cfg) else 'stopped'}  ({store})")
    else:
        print("  games     no store (docs/staging.md, Built-in games)")
    print(f"  binaries  {server_bin('accounts').parent}")


def server_mail(args: argparse.Namespace) -> None:
    f = STAGE / "mail.jsonl"
    if not f.exists():
        say("no mail yet")
        return
    lines = f.read_text(encoding="utf-8", errors="replace").splitlines()[-args.n:]
    for line in lines:
        try:
            m = json.loads(line)
        except json.JSONDecodeError:
            continue
        text = json.dumps(m)
        links = sorted(set(re.findall(r"https?://[^\s\"'<>\\]+", text)))
        print(f"- to {m.get('to')}: {m.get('subject')}")
        for link in links:
            print(f"    {link}")


def admin(*args: str) -> None:
    cfg = load_config()
    run([str(server_bin("admin")), *args], cwd=STAGE, env=server_env(cfg))


def server_seed_fake(args: argparse.Namespace) -> None:
    """tools/staging/seed_fake.py: fake players, their history and live state (docs/staging.md)."""
    cfg = load_config()
    if not accounts_healthy(cfg):
        die("the staging server isn't up: run `server up` first")
    run([sys.executable, str(ROOT / "tools" / "staging" / "seed_fake.py"), "--state", str(FAKE_STATE),
         *(["--remove"] if args.remove else []), *(["--include-seed-ranked"] if args.include_seed_ranked else [])])


def server_seed_tournaments(args: argparse.Namespace) -> None:
    """tools/staging/seed_tournaments.py: accounts and tournaments in every state (docs/staging.md)."""
    cfg = load_config()
    if not accounts_healthy(cfg):
        die("the staging server isn't up: run `server up` first")
    psql = [str(PG_BIN / f"psql{EXE}"), "-h", "127.0.0.1", "-p", str(cfg["pg_port"]), "-U", "pp", "-d", "brawl_staging"]
    env = dict(os.environ, PGPASSWORD=cfg["pg_password"], PGCONNECT_TIMEOUT="10",
               STAGING_PSQL=json.dumps(psql), STAGING_ACCOUNTS=f"http://127.0.0.1:{cfg['accounts_port']}",
               STAGING_ACCOUNTS_FILE=str(TEST_ACCOUNTS))
    run([sys.executable, str(ROOT / "tools" / "staging" / "seed_tournaments.py"),
         *(["--remove"] if args.remove else []), *(["--me", args.me] if args.me else [])], env=env)
    write_test_accounts(cfg)


def server_seed_connections(args: argparse.Namespace) -> None:
    """tools/staging/seed_connections.py: accounts and tournaments played from the stand-in start.gg
    and parry.gg, with people in every link state (docs/staging.md "Connections")."""
    cfg = load_config()
    if not accounts_healthy(cfg):
        die("the staging server isn't up: run `server up` first")
    psql = [str(PG_BIN / f"psql{EXE}"), "-h", "127.0.0.1", "-p", str(cfg["pg_port"]), "-U", "pp", "-d", "brawl_staging"]
    env = dict(os.environ, PGPASSWORD=cfg["pg_password"], PGCONNECT_TIMEOUT="10",
               STAGING_PSQL=json.dumps(psql), STAGING_ACCOUNTS=f"http://127.0.0.1:{cfg['accounts_port']}",
               STAGING_ACCOUNTS_FILE=str(TEST_ACCOUNTS),
               STAGING_FAKE_PLATFORMS=str(FAKE_PLATFORMS))
    run([sys.executable, str(ROOT / "tools" / "staging" / "seed_connections.py"),
         *(["--remove"] if args.remove else []), *(["--me", args.me] if args.me else [])], env=env)
    write_test_accounts(cfg)


def server_platforms(args: argparse.Namespace) -> None:
    """Which start.gg and parry.gg the stage's server talks to: the stand-in (`fake`, the default)
    or the real ones' test tournaments (`real`). Takes effect at the next `server restart`."""
    cfg = load_config()
    if args.which is None:
        print("real" if real_platforms(cfg) else "fake")
        return
    if args.which == "real":
        for name in ("startgg-token.txt", "parry-key.txt"):
            if not (ROOT / "run" / "secrets" / name).exists():
                die(f"run/secrets/{name} is missing")
    cfg["platforms"] = args.which
    CONFIG.write_text(json.dumps(cfg, indent=2) + "\n")
    say(f"platforms: {args.which} (run `server restart` for the server to use them)")


def server_seed_linked(args: argparse.Namespace) -> None:
    """tools/staging/seed_linked.py: tournaments linked to the real start.gg and parry.gg test
    tournaments, everyone there matched to an account here (docs/staging.md "Linked brackets on
    the real test tournaments")."""
    cfg = load_config()
    if not real_platforms(cfg) and not args.remove:
        die("the stage is on the stand-in platforms: `server platforms real`, then `server restart`")
    if not accounts_healthy(cfg):
        die("the staging server isn't up: run `server up` first")
    psql = [str(PG_BIN / f"psql{EXE}"), "-h", "127.0.0.1", "-p", str(cfg["pg_port"]), "-U", "pp", "-d", "brawl_staging"]
    env = dict(os.environ, PGPASSWORD=cfg["pg_password"], PGCONNECT_TIMEOUT="10",
               STAGING_PSQL=json.dumps(psql), STAGING_ACCOUNTS=f"http://127.0.0.1:{cfg['accounts_port']}",
               STAGING_ACCOUNTS_FILE=str(TEST_ACCOUNTS))
    run([sys.executable, str(ROOT / "tools" / "staging" / "seed_linked.py"),
         *(["--remove"] if args.remove else []), *(["--reset"] if args.reset else []),
         *(["--me", args.me] if args.me else [])], env=env)
    write_test_accounts(cfg)


def server_reset_db(args: argparse.Namespace) -> None:
    if not args.yes:
        die("this deletes the staging database (accounts, ratings, history); pass --yes")
    server_down()
    shutil.rmtree(STAGE / "pgdata", ignore_errors=True)
    (STAGE / "mail.jsonl").unlink(missing_ok=True)
    say("staging database deleted; `server up` creates an empty one")


# --------------------------------------------------------------------------- clients (shared)


def client_env(cfg: dict, profile: Path) -> dict[str, str]:
    u = urls(cfg)
    dolphin_args = [
        "-C", f"Dolphin.Online.MatchmakingHost={u['mm_host']}",
        "-C", f"Dolphin.Online.MatchmakingPort={u['mm_port']}",
        "-C", f"Dolphin.Online.AccountsUrl={u['accounts']}",
        "-C", "Dolphin.Online.UseDevServer=False",
    ]
    return {
        "PPO_TEST_MODE": "1",
        "PPO_USER_DATA_DIR": str(profile),
        "PPO_ACCOUNTS_URL": u["accounts"],
        "PPO_WEBSITE_URL": u["site"],
        "PPO_MM_HOST": u["mm_host"],
        "PPO_UPDATES_URL": u["updates"],
        "PPO_DOLPHIN_EXTRA_ARGS": json.dumps(dolphin_args),
        # Every account of the stage (write_test_accounts): the launcher's sidebar (test mode) opens
        # another launcher as any of them with one click, each in a profile of its own beside this
        # one (acct-<name>; launcher src-tauri/app/src/test_accounts.rs). No file, no button.
        "PPO_TEST_ACCOUNTS": str(TEST_ACCOUNTS),
        # Other Games' built-in games come from the stage's store (the site has none in staging).
        **({"PPO_GAMES_CATALOG": u["games"]} if u["games"] else {}),
    }


# Each client starts logged in to a staging account of its own (`run --account`, docs/staging.md
# "Accounts"): Windows profiles a and b are Red and Blue, the Mac's a and b Yellow and Green, so
# the board's runs (each on the next free profile) and its 2v2 are four different players. The
# accounts are made in the staging database the first time one is used (email verified, rules
# accepted, a connect code), password ACCOUNT_PASSWORD.
STAGING_ACCOUNTS = ["Red", "Blue", "Yellow", "Green", "Orange", "Cyan", "Pink", "Purple",
                    "Lime", "Teal", "Gold", "Silver", "Brown", "White", "Black", "Gray"]
ACCOUNT_PASSWORD = "staging-pass"


def profile_account(side: str, profile: str) -> str | None:
    """The staging account a profile logs in to: a and b of each machine first (Windows 1-2, the
    Mac 3-4), then c to h alternating (Windows c 5, Mac c 6, ...). None for other profile names."""
    if len(profile) != 1 or not "a" <= profile <= "h":
        return None
    i, mac = ord(profile) - ord("a"), side == "mac"
    n = i + (2 if mac else 0) if i < 2 else 4 + 2 * (i - 2) + mac
    return STAGING_ACCOUNTS[n]


def account_email(name: str) -> str:
    return f"staging-{name.lower()}@staging.test"


def psql(cfg: dict, sql: str) -> str:
    """One statement's rows against the staging database (-A -t: `|`-separated, no header). A
    connection that times out is tried once more (this PC's loopback connects stall at times)."""
    for _ in range(2):
        out = subprocess.run([str(PG_BIN / f"psql{EXE}"), "-h", "127.0.0.1", "-p", str(cfg["pg_port"]), "-U", "pp",
                              "-d", "brawl_staging", "-v", "ON_ERROR_STOP=1", "-q", "-A", "-t", "-w", "-c", sql],
                             env=dict(os.environ, PGPASSWORD=cfg["pg_password"], PGCONNECT_TIMEOUT="10"),
                             capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60)
        if out.returncode == 0 or "timeout expired" not in out.stderr:
            break
    if out.returncode != 0:
        raise RuntimeError(f"psql: {out.stderr.strip()}")
    return out.stdout.strip()


def sql_str(s: str) -> str:
    return "'" + s.replace("'", "''") + "'"


def accounts_api(cfg: dict, path: str, body: dict) -> tuple[int, dict]:
    """A POST to the staging accounts server, tried twice: this PC's loopback connects stall at
    times (a new one can hang for seconds)."""
    req = lambda: urllib.request.Request(f"http://127.0.0.1:{cfg['accounts_port']}{path}",  # noqa: E731
                                         data=json.dumps(body).encode(), method="POST",
                                         headers={"Content-Type": "application/json"})
    for attempt in range(2):
        try:
            with urllib.request.urlopen(req(), timeout=20) as r:
                return r.status, json.loads(r.read() or b"null") or {}
        except urllib.error.HTTPError as e:
            try:
                return e.code, json.loads(e.read() or b"null") or {}
            except ValueError:
                return e.code, {}
        except OSError:
            if attempt:
                raise
    raise AssertionError


def set_account_password(cfg: dict, uid: str) -> None:
    """ACCOUNT_PASSWORD on the account, hashed by the server itself: a password reset with a token
    made here (sign-ups are limited per network, and the hash format is the server's business)."""
    token = secrets.token_hex(16)
    psql(cfg, f"INSERT INTO email_tokens (token_hash, uid, purpose, expires_at) VALUES "
              f"(sha256({sql_str(token)}::bytea), {sql_str(uid)}, 'reset_password', now() + interval '10 minutes');")
    status, body = accounts_api(cfg, "/v1/auth/password-reset/confirm", {"token": token, "newPassword": ACCOUNT_PASSWORD})
    if status >= 300:
        raise RuntimeError(f"setting the password: {status} {body}")


def ensure_account(cfg: dict, name: str) -> None:
    """The staging account `name`, made if it isn't there yet (its password: set_account_password)."""
    email = account_email(name)
    if psql(cfg, f"SELECT uid FROM users WHERE email = {sql_str(email)};"):
        return
    taken = set(psql(cfg, "SELECT connect_code FROM users WHERE connect_code IS NOT NULL;").split())
    prefix = name[:4].upper()
    code = next(f"{prefix}#{n}" for n in range(1, 10000) if f"{prefix}#{n}" not in taken)
    uid = str(uuid.uuid4())
    psql(cfg, "INSERT INTO users (uid, email, email_verified_at, pw_hash, display_name, connect_code, rules_version) "
              f"VALUES ({sql_str(uid)}, {sql_str(email)}, now(), '!', {sql_str(name)}, {sql_str(code)}, 1);")
    say(f"made the staging account {name} ({email}, {code}, password {ACCOUNT_PASSWORD})")


def account_login(cfg: dict, name: str) -> dict | None:
    """A new session on the staging account `name` (made first if needed): {uid, email,
    displayName, token}, or None (said why) when the server can't give one: the client then
    starts with whatever login its profile had."""
    email = account_email(name)
    login = {"email": email, "password": ACCOUNT_PASSWORD}
    try:
        # The login alone once the account is there: one connection, as this PC's own connects stall at times.
        status, body = accounts_api(cfg, "/v1/auth/login", login)
        if status == 401:  # not made yet, or made by a run that stopped before its password was set
            ensure_account(cfg, name)
            set_account_password(cfg, psql(cfg, f"SELECT uid FROM users WHERE email = {sql_str(email)};"))
            status, body = accounts_api(cfg, "/v1/auth/login", login)
        if status != 200 or not body.get("sessionToken"):
            raise RuntimeError(f"login: {status} {body}")
    except (RuntimeError, OSError, subprocess.TimeoutExpired) as e:
        say(f"warning: could not log the client in to {name} ({e}); it starts with the profile's own login")
        return None
    user = body["user"]
    return {"uid": user["uid"], "email": user["email"], "displayName": user["displayName"],
            "token": body["sessionToken"]}


# Puts a login in a launcher profile (argv: the profile folder, base64 JSON from account_login):
# Settings' accounts (multi_account.service.ts) list only that account, active, and sessions.json
# (accounts/src/session_store.rs) holds its token as `plain:` (the launcher reads those as well as its
# own keychain-encrypted ones). The rest of Settings is kept. Run by Python on either machine.
LOGIN_SCRIPT = r"""
import base64, datetime, json, os, sys
p, a = sys.argv[1], json.loads(base64.b64decode(sys.argv[2]))
os.makedirs(p, exist_ok=True)
f = os.path.join(p, "Settings")
d = json.load(open(f, encoding="utf-8")) if os.path.exists(f) and os.path.getsize(f) else {}
now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.000Z")
d["accounts"] = {"activeId": a["uid"], "list": [{"id": a["uid"], "email": a["email"], "displayName": a["displayName"],
                                                 "displayPicture": "", "lastActive": now}]}
json.dump(d, open(f, "w", encoding="utf-8"), indent=2)
json.dump({"version": 1, "sessions": {a["uid"]: "plain:" + a["token"]}},
          open(os.path.join(p, "sessions.json"), "w", encoding="utf-8"), indent=2)
"""


def write_test_accounts(cfg: dict) -> None:
    """TEST_ACCOUNTS: every account of the staging database, for the launcher's "Switch account" button
    (sidebar, test mode; docs/staging.md "Being someone else"). `server up`, each `run` and the seeders
    write it. The seeders' notes are kept. Each account has a session of its own here, the same one
    every time, so that an account whose password nobody knows is one click too."""
    try:
        old = json.loads(TEST_ACCOUNTS.read_text(encoding="utf-8")) if TEST_ACCOUNTS.exists() else {}
        notes = {a["email"]: a["note"] for a in old.get("accounts", []) if a.get("note")}
        # Sarah's and the clients' own first, then the seeded ones, the made-up players last.
        rows = json.loads(psql(cfg, f"""
WITH u AS (
    SELECT uid, email, display_name, connect_code, created_at,
           encode(sha256(convert_to({sql_str('switch-account:' + cfg['pg_password'] + ':')} || uid, 'UTF8')), 'hex') AS token,
           CASE WHEN {FAKE_ACCOUNTS} THEN 2 WHEN email ~ '^[tcl]-.*@staging[.]test$' THEN 1 ELSE 0 END AS part
      FROM users WHERE email NOT LIKE '%-template@staging.test'
), s AS (
    INSERT INTO sessions (token_hash, uid, expires_at, user_agent)
    SELECT sha256(convert_to(token, 'UTF8')), uid, now() + interval '30 days', 'staging switch account' FROM u
    ON CONFLICT (token_hash) DO UPDATE SET expires_at = excluded.expires_at
)
SELECT coalesce(json_agg(json_build_object('uid', uid, 'email', email, 'name', display_name,
                                           'code', coalesce(connect_code, ''), 'token', token)
                         ORDER BY part, created_at DESC, email), '[]') FROM u;"""))
    except (RuntimeError, OSError, ValueError, subprocess.TimeoutExpired) as e:
        say(f"warning: the launcher's Switch account list is as it was ({e})")
        return
    accounts = [dict(a, note=notes.get(a["email"], "")) for a in rows]
    tmp = TEST_ACCOUNTS.with_suffix(".tmp")
    tmp.write_text(json.dumps({**old, "password": ACCOUNT_PASSWORD, "accounts": accounts}, indent=2) + "\n", encoding="utf-8")
    os.replace(tmp, TEST_ACCOUNTS)


def login_payload(login: dict) -> str:
    return base64.b64encode(json.dumps(login).encode()).decode()


def run_account(args: argparse.Namespace, side: str) -> str | None:
    """The account `run` logs the profile in to: --account (a name, or `none`), else the profile's
    own (profile_account), except with --fresh, whose first start signs up or logs in by hand."""
    if args.account:
        if args.account.lower() == "none":
            return None
        name = next((n for n in STAGING_ACCOUNTS if n.lower() == args.account.lower()), None)
        if not name:
            die(f"--account: one of {', '.join(STAGING_ACCOUNTS)}, or none")
        return name
    return None if args.fresh else profile_account(side, args.profile)


# Port 1 of a client (`run --controls`). Written into its netplay Dolphin's own Dolphin.ini, not
# given as -C: this Dolphin defaults every port to the adapter and opens the adapter while any
# config layer names it, so a keyboard client given only -C would still take the adapter from the
# other one. EmissaryRecomp's keyboard switch is in its Config.toml.
SI_GC_CONTROLLER = 6  # a standard controller: GCPadNew.ini's [GCPad1], the keyboard as Dolphin sets it up
SI_ADAPTER = 12
CONTROLS = {"pad": SI_ADAPTER, "keyboard": SI_GC_CONTROLLER}
DOLPHIN_INI = Path("netplay") / "User" / "Config" / "Dolphin.ini"
EMISSARY_CONFIG = Path("netplay") / "emissary-recomp" / "UserData" / "Config.toml"  # the launcher's EMISSARY_FOLDER


def with_si_devices(ini: str, si: int) -> str:
    """Dolphin.ini with [Core] SIDevice0 = si and SIDevice1-3 = 0 (Dolphin plays the first port set up)."""
    rest = re.sub(r"^SIDevice\d\s*=.*(\r?\n|$)", "", ini, flags=re.M)
    ports = "".join(f"SIDevice{i} = {v}\n" for i, v in enumerate([si, 0, 0, 0]))
    if re.search(r"^\[Core\]\r?\n", rest, flags=re.M):
        return re.sub(r"^\[Core\]\r?\n", lambda m: m.group(0) + ports, rest, count=1, flags=re.M)
    return f"[Core]\n{ports}{rest}"


def set_toml_value(text: str, section: str, key: str, value: str) -> str:
    """`key = value` in `[section]` of a TOML text (either added), every other line as it was (the
    launcher's setTomlValue)."""
    lines = text.splitlines()
    start = next((i for i, line in enumerate(lines) if line.strip() == f"[{section}]"), -1)
    entry = f"{key} = {value}"
    if start < 0:
        while lines and not lines[-1].strip():
            lines.pop()
        return "\n".join([*lines, *([""] if lines else []), f"[{section}]", entry]) + "\n"
    end = next((i for i in range(start + 1, len(lines)) if lines[i].lstrip().startswith("[")), len(lines))
    for i in range(start + 1, end):
        if re.match(rf"^\s*{re.escape(key)}\s*=", lines[i]):
            lines[i] = entry
            return "\n".join(lines) + "\n"
    at = end
    while at > start + 1 and not lines[at - 1].strip():
        at -= 1
    lines.insert(at, entry)
    return "\n".join(lines) + "\n"


def set_win_controls(profile: Path, controls: str) -> None:
    """Port 1 of a Windows profile: its netplay Dolphin's and its EmissaryRecomp's (written before
    the first start too: the launcher's installs keep both files)."""
    ini = profile / DOLPHIN_INI
    ini.parent.mkdir(parents=True, exist_ok=True)
    text = ini.read_text(encoding="utf-8", errors="replace") if ini.exists() else ""
    ini.write_text(with_si_devices(text, CONTROLS[controls]), encoding="utf-8", newline="\n")
    toml = profile / EMISSARY_CONFIG
    toml.parent.mkdir(parents=True, exist_ok=True)
    text = toml.read_text(encoding="utf-8", errors="replace") if toml.exists() else ""
    toml.write_text(set_toml_value(text, "gc_keyboard", "enabled", "true" if controls == "keyboard" else "false"),
                    encoding="utf-8", newline="\n")
    say(f"port 1: {'the GameCube adapter (EmissaryRecomp: a controller)' if controls == 'pad' else 'the keyboard'}")


def with_play_with(settings: str, engine: str) -> str:
    """A launcher Settings file's text with Settings > Add-ons' choice (playProjectPlusWith) = engine."""
    data = json.loads(settings) if settings.strip() else {}
    data.setdefault("settings", {})["playProjectPlusWith"] = engine
    return json.dumps(data, indent=2)


def set_play_with(profile: Path, engine: str) -> None:
    """The launcher's Settings > Add-ons choice (playProjectPlusWith) in the profile's Settings file."""
    f = profile / "Settings"
    f.write_text(with_play_with(f.read_text(encoding="utf-8") if f.exists() else "", engine), encoding="utf-8")


def with_disc(settings: str, iso: str) -> str | None:
    """A launcher Settings file's text with its Brawl disc (settings.isoPath, and every mod build
    that read the same image) moved to iso; None when it already reads iso or has no disc yet (a
    fresh profile picks its own in the first run)."""
    data = json.loads(settings) if settings.strip() else {}
    old = data.get("settings", {}).get("isoPath")
    if not old or os.path.normcase(os.path.normpath(old)) == os.path.normcase(os.path.normpath(iso)):
        return None
    data["settings"]["isoPath"] = iso
    for build in data.get("modBuilds") or []:
        if isinstance(build, dict) and build.get("discPath") == old:
            build["discPath"] = iso
    return json.dumps(data, indent=2)


def set_disc_win(profile: Path, cfg: dict) -> None:
    """Points a Windows profile at config.json's brawl_iso, as if picked in Settings (the stage's
    Dolphin and EmissaryRecomp then read that image)."""
    iso = cfg.get("brawl_iso")
    f = profile / "Settings"
    if not iso or not f.exists():
        return
    if not Path(iso).is_file():
        say(f"warning: config.json brawl_iso {iso} does not exist; the profile keeps its own disc")
        return
    text = with_disc(f.read_text(encoding="utf-8"), str(Path(iso)))
    if text is not None:
        f.write_text(text, encoding="utf-8")
        say(f"the Brawl disc is now {Path(iso)} (config.json brawl_iso)")


def emissary_release() -> str | None:
    """The tag `emissary build` last kept for this stage."""
    if not EMISSARY_RELEASES.exists():
        return None
    tags = sorted(d.name for d in EMISSARY_RELEASES.glob("v*") if (d / "manifest.json").exists())
    return tags[-1] if tags else None


def win_client_env(cfg: dict, profile: Path) -> dict[str, str]:
    """client_env for a Windows client, with the kept P+ zip: a launcher opened from the account
    list links it into its new profile, as seed_pplus_win does for `win run`'s."""
    env = client_env(cfg, profile)
    env["PPO_TEST_PROFILES"] = str(profile.parent)
    kept = kept_pplus_zip()
    if kept:
        env["PPO_TEST_PPLUS_ZIP"] = str(kept)
    return env


def kept_pplus_zip() -> Path | None:
    rs = SRC / PPLUS_RELEASE_RS
    rel = pinned_pplus(rs.read_text(encoding="utf-8")) if rs.exists() else None
    kept = PPLUS_CACHE / f"pplus-{rel['version']}.zip" if rel else None
    return kept if kept and kept.exists() else None


def staging_env_json(cfg: dict, profile: str) -> str:
    """resources/staging-env.json: the launcher applies it at start-up (ppo-platform's staging_env.rs), so the
    staging app keeps its profile and servers even when started from the Dock, Finder or the .exe."""
    env = client_env(cfg, Path("PROFILE"))
    env["PPO_USER_DATA_DIR"] = profile
    return json.dumps(env, indent=2)


def resolve_ref(ref: str) -> str:
    try:
        return git("rev-parse", "--verify", f"{ref}^{{commit}}")
    except subprocess.CalledProcessError:
        die(f"unknown ref {ref!r}")
        raise


# --------------------------------------------------------------------------- P+ for new profiles
#
# A profile's first start downloads P+'s release zip (1.9 GB) to <profile>/netplay/pplus/downloads,
# installs P+ from it and deletes it. The launcher uses a zip it finds there if it verifies
# (install_project_plus_files), so a profile without P+ gets a hard link to the one zip staging keeps:
# after the first, no profile downloads P+ again, and the install is still the launcher's own.


def pinned_pplus(rs: str) -> dict | None:
    """The pinned release's version, url, size and sha256 from pplus_release.rs's text (None if absent)."""
    m = re.search(r"PPlusRelease\s*\{(.*?)\n\s*\}\)", rs, re.S)
    if not m:
        return None
    rel = {}
    for key in ("version", "url", "size", "sha256"):
        f = re.search(rf'^\s*{key}:\s*"?([^",\n]+?)"?(?:\.to_owned\(\))?,', m.group(1), re.M)
        if not f:
            return None
        rel[key] = f.group(1).strip()
    rel["size"] = int(rel["size"].replace("_", ""))
    return rel


def download_pplus(rel: dict, dest: Path) -> None:
    """Downloads the release zip to `dest` (continuing a .part an earlier try left) and checks its
    size and sha256 as the launcher does."""
    dest.parent.mkdir(parents=True, exist_ok=True)
    part = dest.with_name(dest.name + ".part")
    have = part.stat().st_size if part.exists() else 0
    if have > rel["size"]:
        part.unlink()
        have = 0
    if have < rel["size"]:
        say(f"downloading Project+ {rel['version']} once for every staging profile: {rel['url']}"
            + (f" (from byte {have})" if have else ""))
        headers = {"User-Agent": "brawl-staging"} | ({"Range": f"bytes={have}-"} if have else {})
        with urllib.request.urlopen(urllib.request.Request(rel["url"], headers=headers), timeout=60) as r:
            resumed = have > 0 and r.status == 206
            done = have if resumed else 0
            shown = done
            with open(part, "ab" if resumed else "wb") as f:
                while chunk := r.read(1 << 20):
                    f.write(chunk)
                    done += len(chunk)
                    if done - shown >= rel["size"] // 10:
                        shown = done
                        say(f"  {done * 100 // rel['size']}%")
    h = hashlib.sha256()
    with open(part, "rb") as f:
        while chunk := f.read(8 << 20):
            h.update(chunk)
    size = part.stat().st_size
    if size != rel["size"] or h.hexdigest() != rel["sha256"]:
        part.unlink()
        die(f"the Project+ {rel['version']} download has {size} bytes, sha256 {h.hexdigest()}; "
            f"expected {rel['size']}, {rel['sha256']} (deleted: run again)")
    part.replace(dest)
    say(f"kept {dest} for every staging profile")


def seed_pplus_win(profile: Path) -> None:
    """Gives a Windows profile without P+ (new, or --fresh) the kept release zip (see above)."""
    rs = SRC / PPLUS_RELEASE_RS
    rel = pinned_pplus(rs.read_text(encoding="utf-8")) if rs.exists() else None
    if not rel:
        say(f"warning: no pinned P+ release in {rs}: the launcher downloads P+ itself")
        return
    try:
        if json.loads((profile / "netplay" / "pplus" / "pplus.json").read_text()).get("version") == rel["version"]:
            return
    except (OSError, ValueError, AttributeError):
        pass
    name = f"pplus-{rel['version']}.zip"
    kept = PPLUS_CACHE / name
    if not kept.exists():
        download_pplus(rel, kept)
    dest = profile / "netplay" / "pplus" / "downloads" / name
    if not dest.exists():
        dest.parent.mkdir(parents=True, exist_ok=True)
        try:
            os.link(kept, dest)  # the launcher deletes it after the install; the kept one stays
        except OSError:
            shutil.copy2(kept, dest)
    say(f"profile {profile.name} installs Project+ {rel['version']} from {kept} (no download)")


def mac_seed_pplus(rel: dict, profile: str) -> str:
    """seed_pplus_win's script for a Mac profile (zip kept in brawl-staging/pplus). A failed
    download only warns: the launcher then downloads P+ itself."""
    q = shlex.quote
    name = f"pplus-{rel['version']}.zip"
    marker = f'"version": "{rel["version"]}"'
    return f"""
if ! grep -qsF {q(marker)} "{profile}/netplay/pplus/pplus.json"; then
  Z="{MAC_HOME}/pplus/{name}"; D="{profile}/netplay/pplus/downloads"
  if [ ! -f "$Z" ]; then
    mkdir -p "{MAC_HOME}/pplus"
    echo "[staging] downloading Project+ {rel['version']} once for every staging profile"
    if [ "$(stat -f %z "$Z.part" 2>/dev/null || echo 0)" = {rel['size']} ] || curl -fsSL --retry 3 -C - -o "$Z.part" {q(rel['url'])}; then
      if [ "$(stat -f %z "$Z.part")" = {rel['size']} ] && [ "$(shasum -a 256 "$Z.part" | cut -d' ' -f1)" = {rel['sha256']} ]; then
        mv "$Z.part" "$Z"
      else
        rm -f "$Z.part"; echo "[staging] warning: the Project+ download did not verify (deleted)"
      fi
    else
      echo "[staging] warning: the Project+ download failed"
    fi
  fi
  if [ -f "$Z" ]; then
    mkdir -p "$D"; [ -e "$D/{name}" ] || ln "$Z" "$D/{name}" || cp "$Z" "$D/{name}"
    echo "[staging] profile {profile.rsplit('/', 1)[-1]} installs Project+ {rel['version']} from $Z (no download)"
  fi
fi
"""


# A launcher keeps the games it downloads (Other Games and the mods, dolphin_games/src/games.rs) in `<netplay>/games/<id>`:
# each game's release (installed.json), its launcher, card and save, 1-4 GB each. Every profile of every
# stage uses one folder for them (SHARED_GAMES; the Mac's MAC_SHARED_GAMES), so a game is downloaded and
# set up once, not by each new profile or stage. Two launchers that run at once see the same games; a
# launcher sees a game another installed the next time it lists them (start, or opening Other Games).
# The launcher's own copy of a mod's card with our plugin (`pponline-sd-<id>`) stays the profile's own:
# each stage's build puts its own plugin on it, and a game's Dolphin writes to it.
MAC_SHARED_GAMES = "$HOME/code/brawlonline.net/brawl-staging-shared/games"


def _complete(game: Path) -> bool:
    try:
        return json.loads((game / "installed.json").read_text(encoding="utf-8")).get("complete") is True
    except (OSError, ValueError):
        return False


def share_games_win(profile: Path) -> None:
    """Makes the profile's `netplay/games` a junction to SHARED_GAMES. A profile's own games from
    before go into the shared folder, one copy of each game: a complete one before one that isn't,
    else the shared folder's; the other copy is deleted. Only warns when it can't (a running game
    has its files open): the profile keeps its own folder until the next `win run`."""
    link = profile / "netplay" / "games"
    SHARED_GAMES.mkdir(parents=True, exist_ok=True)
    if link.is_junction():
        if os.path.normcase(os.path.realpath(link)) == os.path.normcase(os.path.realpath(SHARED_GAMES)):
            return
        os.rmdir(link)  # the junction alone (to a shared folder that moved)
    elif link.is_dir():
        try:
            moved = 0
            for own in sorted(link.iterdir()):
                shared = SHARED_GAMES / own.name
                if own.is_dir() and shared.is_dir() and _complete(own) and not _complete(shared):
                    shutil.rmtree(shared)
                if not shared.exists():
                    shutil.move(str(own), str(shared))
                    moved += 1 if own.name != "catalog.json" else 0
                elif own.is_dir():
                    shutil.rmtree(own)
                else:
                    own.unlink()
            link.rmdir()
        except OSError as err:
            say(f"warning: profile {profile.name}'s games could not go into the shared {SHARED_GAMES} ({err}): "
                "it keeps its own until the next `win run` (close its game first)")
            return
        if moved:
            say(f"moved {moved} of profile {profile.name}'s games into {SHARED_GAMES}")
    link.parent.mkdir(parents=True, exist_ok=True)
    subprocess.check_call(["cmd", "/c", "mklink", "/J", str(link), str(SHARED_GAMES)], stdout=subprocess.DEVNULL)


def unshare_games_win(profiles: Path) -> None:
    """Removes the shared-games junctions of a profile, or of every profile under a folder (never
    the shared games), before the profile is deleted."""
    for link in [profiles / "netplay" / "games", *profiles.glob("*/netplay/games")]:
        if link.is_junction():
            os.rmdir(link)


def mac_share_games(profile: str) -> str:
    """share_games_win's script for a Mac profile: `netplay/games` a symlink to MAC_SHARED_GAMES.
    A profile's own games go there first, the same way (a failed move leaves the profile its own)."""
    complete = '"complete": true'
    return f"""
S="{MAC_SHARED_GAMES}"; L="{profile}/netplay/games"
mkdir -p "$S" "{profile}/netplay"
if [ ! -L "$L" ]; then
  ok=1; n=0
  if [ -d "$L" ]; then
    for own in "$L"/* "$L"/.[!.]*; do
      [ -e "$own" ] || continue
      shared="$S/$(basename "$own")"
      if [ -d "$own" ] && [ -d "$shared" ] && grep -qsF '{complete}' "$own/installed.json" \\
          && ! grep -qsF '{complete}' "$shared/installed.json"; then
        rm -rf "$shared"
      fi
      if [ -e "$shared" ]; then rm -rf "$own"
      elif mv "$own" "$shared"; then [ "$(basename "$own")" = catalog.json ] || n=$((n + 1))
      else ok=0
      fi
    done
    if [ $ok = 1 ]; then rmdir "$L"; fi
  fi
  if [ $ok = 1 ]; then
    ln -s "$S" "$L"
    [ $n = 0 ] || echo "[staging] moved $n of profile {profile.rsplit('/', 1)[-1]}'s games into $S"
  else
    echo "[staging] warning: profile {profile.rsplit('/', 1)[-1]}'s games could not all go into $S: it keeps its own"
  fi
fi
"""


# --------------------------------------------------------------------------- Windows client


def junction(link: Path, target: Path) -> None:
    if link.exists() and any(link.iterdir()):
        return
    if link.exists():
        link.rmdir()
    link.parent.mkdir(parents=True, exist_ok=True)
    subprocess.check_call(["cmd", "/c", "mklink", "/J", str(link), str(target)], stdout=subprocess.DEVNULL)


def unlink_junctions(root: Path) -> int:
    """Removes the junctions `prepare_worktree` made (never their targets): at this checkout's
    submodule paths and at the worktree's own, which differ once a submodule is dropped."""
    n = 0
    links = ["toolchains", "launcher/node_modules", "launcher/release/app/node_modules", "launcher/src/node_modules"]
    for rel in [*sorted({*submodule_paths(), *submodule_paths(root)}), *links]:
        p = root / rel
        if p.is_junction():
            os.rmdir(p)  # the junction itself, not its target
            n += 1
    return n


def submodule_paths(cwd: Path = ROOT) -> list[str]:
    out = git("ls-files", "-s", cwd=cwd)
    return [line.split("\t", 1)[1] for line in out.splitlines() if line.startswith("160000 ")]


def prepare_worktree(sha: str) -> None:
    if not (SRC / ".git").exists():
        say(f"creating the staging worktree {SRC.relative_to(ROOT)}")
        run(["git", "worktree", "add", "--detach", str(SRC), sha])
    else:
        dirty = git("status", "--porcelain", "--ignore-submodules=all", "--untracked-files=no", cwd=SRC)
        if dirty:
            die(f"the staging worktree has local changes:\n{dirty}")
        # Out of the way first: a submodule that became plain files (game-code/lib/brawlback-common)
        # would otherwise be checked out through its junction, into this checkout's copy.
        unlink_junctions(SRC)
        run(["git", "checkout", "--detach", "--quiet", sha], cwd=SRC)
    # The submodules (Dolphin's Externals, game-code's headers) and the plugin toolchain: links to
    # this checkout's copies, as the other worktrees have. Run from a worktree that has none of its
    # own (a branch's, whose submodule folders are empty), they are the main checkout's: without
    # them Dolphin's configure fails on every Externals folder.
    main = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir")).parent
    for path in submodule_paths():
        for src in (ROOT / path, main / path):
            if src.exists() and any(src.iterdir()):
                junction(SRC / path, src)
                break
    for root in (ROOT, main):
        if (root / "toolchains").exists():
            junction(SRC / "toolchains", root / "toolchains")
            break


# The rank badge PNGs are not in git (Layerlab's license, tools/rank-badges/fetch_badges.sh): a staging
# build gets this checkout's copies, fetched (or placeholders) first if they are missing.
RANK_BADGE_DIRS = ("launcher/src/renderer/components/rank_badge/images", "website/assets/ranks")


def rank_badges_here(log: Path) -> None:
    run([bash(), "tools/rank-badges/fetch_badges.sh"], cwd=ROOT, log=log)


def copy_rank_badges(dest: Path, log: Path) -> None:
    rank_badges_here(log)
    for d in RANK_BADGE_DIRS:
        shutil.rmtree(dest / d, ignore_errors=True)
        shutil.copytree(ROOT / d, dest / d)


def find_vcvars() -> Path:
    vswhere = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")) / \
        "Microsoft Visual Studio" / "Installer" / "vswhere.exe"
    if vswhere.exists():
        vs = subprocess.check_output([str(vswhere), "-latest", "-products", "*", "-requires",
                                      "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                                      "-property", "installationPath"], text=True).strip()
        if vs:
            return Path(vs) / "VC" / "Auxiliary" / "Build" / "vcvars64.bat"
    die("Visual Studio with the C++ tools was not found")
    raise AssertionError


def build_vcvars(build_dir: Path | None) -> Path:
    """vcvars64.bat of the compiler the build dir was configured with (else the latest)."""
    vcvars = find_vcvars()
    cache = build_dir / "CMakeCache.txt" if build_dir else None
    if cache and cache.exists():
        m = re.search(r"^CMAKE_CXX_COMPILER:\w+=(.+?)/VC/Tools/", cache.read_text(errors="replace"), re.M)
        if m:
            vcvars = Path(m.group(1)) / "VC" / "Auxiliary" / "Build" / "vcvars64.bat"
    return vcvars


def toolchain_stamp(build_dir: Path) -> str | None:
    """Size and mtime of the build dir's compiler and of the Windows SDKs' headers."""
    cache = build_dir / "CMakeCache.txt"
    m = re.search(r"^CMAKE_CXX_COMPILER:\w+=(.+)$", cache.read_text(errors="replace"), re.M) \
        if cache.exists() else None
    if not m:
        return None
    bindir = Path(m.group(1).strip()).parent
    files = [bindir / n for n in ("cl.exe", "c1xx.dll", "c2.dll")]
    kits = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")) / "Windows Kits" / "10"
    for sdk in sorted((kits / "Include").glob("10.*")):
        files += [sdk / "um" / "Windows.h", sdk / "cppwinrt" / "winrt" / "base.h"]
    return "\n".join(f"{f} {f.stat().st_size} {f.stat().st_mtime_ns}" for f in files if f.exists())


def clean_after_toolchain_update(build_dir: Path, log: Path) -> None:
    """Builds Dolphin from scratch when the compiler or the Windows SDK changed under the build dir.

    A Visual Studio update reinstalls cl.exe and the Windows SDK in their same folders (14.44.35207,
    10.0.26100.0), and the new files keep their old build dates, so ninja rebuilds nothing: the old
    precompiled header then fails every object with C1853 ("from a different version of the
    compiler"), and objects from before the update don't link with new ones (LNK2038 'C++/WinRT
    version' 2.0.250303.1 vs 2.0.250303.5, 2026-11-13). Their sizes and dates are stamped in the
    build dir; when they differ (or there is no stamp yet), the build dir is cleaned first."""
    stamp = toolchain_stamp(build_dir)
    if stamp is None:
        return
    stamp_file = build_dir / "staging-toolchain.txt"
    if stamp_file.exists() and stamp_file.read_text() == stamp:
        return
    if (build_dir / ".ninja_log").exists():
        say("the compiler or Windows SDK changed since the last build: building Dolphin from scratch")
        msvc(f'cmake --build "{build_dir}" --target clean', cwd=build_dir, log=log, build_dir=build_dir)
    stamp_file.write_text(stamp)


def dedupe_path() -> None:
    """Lists each of this process's PATH folders once, for every command it starts.

    cmd refuses a line over 8191 characters and can't search a PATH that long, and this PC's
    machine and user PATHs list many folders twice, about 7,700 characters together (4,900 without
    the repeats). Anything that adds to PATH went over (board card 818, "Build
    everything" failed): vcvars64.bat puts its folders in front in one `set` line ("The input line is too
    long." then "The syntax of the command is incorrect.", exit 255, at `cmake --build`), and
    `npm run` puts node_modules/.bin folders in front ("'node' is not recognized", at
    `npm run stage:plugin`)."""
    seen: set[str] = set()
    folders = []
    for p in os.environ.get("PATH", "").split(os.pathsep):
        key = os.path.normcase(os.path.normpath(p.strip())) if p.strip() else ""
        if key and key not in seen:
            seen.add(key)
            folders.append(p)
    os.environ["PATH"] = os.pathsep.join(folders)


def msvc(cmd: str, cwd: Path, log: Path, build_dir: Path | None = None) -> None:
    """Runs `cmd` with the MSVC environment of the compiler the build dir was configured with."""
    run(f'call "{build_vcvars(build_dir)}" >nul && {cmd}', cwd=cwd, log=log, shell=True)


def vc_runtime_dir(build_dir: Path) -> Path:
    """The x64 Visual C++ runtime DLLs (msvcp140.dll, vcruntime140.dll, ...) of the build's compiler."""
    # `set`, not `echo %VCToolsRedistDir%`: cmd expands %...% before vcvars runs.
    out = subprocess.run(f'call "{build_vcvars(build_dir)}" >nul && set VCToolsRedistDir',
                         shell=True, capture_output=True, text=True).stdout
    m = re.search(r"^VCToolsRedistDir=(.+?)\s*$", out, re.M)
    crt = sorted((Path(m.group(1)) / "x64").glob("Microsoft.VC*.CRT")) if m else []
    if not crt:
        die(f"the Visual C++ runtime was not found ({m.group(1) if m else 'no VCToolsRedistDir'})")
    return crt[-1]


def pe_imports(path: Path) -> list[str]:
    """The DLLs a PE file imports at load time (its import directory's names)."""
    data = path.read_bytes()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    sections, optional_size = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    optional = pe + 24
    dirs = optional + (112 if struct.unpack_from("<H", data, optional)[0] == 0x20B else 96)
    rva = struct.unpack_from("<I", data, dirs + 8)[0]
    # (virtual size, virtual address, raw size, raw offset) of each section
    table = [struct.unpack_from("<IIII", data, optional + optional_size + i * 40 + 8) for i in range(sections)]

    def offset(r: int) -> int | None:
        for vsize, va, raw_size, raw in table:
            if va <= r < va + max(vsize, raw_size):
                return r - va + raw
        return None

    names, at = [], offset(rva) if rva else None
    while at is not None and (name_rva := struct.unpack_from("<I", data, at + 12)[0]):
        if (o := offset(name_rva)) is not None:
            names.append(data[o:data.index(0, o)].decode("latin-1"))
        at += 20
    return names


def copy_vc_runtime(out: Path, crt: Path) -> None:
    """build-dolphin-windows.ps1's runtime step: the runtime DLLs the bundle (and they) import."""
    scan = [p for p in out.rglob("*") if p.suffix.lower() in (".exe", ".dll")]
    while scan:
        names = {n for p in scan for n in pe_imports(p)
                 if re.fullmatch(r"(msvcp|vcruntime|concrt|vccorlib)140\w*\.dll", n, re.I)}
        scan = []
        for name in sorted(names):
            if (out / name).exists():
                continue
            src = next((f for f in crt.iterdir() if f.name.lower() == name.lower()), None)
            if not src:
                die(f"{name} is imported but not in {crt}")
            shutil.copy2(src, out / src.name)
            scan.append(out / src.name)


def win_build(args: argparse.Namespace) -> None:
    if not IS_WINDOWS:
        die("`win build` runs on Windows")
    cfg = load_config()
    sha = resolve_ref(args.ref)
    log = LOGS / "win-build.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    log.write_text(f"win build {args.ref} {sha}\n")
    below_normal_priority()
    prepare_worktree(sha)
    copy_rank_badges(SRC, log)
    say(f"building {sha[:10]} ({git('log', '-1', '--format=%s', sha)[:70]})")

    # 1. The staging server, from the same commit. Windows locks a running .exe, so a running
    # staging server is stopped for the build and started again on the new binaries at the end.
    server_was_up = any(pid_alive(pid) for pid in load_pids().values())
    if server_was_up:
        say("stopping the staging server for the build (it restarts on the new binaries)")
        server_down()
    run(["cargo", "build", "--workspace"], cwd=SRC / "server", log=log,
        env=dict(os.environ, CARGO_TARGET_DIR=str(CARGO_TARGET)))

    launcher = SRC / "launcher"
    lock = hashlib.sha256((launcher / "package-lock.json").read_bytes()).hexdigest()
    plugin_env = dict(os.environ)
    if args.reuse_dolphin:
        # 2-3. Another stage's Dolphin and game plugin, for a branch that changes neither: nothing
        # of Dolphin is compiled (a full build is half an hour of every core).
        theirs = FIRST_STAGE / "src"
        dsrc = theirs / "dolphin"
        build = dsrc / "build" / "release" / "x64"
        plugin = theirs / "game-code" / "PPOnline" / "PPOnline.rel"
        if STAGE == FIRST_STAGE or not (build / "Binaries" / "Dolphin.exe").exists() or not plugin.exists():
            die("--reuse-dolphin needs the first staging's build (run/staging/src): `win build` there first")
        built = json.loads((FIRST_STAGE / "win" / "build.json").read_text())["sha"]
        for tree in ("dolphin", "game-code"):
            if git("rev-parse", f"{built}:{tree}") != git("rev-parse", f"{sha}:{tree}"):
                say(f"note: {tree}/ differs between {built[:10]} (the Dolphin reused) and {sha[:10]}")
        plugin_env["PPO_PLUGIN_PATH"] = str(plugin)
        # Its node_modules too, when the lock file is the same: linked, not installed again.
        their_lock = theirs / "launcher" / "node_modules" / ".staging-lock"
        if their_lock.exists() and their_lock.read_text() == lock:
            for rel in ("node_modules", "release/app/node_modules"):
                if not (launcher / rel).exists() and (theirs / "launcher" / rel).exists():
                    junction(launcher / rel, theirs / "launcher" / rel)
            # (npm's postinstall makes this one: the app's own modules, seen from src/.)
            if not (launcher / "src" / "node_modules").exists() and (theirs / "launcher" / "release" / "app" / "node_modules").exists():
                junction(launcher / "src" / "node_modules", theirs / "launcher" / "release" / "app" / "node_modules")
    else:
        # 2. Dolphin: the release preset in the worktree's own build dir (as CI configures it).
        dsrc = SRC / "dolphin"
        build = dsrc / "build" / "release" / "x64"
        if not (build / "build.ninja").exists():
            msvc("cmake --preset ninja-release-x64 -DENABLE_AUTOUPDATE=OFF -DENABLE_ANALYTICS=OFF "
                 "-DUSE_DISCORD_PRESENCE=OFF -DENABLE_TESTS=OFF -DENABLE_NOGUI=OFF "
                 '"-DDISTRIBUTOR=brawlonline.net"', cwd=dsrc, log=log)
        clean_after_toolchain_update(build, log)
        msvc(f'cmake --build "{build}" --target project-plus-dolphin dolphin-tool', cwd=dsrc, log=log,
             build_dir=build)

        # 3. The game plugin.
        run([bash(), "./build.sh"], cwd=SRC / "game-code", log=log)

    # 4. The launcher, packaged like a release (the install folder, no installer): the page, its
    # bridge and the program, built by launcher/src-tauri/packaging/win/package.mjs. Version 0.1.0,
    # the tree's own (the bundled Dolphin is 0.1.0-staging.<commit>, the same release).
    marker = launcher / "node_modules" / ".staging-lock"
    if not marker.exists() or marker.read_text() != lock:
        run("npm ci --no-audit --no-fund", cwd=launcher, log=log, shell=True)
        marker.write_text(lock)
    run("npm run stage:plugin", cwd=launcher, log=log, shell=True, env=plugin_env)
    stage_windows_dolphin(build / "Binaries", launcher / "release" / "dolphin", dsrc, sha, log,
                          vc_runtime_dir(build))
    shutil.rmtree(launcher / "release" / "build", ignore_errors=True)
    run("node src-tauri/packaging/win/package.mjs --build --folder --version 0.1.0", cwd=launcher, log=log,
        shell=True, env=dict(os.environ, CARGO_TARGET_DIR=str(CARGO_TARGET)))
    unpacked = launcher / "release" / "build" / "tauri" / "win-unpacked"
    if not (unpacked / "Brawl Online.exe").exists():
        die(f"packaging made no {unpacked / 'Brawl Online.exe'}")
    win_stop(None)
    app = WIN / "app"
    shutil.rmtree(app, ignore_errors=True)
    shutil.copytree(unpacked, app)
    win_env = win_client_env(cfg, win_profile("a"))
    (app / "resources" / "staging-env.json").write_text(json.dumps(win_env, indent=2))
    (WIN / "build.json").write_text(json.dumps({"sha": sha, "ref": args.ref, "built": time.ctime()}) + "\n")
    say(f"Windows client ready: {app / 'Brawl Online.exe'} ({sha[:10]})")
    if server_was_up:
        server_up(args)
    else:
        say("the staging server runs this commit's binaries from the next `server up`")


def stage_windows_dolphin(binaries: Path, out: Path, dsrc: Path, sha: str, log: Path,
                          crt: Path) -> None:
    """build-dolphin-windows.ps1's staging part: what Dolphin needs at run time, then the manifest."""
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    skip_names = {"Tests", "Updater.exe", "DolphinNoGUI.exe", "portable.txt"}
    for p in binaries.iterdir():
        if p.name in skip_names or p.suffix in (".pdb", ".ilk", ".exp", ".lib"):
            continue
        (shutil.copytree if p.is_dir() else shutil.copy2)(p, out / p.name)
    copy_vc_runtime(out, crt)
    if not (out / "COPYING").exists():
        shutil.copy2(dsrc / "COPYING", out / "COPYING")
    if not (out / "Licenses").exists():
        shutil.copytree(dsrc / "LICENSES", out / "Licenses")
    # A version per commit, so a new staging build replaces the Dolphin a profile installed.
    run([bash(), str(SRC / ".github" / "scripts" / "dolphin-manifest.sh"), out.as_posix(),
         f"0.1.0-staging.{sha[:10]}", "Dolphin.exe"], log=log)


def win_profile(name: str) -> Path:
    return WIN / "profiles" / name

# --------------------------------------------------------------------------- Brawlback crossplay
#
# docs/design/brawlback-crossplay.md, docs/staging.md "Brawlback". `brawlback up` starts a stand-in
# for Brawlback's matchmaking server on this PC (fake_brawlback.mjs); `win run --brawlback` points
# a staging launcher at it, signed in as the stand-in's test player; `brawlback peer` is a player
# on Brawlback's own client for that launcher to be matched with (brawlback_peer.mjs). The
# stand-in's port is config.json `brawlback_port` (18590 when unset).

BRAWLBACK = STAGE / "brawlback"
# Brawlback's release (its Windows zip, and the same unpacked for the peer) is kept once for every stage.
BRAWLBACK_CACHE = FIRST_STAGE / "brawlback"
BRAWLBACK_ZIP_URL = "https://github.com/Brawlback-Team/brawlback-client/releases/latest/download/Brawlback-Windows.zip"


def brawlback_port(cfg: dict) -> int:
    return int(cfg.get("brawlback_port", 18590))


def brawlback_pid() -> int | None:
    try:
        pid = int((BRAWLBACK / "pid").read_text())
    except (OSError, ValueError):
        return None
    return pid if pid_alive(pid) else None


def brawlback_release() -> tuple[Path, Path]:
    """Brawlback's Windows release, downloaded once: the zip (what a launcher installs from) and
    the folder "Brawlback Client" unpacked from it (what the peer plays with)."""
    kept = BRAWLBACK_CACHE / "Brawlback-Windows.zip"
    client = BRAWLBACK_CACHE / "Brawlback Client"
    if not kept.exists():
        BRAWLBACK_CACHE.mkdir(parents=True, exist_ok=True)
        say(f"downloading Brawlback's release to {kept} (~600 MB, once)")
        part = kept.with_suffix(".part")
        with urllib.request.urlopen(BRAWLBACK_ZIP_URL) as r, open(part, "wb") as f:
            shutil.copyfileobj(r, f, 4 * 1024 * 1024)
        part.replace(kept)
    if not (client / "Dolphin" / "Dolphin.exe").exists():
        say(f"unpacking {kept}")
        with zipfile.ZipFile(kept) as z:
            z.extractall(BRAWLBACK_CACHE, [n for n in z.namelist() if not n.endswith(".pdb")])
    return kept, client


def brawlback_up(_args: argparse.Namespace) -> None:
    cfg = load_config()
    if brawlback_pid():
        say(f"the Brawlback stand-in already runs (pid {brawlback_pid()})")
        return
    BRAWLBACK.mkdir(parents=True, exist_ok=True)
    LOGS.mkdir(parents=True, exist_ok=True)
    out = open(LOGS / "brawlback.log", "ab")  # noqa: SIM115 - inherited by the detached process
    flags = 0x00000008 | 0x00000200 | 0x08000000 if IS_WINDOWS else 0  # detached, own group, no window
    proc = subprocess.Popen(["node", str(ROOT / "tools" / "staging" / "fake_brawlback.mjs"),
                             "--port", str(brawlback_port(cfg))],
                            cwd=STAGE, stdout=out, stderr=subprocess.STDOUT, creationflags=flags,
                            start_new_session=not IS_WINDOWS)
    (BRAWLBACK / "pid").write_text(str(proc.pid))
    say(f"the Brawlback stand-in listens on 127.0.0.1:{brawlback_port(cfg)} "
        f"(pid {proc.pid}, log {LOGS / 'brawlback.log'})")


def brawlback_down(_args: argparse.Namespace | None = None) -> None:
    pid = brawlback_pid()
    if pid:
        say(f"stopping the Brawlback stand-in ({pid})")
        kill_tree(pid)
    (BRAWLBACK / "pid").unlink(missing_ok=True)


def brawlback_status(_args: argparse.Namespace) -> None:
    cfg = load_config()
    pid = brawlback_pid()
    state = f"running (pid {pid})" if pid else "stopped"
    print(f"  brawlback {state}  ws://127.0.0.1:{brawlback_port(cfg)}")


def stock_pplus_card() -> Path:
    """Project+'s unchanged sd.raw out of the kept release zip (the peer's card), unpacked once."""
    card = BRAWLBACK_CACHE / "sd.raw"
    if card.exists():
        return card
    zips = sorted(PPLUS_CACHE.glob("pplus-*.zip"))
    if not zips:
        die(f"no Project+ release in {PPLUS_CACHE}: start a staging client once (`win run`)")
    BRAWLBACK_CACHE.mkdir(parents=True, exist_ok=True)
    say(f"unpacking Project+'s card from {zips[-1]}")
    part = card.with_suffix(".part")
    with zipfile.ZipFile(zips[-1]) as z, z.open("user/Wii/sd.raw") as src, open(part, "wb") as f:
        shutil.copyfileobj(src, f, 8 * 1024 * 1024)
    part.replace(card)
    return card


def brawlback_peer(args: argparse.Namespace) -> None:
    """A player on Brawlback's own client until stopped (Ctrl+C): searching its Project+ queue, or
    with --room hosting a room that starts when someone joins."""
    cfg = load_config()
    if not brawlback_pid():
        die("the Brawlback stand-in is not running: `brawlback up`")
    iso = args.iso or cfg.get("brawl_iso") or next((str(p) for p in ROOT.glob("*.iso")), None)
    if not iso:
        die("no Brawl disc image: --iso <file> (or config.json brawl_iso)")
    _, client = brawlback_release()
    scratch = BRAWLBACK / f"peer-{args.player}"
    cmd = ["node", str(ROOT / "tools" / "staging" / "brawlback_peer.mjs"),
           "--server", f"ws://127.0.0.1:{brawlback_port(cfg)}", "--player", str(args.player),
           "--client", str(client), "--card", str(stock_pplus_card()), "--iso", iso, "--dir", str(scratch)]
    if args.once:
        cmd.append("--once")
    if args.room:
        cmd += ["--room", args.room]
        if args.password:
            cmd += ["--password", args.password]
    sys.exit(subprocess.call(cmd))


def brawlback_client_env(cfg: dict, profile_name: str, account: str | None = None) -> dict[str, str]:
    """What points a staging launcher at the stand-in: its server, a test player per profile (a is
    1, b is 2, ...) named after the profile's staging account (Red, Blue, ...; else "Player N"),
    Brawlback's release and Project+'s from the kept zips, its Dolphin without sound."""
    kept, _ = brawlback_release()
    env = {
        "PPO_BRAWLBACK_SERVER": f"ws://127.0.0.1:{brawlback_port(cfg)}",
        "PPO_BRAWLBACK_TEST_PLAYER": str(max(1, ord(profile_name[:1].lower() or "a") - ord("a") + 1)),
        "PPO_BRAWLBACK_ZIP": str(kept),
        # No sound: Brawlback's Dolphin takes this from its Dolphin.ini, not from arguments.
        "PPO_BRAWLBACK_DOLPHIN_INI": json.dumps({"DSP": {"Volume": "0", "Backend": "No Audio Output"}}),
    }
    if account:
        env["PPO_BRAWLBACK_TEST_NAME"] = account
    zips = sorted(PPLUS_CACHE.glob("pplus-*.zip"))
    if zips:
        env["PPO_BRAWLBACK_PPLUS_ZIP"] = str(zips[-1])
    return env


def win_processes() -> list[tuple[int, str]]:
    """Processes started from the staging app or a staging profile (launcher, Dolphin)."""
    if not IS_WINDOWS:
        return []
    out = subprocess.run(["powershell", "-NoProfile", "-Command",
                          "Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath } | "
                          "ForEach-Object { \"$($_.ProcessId)`t$($_.ExecutablePath)\" }"],
                         capture_output=True, text=True).stdout
    base = str(WIN).lower()
    procs = []
    for line in out.splitlines():
        pid, _, exe = line.partition("\t")
        if exe.lower().startswith(base) and pid.strip().isdigit():
            procs.append((int(pid), exe))
    return procs


def win_stop(_args: argparse.Namespace | None) -> None:
    for pid, exe in win_processes():
        say(f"stopping {Path(exe).name} ({pid})")
        kill_tree(pid)


def win_run(args: argparse.Namespace) -> None:
    cfg = load_config()
    exe = WIN / "app" / "Brawl Online.exe"
    if not exe.exists():
        die("no Windows staging build yet: `win build`")
    if not args.prod and not accounts_healthy(cfg):
        say("warning: the staging server is not running (`server up`)")
    if args.prod:
        if args.brawlback:
            die("--prod and --brawlback don't go together")
        if args.profile == "a":
            args.profile = "prod"  # never a staging profile: its logins and Dolphin.ini are staging's
    profile = win_profile(args.profile)
    if args.fresh:
        win_reset(args)
    profile.mkdir(parents=True, exist_ok=True)
    seed_pplus_win(profile)
    if not args.prod:  # prod's games and mods are prod's catalog's, not the stage's store
        share_games_win(profile)
    set_disc_win(profile, cfg)
    if args.prod:
        # This stage's build against production (docs/staging.md "Against production"): the
        # launcher's and Dolphin's own defaults are production's. The app's staging-env.json fills
        # every PPO_ variable that is unset, so the staging servers' are set to a blank, which the
        # launcher reads as unset (its default). The update feed stays dead: a staging build must
        # not update itself to the release. Log in by hand with a real account.
        env = dict(os.environ, PPO_TEST_MODE="1", PPO_USER_DATA_DIR=str(profile), PPO_UPDATES_URL=urls(cfg)["updates"])
        for k in ("PPO_ACCOUNTS_URL", "PPO_WEBSITE_URL", "PPO_MM_HOST", "PPO_DOLPHIN_EXTRA_ARGS", "PPO_GAMES_CATALOG",
                  "PPO_TEST_ACCOUNTS"):
            env[k] = " "
        tag = emissary_release()
        if tag:
            env["PPO_EMISSARY_RELEASES"] = str(EMISSARY_RELEASES)
        if args.controls:
            set_win_controls(profile, args.controls)
        if args.engine:
            set_play_with(profile, args.engine)
        flags = 0x00000008 | 0x00000200  # detached, own process group
        subprocess.Popen([str(exe)], cwd=exe.parent, env=env, creationflags=flags,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        built = json.loads((WIN / "build.json").read_text()) if (WIN / "build.json").exists() else {}
        say(f"started the Windows client ({built.get('sha', '?')[:10]}) against PRODUCTION, profile {profile}"
            + (f", EmissaryRecomp {tag}" if tag else ""))
        return
    account = run_account(args, "win")
    login = account_login(cfg, account) if account else None
    if login:
        subprocess.run([sys.executable, "-c", LOGIN_SCRIPT, str(profile), login_payload(login)], check=True)
        say(f"logged in to {account} ({login['email']})")
    write_test_accounts(cfg)  # after the login, which makes the client's account the first time
    env = dict(os.environ, **win_client_env(cfg, profile))
    if args.controls:
        set_win_controls(profile, args.controls)
    tag = emissary_release()
    if tag:
        # The stage's own EmissaryRecomp, as the launcher's feed (its latest release).
        env["PPO_EMISSARY_RELEASES"] = str(EMISSARY_RELEASES)
    if args.engine:
        if args.engine == "emissary" and not tag:
            die("this stage has no EmissaryRecomp build: `emissary build` (after `win build`)")
        set_play_with(profile, args.engine)
        say(f"Play plays Project+ with {'EmissaryRecomp ' + tag if args.engine == 'emissary' else 'Dolphin'}")
    if getattr(args, "brawlback", False):
        if not brawlback_pid():
            say("warning: the Brawlback stand-in is not running (`brawlback up`)")
        env.update(brawlback_client_env(cfg, args.profile, account))
        say(f"Brawlback crossplay goes to the stand-in, as its test player {env['PPO_BRAWLBACK_TEST_PLAYER']}"
            + (f" ({account})" if account else ""))
    flags = 0x00000008 | 0x00000200  # detached, own process group
    subprocess.Popen([str(exe)], cwd=exe.parent, env=env, creationflags=flags,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    built = json.loads((WIN / "build.json").read_text()) if (WIN / "build.json").exists() else {}
    say(f"started the Windows client ({built.get('sha', '?')[:10]}), profile {profile}")


def win_reset(args: argparse.Namespace) -> None:
    profile = win_profile(args.profile)
    if win_processes():
        say("stopping the running staging client first")
        win_stop(None)
        time.sleep(1)
    if profile.exists():
        unshare_games_win(profile)  # the junction alone: the shared games stay
        shutil.rmtree(profile)
        say(f"deleted profile {profile} (the next start is a fresh install; the downloaded games stay shared)")


# --------------------------------------------------------------------------- EmissaryRecomp


# What a release's Windows archive holds (EmissaryRecomp's docs/releases.md): the program, the
# libraries beside it, and its data folders. A local build is one program with the engine inside.
EMISSARY_FILES = ["WiiCompiled.exe", "cacert.pem", "dsp_coef.bin", "initial_pipeline_cache.db"]
EMISSARY_DIRS = ["Sys", "wii_bootstrap"]
EMISSARY_PROTOCOL = 1  # the launcher's EMISSARY_PROTOCOL


def emissary_build(args: argparse.Namespace) -> None:
    """EmissaryRecomp with the core of this stage's `win build` (its src/ worktree), kept as a release
    in emissary/releases/ for the stage's launchers to install (PPO_EMISSARY_RELEASES): the same
    core as the stage's Dolphin, server and launcher. `--mac`: the Mac's build, for `mac run`."""
    if args.mac:
        mac_emissary_build(args)
        return
    if not IS_WINDOWS:
        die("`emissary build` runs on Windows")
    cfg = load_config()
    built = json.loads((WIN / "build.json").read_text()) if (WIN / "build.json").exists() else {}
    if not built.get("sha") or not (SRC / "core" / "standalone" / "CMakeLists.txt").exists():
        die("no core to build with: `win build --ref <a branch with core/>` first")
    if git("rev-parse", "HEAD", cwd=SRC) != built["sha"]:
        die(f"{SRC} is not at the built commit {built['sha'][:10]}: run `win build` again")
    repo = Path(cfg["emissary_repo"])
    ref = args.ref or cfg["emissary_ref"]
    rsha = git("rev-parse", "--verify", f"{ref}^{{commit}}", cwd=repo)
    toolchain = repo / "toolchain"
    cmake = toolchain / "CMake" / "bin" / "cmake.exe"
    if not cmake.exists():
        die(f"no EmissaryRecomp toolchain in {toolchain}")
    game = Path(cfg["emissary_game"])
    if not (game / "sys" / "main.dol").exists():
        die(f"{game} is not an extracted disc's DATA folder (config.json emissary_game)")
    log = LOGS / "emissary-build.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    log.write_text(f"emissary build {ref} {rsha} with core {built['sha']}\n")
    below_normal_priority()
    wt = EMISSARY / "src"
    if not wt.exists():
        EMISSARY.mkdir(parents=True, exist_ok=True)
        run(["git", "-C", str(repo), "worktree", "add", "--detach", str(wt), rsha], log=log)
    else:
        run(["git", "-C", str(wt), "checkout", "--detach", "--force", "--quiet", rsha], log=log)
    version = (wt / "VERSION").read_text().strip()
    tag = f"v{version}-staging.{time.strftime('%Y%m%d%H%M%S')}"
    env = dict(os.environ)
    env["PATH"] = os.pathsep.join([str(toolchain / "llvm-mingw" / "bin"), str(toolchain / "Ninja"),
                                   str(toolchain / "CMake" / "bin"), env.get("PATH", "")])
    # Project+'s code variants, as release CI builds them (the recomp's docs/releases.md): the encrypted spec beside
    # the CI's game code, when there is one and the recomp's game_code.py can read it.
    variants = ROOT / "run" / "private" / "emissary-ci" / "pplus-variants.tar.gz.gpg"
    tool = wt / "tools" / "ci" / "game_code.py"
    if variants.exists() and tool.exists() and "unpack-variants" in tool.read_text(encoding="utf-8"):
        spec = EMISSARY / "variants"
        shutil.rmtree(spec, ignore_errors=True)
        run([sys.executable, str(tool), "unpack-variants", "--in", str(variants), "--out", str(spec),
             "--key-file", str(variants.parent / "game-code.key")], log=log)
        env["EMISSARY_CODE_VARIANTS"] = str(spec / "spec.txt")
        say(f"with Project+'s code variants ({variants.name})")
    build = EMISSARY / "build"
    run([str(cmake), f"-DGAME={game.as_posix()}", f"-DBUILD_DIR={build.as_posix()}", f"-DJOBS={args.jobs}",
         f"-DBRAWL_ONLINE={SRC.as_posix()}", f"-DRELEASE_VERSION={tag}", "-P", str(wt / "build.cmake")],
        cwd=wt, env=env, log=log)
    native = build / "native"
    exe = native / "WiiCompiled.exe"
    if b"BRAWL_ONLINE_CORE" not in exe.read_bytes():
        die(f"{exe} has no Brawl Online core (the launcher would not play it)")
    # The release the launchers install, alone in the feed (its latest).
    shutil.rmtree(EMISSARY_RELEASES, ignore_errors=True)
    dest = EMISSARY_RELEASES / tag
    dest.mkdir(parents=True)
    archive = dest / f"EmissaryRecomp-{tag}-Windows.zip"
    say(f"packing {archive}")
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as z:
        for name in [*EMISSARY_FILES, *sorted(f.name for f in native.glob("*.dll"))]:
            if (native / name).exists():
                z.write(native / name, f"EmissaryRecomp/{name}")
        for d in EMISSARY_DIRS:
            for f in sorted((native / d).rglob("*")):
                if f.is_file():
                    z.write(f, f"EmissaryRecomp/{f.relative_to(native).as_posix()}")
    (dest / "manifest.json").write_text(json.dumps(
        {"version": tag, "brawlOnline": cfg["latest_version"], "protocol": EMISSARY_PROTOCOL}, indent=2) + "\n")
    (EMISSARY / "build.json").write_text(json.dumps(
        {"tag": tag, "ref": ref, "sha": rsha, "core": built["sha"], "built": time.ctime()}) + "\n")
    say(f"EmissaryRecomp {tag} ready ({ref} {rsha[:10]}, core {built['sha'][:10]}): "
        f"`win run --engine emissary` plays with it; a running launcher takes it before its next game")


def mac_emissary_build(args: argparse.Namespace) -> None:
    """`emissary build --mac` (the agent board's "Build Mac recomp"): EmissaryRecomp built on the Mac
    (Apple silicon) from the same recomp ref as on Windows, with the core of the stage's `mac build`
    (its src/ on the Mac, the launcher's own commit), kept as a CI-style release
    (EmissaryRecomp-<tag>-macOS.tar.gz + manifest.json) in the Mac's <stage>/emissary/releases, which
    `mac run` gives the launcher (PPO_EMISSARY_RELEASES). The recomp's tools/release-macos.sh builds
    and checks the program (macOS's own libraries only, signed ad hoc)."""
    cfg = load_config()
    repo = Path(cfg["emissary_repo"])
    ref = args.ref or cfg["emissary_ref"]
    rsha = git("rev-parse", "--verify", f"{ref}^{{commit}}", cwd=repo)
    if not git("ls-tree", "--name-only", rsha, "tools/release-macos.sh", cwd=repo):
        die(f"{ref} ({rsha[:10]}) has no macOS build (tools/release-macos.sh, EmissaryRecomp brawlonline/macos)")
    log = LOGS / "mac-emissary-build.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    log.write_text(f"emissary build --mac {ref} {rsha}\n")
    # The core: the Mac's build checkout, at the commit its app was built from.
    out = subprocess.run([*mac_target(cfg), f'cat "{MAC_HOME}/app/build.json" 2>/dev/null; '
                          f'git -C "{MAC_HOME}/src" rev-parse HEAD 2>/dev/null; '
                          f'grep -c HAVE_PIPE2 "{MAC_HOME}/src/core/standalone/CMakeLists.txt" 2>/dev/null'],
                         capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60).stdout
    lines = [line.strip() for line in out.splitlines() if line.strip()]
    core = json.loads(lines[0]).get("sha", "") if lines and lines[0].startswith("{") else ""
    if not core:
        die("no macOS staging build to take the core from: `mac build` first")
    if len(lines) < 2 or lines[1] != core:
        die(f"the Mac's src/ is not at its app's commit {core[:10]}: run `mac build` again")
    if len(lines) < 3 or lines[2] == "0":
        die(f"the Mac's build ({core[:10]}) predates the core's macOS build (5310e80fa): `mac build` a newer commit")
    # The recomp commit, pushed into a bare repository on the Mac (as `mac build` does the monorepo's).
    mac(cfg, f'mkdir -p "{MAC_EMISSARY}"; [ -d "{MAC_EMISSARY}/repo.git" ] || git init -q --bare "{MAC_EMISSARY}/repo.git"')
    key = os.path.expanduser(cfg["mac_key"]).replace("\\", "/")
    ssh = ssh_tool(cfg, "ssh").replace("\\", "/")
    env = dict(os.environ, GIT_SSH_COMMAND=f'"{ssh}" -i "{key}" -o BatchMode=yes')
    run(["git", "-C", str(repo), "push", "--quiet", "--force",
         f"ssh://{cfg['mac_user']}@{cfg['mac_host']}/~/{MAC_EMISSARY_DIR}/repo.git", f"{rsha}:refs/heads/staging"],
        env=env, log=log)
    version = git("show", f"{rsha}:VERSION", cwd=repo).strip()
    tag = f"v{version}-staging.{time.strftime('%Y%m%d%H%M%S')}"
    name = f"EmissaryRecomp-{tag}-macOS.tar.gz"
    manifest = json.dumps({"version": tag, "brawlOnline": cfg["latest_version"], "protocol": EMISSARY_PROTOCOL},
                          indent=2) + "\n"
    built = json.dumps({"tag": tag, "ref": ref, "sha": rsha, "core": core, "built": time.ctime()})
    m, game, disc = MAC_EMISSARY, cfg["mac_emissary_game"], cfg["mac_emissary_disc"]
    script = f"""
export PATH="$HOME/code/brawlonline.net/brawl-dev/venv/bin:$PATH"
cd "{m}"
[ -d src/.git ] || git clone -q repo.git src
git -C src fetch -q origin staging
git -C src -c advice.detachedHead=false checkout -q -f --detach {rsha}
git -C src clean -q -fdx
if [ ! -f "{game}/sys/main.dol" ]; then
  [ -f "{disc}" ] || {{ echo "no extracted disc in {game} and no disc image {disc} (config.json mac_emissary_disc)" >&2; exit 1; }}
  mkdir -p "$(dirname "{game}")"
  nice -n 10 cmake "-DDISC={disc}" "-DGAME={game}" -P src/extract.cmake
fi
EMISSARY_RELEASE_IN_PLACE=1 EMISSARY_RELEASE_WORK="{m}" EMISSARY_RELEASE_CORE="{MAC_HOME}/src" \\
  nice -n 10 bash src/tools/release-macos.sh "{m}/src" "{game}" "{m}/program" {args.jobs} {tag} {rsha}
P=program/Emissary.app/Contents/MacOS/Emissary; [ -f "$P" ] || P=program/WiiCompiled
grep -q BRAWL_ONLINE_CORE "$P" || {{ echo "$P has no Brawl Online core" >&2; exit 1; }}
rm -rf stage releases && mkdir -p stage releases/{tag}
ditto program stage/EmissaryRecomp
COPYFILE_DISABLE=1 tar -C stage -czf "releases/{tag}/{name}" EmissaryRecomp
printf '%s' {shlex.quote(manifest)} > "releases/{tag}/manifest.json"
printf '%s\\n' {shlex.quote(built)} > build.json
du -h "releases/{tag}/{name}" | cut -f1
"""
    below_normal_priority()
    mac(cfg, script, log=log)
    say(f"EmissaryRecomp {tag} ready on the Mac ({ref} {rsha[:10]}, core {core[:10]}): "
        f"`mac run --engine emissary` plays with it; a running launcher takes it before its next game")


# --------------------------------------------------------------------------- macOS client


def ssh_tool(cfg: dict, name: str) -> str:
    """The ssh or scp to run. On Windows, Git's (OpenSSH 10.5) before System32's: Windows' own
    OpenSSH 9.5 stopped passing on a remote command's output after its first chunk and never
    exited, from Python or PowerShell, with or without -n, so `mac build` hung after the Mac
    finished. config.json "mac_ssh" names another ssh."""
    if cfg.get("mac_ssh"):
        ssh = Path(os.path.expanduser(cfg["mac_ssh"]))
        return str(ssh) if name == "ssh" else str(ssh.with_name(name + ssh.suffix))
    if IS_WINDOWS:
        g = shutil.which("git")
        if g:
            for root in (Path(g).parent.parent, Path(g).parent.parent.parent):
                cand = root / "usr" / "bin" / f"{name}.exe"
                if cand.exists():
                    return str(cand)
    return name


def mac_target(cfg: dict) -> list[str]:
    return [ssh_tool(cfg, "ssh"), "-n", "-i", os.path.expanduser(cfg["mac_key"]), "-o", "BatchMode=yes",
            "-o", "ConnectTimeout=10", f"{cfg['mac_user']}@{cfg['mac_host']}"]


# The Mac's shell for every command: Homebrew's tools, the user's nvm Node (CI uses Node 24), and
# ~/code/brawlonline.net/brawl-staging/bin (the ccache shim from `mac setup`).
MAC_PRELUDE = (f'export PATH="{MAC_BIN}:/opt/homebrew/bin:/usr/local/bin:$PATH"; '
               'export NVM_DIR="$HOME/.nvm"; [ -s "$NVM_DIR/nvm.sh" ] && . "$NVM_DIR/nvm.sh" && '
               'nvm use --silent 24 >/dev/null; set -euo pipefail; ')

# CI's macOS script builds through ccache. Without it installed, a pass-through stand-in: compiler
# calls run as they are (ninja still rebuilds only what changed) and its statistics calls do nothing.
# Dolphin's macOS build must not see Homebrew: with its Qt (6.11) found first through an rpath to
# /opt/homebrew/lib, the bundled Qt 6.8.3 plugins were refused ("mismatching Qt versions") and
# Dolphin aborted at start. CI's runners have no Homebrew Qt or libraries; this makes the Mac's
# build the same. A cmake stand-in for that step adds the ignore lists to the configure call.
CMAKE_SHIM = """#!/bin/sh
# Staging (tools/staging/staging.py): Dolphin's configure ignores Homebrew's prefix, as on CI.
real="$HOME/code/brawlonline.net/brawl-dev/venv/bin/cmake"
[ -x "$real" ] || real=/usr/local/bin/cmake
for a in "$@"; do
  if [ "$a" = "-S" ]; then
    exec "$real" "$@" -DCMAKE_IGNORE_PREFIX_PATH=/opt/homebrew -DCMAKE_SYSTEM_IGNORE_PREFIX_PATH=/opt/homebrew
  fi
done
exec "$real" "$@"
"""

CCACHE_SHIM = """#!/bin/sh
# Pass-through stand-in for ccache (tools/staging/staging.py `mac setup`): no cache.
case "$1" in -*) exit 0 ;; esac
exec "$@"
"""


def mac(cfg: dict, script: str, *, log: Path | None = None, check: bool = True) -> int:
    """Runs a bash script on the Mac (see MAC_PRELUDE; errors stop it)."""
    full = MAC_PRELUDE + script
    first = next((line.strip() for line in script.strip().splitlines() if line.strip()), "")
    multi = len(script.strip().splitlines()) > 1
    label = f"(mac) {first[:90]}" + (" ..." if len(first) > 90 or multi else "")
    return run([*mac_target(cfg), "bash", "-lc", shlex.quote(full)], log=log, check=check, label=label)


def mac_setup(_args: argparse.Namespace) -> None:
    """Checks the Mac's tools; installs nothing (Node comes from the user's nvm). Without a real
    ccache, writes the pass-through shim."""
    cfg = load_config()
    mac(cfg, f"""mkdir -p {MAC_BIN}
command -v node >/dev/null || {{ echo 'no Node: install 24 with nvm (nvm install 24)' >&2; exit 1; }}
echo "node $(node -v)"
command -v cargo >/dev/null || {{ echo 'no Rust: install it with rustup (https://rustup.rs)' >&2; exit 1; }}
echo "$(cargo -V)"
if ! command -v ccache >/dev/null || [ -f {MAC_BIN}/ccache ]; then
  printf '%s' {shlex.quote(CCACHE_SHIM)} > {MAC_BIN}/ccache && chmod +x {MAC_BIN}/ccache
  echo "ccache: pass-through shim in ~/code/brawlonline.net/brawl-staging/bin"
fi
for t in git cmake ninja xcrun; do command -v $t >/dev/null || {{ echo "missing $t" >&2; exit 1; }}; done
[ -d {cfg['mac_qt']}/lib/QtCore.framework ] && echo "Qt: {cfg['mac_qt']}" || {{ echo "no Qt in {cfg['mac_qt']}" >&2; exit 1; }}
""")


def mac_build(args: argparse.Namespace) -> None:
    cfg = load_config()
    sha = resolve_ref(args.ref)
    log = LOGS / "mac-build.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    log.write_text(f"mac build {args.ref} {sha}\n")
    mac(cfg, "command -v node >/dev/null && command -v ccache >/dev/null || "
             "{ echo 'node or ccache missing on the Mac: run `mac setup` first' >&2; exit 1; }")
    # 1. The commit, pushed into a bare repository on the Mac.
    mac(cfg, f"mkdir -p {MAC_HOME}; [ -d {MAC_HOME}/repo.git ] || git init -q --bare {MAC_HOME}/repo.git")
    key = os.path.expanduser(cfg["mac_key"]).replace("\\", "/")
    ssh = ssh_tool(cfg, "ssh").replace("\\", "/")
    env = dict(os.environ, GIT_SSH_COMMAND=f'"{ssh}" -i "{key}" -o BatchMode=yes')
    run(["git", "push", "--quiet", "--force",
         f"ssh://{cfg['mac_user']}@{cfg['mac_host']}/~/{MAC_DIR}/repo.git", f"{sha}:refs/heads/staging"],
        env=env, log=log)
    # 2. The plugin: built here from the same commit (the Mac has no PowerPC toolchain).
    plugin = SRC / "game-code" / "PPOnline" / "PPOnline.rel"
    built = json.loads((WIN / "build.json").read_text()) if (WIN / "build.json").exists() else {}
    if built.get("sha") != sha or not all(plugin.with_name(n).exists()
                                           for n in ("PPOnline.rel",)):
        say("building the plugin for this commit here first")
        below_normal_priority()
        prepare_worktree(sha)
        copy_rank_badges(SRC, log)   # the plugin's rank badges are made from them (bug #884)
        run([bash(), "./build.sh"], cwd=SRC / "game-code", log=log)
    # (its three files, one per kind of build: game-code/build.sh; stage-plugin.js takes the
    # mods' two from beside Project+'s own)
    for name in ("PPOnline.rel",):
        run([ssh_tool(cfg, "scp"), "-q", "-i", key, "-o", "BatchMode=yes", str(plugin.with_name(name)),
             f"{cfg['mac_user']}@{cfg['mac_host']}:{MAC_DIR}/{name}"], log=log)
    rank_badges_here(log)
    badges = STAGE / "rank-badges.tar"
    with tarfile.open(badges, "w") as tar:
        for d in RANK_BADGE_DIRS:
            tar.add(ROOT / d, arcname=d)
    run([ssh_tool(cfg, "scp"), "-q", "-i", key, "-o", "BatchMode=yes", str(badges),
         f"{cfg['mac_user']}@{cfg['mac_host']}:{MAC_DIR}/rank-badges.tar"], log=log)
    # 3. Dolphin and the launcher with CI's own scripts, ad-hoc signed (no identity, no notary).
    # (checkout -f: src/ is only ever built in, and a build can rewrite a tracked file, as npm did to
    # a package-lock.json, which stops the checkout of a commit that changes or deletes that file)
    h = MAC_HOME
    script = f"""
cd {h}
[ -d src/.git ] || git clone -q repo.git src
cd src
git fetch -q origin staging
git checkout -q -f --detach {sha}
rm -rf launcher/src/renderer/components/rank_badge/images website/assets/ranks
tar -xf {h}/rank-badges.tar
export QT_DIR={cfg['mac_qt']} CI_CACHE={h}/cache JOBS=$(sysctl -n hw.ncpu)
mkdir -p {h}/dolphin-bin
printf '%s' {shlex.quote(CMAKE_SHIM)} > {h}/dolphin-bin/cmake && chmod +x {h}/dolphin-bin/cmake
B={h}/cache/dolphin-build-macos-arm64
if grep -q /opt/homebrew "$B/CMakeCache.txt" 2>/dev/null; then rm -rf "$B"; fi
env -u HOMEBREW_PREFIX -u HOMEBREW_CELLAR -u HOMEBREW_REPOSITORY -u PKG_CONFIG_PATH   PATH="{h}/dolphin-bin:{MAC_BIN}:$HOME/code/brawlonline.net/brawl-dev/venv/bin:$(dirname "$(command -v node)"):/usr/bin:/bin:/usr/sbin:/sbin"   nice -n 10 .github/scripts/build-dolphin-macos.sh 0.1.0-staging.{sha[:10]} launcher/release/dolphin arm64
D=launcher/release/dolphin/Dolphin.app/Contents/MacOS/Dolphin
if otool -l "$D" | grep -q /opt/homebrew || otool -L "$D" | grep -q /opt/homebrew; then
  echo "the staging Dolphin still refers to Homebrew (/opt/homebrew): not shipping it" >&2; exit 1
fi
cd launcher
lock=$(shasum -a 256 package-lock.json | cut -d' ' -f1)
if [ "$(cat node_modules/.staging-lock 2>/dev/null)" != "$lock" ]; then
  npm ci --no-audit --no-fund && echo "$lock" > node_modules/.staging-lock
fi
PPO_PLUGIN_PATH={h}/PPOnline.rel npm run stage:plugin
unset MAC_SIGN_IDENTITY
# The page, its bridge and the program, as an ad-hoc signed app bundle (src-tauri/packaging/mac).
rm -rf release/build/tauri-mac
MACOSX_DEPLOYMENT_TARGET=11.0 CARGO_TARGET_DIR={h}/cache/tauri-target \\
  nice -n 10 node src-tauri/packaging/mac/package.mjs --build --app-only --version 0.1.0 --out release/build/tauri-mac --arch arm64
pkill -f '{MAC_PROC}' || true
LSREG=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
for old in "{h}/app/Brawl Online.app" "{MAC_APP}"; do
  if [ -d "$old" ]; then "$LSREG" -u "$old" 2>/dev/null || true; rm -rf "$old"; fi
done
mkdir -p {h}/app
ditto "release/build/tauri-mac/mac-arm64/Brawl Online.app" "{MAC_APP}"
# Its staging settings inside it (applied however it is started), then re-signed ad hoc.
printf '%s' {shlex.quote(staging_env_json(cfg, f"__HOME__/{MAC_DIR}/profiles/a"))}   | sed "s|__HOME__|$HOME|g" > "{MAC_APP}/Contents/Resources/staging-env.json"
codesign --force --deep --sign - "{MAC_APP}"
"$LSREG" -f "{MAC_APP}"
echo '{{"sha": "{sha}"}}' > {h}/app/build.json
"""
    mac(cfg, script, log=log)
    say(f"macOS client ready on the Mac: {MAC_APP} ({sha[:10]})")


def mac_run(args: argparse.Namespace) -> None:
    cfg = load_config()
    if args.fresh:
        mac_reset(args)
    profile = f"{MAC_HOME}/profiles/{args.profile}"
    env = client_env(cfg, Path("PROFILE"))
    if os.environ.get("PPO_REMOTE_DEBUGGING_PORT"):
        # DevTools on the Mac's launcher (127.0.0.1 there), as `win run` passes its environment on.
        env["PPO_REMOTE_DEBUGGING_PORT"] = os.environ["PPO_REMOTE_DEBUGGING_PORT"]
    test_accounts = f"{MAC_HOME}/{TEST_ACCOUNTS.name}"  # the Mac's copy, written below
    envs = " ".join(f"--env {shlex.quote(f'{k}={v}')}" for k, v in env.items()
                    if k not in ("PPO_USER_DATA_DIR", "PPO_TEST_ACCOUNTS")) + f' --env "PPO_TEST_ACCOUNTS={test_accounts}"'
    # The P+ release the Mac's build pins (its src/ is the commit it was built from).
    rs = subprocess.run([*mac_target(cfg), f'cat "{MAC_HOME}/src/{PPLUS_RELEASE_RS.as_posix()}"'],
                        capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60).stdout
    rel = pinned_pplus(rs)
    if not rel:
        say("warning: no pinned P+ release in the Mac's src/: the launcher downloads P+ itself")
    def read(path: str) -> str:
        return subprocess.run([*mac_target(cfg), f'cat "{path}" 2>/dev/null || true'], capture_output=True,
                              text=True, encoding="utf-8", errors="replace", timeout=60).stdout

    def write(path: str, text: str) -> str:
        return f'mkdir -p "$(dirname "{path}")"; echo {base64.b64encode(text.encode()).decode()} | base64 -D > "{path}"\n'

    controls = ""
    if args.controls:
        # As set_win_controls: the netplay Dolphin's port 1 and EmissaryRecomp's keyboard switch.
        ini = f"{profile}/{DOLPHIN_INI.as_posix()}"
        controls = write(ini, with_si_devices(read(ini), CONTROLS[args.controls]))
        toml = f"{profile}/{EMISSARY_CONFIG.as_posix()}"
        controls += write(toml, set_toml_value(read(toml), "gc_keyboard", "enabled",
                                               "true" if args.controls == "keyboard" else "false"))
        say(f"port 1: {'the GameCube adapter (EmissaryRecomp: a controller)' if args.controls == 'pad' else 'the keyboard'}")
    # The stage's EmissaryRecomp on the Mac (`emissary build --mac`), as the launcher's feed.
    tag = read(f"{MAC_EMISSARY}/build.json").strip()
    tag = json.loads(tag).get("tag", "") if tag.startswith("{") else ""
    if tag:
        envs += f' --env "PPO_EMISSARY_RELEASES={MAC_EMISSARY}/releases"'
    engine = ""
    if args.engine:
        if args.engine == "emissary" and not tag:
            die("this stage has no EmissaryRecomp build on the Mac: `emissary build --mac` (after `mac build`)")
        # Edited there (macOS's python3), not sent: a used profile's Settings file is too big for a command line
        # (Windows cuts it, and the Mac's shell then saw an unmatched quote).
        settings = f"{profile}/Settings"
        engine = ('/usr/bin/python3 -c "import json, os, sys; p = sys.argv[1]; '
                  'd = json.load(open(p)) if os.path.exists(p) and os.path.getsize(p) else {}; '
                  "d.setdefault('settings', {})['playProjectPlusWith'] = sys.argv[2]; "
                  'os.makedirs(os.path.dirname(p), exist_ok=True); json.dump(d, open(p, \'w\'), indent=2)" '
                  f'"{settings}" {args.engine}\n')
        say(f"Play plays Project+ with {'EmissaryRecomp ' + tag if args.engine == 'emissary' else 'Dolphin'}")
    account = run_account(args, "mac")
    login = account_login(cfg, account) if account else None
    signin = ""
    if login:
        # As win_run, with the Mac's python3 (the script goes as base64: no quoting through two shells).
        script = base64.b64encode(LOGIN_SCRIPT.encode()).decode()
        signin = f'echo {script} | base64 -D | /usr/bin/python3 - "{profile}" {login_payload(login)}\n'
        say(f"logged in to {account} ({login['email']})")
    write_test_accounts(cfg)
    if TEST_ACCOUNTS.exists():  # over stdin: too long for a command line
        sent = subprocess.run([*mac_target(cfg), f'mkdir -p "{MAC_HOME}"; umask 077; cat > "{test_accounts}"'],
                              input=TEST_ACCOUNTS.read_bytes(), capture_output=True, timeout=60)
        if sent.returncode != 0:
            say("warning: the Switch account list did not get to the Mac")
    mac(cfg, f'[ -d "{MAC_APP}" ] || {{ echo "no macOS staging build yet: mac build" >&2; exit 1; }}; '
             f'mkdir -p "{profile}"; {mac_seed_pplus(rel, profile) if rel else ""}{mac_share_games(profile)}'
             f'{controls}{engine}{signin}'
             f'open -n {envs} --env "PPO_USER_DATA_DIR={profile}" "{MAC_APP}"')
    say(f"started the macOS client on {cfg['mac_host']}, profile ~/{MAC_DIR}/profiles/{args.profile}")


def mac_stop(_args: argparse.Namespace | None) -> None:
    cfg = load_config()
    mac(cfg, f"pkill -f '{MAC_PROC}' || true", check=False)


def mac_reset(args: argparse.Namespace) -> None:
    cfg = load_config()
    mac_stop(None)
    mac(cfg, f'sleep 1; rm -rf "{MAC_HOME}/profiles/{args.profile}"')
    say(f"deleted the Mac profile {args.profile} (the next start is a fresh install)")


# --------------------------------------------------------------------------- CI's tests, before a push
#
# `linux test` and `win test` run on a commit the tests CI runs on it (.github/workflows/client.yml), so a
# test that fails does so here before a push rather than in CI after it (docs/staging.md "CI's tests before
# a push"):
#   linux  the `linux` job's "Launcher checks and tests" (npm typecheck, the page's build, vitest) and its
#          "Rust tests" (cargo-nextest --profile ci, TZ America/New_York), in the WSL distro config.json
#          `linux_distro` names (default BrawlTauriLinux: Ubuntu 24.04 with Node 24, rustup and WebKitGTK's
#          headers), on the commit's files in ~/brawl-ci-tests/src there; the server's e2e tests, which no CI
#          job runs (E2E_SCRIPT); then its "Dolphin" step (GCC refuses code MSVC takes: launcher 0.2.65), when
#          Dolphin's sources changed since they last built (linux_dolphin).
#   win    the `windows-tests` job (CI runs it only when CLIENT_WINDOWS_TESTS is "true"; otherwise this is
#          the only place they run): cargo-nextest --profile ci in the staging worktree, target folder
#          run/staging/test-target.
# The macOS job runs no tests: what fails there fails to build (`mac build`). Every step runs even after
# another failed, the failed tests are named at the end, and each result is kept in
# run/staging/tests/<linux|win>.json for the agent board's Builds panel.

TESTS = STAGE / "tests"
TEST_TARGET = STAGE / "test-target"
ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
# A failed test's line: cargo-nextest's "FAIL [ 0.012s] ppo-main::watchers some_test" (or TIMEOUT, SIGSEGV ...; with
# retries "TRY 3 FAIL [ 0.4s] ( 54/103) e2e::x y" for the last try, the earlier tries' "(───────)" left out),
# vitest's "FAIL  src/x.test.ts > suite > test", tsc's "src/x.ts(12,3): error TS2322: ...".
FAILED_LINE = {
    "nextest": re.compile(r"^\s*(?:TRY \d+ )?(?:FAIL|TIMEOUT|SIG[A-Z]+|ABORT|LEAK-FAIL)\s+\[[^\]]*\]\s+(?:\(\s*\d+/\s*\d+\)\s+)?([^\s(].*?)\s*$"),
    "vitest": re.compile(r"^\s*FAIL\s+(\S+\.(?:test|spec)\.[cm]?[jt]sx?\b.*?)\s*$"),
    "tsc": re.compile(r"^(\S.*?\(\d+,\d+\): error TS\d+.*?)\s*$"),
    # gcc's "../dolphin/Source/x.cpp:202:23: error: ..." (from the tree's folder on), and the linker's.
    "gcc": re.compile(r"^(?:\S*?/(?=(?:dolphin|core)/))?(\S+:\d+:\d+: (?:fatal )?error: .*?|.*undefined reference to .*?)\s*$"),
}
# nextest's status lines, which end a failed test's output.
NEXTEST_STATUS = re.compile(r"^\s*(?:PASS|FAIL|TIMEOUT|SLOW|SIG[A-Z]+|ABORT|LEAK|LEAK-FAIL|TERMINATING|START|RETRY|TRY \d+)\b|^\s*(?:Summary|Cancelling|Starting)\b")
# What ppo-common's testing::loopback says of a test that failed while connections of this PC to itself were held
# up (this PC's loopback stalls, docs/ci.md "Launcher tests"): not the test's fault, and not something CI meets.
LOOPBACK_STALL = "a connection of this computer to itself did not get through"


def split_stalled(lines: list[str], failed: list[str]) -> tuple[list[str], list[str]]:
    """nextest's failed tests: (failed, held up by this PC's loopback stalls), by each one's output."""
    stalled: set[str] = set()
    current = None
    for line in lines:
        m = FAILED_LINE["nextest"].match(line)
        if m:
            current = m.group(1)
        elif NEXTEST_STATUS.match(line):
            current = None
        elif current and LOOPBACK_STALL in line:
            stalled.add(current)
    return [f for f in failed if f not in stalled], [f for f in failed if f in stalled]


# `--all`: the slow tests too, which are #[ignore] (docs/ci.md, "Launcher tests").
IGNORED = ["--run-ignored", "all"]


def nextest_pin(sha: str, triple: str) -> tuple[str, str]:
    """cargo-nextest's version and its `triple` archive's sha256, as the commit's client.yml pins them."""
    yml = git("show", f"{sha}:.github/workflows/client.yml")
    for chunk in re.split(r"(?m)^(?=\s*NEXTEST_VERSION:)", yml)[1:]:
        if f"-{triple}.tar.gz" in chunk:
            v = re.search(r"NEXTEST_VERSION:\s*(\S+)", chunk)
            h = re.search(r"NEXTEST_SHA256:\s*([0-9a-f]{64})", chunk)
            if v and h:
                return v.group(1), h.group(1)
    die(f"client.yml at {sha[:10]} pins no cargo-nextest for {triple}")
    raise AssertionError


def nextest_archive(sha: str, triple: str) -> tuple[str, Path]:
    """The pinned cargo-nextest archive, downloaded once into run/staging/tools (sha256 checked)."""
    version, digest = nextest_pin(sha, triple)
    f = STAGE / "tools" / f"cargo-nextest-{version}-{triple}.tar.gz"
    if not f.exists() or hashlib.sha256(f.read_bytes()).hexdigest() != digest:
        url = (f"https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-{version}/"
               f"cargo-nextest-{version}-{triple}.tar.gz")
        say(f"downloading cargo-nextest {version} ({triple})")
        with urllib.request.urlopen(url, timeout=120) as r:
            data = r.read()
        if hashlib.sha256(data).hexdigest() != digest:
            die(f"{url}: sha256 is not client.yml's {digest}")
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_bytes(data)
    return version, f


def show(lines: list[str]) -> None:
    sys.stdout.buffer.write("".join(line + "\n" for line in lines).encode("utf-8"))
    sys.stdout.flush()


def run_shown(cmd: list[str], *, cwd: Path | None = None, env: dict[str, str] | None = None,
              quiet: bool = False) -> tuple[int, list[str]]:
    """Runs a command with its output shown as it comes (the board's task log; not when `quiet`) and kept, colours
    taken out."""
    if not quiet:
        say("$ " + " ".join(shlex.quote(str(c)) for c in cmd))
    p = subprocess.Popen(cmd, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT)
    lines = []
    assert p.stdout
    for raw in p.stdout:
        line = ANSI.sub("", raw.decode("utf-8", "replace").rstrip("\r\n"))
        lines.append(line)
        if not quiet:
            show([line])
    return p.wait(), lines


class TestRun:
    """One platform's test steps on a commit: each step's outcome and failed tests, saved and summed up."""

    def __init__(self, platform: str, sha: str, ref: str) -> None:
        self.platform, self.sha, self.ref = platform, sha, ref
        self.steps: list[dict] = []
        self.started = time.time()
        job = "linux" if platform == "linux" else "windows-tests"
        say(f"testing {sha[:10]} ({git('log', '-1', '--format=%s', sha)[:70]}) as CI's {job} job does")

    def step(self, name: str, cmd: list[str], kind: str | None = None, **kw) -> bool:
        say(f"== {name}")
        t = time.time()
        rc, lines = run_shown(cmd, **kw)
        return self.record(name, kind, rc, lines, time.time() - t)

    def together(self, steps: list[tuple[str, list[str], str | None]]) -> list[bool]:
        """Steps (name, command, kind) that need nothing of each other, at the same time; each one's output is shown
        whole when it is done, in the order given."""
        say("== at the same time: " + ", ".join(name for name, _, _ in steps))

        def timed(cmd: list[str]) -> tuple[int, list[str], float]:
            t = time.time()
            rc, lines = run_shown(cmd, quiet=True)
            return rc, lines, time.time() - t
        with ThreadPoolExecutor(len(steps)) as pool:
            runs = [pool.submit(timed, cmd) for _, cmd, _ in steps]
            results = []
            for (name, _, kind), r in zip(steps, runs):
                rc, lines, seconds = r.result()
                say(f"== {name}")
                show(lines)
                results.append(self.record(name, kind, rc, lines, seconds))
        return results

    def record(self, name: str, kind: str | None, rc: int, lines: list[str], seconds: float) -> bool:
        pat = FAILED_LINE.get(kind or "")
        failed = list(dict.fromkeys(m.group(1) for m in map(pat.match, lines) if m)) if pat else []
        stalled: list[str] = []
        if kind == "nextest":
            failed, stalled = split_stalled(lines, failed)
        # A run whose only failures were held up by loopback stalls passed as far as CI is concerned.
        ok = rc == 0 or (bool(stalled) and not failed)
        self.steps.append({"name": name, "ok": ok, "code": rc, "failed": failed[:200], "stalled": stalled[:200],
                           "seconds": round(seconds)})
        if stalled:
            say(f"{name}: {len(stalled)} held up by this PC's loopback stalls (not a fault of theirs; CI doesn't "
                "meet them)" + "".join(f"\n    {f}" for f in stalled[:30]))
        if not ok:
            say(f"{name} failed (exit {rc})" + "".join(f"\n    {f}" for f in failed[:30]))
        return ok

    def skip(self, name: str, why: str) -> None:
        say(f"== {name}: not run ({why})")
        self.steps.append({"name": name, "ok": False, "skipped": why, "failed": []})

    def finish(self) -> None:
        ok = all(s["ok"] for s in self.steps)
        TESTS.mkdir(parents=True, exist_ok=True)
        result = {"platform": self.platform, "sha": self.sha, "ref": self.ref, "ok": ok,
                  "at": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "seconds": round(time.time() - self.started),
                  "steps": self.steps}
        (TESTS / f"{self.platform}.json").write_text(json.dumps(result, indent=1) + "\n")
        name = "Linux" if self.platform == "linux" else "Windows"
        stalled = sum(len(s.get("stalled", [])) for s in self.steps)
        if ok:
            say(f"{name}: every step passed on {self.sha[:10]} ({result['seconds'] // 60} min)"
                + (f", but {stalled} test(s) were held up by loopback stalls" if stalled else ""))
            return

        def what(s: dict) -> str:
            if s.get("skipped"):
                return f"{s['name']} not run"
            n = len(s["failed"])
            if not n:
                return f"{s['name']} failed"
            return f"{s['name']}: {n} failed ({', '.join(s['failed'][:3])}{', ...' if n > 3 else ''})"
        die(f"{name}: " + "; ".join(what(s) for s in self.steps if not s["ok"]))


# What Dolphin's Linux build is made of: the same trees as the last build that passed are not built again.
DOLPHIN_INPUTS = ["dolphin", "core", ".gitmodules", ".github/scripts/build-dolphin-linux.sh", ".github/scripts/stamp-version.sh"]
DOLPHIN_STEP = "Dolphin (Linux build)"


def linux_dolphin(tr: TestRun, sh, repo: str) -> None:
    """The CI linux job's "Dolphin" step: its script, on a checkout of the commit in ~/brawl-ci-tests/dolphin-src (a
    shallow repository of its own with the submodules), build tree and ccache in ~/brawl-ci-tests/ci-cache. Only what
    changed is compiled; the first build takes about 20 minutes. The distro needs the packages client.yml's "Build
    packages" step installs."""
    inputs = git("rev-parse", *(f"{tr.sha}:{p}" for p in DOLPHIN_INPUTS)).split()
    passed = TESTS / "linux-dolphin.json"
    last = json.loads(passed.read_text()) if passed.exists() else {}
    if last.get("inputs") == inputs:
        say(f"== {DOLPHIN_STEP}: dolphin/ and core/ are those of {last['sha'][:10]}, which built")
        tr.steps.append({"name": DOLPHIN_STEP, "ok": True, "code": 0, "failed": [], "stalled": [], "seconds": 0,
                         "unchanged": last["sha"]})
        return
    if tr.step(DOLPHIN_STEP, sh(
            'git config --global --get-all safe.directory | grep -qxF "*" || git config --global --add safe.directory "*"; '
            'D="$W/dolphin-src"; [ -d "$D/.git" ] || git init -q "$D"; cd "$D"; '
            f'git fetch -q --depth 1 --no-tags --no-recurse-submodules {shlex.quote(repo)} {tr.sha}; '
            f'git checkout -q -f --detach {tr.sha}; .github/scripts/stamp-version.sh 0.0.1; '
            'CI_CACHE="$W/ci-cache" JOBS="$(nproc)" DOLPHIN_BUILD_TRIES=1 '
            '.github/scripts/build-dolphin-linux.sh 0.0.1 "$W/dolphin-out"'), "gcc"):
        passed.write_text(json.dumps({"sha": tr.sha, "inputs": inputs}) + "\n")


# The server's e2e tests (server/crates/e2e), which no CI job runs: server.yml deploys without tests. Each test
# starts its own accounts and mm against a database of its own in a Postgres of this run's own: a cluster in
# ~/brawl-ci-tests/pgdata, started for the step and stopped after it, of the distro's postgresql-16 package
# (`create_main_cluster = false` in /etc/postgresql-common/createcluster.conf first: only its programs are used).
# In WSL, not on Windows, where they ran until 2026-12-23: their thousands of loopback connections set off that
# PC's loopback stalls, in which tests failed and waited 30 s to be tried again (3 to 10 minutes for what takes
# 25 s here). Most of a test's time is waiting (tickets, sweeps), so more run at once than there are CPUs.
E2E_STEP = "Server tests (e2e)"
E2E_SCRIPT = """\
B=/usr/lib/postgresql/16/bin; D="$W/pgdata"
[ -x "$B/initdb" ] || { echo "error: this distro has no Postgres 16: apt-get install postgresql-16 (docs/staging.md)"; exit 1; }
if [ ! -f "$D/PG_VERSION" ]; then
  rm -rf "$D"; echo pp-test > "$W/pgpass.tmp"
  "$B/initdb" -D "$D" -U pp -A scram-sha-256 --pwfile="$W/pgpass.tmp" -E UTF8 --locale=C > /dev/null
  rm "$W/pgpass.tmp"
fi
# One a stopped run left behind.
"$B/pg_ctl" -D "$D" -m immediate -w stop > /dev/null 2>&1 || true
"$B/pg_ctl" -D "$D" -l "$W/postgres.log" -w start -o "-p 54349 -c listen_addresses=127.0.0.1 \
-c unix_socket_directories= -c max_connections=1000 -c fsync=off -c synchronous_commit=off -c full_page_writes=off" \
> /dev/null || { tail -n 20 "$W/postgres.log"; exit 1; }
trap '"$B/pg_ctl" -D "$D" -m immediate -w stop > /dev/null' EXIT
cd "$W/src/server"
export CARGO_TARGET_DIR="$W/server-target" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
export TEST_DATABASE_URL="postgres://pp:pp-test@127.0.0.1:54349/postgres?sslmode=disable"
NEXTEST nextest run -p e2e --locked --no-fail-fast --retries 1 --color never -j "$(( $(nproc) * 3 / 2 ))"
"""


def linux_test(args: argparse.Namespace) -> None:
    if not IS_WINDOWS:
        die("`linux test` runs on Windows, in WSL")
    distro = load_config().get("linux_distro") or "BrawlTauriLinux"
    sha = resolve_ref(args.ref)
    below_normal_priority()
    tr = TestRun("linux", sha, args.ref)
    TESTS.mkdir(parents=True, exist_ok=True)
    tar = TESTS / "linux-src.tar"
    run(["git", "archive", "--format=tar", "-o", str(tar), sha])
    version, nx = nextest_archive(sha, "x86_64-unknown-linux-gnu")

    def wsl_path(p: Path) -> str:
        p = p.resolve()
        return f"/mnt/{p.drive[0].lower()}{p.as_posix()[2:]}"

    # Without the Windows folders WSL adds to PATH (/mnt/c/...): as on CI's runner, a program that isn't there is
    # ENOENT, where those folders made it EACCES (four tests of programs that are not installed failed so).
    def sh(script: str) -> list[str]:
        prelude = ('set -eo pipefail; export W="$HOME/brawl-ci-tests" NO_COLOR=1 FORCE_COLOR=0 '
                   'CARGO_TERM_COLOR=never PATH="$(printf %s "$PATH" | tr : "\\n" | grep -v "^/mnt/" | paste -sd:)"; ')
        return ["wsl.exe", "-d", distro, "-e", "bash", "-lc", prelude + script]

    # The commit's files into ~/brawl-ci-tests/src, only the changed ones rewritten (rsync by checksum: an archive
    # gives every file the commit's time, which would rebuild every crate of the workspace); node_modules stays.
    # The rank badges are placeholders (tools/rank-badges/fetch_badges.sh without a token), as on a fork. The page's
    # build stamps `git rev-parse --short HEAD`, so src is also a repository of its own with one commit of the files
    # (its hash is not the commit's; the message names it).
    if not tr.step("Source and dependencies", sh(
            f'mkdir -p "$W/in" "$W/src" "$W/nextest-{version}"; rm -rf "$W/in"; mkdir "$W/in"; '
            f'tar -xf {shlex.quote(wsl_path(tar))} -C "$W/in"; '
            '(cd "$W/in" && bash tools/rank-badges/fetch_badges.sh); '
            'rsync -rlc --delete --exclude /launcher/node_modules --exclude /.git "$W/in/" "$W/src/"; rm -rf "$W/in"; '
            '[ -d "$W/src/.git" ] || git -C "$W/src" init -q; '
            'git -C "$W/src" add -A && git -C "$W/src" -c user.name=staging -c user.email=staging@localhost '
            f'commit -q --allow-empty -m "{sha}"; '
            f'[ -x "$W/nextest-{version}/cargo-nextest" ] || tar -xzf {shlex.quote(wsl_path(nx))} -C "$W/nextest-{version}"; '
            'cd "$W/src/launcher"; lock=$(sha256sum package-lock.json | cut -c1-64); '
            'if [ "$(cat node_modules/.ci-tests-lock 2>/dev/null)" != "$lock" ]; then '
            'npm ci --no-audit --no-fund; echo "$lock" > node_modules/.ci-tests-lock; fi')):
        for name in ("Typecheck", "Page build", E2E_STEP, "Launcher tests (vitest)", "Rust tests (nextest)", DOLPHIN_STEP):
            tr.skip(name, "no source or dependencies")
        tr.finish()
        return
    _, built, _ = tr.together([
        ("Typecheck", sh('cd "$W/src/launcher" && nice -n 19 npm run typecheck'), "tsc"),
        ("Page build", sh('cd "$W/src/launcher" && nice -n 19 npm run build'), None),
        (E2E_STEP, sh(E2E_SCRIPT.replace("NEXTEST", f'"$W/nextest-{version}/cargo-nextest"')), "nextest"),
    ])
    # (The tests read the built page.)
    if built:
        tr.step("Launcher tests (vitest)", sh('cd "$W/src/launcher" && nice -n 19 npm test'), "vitest")
    else:
        tr.skip("Launcher tests (vitest)", "they read the built page")
    # Two tests' recorded reference data hold local times of New York (as the CI job's TZ).
    tr.step("Rust tests (nextest)", sh(
        f'cd "$W/src/launcher/src-tauri" && TZ=America/New_York CARGO_TARGET_DIR="$W/target" nice -n 19 '
        f'"$W/nextest-{version}/cargo-nextest" nextest run --workspace --locked --profile ci --color never '
        f'-j "$(nproc)" {" ".join(IGNORED) if args.all else ""}'), "nextest")
    linux_dolphin(tr, sh, wsl_path(ROOT))
    tr.finish()


def win_test(args: argparse.Namespace) -> None:
    if not IS_WINDOWS:
        die("`win test` runs on Windows")
    sha = resolve_ref(args.ref)
    below_normal_priority()
    tr = TestRun("win", sha, args.ref)
    prepare_worktree(sha)
    launcher = SRC / "launcher"
    version, nx = nextest_archive(sha, "x86_64-pc-windows-msvc")
    exe = STAGE / "tools" / f"nextest-{version}" / "cargo-nextest.exe"
    if not exe.exists():
        with tarfile.open(nx) as t:
            t.extractall(exe.parent, filter="data")
    zone = subprocess.run(["tzutil", "/g"], capture_output=True, text=True).stdout.strip()
    if zone != "Eastern Standard Time":
        say(f"note: this PC's time zone is {zone!r}, not Eastern (CI's): two tests' recorded local times may differ")
    # As the CI job: npm ci first (some tests run the launcher's Node scripts), the dev profile without debug info
    # or incremental files.
    lock = hashlib.sha256((launcher / "package-lock.json").read_bytes()).hexdigest()
    marker = launcher / "node_modules" / ".staging-lock"
    if (not marker.exists() or marker.read_text() != lock) and not tr.step(
            "Dependencies", ["cmd", "/c", "npm ci --no-audit --no-fund"], cwd=launcher):
        tr.skip("Rust tests (nextest)", "npm ci failed")
        tr.finish()
        return
    if marker.parent.exists():
        marker.write_text(lock)
    env = dict(os.environ, CARGO_TARGET_DIR=str(TEST_TARGET), CARGO_INCREMENTAL="0", CARGO_PROFILE_DEV_DEBUG="0",
               CARGO_TERM_COLOR="never", NO_COLOR="1")
    tr.step("Rust tests (nextest)", [str(exe), "nextest", "run", "--workspace", "--locked", "--profile", "ci",
                                     "--color", "never", *(IGNORED if args.all else [])], "nextest",
            cwd=launcher / "src-tauri", env=env)
    tr.finish()


def test_both(args: argparse.Namespace) -> None:
    """Linux, then Windows; fails if either did."""
    failed = []
    for name, fn in (("linux", linux_test), ("win", win_test)):
        try:
            fn(args)
        except SystemExit as e:
            if e.code:
                failed.append(name)
    if failed:
        die(f"failed on {' and '.join(failed)}: see each one's last line above")


# --------------------------------------------------------------------------- whole environment


def status(args: argparse.Namespace) -> None:
    cfg = load_config()
    print("server:")
    server_status(args)
    brawlback_status(args)
    built = json.loads((WIN / "build.json").read_text()) if (WIN / "build.json").exists() else None
    print(f"windows client: {built['sha'][:10] + ' (' + built['ref'] + ', ' + built['built'] + ')' if built else 'not built'}")
    for pid, exe in win_processes():
        print(f"  running {Path(exe).name} ({pid})")
    profiles = sorted(p.name for p in (WIN / "profiles").iterdir()) if (WIN / "profiles").exists() else []
    print(f"  profiles: {', '.join(profiles) or 'none'}")
    if (EMISSARY / "build.json").exists():
        e = json.loads((EMISSARY / "build.json").read_text())
        print(f"emissary: {e['tag']} ({e['ref']} {e['sha'][:10]}, core {e['core'][:10]}, {e['built']})")
    print(f"mac client ({cfg['mac_host']}):")
    mac(cfg, f"cat {MAC_HOME}/app/build.json 2>/dev/null || echo '  not built'; "
             f"[ -f {MAC_EMISSARY}/build.json ] && sed 's/^/  emissary: /' {MAC_EMISSARY}/build.json; "
             f"ls {MAC_HOME}/profiles 2>/dev/null | sed 's/^/  profile /'; "
             f"pgrep -fl '{MAC_PROC}' | sed 's/^/  running /' || true", check=False)


def down(args: argparse.Namespace) -> None:
    win_stop(None)
    brawlback_down()
    try:
        mac_stop(None)
    except SystemExit:
        say("could not reach the Mac to stop its client")
    server_down(args)


def destroy(args: argparse.Namespace) -> None:
    """Everything staging made: processes, the worktree (its links first), builds, the database."""
    if not args.yes:
        die(f"this deletes {STAGE.relative_to(ROOT)} (database included) and ~/{MAC_DIR} on the Mac; pass --yes")
    down(args)
    if SRC.exists():
        n = unlink_junctions(SRC)
        say(f"unlinked {n} junctions in the staging worktree")
        run(["git", "worktree", "remove", "--force", str(SRC)], check=False)
    if (EMISSARY / "src").exists():
        run(["git", "-C", str(EMISSARY / "src"), "worktree", "remove", "--force", str(EMISSARY / "src")], check=False)
    unshare_games_win(WIN / "profiles")  # the profiles' links to the shared games, never the games
    shutil.rmtree(STAGE, ignore_errors=True)
    if args.mac:
        cfg_mac = dict(DEFAULTS)
        mac(cfg_mac, f"rm -rf {MAC_HOME}", check=False)
    say("staging removed")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="area", required=True)

    s = sub.add_parser("server", help="the staging server on this PC").add_subparsers(dest="cmd", required=True)
    s.add_parser("up").set_defaults(func=server_up)
    s.add_parser("down").set_defaults(func=server_down)
    s.add_parser("restart").set_defaults(func=lambda a: (server_down(a), server_up(a)))
    s.add_parser("status").set_defaults(func=server_status)
    p = s.add_parser("mail", help="the last mails (verification links)")
    p.add_argument("-n", type=int, default=5)
    p.set_defaults(func=server_mail)
    p = s.add_parser("verify", help="mark an account's email verified")
    p.add_argument("email")
    p.set_defaults(func=lambda a: admin("user", "verify-email", a.email))
    p = s.add_parser("admin", help="run the admin tool against the staging database")
    p.add_argument("rest", nargs=argparse.REMAINDER)
    p.set_defaults(func=lambda a: admin(*a.rest))
    p = s.add_parser("seed-fake", help="fake players, rooms, live games and history (--remove: take them out)")
    p.add_argument("--remove", action="store_true", help="delete the fake accounts and their rows")
    p.add_argument("--include-seed-ranked", action="store_true",
                   help="also give seed_ranked.py's accounts fake friends and matches")
    p.set_defaults(func=server_seed_fake)
    p = s.add_parser("seed-tournaments",
                     help="accounts and tournaments in every state (--remove: take them out)")
    p.add_argument("--remove", action="store_true", help="delete the seeded tournaments and accounts")
    p.add_argument("--me", default="", help="the email of the account that plays every part (default: me@staging.test, made if missing)")
    p.set_defaults(func=server_seed_tournaments)
    p = s.add_parser("seed-connections",
                     help="accounts and tournaments played from the stand-in start.gg and parry.gg")
    p.add_argument("--remove", action="store_true", help="take the seeded accounts and tournaments out again")
    p.add_argument("--me", help="an existing account's email to give every part to (default me@staging.test)")
    p.set_defaults(func=server_seed_connections)
    p = s.add_parser("platforms", help="the stand-in start.gg and parry.gg (fake) or the real test tournaments (real)")
    p.add_argument("which", nargs="?", choices=["fake", "real"])
    p.set_defaults(func=server_platforms)
    p = s.add_parser("seed-linked",
                     help="tournaments linked to the real start.gg and parry.gg test tournaments (after `platforms real`)")
    p.add_argument("--reset", action="store_true", help="take both test brackets there back to the start first")
    p.add_argument("--remove", action="store_true")
    p.add_argument("--me", default="")
    p.set_defaults(func=server_seed_linked)
    p = s.add_parser("reset-db", help="delete the staging database")
    p.add_argument("--yes", action="store_true")
    p.set_defaults(func=server_reset_db)

    for area, build, run_, stop, reset in (("win", win_build, win_run, win_stop, win_reset),
                                           ("mac", mac_build, mac_run, mac_stop, mac_reset)):
        c = sub.add_parser(area, help=f"the {'Windows' if area == 'win' else 'macOS'} client")
        cs = c.add_subparsers(dest="cmd", required=True)
        p = cs.add_parser("build", help="build and package a commit")
        p.add_argument("--ref", default="main", help="commit to build (default main; committed work only)")
        if area == "win":
            p.add_argument("--reuse-dolphin", action="store_true",
                           help="a named stage: the first staging's Dolphin and plugin, not a build of them")
        p.set_defaults(func=build)
        p = cs.add_parser("run", help="start the client against the staging server")
        p.add_argument("--fresh", action="store_true", help="delete the profile first (a fresh install)")
        p.add_argument("--profile", default="a", help="profile name (a second account: --profile b)")
        p.add_argument("--account", help="the staging account it starts logged in to (" + ", ".join(STAGING_ACCOUNTS[:4])
                       + ", ...; none: the profile's own login). Default: the profile's (Windows a Red, b Blue, "
                         "Mac a Yellow, b Green), none with --fresh")
        p.add_argument("--controls", choices=sorted(CONTROLS),
                       help="port 1: the GameCube adapter (EmissaryRecomp: a controller) or the keyboard")
        p.add_argument("--engine", choices=["dolphin", "emissary"],
                       help="what Play plays Project+ with (emissary: the stage's "
                            + ("`emissary build`)" if area == "win" else "`emissary build --mac`)"))
        if area == "win":
            p.add_argument("--brawlback", action="store_true",
                           help="Brawlback crossplay against this stage's stand-in server (`brawlback up`)")
            p.add_argument("--prod", action="store_true",
                           help="this stage's build against PRODUCTION (profile `prod` unless --profile; log in "
                                "by hand with a real account; no staging account, server or shared games)")
        p.set_defaults(func=run_)
        cs.add_parser("stop").set_defaults(func=stop)
        p = cs.add_parser("reset", help="delete a profile (fresh install on the next run)")
        p.add_argument("--profile", default="a")
        p.set_defaults(func=reset)
        if area == "mac":
            cs.add_parser("setup", help="check the Mac's tools (nvm Node 24, Qt) and add the ccache shim"
                          ).set_defaults(func=mac_setup)
        else:
            p = cs.add_parser("test", help="the tests CI's windows-tests job runs, on a commit")
            p.add_argument("--ref", default="main", help="commit to test (default main; committed work only)")
            p.add_argument("--all", action="store_true", help="the slow tests too (#[ignore]; docs/ci.md)")
            p.set_defaults(func=win_test)

    c = sub.add_parser("linux", help="CI's Linux tests in WSL")
    cs = c.add_subparsers(dest="cmd", required=True)
    p = cs.add_parser("test", help="the tests CI's linux job runs (typecheck, page build, vitest, nextest, Dolphin's build) and the server's e2e tests, on a commit")
    p.add_argument("--ref", default="main", help="commit to test (default main; committed work only)")
    p.add_argument("--all", action="store_true", help="the slow tests too (#[ignore]; docs/ci.md)")
    p.set_defaults(func=linux_test)
    p = sub.add_parser("test", help="CI's tests on a commit: `linux test`, then `win test`")
    p.add_argument("--ref", default="main", help="commit to test (default main; committed work only)")
    p.add_argument("--all", action="store_true", help="the slow tests too (#[ignore]; docs/ci.md)")
    p.set_defaults(func=test_both)

    c = sub.add_parser("emissary", help="EmissaryRecomp for this stage's launchers")
    cs = c.add_subparsers(dest="cmd", required=True)
    p = cs.add_parser("build", help="build it with the core of the stage's `win build`, kept as the stage's release")
    p.add_argument("--ref", default="", help="EmissaryRecomp commit (default: config.json emissary_ref)")
    p.add_argument("--jobs", type=int, default=6)
    p.add_argument("--mac", action="store_true",
                   help="build it on the Mac (Apple silicon) with the core of the stage's `mac build`, for `mac run`")
    p.set_defaults(func=emissary_build)

    c = sub.add_parser("brawlback", help="a stand-in for Brawlback's matchmaking, and a player on its client")
    cs = c.add_subparsers(dest="cmd", required=True)
    cs.add_parser("up", help="start the stand-in server").set_defaults(func=brawlback_up)
    cs.add_parser("down").set_defaults(func=brawlback_down)
    cs.add_parser("status").set_defaults(func=brawlback_status)
    p = cs.add_parser("peer", help="a player on Brawlback's own client who searches its queue (Ctrl+C ends)")
    p.add_argument("--player", type=int, default=9, help="the stand-in's test player number (default 9)")
    p.add_argument("--iso", help="Brawl disc image (default: config.json brawl_iso, or the checkout's)")
    p.add_argument("--once", action="store_true", help="leave after one match")
    p.add_argument("--room", choices=["project-plus", "brawl"],
                   help="host a room for this game (Project+, or vanilla Brawl) instead of searching the queue")
    p.add_argument("--password", help="the room's password")
    p.set_defaults(func=brawlback_peer)

    sub.add_parser("status", help="server, builds, profiles, running clients").set_defaults(func=status)
    sub.add_parser("down", help="stop the clients and the server (the database stays)").set_defaults(func=down)
    p = sub.add_parser("destroy", help="remove everything staging made")
    p.add_argument("--yes", action="store_true")
    p.add_argument("--mac", action="store_true", help="also delete ~/code/brawlonline.net/brawl-staging on the Mac")
    p.set_defaults(func=destroy)

    args = ap.parse_args()
    dedupe_path()
    args.func(args)


if __name__ == "__main__":
    main()
