"""A real Wii (or the Dolphin that stands in for one) with a test bench build of the plugin, seen as a harness client.

``HarnessClient``'s calls that a console can answer: memory, controllers, waiting and pictures, over UDP with the thread
in ``game-code/PPOnline/source/wii/bench.cpp``. ``tools/gamecode/drive.py`` and the tests' ``WiiGame`` work with it as
with a Dolphin. A frame here is one PADRead of the game's.
"""
from __future__ import annotations

import os
import socket
import struct
import threading
import time
import zlib
from pathlib import Path
from typing import Any, Mapping, Sequence

from . import protocol
from .client import HarnessClient, HarnessCommandError, HarnessConnectionError, HarnessTimeoutError

PORT = 43326
MAGIC = 0x424F4231                        # "BOB1"
HELLO, READ, WRITE, PAD, SCRIPT, RELEASE, PROFILE, LEAVE, CALL = range(9)
DATA = 1408                               # bytes of memory in one answer
SAMPLES, LOOK = 1024, 96                  # bench.cpp Samples, and the bytes of each
_HEAD = struct.Struct(">IIBBHI")
STATE = "version polls ticks samples taken period rollback scripts refused error result faults".split()
# PAD's bits
BUTTONS = {"DLEFT": 1, "DRIGHT": 2, "DDOWN": 4, "DUP": 8, "Z": 0x10, "R": 0x20, "L": 0x40, "A": 0x100, "B": 0x200,
           "X": 0x400, "Y": 0x800, "START": 0x1000}


def _pad(p: Mapping[str, Any]) -> bytes:
    bits = 0
    for b in protocol.normalize_buttons(p["buttons"]):
        bits |= BUTTONS[b]

    def axis(v: int) -> int:                 # a real controller's reach, not the full byte
        return max(-100, min(100, v - 128))
    left, right = int(p["l"]), int(p["r"])
    return struct.pack(">H4b2B2BbB", bits, axis(p["main"][0]), axis(p["main"][1]), axis(p["c"][0]), axis(p["c"][1]),
                       left, right, 0, 0, 0, 0)


