"""The Skins tab's live view (docs/design/skins.md §3.5): one preview match that never ends, its
picture served as motion JPEG on 127.0.0.1, and the fighter swapped in it when the launcher writes
the same request again with another one.

The replay is test_skin_preview's (the launcher's bytes) with a 99-minute timer; the comm file adds
`previewLoop` (past the file's last frame its inputs go on from there), `previewView` and
`previewFighter`. P1's stick is Dolphin's own in a live preview (it walks where the fighter stands).

- test_live_view: the Dolphin starts unthrottled (as the launcher's) and the picture comes only from
  the loop's first frame, the game then at its own speed; the stream gives JPEG frames; the match
  plays past the file's last frame; a pick
  swaps the fighter (Mario to Fox in costume 2, then Peach) in about 0.6 s each; the
  fighter walks away and back again and again without drifting off.
"""

from __future__ import annotations

import json
import socket
import threading
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.instance import DolphinInstance, InstanceConfig

import test_skin_preview as P

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

LOOP_FROM = 155  # preview_replay.rs PREVIEW_LOOP_FROM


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


def _frame_rate(port: int, secs: float = 3.0) -> float:
    """The JPEG parts a second the view's stream gives over `secs`."""
    s = socket.create_connection(("127.0.0.1", port), timeout=10)
    s.sendall(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
    buf = b""
    count = 0
    start = None
    while True:
        buf += s.recv(1 << 20)
        while (at := buf.find(b"\xff\xd9")) >= 0:
            buf = buf[at + 2:]
            if start is None:
                start = time.monotonic()  # (from the first whole frame)
            else:
                count += 1
        if start is not None and time.monotonic() - start >= secs:
            break
    s.close()
    return count / (time.monotonic() - start)


class _Arrivals:
    """When the view's JPEG frames come, read on a thread until stop()."""

    def __init__(self, port: int) -> None:
        self.times: list[float] = []
        self._stop = False
        self._sock = socket.create_connection(("127.0.0.1", port), timeout=10)
        self._sock.sendall(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        self._thread = threading.Thread(target=self._run, daemon=True)
        self._thread.start()

    def _run(self) -> None:
        buf = b""
        while not self._stop:
            try:
                buf += self._sock.recv(1 << 20)
            except OSError:
                return
            while (at := buf.find(b"\xff\xd9")) >= 0:
                buf = buf[at + 2:]
                self.times.append(time.monotonic())

    def stop(self) -> list[float]:
        self._stop = True
        self._sock.close()
        self._thread.join(5)
        return list(self.times)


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
            "previewLoop": LOOP_FROM, "previewView": {"width": 854, "height": 480, "fps": 60},
            "previewFighter": {"port": 0, "kind": kind, "costume": costume}}))

    request(B.CHAR_KIND["mario"], 0)
    args = ["-C", "Dolphin.Core.EmulationSpeed=0", "-C", "Logger.Logs.VIDEO=True", "-i", str(comm)]
    inst = dolphin("live", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                  extra_args=tuple(args)), client_timeout=60.0)
    d = inst.create()
    P._plugin_card(d / "Wii" / "sd.raw")
    launched = time.monotonic()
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
    # Nothing before the loop's first frame (the countdown, the camera still wide).
    shown_at = status().get("frame", 0)
    print(f"picture from frame {shown_at}, {time.monotonic() - launched:.1f} s after launch")
    assert shown_at >= LOOP_FROM, status()  # (the status' frames count from the file's first, 1)
    # Its first frame is the whole picture (after the unseen frames the stage is black for some
    # 16 frames: ~5 KB JPEGs; the stage and the fighter ~47 KB).
    first = _read_frames(port, 1)[0]
    (out / "first.jpg").write_bytes(first)
    assert len(first) > 20000, f"the first frame is {len(first)} bytes (black?)"
    # The game's 60 frames a second, all of them (Dolphin's VIDEO log has the encoder's cost every 10 s).
    rate = _frame_rate(port)
    print(f"view: {rate:.1f} frames a second")
    assert rate >= 50, rate
    # From there the game's own speed (60 frames a second), no longer unthrottled.
    f0, t0 = status().get("frame", 0), time.monotonic()
    time.sleep(2.0)
    speed = (status().get("frame", 0) - f0) / (time.monotonic() - t0)
    print(f"{speed:.0f} game frames a second once shown")
    assert 40 <= speed <= 75, speed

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
        watch = _Arrivals(port)
        time.sleep(0.5)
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
        # The picture is held while the fighter is swapped in (no fighter, the camera pulling back
        # and in again), and goes on once the new one stands.
        time.sleep(2.0)
        times = watch.stop()
        gaps = [(b - a, b) for a, b in zip(times, times[1:]) if b > t0]
        held, back = max(gaps)
        print(f"{name}: picture held {held:.2f} s, on again {back - t0:.2f} s after the pick")
        assert held > 0.3, f"the picture was not held ({held:.2f} s)"
        assert back - t0 < 3.0, f"the picture came back {back - t0:.2f} s after the pick"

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
    home = max(xs)  # (where it stands; the samples may start anywhere on its walk)
    assert min(xs) < home - 30, "it did not walk away"
    late = xs[len(xs) // 2:]
    assert max(late) > home - 10, "it did not come back"
    assert min(xs) > home - 90, "it walked too far"
    c.screenshot(str((out / "end.png").resolve()))
