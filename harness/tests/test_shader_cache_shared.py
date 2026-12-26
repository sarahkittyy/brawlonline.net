"""Every Brawl build shares one shader cache (board card, 2026-12-09).

Dolphin names its game-specific shader files (Cache/Shaders/<api>-specialized-{vs,ps}-<id>-...,
and Cache/<id>.uidcache) by the game id, and an executable's id is its file name: P+'s Netplay
Launcher, its Offline Launcher and each mod's own launcher compiled their own copy of the same
Brawl shaders. An executable booted with a disc in the drive now names them by the disc's id
(SConfig::GetShaderCacheGameID, RSBE01), and the first boot under that name moves the launcher's
old files into the shared ones (ShaderCache MoveOldGameCache / LoadPipelineUIDCache).

Checked here with P+'s two launchers: the Offline Launcher's boot writes RSBE01's files; the
Netplay Launcher's, given those under its own old name (one of them marked as another Dolphin
build's, as after a launcher update), finds and moves every shader and pipeline UID into RSBE01's
without compiling them again, and deletes the old files.
"""

from __future__ import annotations

import re
import shutil
import struct
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness.instance import DolphinInstance, InstanceConfig

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

NET_OLD = "ID-Project+ Netplay Launcher"
SPECIALIZED = re.compile(r"^(?P<api>[^-]+)-specialized-(?P<kind>vs|ps)-(?P<id>.+)-(?P<host>[0-9A-F]{8})\.cache$")


def _keys(p: Path) -> set[bytes]:
    """The keys of a LinearDiskCache file (header 48 bytes; entries: u32 size, key, value, u32 n)."""
    b = p.read_bytes()
    key_size = struct.unpack_from("<H", b, 4)[0]
    o, keys = 48, set()
    while o + 4 <= len(b):
        size = struct.unpack_from("<I", b, o)[0]
        o += 4
        if o + key_size + size + 4 > len(b):
            break
        keys.add(b[o:o + key_size])
        o += key_size + size + 4
    return keys


def _boot(dolphin: Callable[..., DolphinInstance], gpu_backend: str, name: str, boot: str,
          seed: Callable[[Path], Any]) -> tuple[DolphinInstance, str]:
    inst = dolphin(name, boot=boot, config=InstanceConfig(video_backend=gpu_backend))
    d = inst.create()
    logger = d / "Config" / "Logger.ini"
    text = logger.read_text() if logger.exists() else "[Logs]\n[Options]\n"
    text = re.sub(r"(?m)^VIDEO\s*=.*\n", "", text).replace("[Logs]\n", "[Logs]\nVIDEO = True\n", 1)
    text = re.sub(r"(?m)^Verbosity\s*=.*$", "Verbosity = 4", text)
    if "Verbosity" not in text:
        text = text.replace("[Options]\n", "[Options]\nVerbosity = 4\n", 1)
    logger.write_text(text)
    cache = d / "Cache"
    shutil.rmtree(cache / "Shaders", ignore_errors=True)
    for f in cache.glob("*.uidcache"):
        f.unlink()
    (cache / "Shaders").mkdir(parents=True, exist_ok=True)
    seed(cache)
    inst.launch()
    c = inst.connect()
    c.wait_state("running", timeout=120)
    c.wait_frames(600, timeout_ms=120000)  # boot screens and the first menus draw
    inst.stop()
    return inst, inst.log_path.read_text(errors="replace") if inst.log_path.exists() else ""


