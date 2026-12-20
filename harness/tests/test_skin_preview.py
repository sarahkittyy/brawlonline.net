"""Skin previews (docs/design/skins.md §3): a made-up replay played with the comm file's `"preview":
true`, and a card read through an SD card overlay (`[Core] WiiSDCardOverlay`).

The replay is the launcher's (ppo-skins preview_replay.rs) with a walking tape in port 1's pads
(the launcher's live view leaves them neutral and Dolphin walks it: test_skin_live.py): three
ports on Smashville in a time match, port 1 the previewed fighter walking left and back as far,
ports 2 and 3 Mario, carrying the gone marker from the first frame. It has no recording's state (sync block, task
order, init block): preview mode plays the game's own.

- test_preview_walks: the fighter walks left and comes back where it started, the other two are
  taken out, and the playback reaches the replay's last frame.
- test_overlay_card: the plugin is taken off the card and put back only through an overlay (the
  sectors a copy of the card with it differs in): the preview plays, so Dolphin read the overlay.
"""

from __future__ import annotations

import json
import shutil
import struct
import sys
import time
import zlib
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.instance import DolphinInstance, InstanceConfig

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online_game import PLUGIN, ROOT  # noqa: E402
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

ART = ROOT / "run" / "artifacts" / "skin_preview"
SMASHVILLE = 0x21
FRAMES = 400
# preview_replay.rs WALK: [first, end, stick X]
WALK = [(165, 245, -0x50), (275, 355, 0x50), (381, 384, -0x30)]


def _stick_x(f: int) -> int:
    for a, b, x in WALK:
        if a <= f < b:
            ramp = min(abs(x), (f - a + 1) * 0x10)
            return -ramp if x < 0 else ramp
    return 0


def _session(kind: int, costume: int, stage: int, minutes: int = 5) -> bytes:
    s = bytearray(0x640)
    s[0x05], s[0x06], s[0x07] = 2, 1, 0xFF          # direct, game 1, no last winner
    s[0x08:0x0A] = struct.pack(">H", stage)
    s[0x0B] = 3
    for i in range(4):
        p = 0x0C + i * 0x80
        s[p] = 1 if i < 3 else 0
        # The others are Mario (preview_replay.rs GONE_KIND): three Peaches hang at the first frame.
        s[p + 1] = kind if i == 0 else 0x00 if i < 3 else 0xFF
        s[p + 2] = costume if i == 0 else 0
        s[p + 3] = 0xFF
    s[0x220:0x227] = bytes([1, 0, 3, minutes, 10, 1, 1])  # valid, time, 3 stocks, minutes, 1.0x, TA, pause
    return bytes(s)


def _chunk(typ: bytes, raw: bytes, deflate: bool, critical: bool) -> bytes:
    stored = zlib.compress(raw) if deflate else raw
    flags = (1 if deflate else 0) | (2 if critical else 0)
    return struct.pack("<4sIIII", typ, flags, len(stored), len(raw), zlib.crc32(stored)) + stored


def make_preview(dst: Path, kind: int, costume: int = 0, stage: int = SMASHVILLE, minutes: int = 5) -> None:
    out = bytearray(b"\x89BRP\r\n\x1a\n" + struct.pack("<HHI", 1, 0, 32) + b"skinpreview.test")
    info = {"v": 1, "mode": "preview", "stageId": stage,
            "players": [{"port": 1, "displayName": "", "characterId": kind, "costume": costume}]}
    setp = {"v": 1, "start_frame": 120, "match_index": 0, "seed": 0x5EED, "ports": 7, "local_slot": 0,
            "host_slot": 0, "session": _session(kind, costume, stage, minutes).hex(), "sync_task_order": False,
            "holds": [0, 0, 0, 0]}
    out += _chunk(b"INFO", json.dumps(info).encode(), False, False)
    out += _chunk(b"SETP", json.dumps(setp).encode(), False, True)
    gone = bytearray(0x40)
    gone[0x39:0x3C] = b"GON"
    for first in range(0, FRAMES, 60):
        count = min(60, FRAMES - first)
        raw = bytearray(struct.pack("<IHBB", first, count, 7, 0))
        for port in range(3):
            prev = bytes(0x40)
            for f in range(first, first + count):
                cur = bytearray(0x40)
                if port == 0:
                    cur[0x30] = _stick_x(f) & 0xFF
                else:
                    cur = gone
                raw += bytes(cur) if f == first else bytes(a ^ b for a, b in zip(cur, prev))
                prev = bytes(cur)
        raw += bytes(4 * count) + struct.pack("<H", 0)
        out += _chunk(b"FRMS", bytes(raw), True, True)
    dst.write_bytes(bytes(out))


