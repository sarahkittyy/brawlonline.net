#!/usr/bin/env python3
"""The Wii's test bench: a console that takes its builds, its account and its matches from the staging server on this PC.

    python tools/wii/bench.py up                    # the server the app talks to, beside staging's (staging.py server up)
    python tools/wii/bench.py publish               # build what changed; the app installs it within seconds, on its home screen
    python tools/wii/bench.py card OUT              # the files for the SD card, once: from then on updates come by themselves
    python tools/wii/bench.py play                  # start the game from here
    python tools/wii/bench.py status | reports
    python tools/wii/bench.py shot picture.png      # what the TV shows
    python tools/wii/bench.py profile --seconds 20  # where the console's time goes, by function
    python tools/wii/bench.py match --ping awful    # a match against a player on this PC with that connection, by itself
    python tools/wii/bench.py home                  # from the game back to the Homebrew Channel
    python tools/wii/bench.py send                  # the app to a Wii that shows the Homebrew Channel
    python tools/wii/bench.py put DIR               # files onto the card of a Wii that shows the Homebrew Channel (card's OUT)

The app and the plugin are the released ones with three differences (BENCH in wii/app, WII_BENCH in game-code): the
server's address, a key of the bench's own, and in the plugin a small thread that lets this PC, and no other, read its
memory and press its buttons (game-code/PPOnline/source/wii/bench.cpp). The update itself is the real one: the same
feed, packages, signature check, HTTPS and installation, so this also tests that. A released app takes nothing from
here, and this one nothing from brawlonline.net.

Everything is in run/staging/wii/ of the main checkout: key and certificates, the feed, what the Wii sent (reports/).
"""
from __future__ import annotations

import argparse
import hashlib
import http.server
import json
import os
import re
import shutil
import socket
import ssl
import struct
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve()
ROOT = HERE.parents[2]
MAIN = Path(subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=ROOT, check=True,
                           capture_output=True, text=True).stdout.strip()).parent
DIR = MAIN / "run" / "staging" / "wii"
FEED, REPORTS, STATE, SEEN, PLAY = DIR / "feed", DIR / "reports", DIR / "state.json", DIR / "seen.json", DIR / "play"
KEY, CERT, CERT_KEY, INCLUDE = DIR / "key.pem", DIR / "cert.pem", DIR / "cert-key.pem", DIR / "include"
TLS_PORT, WIILOAD, WRITER = 18443, 4299, 18444   # WRITER: wii/writer/main.cpp Port
MM_PORT, MM_STATUS = 43214, 43282               # the bench's own matchmaker (matchmaker()), for publish --own-mm
HOST = "brawlonline.net"                        # direct.h `host`: the name its certificate has to have
FIRST = 1000                                    # the bench's numbers start above: nobody takes 1007 for a release
TASK = "BrawlOnlineWiiBench"
VERSION = "0.2.79"

sys.path[:0] = [str(HERE.parent), str(MAIN / "tools" / "staging"), str(ROOT / "harness"), str(ROOT / "tools" / "gamecode")]
import release  # noqa: E402
import staging  # noqa: E402


def say(text: str) -> None:
    print(text, flush=True)


# ---- once: a key and a certificate of the bench's own, and the app's two files with them
def _der(tag: int, body: bytes) -> bytes:
    n = len(body)
    return bytes([tag]) + (bytes([n]) if n < 128 else bytes([0x82]) + struct.pack(">H", n)) + body