class WiiConsole(HarnessClient):
    def __init__(self, host: str, port: int = PORT, timeout: float = 5.0):
        super().__init__(port, host, timeout)
        self._udp: socket.socket | None = None
        self._id = int(time.time() * 1000) & 0xFFFFFFF
        self._udp_lock = threading.RLock()

    # ---- questions and answers
    @property
    def connected(self) -> bool:
        return self._udp is not None

    def open(self, timeout: float | None = None) -> "WiiConsole":
        self._udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self._udp.connect((self.host, self.port))
        try:
            self.state(timeout or 3.0)
        except HarnessTimeoutError as e:
            self.close()
            raise HarnessConnectionError(f"no answer from {self.host}: the game is not running there, or not with a bench build") from e
        return self

    def close(self) -> None:
        with self._udp_lock:
            if self._udp is not None:
                try:
                    self._ask([(RELEASE, 0, 0, b"", 0)], 0.5)
                except HarnessTimeoutError:
                    pass
                self._udp.close()
                self._udp = None

    def _ask(self, questions: list[tuple[int, int, int, bytes, int]], timeout: float | None = None) -> list[bytes]:
        """(op, port, address, data, size) each; at most eight on their way, asked again after a moment."""
        with self._udp_lock:
            if self._udp is None:
                raise HarnessConnectionError("not connected")
            first, answers = self._id, [None] * len(questions)  # type: list[Any]
            self._id += len(questions)
            waiting: dict[int, float] = {}
            todo = iter(range(len(questions)))
            deadline = time.monotonic() + (timeout or self.timeout) + len(questions) / 100
            wait = 0.05

            def ask(i: int) -> None:
                op, port, addr, data, size = questions[i]
                assert self._udp
                try:
                    self._udp.send(_HEAD.pack(MAGIC, (first + i) & 0xFFFFFFFF, op, port, size or len(data), addr) + data)
                except OSError:
                    pass
                waiting[i] = time.monotonic()
            for i in todo:
                ask(i)
                if len(waiting) == 8:
                    break
            while waiting:
                now = time.monotonic()
                if now > deadline:
                    raise HarnessTimeoutError(f"no answer from the Wii at {self.host}")
                self._udp.settimeout(wait)
                try:
                    raw = self._udp.recv(2048)
                except (socket.timeout, ConnectionResetError):
                    raw = b""
                if len(raw) >= _HEAD.size:
                    magic, rid, op, bad, size, addr = _HEAD.unpack_from(raw)
                    i = (rid - first) & 0xFFFFFFFF
                    if magic == MAGIC and i in waiting:
                        del waiting[i]
                        if bad:
                            raise HarnessCommandError("wii", f"refused: op {op} at {addr:08x}")
                        answers[i] = raw[_HEAD.size:_HEAD.size + size]
                        n = next(todo, None)
                        if n is not None:
                            ask(n)
                for i, at in list(waiting.items()):
                    if time.monotonic() - at > 0.15:
                        ask(i)
            return answers

    def state(self, timeout: float | None = None) -> dict[str, int]:
        raw = self._ask([(HELLO, 0, 0, b"", 0)], timeout)[0]     # an older plugin says less
        out = dict(zip(STATE, struct.unpack(">9IiII", raw[:48].ljust(48, b"\0"))))
        self.fault = struct.unpack(">16I", raw[48:112].ljust(64, b"\0"))
        return out

    # ---- HarnessClient's
    def ping(self, timeout: float | None = None, check_version: bool = True) -> int:
        self.state(timeout)
        return protocol.PROTOCOL_VERSION

    def read_mem(self, addr: int | str, length: int) -> bytes:
        a, n = protocol.parse_addr(addr), int(length)
        return b"".join(self._ask([(READ, 0, a + i, b"", min(DATA, n - i)) for i in range(0, n, DATA)])) if n else b""

    def write_mem(self, addr: int | str, data: bytes | bytearray | str) -> None:
        b = bytes.fromhex(data) if isinstance(data, str) else bytes(data)
        a = protocol.parse_addr(addr)
        self._ask([(WRITE, 0, a + i, b[i:i + DATA], 0) for i in range(0, len(b), DATA)])

    def call(self, cmd: str, *, timeout: float | None = None, **args: Any) -> dict[str, Any]:
        if cmd == "status":
            s = self.state(timeout)
            return {"state": "running", "frame": s["polls"], "input_polls": s["polls"], "game_id": "RSBE01"}
        if cmd == "read_u32":
            return {"value": int.from_bytes(self.read_mem(args["addr"], 4), "big")}
        if cmd == "pad_set":
            self._ask([(PAD, args["port"], 0, _pad(args), 0)], timeout)
            return {}
        if cmd == "pad_clear":                # still plugged in, nothing pressed; close() gives the port back
            self._ask([(PAD, args["port"], 0, _pad({"buttons": [], "main": (128, 128), "c": (128, 128), "l": 0, "r": 0}), 0)], timeout)
            return {}
        if cmd == "pad_script":
            now, at, frames = self.state()["polls"], 0, args["frames"]
            for i in range(0, len(frames), 64):
                part = frames[i:i + 64]
                if i:                        # its place is free when the part before it is through
                    self.wait_frame(input_polls=now + at, timeout_ms=60000)
                self._ask([(SCRIPT, args["port"], 0, b"".join(_pad(f) + struct.pack(">HH", min(f["hold"], 65535), 0) for f in part), 0)], timeout)
                at += sum(f["hold"] for f in part)
            return {"starts_at": now + 1, "ends_at": now + 1 + at}
        if cmd == "pad_script_status":
            left = self.state()["scripts"] >> 8 * args["port"] & 255
            return {"active": left > 0, "remaining": left}
        if cmd == "wait_frame":
            want = args.get("input_polls", args.get("frame"))
            end = time.monotonic() + args.get("timeout_ms", 10000) / 1000
            while True:
                polls = self.state(timeout)["polls"]
                if polls >= want:
                    return {"frame": polls, "input_polls": polls}
                if time.monotonic() > end:
                    raise HarnessTimeoutError(f"the Wii is at frame {polls}, not {want}")
                time.sleep(min(max((want - polls) / 60 - 0.01, 0.004), 0.5))
        if cmd == "screenshot":
            return self._screenshot(Path(args["path"]))
        raise HarnessCommandError(cmd, "a Wii has no such call")

    def scene(self) -> str:
        from . import brawl
        return str(brawl.read_scene(self.read_mem).name)

    def _screenshot(self, path: Path) -> dict[str, Any]:
        """The picture the video hardware reads: YUYV, 640 wide. Both of its two frame buffers are drawn in turns, so one
        that moves can be of two frames."""
        base = int.from_bytes(self.read_mem(0xCC00201C, 4), "big")
        at = (base & 0xFFFFFF) << 5 if base & 0x10000000 else base & 0xFFFFFF
        w, h = 640, 480
        raw = self.read_mem((0xD0000000 if at >= 0x10000000 else 0xC0000000) + (at & 0x0FFFFFFF), w * h * 2)
        import numpy as np
        v = np.frombuffer(raw, np.uint8).reshape(h, w // 2, 4).astype(float)
        y = (v[:, :, [0, 2]].reshape(h, w) - 16) * 1.164
        cb, cr = v[:, :, 1].repeat(2, 1) - 128, v[:, :, 3].repeat(2, 1) - 128
        rgb = np.stack([y + 1.596 * cr, y - .392 * cb - .813 * cr, y + 2.017 * cb], -1).clip(0, 255).astype(np.uint8)

        def chunk(kind: bytes, data: bytes) -> bytes:
            return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
        rows = b"".join(b"\0" + row.tobytes() for row in rgb)
        path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) +
                         chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b""))
        return {"path": str(path), "width": w, "height": h}

    # ---- the console's own
    def profile(self, rate: int) -> None:
        """`rate` looks a second at what the console is doing (0: none); samples() has them."""
        # A little off the round number: the plugin's threads wake every millisecond, and it would see only them.
        self._ask([(PROFILE, 0, int(60750000 / rate * 0.9871) | 1 if rate else 0, b"", 0)])

    def leave(self) -> None:
        """Out of the game, to the Homebrew Channel."""
        self._ask([(LEAVE, 0, 0, b"", 0)])

    def run(self, function: int, *args: int, timeout: float = 5.0) -> int:
        """A function in the console's memory, in the bench's thread: up to four numbers in, one out."""
        a = [x & 0xFFFFFFFF for x in args] + [0] * (4 - len(args))
        raw = self._ask([(CALL, 0, function, struct.pack(">4I", *a), 0)], timeout)[0]
        return int(struct.unpack_from(">I", raw, 40)[0])
