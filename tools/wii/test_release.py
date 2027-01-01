"""What a release gives a Wii to download, with a key of the test's own: python -m pytest tools/wii/test_release.py"""
import sys
import zipfile
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release as R  # noqa: E402

check_game, check_app = R.check_game, R.check_app


@pytest.fixture(autouse=True)
def key(tmp_path, monkeypatch):
    pem = tmp_path / "key.pem"
    pem.write_bytes(R.openssl("ecparam", "-name", "prime256v1", "-genkey", "-noout"))
    der = R.openssl("ec", "-in", str(pem), "-pubout", "-outform", "DER")
    monkeypatch.delenv("WII_SIGNING_KEY", raising=False)
    monkeypatch.setenv("WII_SIGNING_KEY_FILE", str(pem))
    monkeypatch.setattr(R, "public_key", lambda: der[-65:])
    monkeypatch.setattr(R, "check_game", lambda data: None)
    monkeypatch.setattr(R, "check_app", lambda data: None)


def app(text="app"):
    return lambda n: f"{text} {n}".encode().ljust(300, b".")


def game(text="game"):
    return lambda v: f"{text} {v}".encode().ljust(300, b".")


def feed(r):
    return (r.version, r.app, r.game)


def test_only_what_changed_gets_a_new_number(tmp_path):
    a, b, c, d = (tmp_path / n for n in "abcd")
    assert feed(R.release("0.2.80", str(tmp_path / "none"), a, app(), game())) == ("0.2.80", 2, 2)
    # a release that changed nothing on a console: nothing to download, though its version is newer
    assert R.release("0.2.81", str(a), b, app(), game()) is None and not b.exists()
    assert feed(R.release("0.2.81", str(a), b, app(), game("new game"))) == ("0.2.81", 2, 3)
    assert (b / "wii-app-2.bwc").read_bytes() == (a / "wii-app-2.bwc").read_bytes()
    # the app alone: the plugin and its version stay, so mm lets the same consoles in
    assert feed(R.release("", str(b), c, app("new app"), None)) == ("0.2.81", 3, 3)
    assert R.release("", str(c), d, app("new app"), None) is None


def test_the_wii_alone_keeps_the_version_so_nobody_is_turned_away(tmp_path):
    a, b, c, d = (tmp_path / n for n in "abcd")
    with pytest.raises(SystemExit):
        R.release(None, str(tmp_path / "none"), a, app(), game())
    R.release("0.2.80", str(tmp_path / "none"), a, app(), game())
    assert R.release(None, str(a), b, app(), game()) is None and not b.exists()
    assert feed(R.release(None, str(a), b, app("new app"), game("new game"))) == ("0.2.80", 3, 3)
    # the launcher's next release, from the same sources: a console has them
    assert R.release("0.2.81", str(b), c, app("new app"), game("new game")) is None
    assert feed(R.release("0.2.81", str(b), d, app("new app"), game("newer game"))) == ("0.2.81", 3, 4)


def test_a_test_card_takes_the_next_release_and_cannot_be_published(tmp_path):
    a, b = tmp_path / "a", tmp_path / "b"
    R.release("0.2.80", str(tmp_path / "none"), a, app(), game())
    assert feed(R.test_card(str(a), b, app("try"), game("try"))) == ("0.2.80", 2, 2)
    assert {f.name for f in b.iterdir()} == set(R.ZIPS)
    with zipfile.ZipFile(b / "BrawlOnline-Wii.zip") as z:
        assert z.read(R.PLUGIN) == game("try")("0.2.80") and z.read(f"{R.FOLDER}/boot.dol") == app("try")(2)
        assert z.read(f"{R.FOLDER}/installed.bin") == z.read(f"{R.FOLDER}/game.ver") == bytes((0, 0, 0, 2))
        with zipfile.ZipFile(a / "BrawlOnline-Wii.zip") as released:
            assert z.namelist() == released.namelist()


def test_two_zips_that_differ_in_the_lag_switch_alone(tmp_path):
    R.release("0.2.80", str(tmp_path / "none"), tmp_path / "a", app(), game())
    files = []
    for name in R.ZIPS:
        with zipfile.ZipFile(tmp_path / "a" / name) as z:
            files.append({n: z.read(n) for n in z.namelist()})
    less, stock = files
    assert {n for n in less if less[n] != stock[n]} == {f"{R.FOLDER}/lag.bin"} and less.keys() == stock.keys()
    assert (less[f"{R.FOLDER}/lag.bin"], stock[f"{R.FOLDER}/lag.bin"]) == (b"ON 1", b"OFF1")


def test_windows_unpacks_the_files_with_the_archive_flag(tmp_path):
    R.release("0.2.80", str(tmp_path / "none"), tmp_path / "a", app(), game())
    for name in R.ZIPS:
        with zipfile.ZipFile(tmp_path / "a" / name) as z:
            assert {(i.create_system, i.external_attr) for i in z.infolist()} == {(0, 0x20)}


def test_a_changed_or_foreign_package_is_refused(tmp_path):
    package = R.sign(R.GAME, 3, b"x" * 300)
    assert R.verify(package, R.GAME, 3) == b"x" * 300
    for bad in (package[:-1] + b"y", package[:7] + b"\4" + package[8:], package[:20] + b"\0\0" + package[22:]):
        with pytest.raises(SystemExit):
            R.verify(bad, R.GAME, bad[7])
    with pytest.raises(SystemExit):
        R.verify(package, R.APP, 3)
    R.release("0.2.80", str(tmp_path / "none"), tmp_path / "a", app(), game())
    (tmp_path / "a/wii-game-2.bwg").write_bytes(package)
    with pytest.raises(SystemExit):
        R.release("0.2.81", str(tmp_path / "a"), tmp_path / "b", app(), game())


def test_nothing_of_the_test_bench_gets_into_a_release(tmp_path, monkeypatch):
    for name in "BENCH", "WII_BENCH", "WII_BENCH_MM", "WII_BENCH_SITE", "WII_LOCAL":
        monkeypatch.setenv(name, "1")
    env = R.player_env(WII_PLAYER="1")
    assert env["WII_PLAYER"] == "1" and "PATH" in {k.upper() for k in env}
    assert not [k for k in env if "BENCH" in k or k == "WII_LOCAL"]
    players = b"brawlonline.net /updates/launcher/latest-wii.yml"
    check_app(players)
    plugin = bytes.fromhex("00005051") + b"plugins/bo-player.bin mm.brawlonline.net"
    check_game(plugin)
    monkeypatch.setattr(R, "check_app", check_app)
    for bench in (players + b" /bench/%s", players + b" Brawl Online Wii bench"):
        with pytest.raises(SystemExit):
            R.release("0.2.80", str(tmp_path / "none"), tmp_path / "a", lambda n: bench.ljust(300, b"."), game())
    with pytest.raises(SystemExit):
        check_game(plugin.replace(b"mm.brawlonline.net", b"192.168.0.2"))
    assert not (tmp_path / "a").exists()