def setup() -> dict[str, Any]:
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec
    from cryptography.x509.oid import NameOID
    import datetime
    cfg = staging.load_config()
    for d in (FEED, REPORTS, INCLUDE):
        d.mkdir(parents=True, exist_ok=True)

    def pem(key: Any) -> bytes:
        return key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.TraditionalOpenSSL,
                                 serialization.NoEncryption())

    def point(key: Any) -> bytes:
        return key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint)
    if not KEY.exists():
        KEY.write_bytes(pem(ec.generate_private_key(ec.SECP256R1())))
    if not CERT.exists() or not (INCLUDE / "roots.c").exists():
        ca, leaf = ec.generate_private_key(ec.SECP256R1()), ec.generate_private_key(ec.SECP256R1())
        name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "Brawl Online Wii bench")])
        start = datetime.datetime(2020, 1, 1)   # (a console's clock can be years behind)

        def cert(subject: x509.Name, key: Any, is_ca: bool) -> x509.CertificateBuilder:
            return (x509.CertificateBuilder().subject_name(subject).issuer_name(name).public_key(key.public_key())
                    .serial_number(x509.random_serial_number()).not_valid_before(start)
                    .not_valid_after(datetime.datetime(2045, 1, 1))
                    .add_extension(x509.BasicConstraints(is_ca, None), critical=True))
        root = cert(name, ca, True).sign(ca, hashes.SHA256())
        site = cert(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, HOST)]), leaf, False).add_extension(
            x509.SubjectAlternativeName([x509.DNSName(HOST)]), critical=False).sign(ca, hashes.SHA256())
        CERT_KEY.write_bytes(pem(leaf))
        CERT.write_bytes(site.public_bytes(serialization.Encoding.PEM))

        def array(b: bytes) -> str:
            return "{" + ",".join(map(str, b)) + "}"
        (INCLUDE / "roots.c").write_text(
            '#include "bearssl.h"\n'
            f"static unsigned char dn[]={array(root.subject.public_bytes())};\n"
            f"static unsigned char q[]={array(point(ca))};\n"
            "const br_x509_trust_anchor wii_roots[1]={{{dn,sizeof dn},BR_X509_TA_CA,"
            "{BR_KEYTYPE_EC,{.ec={BR_EC_secp256r1,q,sizeof q}}}}};\nconst unsigned wii_root_count=1;\n", newline="\n")
    key = serialization.load_pem_private_key(KEY.read_bytes(), None)
    header = (f"#pragma once\n// Written by tools/wii/bench.py.\n#define BENCH_ADDRESS {address(cfg)}\n#define BENCH_TLS_PORT {TLS_PORT}\n"
              f'#define BENCH_SITE "{site_of(cfg)}"\nstatic const unsigned char ReleasePublic[65]={{{",".join(map(str, point(key)))}}};\n')
    file = INCLUDE / "bench_server.h"
    if not file.exists() or file.read_text() != header:
        file.write_text(header, newline="\n")
    os.environ.pop("WII_SIGNING_KEY", None)
    os.environ["WII_SIGNING_KEY_FILE"] = str(KEY)
    release.public_key = lambda: point(key)
    return cfg


def address(cfg: dict[str, Any]) -> str:
    return "0x" + socket.inet_aton(cfg["lan_ip"]).hex().upper()


def site_of(cfg: dict[str, Any]) -> str:
    return f"{cfg['lan_ip']}:{cfg['accounts_port']}"


def state() -> dict[str, Any]:
    return {"app": FIRST, "game": FIRST, **(json.loads(STATE.read_text()) if STATE.exists() else {})}


# ---- the server: what brawlonline.net is to a released app
class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = 30
    accounts = 0

    def log_message(self, *a: Any) -> None:
        say(f"{time.strftime('%X')} {self.client_address[0]} {a[1]} {a[2]}" if len(a) == 4 else f"{self.client_address[0]} {a[0] % a[1:]}")

    def reply(self, status: int, body: bytes, kind: str = "application/octet-stream") -> None:
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)
        self.close_connection = True

    def do_GET(self) -> None:
        self.answer(b"")

    def do_POST(self) -> None:
        self.answer(self.rfile.read(min(int(self.headers.get("Content-Length") or 0), 1 << 23)))

    do_PUT = do_POST                            # a bug report's logs

    def answer(self, body: bytes) -> None:
        folder, _, name = self.path.rpartition("/")
        agent = re.fullmatch(r"brawl-online-wii/(\d+)", self.headers.get("User-Agent") or "")
        if agent:
            SEEN.write_text(json.dumps({"address": self.client_address[0], "app": int(agent[1]), "at": time.time()}))
        if folder == "/updates/launcher" and re.fullmatch(r"latest-wii\.yml|wii-(app|game)-\d+\.bw[cg]", name):
            file = FEED / name
            if not file.is_file():
                return self.reply(404, b"")
            data = file.read_bytes()
            if name.endswith(".yml") and PLAY.exists():
                data += b"play: 1\n"
            return self.reply(200, data)
        if folder == "/bench" and re.fullmatch(r"[a-z.-]{1,20}", name) and self.command == "POST":
            if name == "starting":
                PLAY.unlink(missing_ok=True)
            else:
                (REPORTS / f"{time.strftime('%m%d-%H%M%S')}-{name}").write_bytes(body)
            return self.reply(200, b"{}", "application/json")
        if folder.startswith("/v1"):
            ask = urllib.request.Request(f"http://127.0.0.1:{self.accounts}{self.path}", data=None if self.command == "GET" else body,
                                         method=self.command, headers={k: v for k, v in self.headers.items()
                                                                       if k.lower() in ("content-type", "authorization", "accept", "user-agent", "x-upload-token")})
            try:
                with urllib.request.urlopen(ask, timeout=20) as r:
                    return self.reply(r.status, r.read(), "application/json")
            except urllib.error.HTTPError as e:
                return self.reply(e.code, e.read(), "application/json")
            except OSError:
                return self.reply(502, b"{}", "application/json")
        return self.reply(404, b"")


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    tls: ssl.SSLContext

    def finish_request(self, request: Any, client_address: Any) -> None:
        # The handshake in the connection's own thread: a console that only knocks (connection.h) holds up nobody.
        request.settimeout(20)
        with self.tls.wrap_socket(request, server_side=True) as s:
            super().finish_request(s, client_address)

    def handle_error(self, request: Any, client_address: Any) -> None:
        e = sys.exc_info()[1]
        if not isinstance(e, (ssl.SSLError, OSError)):
            super().handle_error(request, client_address)


