"""A whole-machine session (Other Games, Core/Rollback/MachineSession.cpp) lives through control
messages no Dolphin sends. The session's port takes a connection from anyone and reads its messages
before it knows who sent them, so one message must never end the game: picojson aborts the process
for a number that overflows a double (1e999) and recurses once per bracket.

One Dolphin plays Brawl's disc in a session that waits for another player. That player is this
test: enough of ENet's protocol to connect and send reliable messages (a new connection for each,
as each may be refused).

Instances are named ``mhp-*``.
"""

from __future__ import annotations

import json
import random
import socket
import struct
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig

pytestmark = [pytest.mark.slow, pytest.mark.dolphin]

CHANNEL_CONTROL = 1  # MachineSession.cpp
ACK, CONNECT, VERIFY_CONNECT, SEND_RELIABLE = 1, 2, 3, 6
WANTS_ACK = 0x80
# Bytes after the 4-byte command header, and where a command's data length is among them.
SIZES = {1: 4, 2: 44, 3: 40, 4: 4, 5: 0, 6: 2, 7: 4, 8: 20, 9: 4, 10: 8, 11: 12, 12: 20}
DATA_LEN_AT = {6: 0, 7: 2, 8: 2, 9: 2, 12: 2}


class Peer:
    """An ENet connection to 127.0.0.1:port."""

    def __init__(self, port: int) -> None:
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.sock.bind(("127.0.0.1", 0))
        self.to = ("127.0.0.1", port)
        self.head = 0x0FFF  # their id for us and the session, once they answered
        self.received: list[bytes] = []
        self.acked: set[tuple[int, int]] = set()
        self.verified = False
        self.connect = struct.pack(">HBB10I", 0, 0xFF, 0xFF, 1392, 65536, 8, 0, 0, 5000, 2, 2,
                                   random.getrandbits(32), 0)

    def _send(self, command: int, channel: int, seq: int, body: bytes) -> None:
        now = int(time.monotonic() * 1000) & 0xFFFF
        self.sock.sendto(struct.pack(">HHBBH", self.head | 0x8000, now, command, channel, seq) + body, self.to)

    def pump(self, seconds: float) -> None:
        end = time.monotonic() + seconds
        while (left := end - time.monotonic()) > 0:
            self.sock.settimeout(left)
            try:
                data = self.sock.recv(4096)
            except (TimeoutError, ConnectionResetError):
                continue
            head, = struct.unpack_from(">H", data)
            sent = struct.unpack_from(">H", data, 2)[0] if head & 0x8000 else 0
            at = 4 if head & 0x8000 else 2
            while at + 4 <= len(data):
                command, channel, seq = struct.unpack_from(">BBH", data, at)
                kind, body = command & 0x0F, at + 4
                if kind not in SIZES:
                    break
                size = SIZES[kind]
                if kind in DATA_LEN_AT:
                    size += struct.unpack_from(">H", data, body + DATA_LEN_AT[kind])[0]
                if kind == VERIFY_CONNECT:
                    peer_id, _, session = struct.unpack_from(">HBB", data, body)
                    self.head = peer_id | (session << 12)
                    self.verified = True
                elif kind == ACK:
                    self.acked.add((channel, struct.unpack_from(">H", data, body)[0]))
                elif kind == SEND_RELIABLE:
                    self.received.append(data[body + 2:body + size])
                if command & WANTS_ACK:
                    self._send(ACK, channel, seq, struct.pack(">HH", seq, sent))
                at = body + size

    def open(self, timeout: float) -> bool:
        end = time.monotonic() + timeout
        while not self.verified and time.monotonic() < end:
            self._send(CONNECT | WANTS_ACK, 0xFF, 1, self.connect)
            self.pump(0.25)
        # Their hello comes once their side is connected.
        while self.verified and not self.received and time.monotonic() < end:
            self.pump(0.05)
        return bool(self.received)

    def message(self, data: bytes) -> bool:
        """Sends one control message, as the connection's first; True once ENet acknowledged it."""
        for _ in range(20):
            self._send(SEND_RELIABLE | WANTS_ACK, CHANNEL_CONTROL, 1, struct.pack(">H", len(data)) + data)
            self.pump(0.1)
            if (CHANNEL_CONTROL, 1) in self.acked:
                return True
        return False


# The harmless ones first: they show that the session takes a connection and a message each time.
MESSAGES = {
    "empty object": b"{}",
    "not an object": b"[1]",
    "not JSON": bytes(range(256)),
    "a slot past a double": b'{"type":"hello","slot":1e999}',
    "a clock past a double": b'{"type":"hello","slot":0,"rtc":-1e999}',
    "a long whole number": b'{"type":"hello","slot":1' + b"0" * 400 + b"}",
    "in a list": b'{"type":"epoch_go","move":[1e999,0]}',
    "brackets": b"[" * 1300,
    "brackets in an object": b'{"type":' + b"[" * 1300,
}


def test_machine_session_survives_hostile_control_messages(dolphin: Callable[..., DolphinInstance]) -> None:
    iso: Path = paths.game_iso() or paths.fallback_iso()
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    # This test is player 1, the game player 2.
    session = {"slot": 1, "port": port, "peers": [{"slot": 0, "host": "127.0.0.1", "port": 9}], "delay": 1}
    cfg = InstanceConfig(cpu_thread=True, video_backend="Null", standard_controllers=(0,), other_ports="none",
                         config_args=["Dolphin.Core.WiiSDCard=False", f"Dolphin.Core.DefaultISO={iso}",
                                      "Logger.Options.WriteToFile=True", "Logger.Options.Verbosity=4",
                                      "Logger.Logs.Brawlback=True"])
    inst = dolphin("mhp-0", config=cfg, boot=str(iso), connect_timeout=120,
                   env={"PPR_MACHINE_SESSION": json.dumps(session)})
    inst.create()
    inst.launch()
    inst.connect()

    first = Peer(port)
    assert first.open(60), "the session never answered a connection"
    assert json.loads(first.received[0])["type"] == "hello", first.received[0]
    assert inst.process is not None
    for what, data in MESSAGES.items():
        peer = Peer(port)
        assert peer.open(10), f"{what}: the session took no connection before it"
        peer.message(data)
        # The network thread still answers a new connection (a crashing game can take seconds to exit).
        alive = Peer(port).open(10)
        assert alive, f"{what}: the game stopped (exit code {inst.process.poll()})"
        print(f"{what}: still running", flush=True)

    # A real hello still counts: the session has its other player (of two connections, both sides
    # keep the lower slot's, which is this one).
    peer = Peer(port)
    assert peer.open(10)
    assert peer.message(b'{"type":"hello","slot":0,"name":"P1","playing":true,"proto":1}')
    peer.pump(0.5)
    status: dict[str, Any] = inst.client.call("machine_status")
    print(json.dumps(status)[:1500], flush=True)
    assert any(p["slot"] == 0 and p["connected"] for p in status["peers"]), status["peers"]
