"""The account the website puts into a Wii download (website/wii/account.js, run by node):
python -m pytest tools/wii/test_account.py"""
import io
import json
import struct
import subprocess
import zipfile
import zlib
from pathlib import Path

import pytest

import release as R

SCRIPT = Path(__file__).resolve().parents[2] / "website/wii/account.js"
PROFILE = "Project+/pf/plugins/bo-player.bin"
USER = {"uid": "u1", "playKey": "k" * 43, "connectCode": "WEND#123", "displayName": "Wendy é", "latestVersion": "0"}


def signed_in(tmp_path, data: bytes, user: dict) -> bytes:
    (tmp_path / "in.zip").write_bytes(data)
    code = ("const [,m,i,o,u]=process.argv,fs=require('fs');"
            "fs.writeFileSync(o,require(m).signIn(new Uint8Array(fs.readFileSync(i)),JSON.parse(u)))")
    done = subprocess.run(["node", "-e", code, str(SCRIPT), str(tmp_path / "in.zip"), str(tmp_path / "out.zip"), json.dumps(user)],
                          capture_output=True, text=True)
    if done.returncode:
        raise ValueError(done.stderr)
    return (tmp_path / "out.zip").read_bytes()


def test_the_zip_has_the_account_and_every_other_file_as_before(tmp_path):
    files = R.card_files(1, b"app" * 100, 1, bytes(72) + b"game" * 100, "0.2.80", True)
    R.write_zip(tmp_path / "card.zip", files)
    with zipfile.ZipFile(io.BytesIO(signed_in(tmp_path, (tmp_path / "card.zip").read_bytes(), USER))) as z:
        assert z.testzip() is None
        got = {n: z.read(n) for n in z.namelist()}
    account = got.pop(PROFILE)
    assert got == files
    # profile.rs `encode`, field by field
    game = "Project+:87ae4ef122dbbc280340c784572dd2b0"
    body = struct.pack("4s64s256s9s61s42s", b"BWA1", b"u1", b"k" * 43, b"WEND#123", "Wendy é".encode(), game.encode())
    assert account == body + struct.pack(">I", zlib.crc32(body)) and len(account) == 440


@pytest.mark.parametrize("bad", [{"connectCode": "wend#1"}, {"connectCode": "WEND#0"}, {"displayName": "  "}, {"playKey": "a b"},
                                 {"uid": ""}, {"playKey": "k" * 256}])
def test_an_account_the_app_would_refuse_is_not_put_in(tmp_path, bad):
    R.write_zip(tmp_path / "card.zip", {"a": b"a"})
    with pytest.raises(ValueError, match="log in on the Wii"):
        signed_in(tmp_path, (tmp_path / "card.zip").read_bytes(), {**USER, **bad})


def test_half_a_download_is_refused(tmp_path):
    R.write_zip(tmp_path / "card.zip", {"a": b"a" * 500})
    with pytest.raises(ValueError, match="damaged"):
        signed_in(tmp_path, (tmp_path / "card.zip").read_bytes()[:-9], USER)