def end_matchmaker() -> None:
    """Stops the mm that runs, if it is still ours. The server starts the next one: a run asks for that when nothing of
    the last run may count (2V2 holds four players apart for ten minutes after one of them failed to connect)."""
    here, note = DIR / "mm" / "mm.exe", DIR / "mm" / "pid"
    if note.exists():
        subprocess.run(["powershell", "-NoProfile", "-Command", f"Get-Process -Id {int(note.read_text())} -ErrorAction SilentlyContinue | "
                        f"Where-Object Path -eq '{here}' | Stop-Process -Force -PassThru | Wait-Process"], capture_output=True)


def twos_stages(only: list[int] | None = None) -> None:
    """The matchmaker's stage lists, for its next start: the repository's, 2V2's as given."""
    lists = json.loads((ROOT / "server" / "config" / "rulesets.json").read_text(encoding="utf-8"))
    if only:
        lists["twos"]["stages"] = only
    (DIR / "mm" / "rulesets.json").write_text(json.dumps(lists), encoding="utf-8")


def fresh_matchmaker() -> None:
    note = DIR / "mm" / "pid"
    was = note.read_text() if note.exists() else ""
    end_matchmaker()
    for _ in range(100):
        time.sleep(0.1)
        if note.exists() and note.read_text() not in ("", was):
            try:
                socket.create_connection(("127.0.0.1", MM_STATUS), 1).close()
                return
            except OSError:
                pass
    raise SystemExit("The mm did not start again: bench.py down, then up")


def matchmaker(cfg: dict[str, Any]) -> None:
    """This checkout's mm beside staging's, with staging's accounts, for a plugin made with `publish --own-mm`: scripted
    doubles start it again and give it their own stages, which staging's players must not notice. Rooms and searches are
    in one mm only, so a Wii on this one meets nobody who plays on staging. Started again whenever it ends."""
    built = ROOT / "server" / "target" / "debug" / "mm.exe"
    here, note = DIR / "mm" / "mm.exe", DIR / "mm" / "pid"
    here.parent.mkdir(parents=True, exist_ok=True)
    end_matchmaker()                            # the last one's
    if not built.exists():
        say("No mm of this checkout (cargo build -p mm in server/): no matches")
        return
    shutil.copy2(built, here)                   # the next build replaces the other
    twos_stages()
    env = {**staging.server_env(cfg), "MM_RULESETS_FILE": str(DIR / "mm" / "rulesets.json"), "MM_LISTEN": f"0.0.0.0:{MM_PORT}", "MM_STATUS_LISTEN": f"127.0.0.1:{MM_STATUS}"}

    def keep() -> None:
        while True:
            with open(DIR / "mm" / "mm.log", "ab") as log:
                p = subprocess.Popen([str(here)], cwd=here.parent, env=env, stdout=log, stderr=subprocess.STDOUT, creationflags=0x08000000)
            note.write_text(str(p.pid))
            say(f"mm on {MM_PORT}, pid {p.pid}")
            p.wait()
            time.sleep(1)
    threading.Thread(target=keep, daemon=True).start()


