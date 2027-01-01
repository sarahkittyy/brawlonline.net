"""What the Wii downloads: built, compared with what is published, signed, and laid out for the server.

    python tools/wii/release.py build --version 0.2.80 --bearssl DIR --out OUT
    python tools/wii/release.py pack  --version 0.2.80 --app boot.dol --game PPOnline.rel --out OUT   (built already)
    python tools/wii/release.py check OUT

A Wii has two files of ours: the app (boot.dol) and the game plugin (PPOnline.rel). Most releases of the launcher
change neither. `build` makes both as they were made for the release that is published (the same version and number
in them) and compares the bytes: the same bytes, and there is nothing for a Wii to download, whatever the commits
changed. Else the changed one is built again under the new version and its next number, and signed.

OUT gets, when something changed:
    latest-wii.yml        version: the release the game plugin is from (mm turns older ones away), app: and game: numbers
    wii-app-<n>.bwc       product, number, signature, boot.dol
    wii-game-<n>.bwg      product, number, signature, PPOnline.rel
    BrawlOnline-Wii.zip   the files to unpack over Project+'s Wii SD card
    BrawlOnline-Wii-Stock-Lag.zip   the same with the app's "Less input lag" off
`pp-release wii OUT` publishes them. The signature is ECDSA P-256 over product, number and bytes; the app has the
public half (wii/app/release_key.h). The private one (PEM) is WII_SIGNING_KEY, or the file WII_SIGNING_KEY_FILE.

--app-only leaves the plugin as published: for a change to the app alone, which is no release of the launcher.
--wii-only builds both with no release of the launcher (the branch wii-release, .github/workflows/wii-push.yml): a changed
plugin gets its next number and keeps the published `version`, so mm turns nobody away who doesn't have it yet.
--test makes only the two zips, for a card to try before that (tools/wii/try_card.py): both files are built, with the
published version and numbers, so the card takes the next release like any other.
WII_APP_IMAGE builds the app in that Docker image (devkitPPC with libogc and libfat) rather than the one installed.
"""
from __future__ import annotations

import argparse
import hashlib
import hmac
import io
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FEED = "https://brawlonline.net/updates/launcher"
FOLDER = "apps/brawl-wii-check"                 # the app's on the card (main.cpp `root`)
PLUGIN = "Project+/pf/plugins/PPOnline.rel"
MAX = 4 * 1024 * 1024 - 64                      # wire.h Max
APP, GAME = b"BWC1", b"BWG1"
NAMES = {APP: "wii-app-{}.bwc", GAME: "wii-game-{}.bwg"}
ZIPS = {"BrawlOnline-Wii.zip": True, "BrawlOnline-Wii-Stock-Lag.zip": False}
# direct.h `channel`: finds a damaged card, no secret.
ENVELOPE = b"Brawl Online Wii envelope".ljust(32, b"\0")


# ---- signatures
def public_key() -> bytes:
    text = (ROOT / "wii/app/release_key.h").read_text(encoding="utf-8")
    point = bytes(int(n) for n in re.findall(r"\d+", text[text.index("]={") + 3:]))
    if len(point) != 65 or point[0] != 4:
        raise SystemExit("wii/app/release_key.h: no P-256 point")
    return point


def openssl(*args: str, data: bytes | None = None) -> bytes:
    return subprocess.run([os.environ.get("OPENSSL", "openssl"), *args], input=data, check=True, stdout=subprocess.PIPE).stdout


def _raw(der: bytes) -> bytes:
    """r and s of a DER signature, 32 bytes each."""
    out, at = b"", 2
    for _ in range(2):
        n = der[at + 1]
        out += der[at + 2:at + 2 + n].lstrip(b"\0").rjust(32, b"\0")
        at += 2 + n
    return out


def _der(raw: bytes) -> bytes:
    body = b""
    for part in (raw[:32], raw[32:]):
        part = part.lstrip(b"\0") or b"\0"
        part = (b"\0" + part) if part[0] & 0x80 else part
        body += bytes((2, len(part))) + part
    return bytes((0x30, len(body))) + body


