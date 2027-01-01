"""Files onto an SD card (try_card.py): the account stays with its server. python -m pytest tools/wii/test_try_card.py"""
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import try_card as T  # noqa: E402

APP = T.release.FOLDER


def files(number, **more):
    return {f"{APP}/boot.dol": b"app %d" % number, f"{APP}/installed.bin": number.to_bytes(4, "big"), T.LAG: b"ON 1",
            T.release.PLUGIN: b"plugin %d" % number} | more


@pytest.fixture
def card(tmp_path):
    (tmp_path / T.PLUGINS).mkdir(parents=True)
    (tmp_path / APP).mkdir(parents=True)
    (tmp_path / T.PLAYER).write_bytes(b"sarah")
    (tmp_path / T.LAG).write_bytes(b"OFF1")
    for name in T.LEFT:
        (tmp_path / APP / name).write_bytes(b"old")
    return tmp_path


def test_to_staging_and_back(card):
    T.write(card, files(1005, **{T.PLAYER: b"orange"}))
    assert (card / T.PLAYER).read_bytes() == b"orange" and (card / T.KEPT).read_bytes() == b"sarah"
    T.write(card, files(1006, **{T.PLAYER: b"orange"}))          # the next staging build keeps the same one
    assert (card / T.KEPT).read_bytes() == b"sarah"
    T.write(card, files(3))
    assert (card / T.PLAYER).read_bytes() == b"sarah" and not (card / T.KEPT).exists()
    assert (card / f"{APP}/boot.dol").read_bytes() == b"app 3" and (card / T.release.PLUGIN).read_bytes() == b"plugin 3"
    assert (card / T.LAG).read_bytes() == b"OFF1"
    assert not [f for f in card.rglob("*") if f.name in T.LEFT or f.suffix == ".put"]


def test_production_over_production_keeps_the_account(card):
    T.write(card, files(3))
    assert (card / T.PLAYER).read_bytes() == b"sarah"


def test_a_card_that_fails_keeps_what_it_had(card, monkeypatch):
    before = {f: f.read_bytes() for f in card.rglob("*") if f.is_file()}
    real = Path.read_bytes
    monkeypatch.setattr(Path, "read_bytes", lambda p: b"bad" if p.name == "PPOnline.rel.put" else real(p))
    with pytest.raises(SystemExit):
        T.write(card, files(1005, **{T.PLAYER: b"orange"}))
    monkeypatch.undo()
    assert {f: f.read_bytes() for f in card.rglob("*") if f.is_file()} == before


def test_not_a_card_with_project_plus(tmp_path):
    with pytest.raises(SystemExit):
        T.write(tmp_path, files(3))
