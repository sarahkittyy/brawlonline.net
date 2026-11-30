"""Spectating an Other Games room through the server (docs/design/machine-spectating.md).

A logged-in host opens an Other Games room on a GameCube disc (armed from PPR_MODS_ROOM as the
launcher arms it) and plays it with the session's seeded test input. Its game uploads the
session's machine stream to our local mm under the room's stream (``mods-state``'s ``stream``),
through the P+ spectate uploader. A relay reads mm's ``GET /live/{stream}`` into a stream file, as
the launcher writes a spectated game's file, and a spectator Dolphin plays the session from that
file: it boots the same disc, holds no slot and has no connection to anyone. Every frame's
checksum must equal the players'.

A second member who joins the room later is a witness (its digests check the host's chunks); when
the host leaves, the witness's game takes the upload over and the spectator goes on.

Needs a GameCube disc the session keeps in sync: ``PPHARNESS_GC_ISO`` (Melee NTSC 1.02 was the
test game), the Dolphin build (``PPHARNESS_DOLPHIN``) and the online backend (``server`` marker).
"""

from __future__ import annotations

import base64
import json
import os
import threading
import time
import urllib.request
from pathlib import Path
from typing import Any

import pytest

from ppharness.backend import OnlineBackend, OnlineUser
from ppharness.instance import DolphinInstance, InstanceConfig, find_free_port

from test_online import _logged_in, _make_backend, _wait

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.slow]

ISO = os.environ.get("PPHARNESS_GC_ISO")
BUILD = {"hash": "cd" * 32, "name": "Melee test build"}
MAGIC = b"BMSTRM\x01\n"


@pytest.fixture(scope="module")
def backend() -> Any:
    be = _make_backend(spectate="on")
    try:
        yield be
    finally:
        be.stop()


def _online_ini(be: OnlineBackend) -> dict[str, dict[str, Any]]:
    return {"Online": {"UseDevServer": True, "MatchmakingPort": be.mm_port, "DevAccountsUrl": be.accounts_url}}


def _dolphin(tmp: Path, name: str, env: dict[str, str], ini: dict[str, Any] | None = None,
             user: OnlineUser | None = None, pads: tuple[int, ...] = (0,)) -> DolphinInstance:
    cfg = InstanceConfig(cpu_thread=True, video_backend="Null", standard_controllers=pads, other_ports="none",
                         dolphin_ini=ini or {},
                         config_args=[f"Dolphin.Core.DefaultISO={ISO}", "Logger.Options.WriteToFile=True",
                                      "Logger.Options.Verbosity=4", "Logger.Logs.Brawlback=True",
                                      "Logger.Logs.NETPLAY=True", "Dolphin.Core.WiiSDCard=False"])
    template = tmp / "template-user"
    (template / "Config").mkdir(parents=True, exist_ok=True)
    inst = DolphinInstance(name, port=find_free_port(), config=cfg, boot=ISO, instances_root=tmp, keep=True,
                           platform="headless", connect_timeout=120, env=env, template=template)
    user_dir = inst.create()
    if user:
        user.write_user_json(user_dir)
    inst.launch()
    inst.connect()
    if user:
        _logged_in(inst, user)
    return inst


class Relay:
    """mm's live stream into a stream file (what the launcher does for a spectator)."""

    def __init__(self, be: OnlineBackend, stream: str, path: Path) -> None:
        self.url = f"http://127.0.0.1:{be.mm_status_port}/live/{stream}"
        self.path = path
        self.chunks = 0
        self.lines: list[dict[str, Any]] = []
        self.thread = threading.Thread(target=self._run, daemon=True)
        path.write_bytes(MAGIC)

    def start(self) -> "Relay":
        self.thread.start()
        return self

    def _run(self) -> None:
        with urllib.request.urlopen(self.url, timeout=600) as r, self.path.open("ab") as f:
            for raw in r:
                if not raw.strip():
                    continue
                line = json.loads(raw)
                if line.get("t") == "chunk":
                    f.write(base64.b64decode(line["b"]))
                    f.flush()
                    self.chunks += 1
                else:
                    self.lines.append(line)
                if line.get("t") == "over":
                    return


def _live(be: OnlineBackend) -> list[dict[str, Any]]:
    with urllib.request.urlopen(f"http://127.0.0.1:{be.mm_status_port}/status", timeout=10) as r:
        return json.load(r).get("live") or []


@pytest.mark.skipif(not ISO, reason="PPHARNESS_GC_ISO (a GameCube disc, e.g. Melee NTSC 1.02) not set")
def test_a_spectator_follows_an_other_games_room_through_mm(backend: OnlineBackend, tmp_path: Path) -> None:
    be = backend
    alice = be.create_user("alice", "ALIC")
    bob = be.create_user("bob", "BOBB")
    room = {"host": True, "build": BUILD, "public": False, "controller": "gc"}
    host = _dolphin(tmp_path, "host", {"PPR_MODS_ROOM": json.dumps(room), "PPR_MACHINE_TEST_INPUT": "7:600"},
                    _online_ini(be), alice)
    joiner = spectator = None
    try:
        code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the room's code")
        # The room's stream is listed once the host's game uploads it.
        entry = _wait(lambda: next((e for e in _live(be) if e.get("mode") == "mods"), None), 90,
                      "the room's stream on mm")
        assert entry["room"] == code
        stream_file = tmp_path / "watch.mstr"
        relay = Relay(be, entry["id"], stream_file).start()
        _wait(lambda: relay.chunks >= 2, 60, "the stream's first chunks")
        spectator = _dolphin(tmp_path, "spectator", {"PPR_MACHINE_SESSION": json.dumps({"watch": str(stream_file)})},
                             pads=())

        def watch() -> dict[str, Any]:
            return spectator.client.call("machine_status").get("watch") or {}

        _wait(lambda: (watch().get("matched") or 0) > 600, 120, "the spectator's first 10 s in sync")

        # A member who joins is a witness; once it plays, the host leaves and its game takes over.
        joiner = _dolphin(tmp_path, "joiner", {"PPR_MODS_ROOM": json.dumps({"join": code, "build": BUILD, "controller": "gc"}),
                                               "PPR_MACHINE_TEST_INPUT": "8:600"}, _online_ini(be), bob)
        _wait(lambda: joiner.client.call("machine_status").get("phase") == "running", 180, "the joiner plays")
        _wait(lambda: (joiner.client.call("spectate_status") or {}).get("role") in ("witness", "primary"), 60,
              "the joiner's upload role")
        at_join = watch().get("next") or 0
        _wait(lambda: (watch().get("next") or 0) > at_join + 900, 120, "the spectator past the join")
        host_frame = host.client.call("machine_status").get("frame") or 0
        host.stop()
        _wait(lambda: (joiner.client.call("spectate_status") or {}).get("role") == "primary", 90,
              "the joiner's game takes the upload over")
        _wait(lambda: (watch().get("next") or 0) > host_frame + 900, 180, "the spectator past the takeover")

        w = watch()
        print(f"spectator: {w}")
        print(f"joiner upload: {joiner.client.call('spectate_status')}")
        assert w["mismatched"] == 0, f"the spectator lost sync at frame {w['first_mismatch']}"
        assert w["epochs"] >= 1, "the join's epoch reached the spectator"
        assert not [ln for ln in relay.lines if ln.get("t") == "bad"], relay.lines
        js = joiner.client.call("machine_status")
        assert js.get("desyncs") == 0
    finally:
        for inst in (spectator, joiner, host):
            if inst is not None:
                try:
                    inst.stop()
                except Exception:  # noqa: BLE001
                    pass