def sign(product: bytes, number: int, data: bytes) -> bytes:
    """The package a Wii downloads."""
    if not 256 <= len(data) <= MAX:
        raise SystemExit(f"{product.decode()}: {len(data)} bytes")
    head = product + struct.pack(">I", number)
    with tempfile.TemporaryDirectory() as tmp:
        key = Path(os.environ.get("WII_SIGNING_KEY_FILE", ""))
        if os.environ.get("WII_SIGNING_KEY"):
            key = Path(tmp) / "key.pem"
            key.touch(0o600)
            key.write_text(os.environ["WII_SIGNING_KEY"])
        if not key.is_file():
            raise SystemExit("No key: set WII_SIGNING_KEY or WII_SIGNING_KEY_FILE")
        package = head + _raw(openssl("dgst", "-sha256", "-sign", str(key), data=head + data)) + data
    verify(package, product, number)
    return package


def verify(package: bytes, product: bytes, number: int) -> bytes:
    """The bytes in a package, if the key in the app accepts it."""
    if len(package) < 72 + 256 or package[:4] != product or struct.unpack(">I", package[4:8])[0] != number:
        raise SystemExit(f"Not {product.decode()} {number}")
    with tempfile.TemporaryDirectory() as tmp:
        pub, sig = Path(tmp) / "pub.der", Path(tmp) / "sig.der"
        pub.write_bytes(bytes.fromhex("3059301306072a8648ce3d020106082a8648ce3d030107034200") + public_key())
        sig.write_bytes(_der(package[8:72]))
        try:
            openssl("dgst", "-sha256", "-keyform", "DER", "-verify", str(pub), "-signature", str(sig), data=package[:8] + package[72:])
        except subprocess.CalledProcessError:
            raise SystemExit(f"{product.decode()} {number}: not signed by the key in wii/app/release_key.h") from None
    return package[72:]


def envelope(package: bytes) -> bytes:
    """A package as the app keeps it on the card (game.h: game.bwg)."""
    body = b"BWR1" + package[4:8] + bytes(8) + struct.pack(">I", len(package) - 8) + package[8:]
    return body + hmac.digest(ENVELOPE, body, "sha256")


# ---- the feed
class Feed:
    def __init__(self, version: str = "", app: int = 0, game: int = 0) -> None:
        self.version, self.app, self.game = version, app, game

    @classmethod
    def parse(cls, text: str) -> "Feed":
        got = dict(re.findall(r"^(\w+): *'?([\w.]+)'?\s*$", text, re.M))
        if not re.fullmatch(r"\d+\.\d+\.\d+", got.get("version", "")):
            raise SystemExit("latest-wii.yml: no version")
        return cls(got["version"], int(got["app"]), int(got["game"]))

    def text(self) -> str:
        return (f"version: {self.version}\napp: {self.app}\ngame: {self.game}\n")


def fetch(source: str, name: str) -> bytes | None:
    """A published file, from the feed's address or a folder."""
    if not source.startswith("http"):
        p = Path(source) / name
        return p.read_bytes() if p.is_file() else None
    try:
        with urllib.request.urlopen(urllib.request.Request(f"{source}/{name}", headers={"User-Agent": "brawl-online-wii-release"}), timeout=60) as r:
            return r.read(MAX + 73)
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None
        raise


# ---- the builds
def player_env(**more: str) -> dict[str, str]:
    """The environment of a player's build: nothing that makes one for a test server or the test bench, whose PC may
    control the console (tools/wii/bench.py), even when it is set where this runs. CI's locale: make lists the sources,
    and so links them, in the locale's order."""
    return {k: v for k, v in os.environ.items() if k not in ("WII_LOCAL", "BENCH") and not k.startswith("WII_BENCH")} | {"LC_ALL": "C.UTF-8"} | more


def build_game(version: str) -> bytes:
    env = player_env(WII_NATIVE="1", WII_PLAYER="1", WII_STAGING="0", WII_VERSION=version)
    code = ROOT / "game-code"
    for module in code.glob("PPOnline*/"):
        shutil.rmtree(module / "build", ignore_errors=True)      # the desktop plugin's objects have other flags
    subprocess.run(["bash", "build.sh"], cwd=code, env=env, check=True, stdout=subprocess.DEVNULL)
    return (code / "PPOnline/PPOnline.rel").read_bytes()


