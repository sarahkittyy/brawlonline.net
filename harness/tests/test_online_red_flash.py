"""Gecko Codes > Red Flash on L-Cancel Failure (docs/game-code.md, Gecko Codes; GitHub issue #32,
AlephZeroChill's test from the patch there, on LOCAL.codes): two Direct peers on Final Destination,
one with `[Online] RedFlashLCancel`, the other with `[Online] DisableScreenShake` (each machine's own
Gecko Codes). A missed L-cancel flashes that player's fighter red on that machine only, a made one
P+'s own white on both, a miss by the other player and a landing without an aerial nothing; every
confirmed checksum agrees."""

from __future__ import annotations

import struct
from dataclasses import dataclass
from typing import Callable

import pytest

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.client import PadInput
from ppharness.instance import DolphinInstance

from test_online_alt_costumes import _running
from test_online_game import Game, _confirmed_checksums, _connected_direct, backend  # noqa: F401 (fixture)
import online_set  # noqa: E402
import ppom  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow]

RED, WHITE = b"\xff\x00\x00", b"\xff\xff\xff"


@dataclass(frozen=True)
class FighterSample:
    landings: float
    successes: float
    colour: bytes
    flash_on: bool
    action: int


def _modules(g: Game) -> dict[int, tuple[int, int, int]]:
    """Each fighter's L-cancel counters and colour blend module (P+ 3.2.1)."""
    m = B.Mem(g.c.read_mem)
    entries = m.ptr(B.FT_ENTRY_MANAGER)
    result = {}
    for i in range(m.u32(B.FT_ENTRY_MANAGER + 4)):
        entry = entries + i * B.FTE_SIZE
        port = m.s32(entry + B.FTE_PLAYER_NO)
        if port not in (0, 1):
            continue
        enu = m.chain(B._fighter_of_entry(m, entry) + B.FIGHTER_ACCESSER, B.ACC_ENUMERATION)
        floats = m.chain(enu + 0x64, 0x20, 0x14)
        result[port] = (floats + 42 * 4, m.ptr(enu + B.ENUM_COLOR_BLEND), m.ptr(enu + 0x70) + 0x34)
    assert set(result) == {0, 1}, result
    return result


def _hop(games: tuple[Game, Game], actor: Game, *, aerial: bool = True,
         shield_at: int | None = None) -> list[dict[tuple[str, int], FighterSample]]:
    """One short hop on FD; shield_at is a script frame, starting at zero."""
    try:
        for g in games:
            g.c.pause()
        modules = {g.name: _modules(g) for g in games}

        def sample() -> dict[tuple[str, int], FighterSample]:
            result = {}
            for g in games:
                for port, (stats, cb, status) in modules[g.name].items():
                    landings, successes = struct.unpack(">ff", g.c.read_mem(stats, 8))
                    # Colour bytes remain stale after a flash; also read the enable byte.
                    blend = g.c.read_mem(cb + 0xB8, 0x35)
                    action = struct.unpack(">i", g.c.read_mem(status, 4))[0]
                    result[g.name, port] = FighterSample(landings, successes, blend[:4], bool(blend[0x34]), action)
            return result

        rows = [sample()]
        inputs = []
        for frame in range(80):
            buttons = []
            if frame < 3:
                buttons.append("X")
            if aerial and 6 <= frame < 9:
                buttons.append("A")
            if frame == shield_at:
                buttons.append("L")
            inputs.append(PadInput(buttons=buttons, main=(128, 0) if 9 <= frame < 30 else (128, 128)))
        actor.c.pad_script(actor.pad, inputs)
        for _ in range(80):
            for g in games:
                g.c.frame_advance()
            rows.append(sample())
        return rows
    finally:
        for g in games:
            g.c.resume()


def _check_landing(rows, actor_port: int, *, landings: int, successes: int) -> None:
    for key, before in rows[0].items():
        samples = [row[key] for row in rows]
        after = samples[-1]
        expected = (landings, successes) if key[1] == actor_port else (0, 0)
        actual = (after.landings - before.landings, after.successes - before.successes)
        assert actual == expected, (key, samples)
        if landings == 0 and key[1] == actor_port:
            assert any(s.action in (22, 23) for s in samples), ("no empty landing", key, samples)


def _check_flashes(rows, expected: dict[tuple[str, int], bytes]) -> None:
    for key, before in rows[0].items():
        samples = [row[key] for row in rows]
        after = samples[-1]
        active = [i for i, sample in enumerate(samples) if sample.flash_on]
        colour = expected.get(key)
        assert {samples[i].colour[:3] for i in active} == ({colour} if colour else set()), (key, samples)
        assert not before.flash_on and not after.flash_on, (key, samples)
        if not colour:
            continue

        landed = next(i for i, sample in enumerate(samples) if sample.landings > before.landings)
        assert landed <= active[0] <= landed + 1, (key, samples)
        assert 2 <= len(active) <= 6 and active[-1] - active[0] + 1 == len(active), (key, samples)
        alphas = [samples[i].colour[3] for i in active]
        assert all(x > y for x, y in zip(alphas, alphas[1:])), (key, alphas)
        assert after.colour[3] == 0, (key, after)


def test_red_flash_is_local_and_the_match_stays_in_sync(backend: OnlineBackend,
                                                        dolphin: Callable[..., DolphinInstance],
                                                        gpu_backend: str) -> None:
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "red-flash", ("faye", "gail"),
                                  dolphin_ini=({"Online": {"RedFlashLCancel": True}},
                                               {"Online": {"DisableScreenShake": True}}),
                                  pick_game_1=False)
    online_set.wait(lambda: all(g.scene() == "scSelStage" for g in (a, b)), 90, "both stage selects")
    a.steps("wait 40")
    B.sss_pick_stage(a.c, B.STAGE_KIND["final_destination"], 0)
    host, join = _running(a, b)
    ports = {g.name: online_set.local(g.c)["local_port"] for g in (a, b)}
    assert online_set.local(a.c)["codes"] == ppom.CODE_RED_FLASH_L_CANCEL
    assert online_set.local(b.c)["codes"] == ppom.CODE_NO_SCREEN_SHAKE

    missed = _hop((a, b), a)
    _check_landing(missed, ports[a.name], landings=1, successes=0)
    _check_flashes(missed, {(a.name, ports[a.name]): RED})

    made = _hop((a, b), a, shield_at=18)
    _check_landing(made, ports[a.name], landings=1, successes=1)
    _check_flashes(made, {(g.name, ports[a.name]): WHITE for g in (a, b)})

    disabled = _hop((a, b), b)
    _check_landing(disabled, ports[b.name], landings=1, successes=0)
    _check_flashes(disabled, {})

    empty = _hop((a, b), a, aerial=False)
    _check_landing(empty, ports[a.name], landings=0, successes=0)
    _check_flashes(empty, {})

    a.steps("wait 300")
    ck = _confirmed_checksums(host, join)
    assert ck["mismatches"] == 0 and ck["compared"] > 300, ck
    for g in (a, b):
        assert online_set.gstatus(g.c)["phase"] == "running", g.name
        assert not online_set.local(g.c)["disconnected"], g.name
    for g in (a, b):
        g.c.mm_cancel()
