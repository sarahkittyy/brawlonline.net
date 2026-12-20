"""The Skins tab's live view (docs/design/skins.md §3.5): one preview match that never ends, its
picture served as motion JPEG on 127.0.0.1, and the fighter swapped in it when the launcher writes
the same request again with another one.

The replay is test_skin_preview's (the launcher's bytes) with a 99-minute timer; the comm file adds
`previewLoop` (past the file's last frame its inputs go on from there), `previewView` and
`previewFighter`. P1's stick is Dolphin's own in a live preview (it walks where the fighter stands).

- test_live_view: the stream gives JPEG frames; the match plays past the file's last frame; a pick
  swaps the fighter (Mario to Fox in costume 2, then Peach) in about 0.6 s each; the
  fighter walks away and back again and again without drifting off.
"""

from __future__ import annotations

import json
import socket
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.instance import DolphinInstance, InstanceConfig

import test_skin_preview as P

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

LOOP_FROM = 155  # preview_replay.rs PREVIEW_CLIP_START


def _read_frames(port: int, count: int, timeout: float = 15.0) -> list[bytes]:
    """`count` JPEG parts of the view's multipart stream."""
    s = socket.create_connection(("127.0.0.1", port), timeout=timeout)
    s.sendall(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
    buf = b""
    frames: list[bytes] = []
    end = time.monotonic() + timeout
    while len(frames) < count and time.monotonic() < end:
        chunk = s.recv(65536)
        if not chunk:
            break
        buf += chunk
        while True:
            at = buf.find(b"Content-Length: ")
            if at < 0:
                break
            eol = buf.find(b"\r\n\r\n", at)
            if eol < 0:
                break
            size = int(buf[at + 16:buf.find(b"\r\n", at)])
            if len(buf) < eol + 4 + size:
                break
            frames.append(buf[eol + 4:eol + 4 + size])
            buf = buf[eol + 4 + size:]
    s.close()
    assert buf.startswith(b"HTTP/1.1 200") or frames, buf[:200]
    return frames


def test_live_view(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    out = P.ART / "live"
    out.mkdir(parents=True, exist_ok=True)
    rep = out / "preview.brep"
    P.make_preview(rep, B.CHAR_KIND["mario"], minutes=99)
    comm = out / "comm.json"
    status_file = Path(str(comm) + ".status.json")
    status_file.unlink(missing_ok=True)

    def request(kind: int, costume: int) -> None:
        comm.write_text(json.dumps({
            "mode": "normal", "replay": str(rep), "commandId": "live", "preview": True,
            "previewLoop": LOOP_FROM, "previewView": {"width": 640, "height": 360, "fps": 30},
            "previewFighter": {"port": 0, "kind": kind, "costume": costume}}))

    request(B.CHAR_KIND["mario"], 0)
    args = ["-i", str(comm)]
    inst = dolphin("live", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                  extra_args=tuple(args)), client_timeout=60.0)
    d = inst.create()
    P._plugin_card(d / "Wii" / "sd.raw")
    inst.launch()
    inst.connect()
    c = inst.client

    def status() -> dict[str, Any]:
        try:
            return json.loads(status_file.read_text())
        except (OSError, ValueError):
            return {}

    end = time.monotonic() + 300
    while status().get("state") != "playing" or not status().get("viewPort"):
        assert status().get("state") != "error", status()
        assert time.monotonic() < end, f"the live view never started: {status()}"
        time.sleep(0.2)
    port = int(status()["viewPort"])

    def p1() -> B.PlayerState | None:
        return next((p for p in B.read_players(c.read_mem) if p.port == 0), None)

    # Swaps once the match runs (a pick made before GO! waits for it): the record written, the
    # game puts the new fighter in.
    end = time.monotonic() + 30
    while status().get("frame", 0) < 200:
        assert time.monotonic() < end, status()
        time.sleep(0.1)

    # The picture, the match playing: JPEGs, and not the same one over and over.
    frames = _read_frames(port, 8)
    assert len(frames) == 8, f"{len(frames)} frames"
    assert all(f.startswith(b"\xff\xd8") and f.endswith(b"\xff\xd9") for f in frames)
    assert len(set(frames)) > 1, "the view does not move"
    (out / "frame.jpg").write_bytes(frames[-1])
    print("frame sizes:", [len(f) for f in frames])
    for name, costume in (("fox", 2), ("peach", 0)):
        kind = B.CHAR_KIND[name]
        t0 = time.monotonic()
        request(kind, costume)
        while True:
            p = p1()
            if p and p.character == kind and p.x is not None and p.action is not None:
                break
            assert time.monotonic() - t0 < 10, f"{name} never came: {p}"
            time.sleep(0.02)
        took = time.monotonic() - t0
        print(f"{name}: in {took:.2f} s")
        # (About 0.6 s; the fighter's files read from a cold disk take longer.)
        assert took < 3.0, f"{name} took {took:.2f} s"

    # The walk: away and back, many times over, past the file's last frame, never off the stage.
    xs: list[float] = []
    t0 = time.monotonic()
    while time.monotonic() - t0 < 18:
        p = p1()
        if p and p.x is not None:
            xs.append(p.x)
        time.sleep(0.05)
    s = status()
    print(f"x from {xs[0]:.1f}: min {min(xs):.1f}, max {max(xs):.1f}, last {xs[-1]:.1f}; frame {s.get('frame')}")
    assert s.get("state") == "playing" and s.get("frame", 0) > 1000, s
    assert min(xs) < xs[0] - 30, "it did not walk away"
    home = max(xs)
    late = xs[len(xs) // 2:]
    assert max(late) > home - 10, "it did not come back"
    assert min(xs) > home - 90, "it walked too far"
    c.screenshot(str((out / "end.png").resolve()))