def build_app(number: int, bearssl: str, work: Path) -> bytes:
    env = player_env(APP=str(number), BEARSSL=bearssl)
    command = ["bash", str(ROOT / "wii/app/build.sh"), str(work)]
    if image := os.environ.get("WII_APP_IMAGE"):
        user = ["--user", f"{os.getuid()}:{os.getgid()}"] if hasattr(os, "getuid") else []
        command = ["docker", "run", "--rm", "--network", "none", *user, "-e", f"APP={number}", "-e", "BEARSSL=/bearssl",
                   "-v", f"{ROOT}:/src:ro", "-v", f"{Path(bearssl).resolve()}:/bearssl:ro", "-v", f"{work.resolve()}:/out",
                   image, "bash", "/src/wii/app/build.sh", "/out"]
    subprocess.run(command, env=env, check=True)
    return (work / "boot.dol").read_bytes()


# In every build for the test bench and in no other: the app's reports to it, and the name in its certificate (bench.py).
BENCH = (b"/bench/", b"Brawl Online Wii bench")


def check_game(data: bytes) -> None:
    # A bench build has the PC's address in place of mm's name (mmlink.cpp).
    if data[:4] != bytes.fromhex("00005051") or b"plugins/bo-player.bin" not in data or b"mm.brawlonline.net" not in data or b"127.0.0.1" in data:
        raise SystemExit("PPOnline.rel is not a player's build for the Wii")


def check_app(data: bytes) -> None:
    if b"brawlonline.net" not in data or any(mark in data for mark in BENCH):
        raise SystemExit("boot.dol is not a player's build for the Wii")


# ---- the card
def meta(app: int) -> str:
    return ('<?xml version="1.0" encoding="UTF-8"?>\n<app version="1"><name>Brawl Online for Wii</name>'
            '<coder>Brawl Online by sarahkittyy / Wii port by Hero88go and Seimy</coder>'
            f'<version>{app}</version><short_description>Rollback for P+!</short_description>'
            '<long_description>Rollback for P+!</long_description>'
            '<ahb_access/></app>\n')


def icon() -> bytes:
    """The Homebrew Channel picture inside the app (check_icon.h)."""
    text = (ROOT / "wii/app/check_icon.h").read_text(encoding="utf-8")
    return bytes(int(h, 16) for h in re.findall(r"\\x([0-9A-Fa-f]{2})", text))


def card_files(app: int, app_data: bytes, game: int, game_package: bytes, less_lag: bool) -> dict[str, bytes]:
    """The files of ours on a card, by path. `less_lag`: how the app's switch starts."""
    return {
        f"{FOLDER}/boot.dol": app_data,
        f"{FOLDER}/meta.xml": meta(app).encode(),
        f"{FOLDER}/icon.png": icon(),
        f"{FOLDER}/installed.bin": struct.pack(">I", app),
        f"{FOLDER}/game.bwg": envelope(game_package),
        f"{FOLDER}/game.ver": struct.pack(">I", game),
        f"{FOLDER}/lag.bin": b"ON 1" if less_lag else b"OFF1",
        f"{FOLDER}/LICENSE.txt": (ROOT / "wii/LICENSE").read_bytes(),
        PLUGIN: game_package[72:],
    }


def write_zip(path: Path, files: dict[str, bytes]) -> None:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name in sorted(files):
            info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            # The game passes over a plugin without the archive flag. Explorer sets it only as a zip made on DOS says.
            info.create_system, info.external_attr = 0, 0x20
            z.writestr(info, files[name])
    path.write_bytes(buf.getvalue())


# ---- the release
def write_zips(out: Path, feed: Feed, app_data: bytes, game_package: bytes) -> None:
    for name, less_lag in ZIPS.items():
        write_zip(out / name, card_files(feed.app, app_data, feed.game, game_package, less_lag))


def test_card(source: str, out: Path, app_of, game_of) -> Feed:
    """The zips alone, with the published numbers: no feed and no packages, so nothing here can be published."""
    text = fetch(source, "latest-wii.yml")
    if not text:
        raise SystemExit("Nothing is published for the Wii yet")
    feed = Feed.parse(text.decode())
    game, app = game_of(feed.version), app_of(feed.app)
    check_game(game)
    check_app(app)
    out.mkdir(parents=True, exist_ok=True)
    write_zips(out, feed, app, sign(GAME, feed.game, game))
    print(f"test card: app {feed.app}, game {feed.game}, from {feed.version}, as published")
    return feed