def serve() -> None:
    cfg = setup()
    matchmaker(cfg)
    Site.accounts = cfg["accounts_port"]
    server = Server(("0.0.0.0", TLS_PORT), Site)
    server.tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    server.tls.load_cert_chain(CERT, CERT_KEY)
    say(f"serving on {cfg['lan_ip']}:{TLS_PORT}")
    server.serve_forever()


def serving() -> bool:
    try:
        socket.create_connection(("127.0.0.1", TLS_PORT), 1).close()
        return True
    except OSError:
        return False


def up() -> None:
    cfg = setup()
    if not staging.accounts_healthy(cfg):
        raise SystemExit("Staging is not running: python tools/staging/staging.py server up")
    if not serving():
        # A task of its own: it outlives the window or the session that started it. python.exe is what Windows' firewall lets in.
        command = f'conhost.exe --headless "{sys.executable}" "{HERE}" serve --log'
        subprocess.run(["schtasks", "/Create", "/F", "/TN", TASK, "/SC", "ONCE", "/ST", "00:00", "/IT", "/TR", command],
                       check=True, capture_output=True)
        subprocess.run(["schtasks", "/Run", "/TN", TASK], check=True, capture_output=True)
        for _ in range(50):
            if serving():
                break
            time.sleep(0.2)
        else:
            raise SystemExit(f"The server did not start: {DIR / 'serve.log'}")
    status()


def down() -> None:
    subprocess.run(["schtasks", "/End", "/TN", TASK], capture_output=True)
    pid = staging.port_owners().get(("TCP", TLS_PORT))
    if pid and (staging.process_name(pid) or "").lower().startswith("python"):
        staging.kill_tree(pid)


# ---- builds
def wsl_path(p: Path) -> str:
    p = p.resolve()
    return f"/mnt/{p.drive[0].lower()}{p.as_posix()[2:]}"


def wsl(*args: str) -> None:
    out = subprocess.run(["wsl", "-d", os.environ.get("BENCH_WSL", "Arch"), "bash", wsl_path(HERE.with_name("bench_build.sh")), *args],
                         capture_output=True, text=True, encoding="utf-8", errors="replace")
    if out.returncode:
        raise SystemExit(out.stdout + out.stderr)
    if out.stdout.strip():
        say(out.stdout.strip())


def sources(*paths: Path) -> str:
    h = hashlib.sha256()
    for root in paths:
        for f in sorted(root.rglob("*") if root.is_dir() else [root]):
            if f.is_file():
                h.update(f.relative_to(root).as_posix().encode() + b"\0" + f.read_bytes())
    return h.hexdigest()


def publish(force: bool = False, own_mm: bool = False) -> None:
    cfg = setup()
    was = state()
    now = dict(was, mm=MM_PORT if own_mm else cfg["mm_port"])      # the port that is in the plugin
    app_from = sources(ROOT / "wii", ROOT / "game-code/PPOnline/include", INCLUDE)
    newer = force or app_from != was.get("app_from") or not (FEED / f"wii-app-{was['app']}.bwc").exists()
    built = DIR / "build"
    say("building " + ("the plugin and the app..." if newer else "the plugin..."))
    with ThreadPoolExecutor(2) as both:
        game_built = both.submit(wsl, "game", wsl_path(ROOT), wsl_path(built), VERSION, address(cfg), str(now["mm"]), site_of(cfg))
        if newer:
            now["app"], now["app_from"] = was["app"] + 1, app_from
            both.submit(wsl, "app", wsl_path(ROOT), wsl_path(built), str(now["app"]), wsl_path(INCLUDE)).result()
        game_built.result()
    if newer:
        (FEED / f"wii-app-{now['app']}.bwc").write_bytes(release.sign(release.APP, now["app"], (built / "boot.dol").read_bytes()))
    game = (built / "PPOnline.rel").read_bytes()
    old = FEED / f"wii-game-{was['game']}.bwg"
    if force or not old.exists() or old.read_bytes()[72:] != game:
        now["game"] += 1
        (FEED / f"wii-game-{now['game']}.bwg").write_bytes(release.sign(release.GAME, now["game"], game))
        names = DIR / "names" / str(now["game"])
        names.mkdir(parents=True, exist_ok=True)
        for f in [*built.glob("PPOnline*.elf"), built / "PPOnline.rel"]:
            shutil.copy2(f, names)
    # The feed last: it never names a package that isn't there.
    new = FEED / "latest.new"
    new.write_text(release.Feed(VERSION, now["app"], now["game"]).text(), newline="\n")
    new.replace(FEED / "latest-wii.yml")
    STATE.write_text(json.dumps(now, indent=1))
    for kind, number in (("app", now["app"]), ("game", now["game"])):
        for f in FEED.glob(f"wii-{kind}-*"):
            if int(re.findall(r"\d+", f.name)[0]) < number - 4:
                f.unlink()
    say(", ".join(f"{k} {now[k]}" + (" (new)" if now[k] != was[k] else " (as it was)") for k in ("app", "game")) + f", matchmaker on {now['mm']}")