def test_brawl_launchers_share_one_shader_cache(dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str) -> None:
    first, _ = _boot(dolphin, gpu_backend, "shader-cache-offline", "offline", lambda c: None)
    shaders = first.user_dir / "Cache" / "Shaders"
    specialized = {m["kind"]: (p, m) for p in shaders.iterdir() if (m := SPECIALIZED.match(p.name))}
    assert set(specialized) == {"vs", "ps"}, sorted(p.name for p in shaders.iterdir())
    assert all(m["id"] == "RSBE01" for _, m in specialized.values()), \
        "an executable booted with the Brawl disc names its shader cache by the disc"
    assert (first.user_dir / "Cache" / "RSBE01.uidcache").is_file()
    assert not list((first.user_dir / "Cache").glob("ID-*.uidcache"))
    keys = {kind: _keys(p) for kind, (p, _) in specialized.items()}
    assert keys["ps"] and keys["vs"], "the boot compiled shaders"
    uid_bytes = (first.user_dir / "Cache" / "RSBE01.uidcache").read_bytes()

    def seed(cache: Path) -> None:
        # The first boot's files under the Netplay Launcher's old name; the pixel shaders' marked
        # as another Dolphin build's (header revision), whose shaders this build makes the same.
        for kind, (p, m) in specialized.items():
            b = bytearray(p.read_bytes())
            if kind == "ps":
                b[8:48] = b"0123456789abcdef0123456789abcdef01234567"
            (cache / "Shaders" / f"{m['api']}-specialized-{kind}-{NET_OLD}-{m['host']}.cache").write_bytes(b)
        (cache / f"{NET_OLD}.uidcache").write_bytes(uid_bytes)

    second, log = _boot(dolphin, gpu_backend, "shader-cache-netplay", "netplay", seed)
    cache = second.user_dir / "Cache"
    names = sorted(p.name for p in (cache / "Shaders").iterdir())
    assert not [n for n in names if NET_OLD in n], f"old files left: {names}"
    assert not (cache / f"{NET_OLD}.uidcache").exists()
    for kind, (_, m) in specialized.items():
        shared = cache / "Shaders" / f"{m['api']}-specialized-{kind}-RSBE01-{m['host']}.cache"
        assert keys[kind] <= _keys(shared), f"{kind}: shaders lost moving into {shared.name}"
        moved = re.findall(rf"Moved (\d+) shaders from .*?specialized-{kind}-{re.escape(NET_OLD)}", log)
        assert moved and int(moved[0]) == len(keys[kind]), \
            f"{kind}: every old shader moved as it was, none compiled again ({moved})"
    shared_uids = (cache / "RSBE01.uidcache").read_bytes()
    assert len(shared_uids) >= len(uid_bytes) and shared_uids[:8] == uid_bytes[:8]
    assert re.search(r"Moved \d+ pipeline UIDs from .*?" + re.escape(NET_OLD), log)


def _uid_record_size(uids: bytes) -> int:
    """The size of a .uidcache's records (header 8 bytes): each starts with its vertex declaration,
    whose position (after the stride) is always enabled floats, 2 or 3 of them."""
    body = uids[8:]
    for size in range(244, len(body) + 1, 4):
        if len(body) % size == 0 and all(
                struct.unpack_from("<I", body, o + 4)[0] == 4 and body[o + 16] == 1
                and struct.unpack_from("<I", body, o + 8)[0] in (2, 3)
                for o in range(0, len(body), size)):
            return size
    raise AssertionError("no record size fits the .uidcache")


def test_damaged_pipeline_uids_do_not_stop_the_boot(dolphin: Callable[..., DolphinInstance],
                                                    gpu_backend: str) -> None:
    """Bug report #1046: a .uidcache of the right size with a damaged record in it. Its vertex
    format had an attribute enabled with no components, which crashed Dolphin (Vulkan) while it
    loaded the file, at every boot of every Brawl build. Such records are left out now."""
    first, _ = _boot(dolphin, gpu_backend, "uid-cache-good", "offline", lambda c: None)
    good = (first.user_dir / "Cache" / "RSBE01.uidcache").read_bytes()
    size = _uid_record_size(good)
    record = good[8:8 + size]

    no_components = bytearray(record)
    struct.pack_into("<I", no_components, 8, 0)
    bad_type = bytearray(record)
    struct.pack_into("<I", bad_type, 4, 0x3F800000)
    # The end of one record after a hole: what a block missing from the file leaves.
    half = bytes(size // 2) + record[size // 2:]
    noise = b"\xff" * size
    damaged = [bytes(no_components), bytes(bad_type), half, noise, bytes(size)]
    seeded = good[:8] + b"".join(damaged) + good[8:]

    second, log = _boot(dolphin, gpu_backend, "uid-cache-damaged", "offline",
                        lambda c: (c / "RSBE01.uidcache").write_bytes(seeded))
    assert f"Left out {len(damaged)} damaged pipeline UIDs" in log
    after = (second.user_dir / "Cache" / "RSBE01.uidcache").read_bytes()
    assert after[:len(seeded)] == seeded, "the good records are kept, new ones go after them"
    assert (len(after) - 8) % size == 0