def release(version: str | None, source: str, out: Path, app_of, game_of) -> Feed | None:
    """`app_of(number)` and `game_of(version)` build; `game_of` None keeps the published plugin. `version` None: the
    published one. None: a Wii has nothing to download."""
    text = fetch(source, "latest-wii.yml")
    if version is None:
        if not text:
            raise SystemExit("Nothing is published for the Wii yet: the next release of the launcher brings both")
        version = Feed.parse(text.decode()).version
    # Nothing published yet: the first is 2. A card laid out by hand before that says 1, and has to take it.
    old = Feed.parse(text.decode()) if text else Feed("", 1, 1)
    new = Feed(old.version, old.app, old.game)
    packages: dict[bytes, bytes] = {}

    def published(product: bytes, number: int) -> bytes | None:
        name = NAMES[product].format(number)
        data = fetch(source, name) if text else None
        if text and data is None:
            raise SystemExit(f"The feed names {name}, which is not published")
        return data

    before = published(GAME, old.game)
    if game_of is None:
        if not before:
            print("No plugin is published yet: the next release of the launcher brings both.")
            return None
        verify(before, GAME, old.game)
        packages[GAME] = before
    elif before and verify(before, GAME, old.game) == game_of(old.version):
        packages[GAME] = before
        print(f"game plugin: as published ({old.game}, from {old.version})")
    else:
        new.game, new.version = old.game + 1, version
        data = game_of(version)
        check_game(data)
        packages[GAME] = sign(GAME, new.game, data)
        print(f"game plugin: changed, now {new.game} ({len(data)} bytes, from {version})")
    before = published(APP, old.app)
    if before and verify(before, APP, old.app) == app_of(old.app):
        packages[APP] = before
        print(f"app: as published ({old.app})")
    else:
        new.app = old.app + 1
        data = app_of(new.app)
        check_app(data)
        packages[APP] = sign(APP, new.app, data)
        print(f"app: changed, now {new.app} ({len(data)} bytes)")
    if text and (new.app, new.game) == (old.app, old.game):
        print("Nothing for a Wii to download.")
        return None
    out.mkdir(parents=True, exist_ok=True)
    (out / NAMES[APP].format(new.app)).write_bytes(packages[APP])
    (out / NAMES[GAME].format(new.game)).write_bytes(packages[GAME])
    write_zips(out, new, packages[APP][72:], packages[GAME])
    (out / "latest-wii.yml").write_text(new.text(), newline="\n")
    return new


def check(out: Path) -> None:
    feed = Feed.parse((out / "latest-wii.yml").read_text())
    for product, number, players in ((APP, feed.app, check_app), (GAME, feed.game, check_game)):
        data = verify((out / NAMES[product].format(number)).read_bytes(), product, number)
        players(data)
        print(f"{NAMES[product].format(number)}: {len(data)} bytes, {hashlib.sha256(data).hexdigest()}")
    print(feed.text(), end="")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in "build", "pack":
        p = sub.add_parser(name)
        p.add_argument("--version", default="", help="this release (not with the three below)")
        p.add_argument("--out", required=True, type=Path)
        p.add_argument("--published", default=FEED, help="address or folder of what is published")
        if name == "build":
            p.add_argument("--bearssl", required=True)
            how = p.add_mutually_exclusive_group()
            how.add_argument("--app-only", action="store_true", help="leave the game plugin as published")
            how.add_argument("--wii-only", action="store_true", help="both, with no release of the launcher")
            how.add_argument("--test", action="store_true", help="the zips alone, for a card to try")
        else:
            p.add_argument("--app", required=True, type=Path)
            p.add_argument("--game", required=True, type=Path)
    sub.add_parser("check").add_argument("out", type=Path)
    a = ap.parse_args()
    if a.cmd == "check":
        return check(a.out)
    app_only, wii_only, test = (getattr(a, n, False) for n in ("app_only", "wii_only", "test"))
    if not (app_only or wii_only or test) and not re.fullmatch(r"\d+\.\d+\.\d+", a.version):
        raise SystemExit("--version: 0.2.80")
    if a.cmd == "pack":
        release(a.version, a.published, a.out, lambda n: a.app.read_bytes(), lambda v: a.game.read_bytes())
        return None
    with tempfile.TemporaryDirectory() as tmp:
        def app_of(number: int) -> bytes:
            return build_app(number, a.bearssl, Path(tmp))
        if test:
            test_card(a.published, a.out, app_of, build_game)
        else:
            release(None if wii_only else a.version, a.published, a.out, app_of, None if app_only else build_game)
    return None


if __name__ == "__main__":
    sys.exit(main())