# ---- the card
def profile(user: dict[str, Any]) -> bytes:
    """bo-player.bin (player_profile.h) of an account's user.json."""
    body = struct.pack(">4s64s256s9s61s42s", b"BWA1", user["uid"].encode(), user["playKey"].encode(), user["connectCode"].encode(),
                       user["displayName"].encode(), b"Project+:" + b"0" * 32)
    return body + struct.pack(">I", zlib.crc32(body))


ASKED: dict[str, dict[str, Any]] = {}


def user_json(cfg: dict[str, Any], account: str) -> dict[str, Any]:
    if account not in ASKED:
        ASKED[account] = ask_user_json(cfg, account)
    return ASKED[account]


def ask_user_json(cfg: dict[str, Any], account: str) -> dict[str, Any]:
    """What a client is given of this staging account. Its session is kept for the next run: signing in every time runs
    into the server's limit."""
    note = DIR / "sessions.json"

    def ask(token: str) -> dict[str, Any]:
        request = urllib.request.Request(f"http://127.0.0.1:{cfg['accounts_port']}/v1/me/user-json", headers={"Authorization": f"Bearer {token}"})
        for left in (5, 4, 3, 2, 1, 0):         # this PC's own connections stall or drop at times
            try:
                with urllib.request.urlopen(request, timeout=3) as r:
                    return json.load(r)
            except urllib.error.HTTPError:
                raise
            except OSError:
                if not left:
                    raise
        raise AssertionError
    kept = json.loads(note.read_text()) if note.exists() else {}
    if account in kept:
        try:
            return ask(kept[account])
        except urllib.error.HTTPError as e:
            if e.code != 401:                   # that session is over
                raise
    login = staging.account_login(cfg, account)
    if not login:
        raise SystemExit(f"Could not sign in to the staging account {account}")
    note.write_text(json.dumps({**(json.loads(note.read_text()) if note.exists() else {}), account: login["token"]}))
    return ask(login["token"])


def card(out: Path, account: str) -> None:
    cfg, now = setup(), state()
    app = release.verify((FEED / f"wii-app-{now['app']}.bwc").read_bytes(), release.APP, now["app"])
    game = (FEED / f"wii-game-{now['game']}.bwg").read_bytes()
    release.verify(game, release.GAME, now["game"])
    files = release.card_files(now["app"], app, now["game"], game, True)
    if account:
        files["Project+/pf/plugins/bo-player.bin"] = profile(user_json(cfg, account))
    for name, data in files.items():
        (out / name).parent.mkdir(parents=True, exist_ok=True)
        (out / name).write_bytes(data)
    say(f"app {now['app']}, game {now['game']}, {len(files)} files in {out}")


# ---- the console
def console_address(given: str | None = None) -> str:
    if given:
        return given
    if not SEEN.exists():
        raise SystemExit("No Wii has asked for updates yet: open Brawl Online for Wii on it, or give --wii ADDRESS")
    return str(json.loads(SEEN.read_text())["address"])


def link(given: str | None = None) -> Any:
    from ppharness.wii_console import WiiConsole
    return WiiConsole(console_address(given)).open()