def sector_overlay(base: Path, changed: Path, dst: Path) -> int:
    """The overlay (Dolphin's SDCardStorage.h) of the 512-byte sectors `changed` differs from `base` in."""
    ranges: list[tuple[int, bytearray]] = []
    block = 1 << 20
    with open(base, "rb") as a, open(changed, "rb") as b:
        off = 0
        while True:
            x, y = a.read(block), b.read(block)
            if not x:
                break
            if x != y:
                for s in range(0, len(x), 512):
                    if x[s:s + 512] != y[s:s + 512]:
                        at = off + s
                        if ranges and ranges[-1][0] + len(ranges[-1][1]) == at:
                            ranges[-1][1].extend(y[s:s + 512])
                        else:
                            ranges.append((at, bytearray(y[s:s + 512])))
            off += len(x)
    body = b"".join(struct.pack("<QII", at, len(data), 0) + bytes(data) for at, data in ranges)
    dst.write_bytes(b"BOSDOVL1" + struct.pack("<II", len(ranges), 0) + body)
    return len(ranges)


def _play(dolphin: Callable[..., DolphinInstance], gpu_backend: str, rep: Path, out: Path,
          prepare_card: Callable[[Path], list[str]]) -> list[list[B.PlayerState]]:
    """Plays `rep` with `"preview": true` in a viewer whose card `prepare_card` makes (it gives
    extra Dolphin arguments); the fighters' states, sampled until the last frame."""
    out.mkdir(parents=True, exist_ok=True)
    comm = out / "comm.json"
    status_file = Path(str(comm) + ".status.json")
    status_file.unlink(missing_ok=True)
    comm.write_text(json.dumps({"mode": "normal", "replay": str(rep), "commandId": "p1", "preview": True}))
    args: list[str] = ["-i", str(comm)]
    inst = dolphin("preview", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                     extra_args=tuple(args)), client_timeout=60.0)
    d = inst.create()
    inst.config.extra_args = (*args, *prepare_card(d / "Wii" / "sd.raw"))
    inst.launch()
    inst.connect()

    def status() -> dict[str, Any]:
        try:
            return json.loads(status_file.read_text())
        except (OSError, ValueError):
            return {}

    end = time.monotonic() + 300
    while status().get("state") not in ("playing", "ended", "error"):
        assert time.monotonic() < end, f"playback never started: {status()}"
        time.sleep(0.5)
    samples: list[list[B.PlayerState]] = []
    end = time.monotonic() + 120
    while True:
        s = status()
        assert s.get("state") != "error", s
        if s.get("frame", -1) >= 0:
            samples.append(B.read_players(inst.client.read_mem))
        if s.get("frame", -1) == FRAMES - 1 or s.get("at_end"):
            break
        assert time.monotonic() < end, f"playback never reached its last frame: {s}"
        time.sleep(0.1)
    inst.client.screenshot(str((out / "end.png").resolve()))
    return samples


def _plugin_card(card: Path) -> list[str]:
    patch_sd.patch_image(card, [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    return []


def test_preview_walks(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    out = ART / "walk"
    out.mkdir(parents=True, exist_ok=True)
    rep = out / "preview.brep"
    make_preview(rep, B.CHAR_KIND["mario"])
    samples = _play(dolphin, gpu_backend, rep, out, _plugin_card)
    p1 = [next((p for p in s if p.port == 0 and p.x is not None), None) for s in samples]
    xs = [p.x for p in p1 if p is not None]
    assert len(xs) > 20, samples[-1:]
    start, low, last = xs[0], min(xs), xs[-1]
    print(f"P1 x: start {start:.1f}, leftmost {low:.1f}, end {last:.1f}")
    assert low < start - 20, "the fighter did not walk left"
    # (The turn at the end moves it a little, more for some fighters.)
    assert abs(last - start) < 12, "the fighter did not come back where it started"
    others = [p for p in samples[-1] if p.port in (1, 2)]
    print("others at the end:", [(p.port, p.action, p.x) for p in others])
    assert all(p.x is None or p.action == 0x10B for p in others), "a gone port's fighter is still in the match"


def test_overlay_card(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    out = ART / "overlay"
    out.mkdir(parents=True, exist_ok=True)
    rep = out / "preview.brep"
    make_preview(rep, B.CHAR_KIND["game_and_watch"])
    overlay = out / "card.overlay"
    sd_path = patch_sd.plugin_sd_path(PLUGIN)

    def card_with_overlay(card: Path) -> list[str]:
        # The card without the plugin; a copy with it; the overlay is their difference.
        patch_sd.patch_image(card, [], removes=[sd_path])
        with_plugin = out / "with-plugin.raw"
        shutil.copyfile(card, with_plugin)
        try:
            patch_sd.patch_image(with_plugin, [(PLUGIN.read_bytes(), sd_path)])
            print("overlay ranges:", sector_overlay(card, with_plugin, overlay))
        finally:
            with_plugin.unlink(missing_ok=True)
        return ["-C", f"Dolphin.Core.WiiSDCardOverlay={overlay}"]

    samples = _play(dolphin, gpu_backend, rep, out, card_with_overlay)
    assert any(p.port == 0 and p.x is not None for p in samples[-1]), samples[-1:]