def play() -> None:
    PLAY.write_text("")
    say("Asked for. The app starts the game at its next look, within ten seconds of its home screen.")
    for _ in range(150):
        if not PLAY.exists():
            return say("The game starts.")
        time.sleep(0.2)
    PLAY.unlink(missing_ok=True)                # not at some later time, when nobody expects it
    raise SystemExit("The app did not ask: is it on its home screen?")


def send(given: str | None, dol: Path | None = None, wait: float = 60) -> None:
    """The Homebrew Channel's own protocol (wiiload): it runs what it is sent. It is asked for `wait` seconds."""
    data = (dol or DIR / "build" / "boot.dol").read_bytes()
    packed = zlib.compress(data, 9)
    name = b"sd:/apps/brawl-wii-check/boot.dol\0"
    to, end = (console_address(given), WIILOAD), time.time() + wait
    while True:                                 # its network takes a while to come up
        try:
            s = socket.create_connection(to, 5)
            break
        except OSError as e:
            if time.time() > end:
                raise SystemExit(f"{to[0]} does not answer: is the Homebrew Channel open there? ({e})") from None
            time.sleep(1)
    with s:
        s.sendall(b"HAXX" + bytes((0, 5)) + struct.pack(">HII", len(name), len(packed), len(data)))
        for i in range(0, len(packed), 4096):
            s.sendall(packed[i:i + 4096])
        s.sendall(name)
    say("Sent.")


def pack(folder: Path) -> bytes:
    """A card's files for wii/writer. The app's lag switch stays as it is on the card."""
    files = {f.relative_to(folder).as_posix(): f.read_bytes() for f in sorted(folder.rglob("*")) if f.is_file() and f.name != "lag.bin"}
    if f"{release.FOLDER}/installed.bin" not in files:
        raise SystemExit(f"{folder}: no {release.FOLDER}/installed.bin")
    out = b"BOPK" + struct.pack(">I", len(files))
    for name, data in files.items():
        out += struct.pack(">II", len(name), len(data)) + name.encode() + data
    return out


def put(given: str | None, folder: Path, wait: float = 60) -> None:
    """The card's files over the network: a player's build to the bench's console, or the bench's back (`card`)."""
    built = DIR / "build"
    built.mkdir(parents=True, exist_ok=True)
    (built / "card.pack").write_bytes(pack(folder))
    wsl("writer", wsl_path(ROOT), wsl_path(built), wsl_path(built / "card.pack"))
    send(given, built / "writer.dol", wait)
    to, end, told = (console_address(given), WRITER), time.time() + 90, b""
    while not told:                             # it writes first, then starts its network
        try:
            with socket.create_connection(to, 3) as s:
                s.settimeout(10)
                while part := s.recv(4096):
                    told += part
        except OSError:
            if time.time() > end:
                raise SystemExit("The Wii did not say what it did: its TV does.") from None
            time.sleep(1)
    say(told.decode(errors="replace").strip())
    if not told.rstrip().endswith(b"done"):
        raise SystemExit(1)


def crashes(c: Any) -> bool:
    """Says where a thread of the game crashed, if one did (bench.cpp, crashed)."""
    if not (n := c.state()["faults"]):
        return False
    from bench_profile import Names
    names = Names(c, DIR)
    which, pc, lr, dar, dsisr, *_regs = c.fault

    def at(a: int) -> str:
        return f"{a:08x} {' '.join(names(a))}"
    say(f"CRASHED {n} times, the last: error {which}, address {dar:08x} (dsisr {dsisr:08x})\n  in {at(pc)}\n  from {at(lr)}")
    for a in c.fault[9:]:
        if a:
            say(f"  from {at(a)}")
    say("  `bench.py home` still works.")
    return True


def status() -> None:
    now = state()
    say(f"server    {'running' if serving() else 'stopped'}  port {TLS_PORT}   log {DIR / 'serve.log'}")
    say(f"feed      app {now['app']}, game {now['game']}")
    if SEEN.exists():
        seen = json.loads(SEEN.read_text())
        say(f"Wii       {seen['address']}, app {seen['app']}, last asked {time.time() - seen['at']:.0f} s ago")
        try:
            c = link()
            say(f"          in the game, {c.scene()}")
            crashes(c)
        except Exception:
            say("          not in the game")


def reports() -> None:
    for kind in ("start.txt", "bo-net.txt", "game.txt", "card.txt", "update.txt"):
        for f in sorted(REPORTS.glob(f"*-{kind}"))[-1:]:
            say(f"---- {f.name}\n{f.read_text(errors='replace').strip()}")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = {n: sub.add_parser(n) for n in ("up", "down", "serve", "publish", "card", "play", "status", "reports", "shot", "profile",
                                        "match", "home", "send", "put")}
    s["serve"].add_argument("--log", action="store_true", help="write to serve.log")
    s["publish"].add_argument("--force", action="store_true", help="new numbers even when nothing changed")
    s["publish"].add_argument("--own-mm", action="store_true", help="the plugin plays through the bench's own matchmaker, not staging's: "
                              "for match --twos. Rooms made on staging are not found there")
    s["card"].add_argument("out", type=Path)
    s["card"].add_argument("--account", default="Orange", help="the staging account it is signed in to ('' for none)")
    s["put"].add_argument("folder", type=Path)
    s["shot"].add_argument("out", type=Path)
    s["profile"].add_argument("--seconds", type=float, default=20)
    s["profile"].add_argument("--rate", type=int, default=2000, help="looks a second")
    s["profile"].add_argument("--lines", type=int, default=40)
    s["match"].add_argument("--ping", default="typical", help="a preset of ppharness/netsim.py, or milliseconds")
    s["match"].add_argument("--seconds", type=float, default=60)
    s["match"].add_argument("--account", default="Cyan", help="the staging account of the player on this PC")
    s["match"].add_argument("--dolphin", help="the PC's Dolphin (default: this checkout's)")
    s["match"].add_argument("--profile", action="store_true", help="and where the console's time goes meanwhile")
    s["match"].add_argument("--trial", help="DEPTH[,EVERY]: go back that many frames every so many, though nothing was wrong, "
                            "and say what it cost (rb_match.inc, Trial)")
    s["match"].add_argument("--stages", help="0x01,0x21,...: a game of --seconds on each of these, one after the other, and what it costs")
    s["match"].add_argument("--twos", action="store_true", help="2V2: the Wii and three players on this PC, found by the queue; --games games")
    s["match"].add_argument("--games", type=int, default=3)
    s["match"].add_argument("--force", type=int, default=0, help="1: no rollback, N: at most N-1 frames ahead, whatever they cost (rb_stats.h)")
    s["match"].add_argument("--ranked", action="store_true", help="a whole Ranked set, found by the queue: characters, strikes and bans, "
                            "three games, the rating")
    s["match"].add_argument("--stay", action="store_true", help="the Wii is played by hand: this only plays the opponent")
    for n in ("shot", "profile", "match", "home", "send", "put"):
        s[n].add_argument("--wii", help="its address (default: the last that asked for updates)")
    a = ap.parse_args()
    if a.cmd == "serve":
        if a.log:
            DIR.mkdir(parents=True, exist_ok=True)
            sys.stdout = sys.stderr = open(DIR / "serve.log", "a", buffering=1, encoding="utf-8")  # noqa: SIM115
        serve()
    elif a.cmd == "publish":
        publish(a.force, a.own_mm)
    elif a.cmd == "card":
        card(a.out, a.account)
    elif a.cmd == "send":
        send(a.wii)
    elif a.cmd == "put":
        put(a.wii, a.folder)
    elif a.cmd == "shot":
        link(a.wii).screenshot(a.out.resolve())
        say(str(a.out.resolve()))
    elif a.cmd == "home":
        link(a.wii).leave()
    elif a.cmd == "profile":
        import bench_profile
        say(bench_profile.run(link(a.wii), DIR, a.seconds, a.rate, a.lines))
    elif a.cmd == "match":
        venv = MAIN / ".venv" / "Scripts" / "python.exe"
        try:
            import pytest  # noqa: F401  (the steps are the tests')
        except ImportError:
            if not venv.exists() or os.environ.get("BENCH_VENV"):
                raise
            sys.exit(subprocess.run([str(venv), str(HERE), *sys.argv[1:]], env={**os.environ, "BENCH_VENV": "1"}).returncode)
        sys.modules["bench"] = sys.modules["__main__"]
        import bench_match
        bench_match.run(a)
    else:
        {"up": up, "down": down, "play": play, "status": status, "reports": reports}[a.cmd]()


if __name__ == "__main__":
    main()
