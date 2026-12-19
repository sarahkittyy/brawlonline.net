"""Settings > Game > Pause Behavior: Hold (`[Online] HoldToPause`) in matches with a real pause.

That player's START pauses only once held 50 frames (P+'s own Hold START, on for that machine
alone: online_match.cpp noPause, docs/game-code.md "Pause Behavior: Hold"), whatever the match's
pause rule; the other players pause as the rule says. Direct stands in for a room: both take the
pause rule from the server's rules and pause the same way."""
from __future__ import annotations

import json
from typing import Callable, Iterator

import pytest

from ppharness import paths
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online import _make_backend
from test_online_alt_costumes import _running
from test_online_game import Game, _confirmed_checksums, _connected_direct, backend  # noqa: F401 (fixture)
from test_online_ranked import _paused
import online_set  # noqa: E402
import ppom  # noqa: E402

PPLUS_PAUSE_OFF = 0x80584084


@pytest.fixture(scope="module")
def hold_rule_backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    """The server with Direct's pause rule at P+'s hold (as a room's ruleset can set it)."""
    rulesets = json.loads((paths.workspace_root() / "server" / "config" / "rulesets.json").read_text(encoding="utf-8"))
    rulesets["direct"]["rules"] = dict(rulesets["direct"]["rules"], pause="hold")
    path = tmp_path_factory.mktemp("rulesets") / "rulesets.json"
    path.write_text(json.dumps(rulesets), encoding="utf-8")
    be = _make_backend(rulesets_file=path)
    try:
        yield be
    finally:
        be.stop()


def _match(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
           test: str) -> tuple[Game, Game, Game, Game]:
    """A with Pause Behavior: Hold, B without, in a running Direct match; (a, b, host, joiner)."""
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, test, ("rhea", "sage"),
                                  dolphin_ini=({"Online": {"HoldToPause": True}}, None))
    host, join = _running(a, b)
    assert online_set.local(a.c)["codes"] == ppom.CODE_HOLD_TO_PAUSE
    assert online_set.local(b.c)["codes"] == 0
    return a, b, host, join


def _both_paused(a: Game, b: Game, want: bool, what: str) -> None:
    online_set.wait(lambda: all(_paused(g) == want for g in (a, b)), 10, what)


def _settle(a: Game, b: Game) -> None:
    a.steps("wait 40")
    for g in (a, b):
        assert online_set.gstatus(g.c)["phase"] == "running", g.name
        assert not g.debug_scratch()[10] & 0x40000, (g.name, "a quit")


def _in_sync(host: Game, join: Game) -> None:
    ck = _confirmed_checksums(host, join)
    assert ck["mismatches"] == 0 and ck["compared"] > 300, ck
    for g in (host, join):
        g.c.mm_cancel()


@pytest.mark.slow
def test_hold_to_pause_in_a_press_pause_match(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                              gpu_backend: str) -> None:
    """Direct's pause rule is a press. A (Hold): a tap and a 30-frame hold pause nothing, 70 frames
    pause both machines, a tap unpauses both. B (Press): a tap pauses both, a tap unpauses. Every
    confirmed checksum agrees."""
    a, b, host, join = _match(backend, dolphin, gpu_backend, "hold-to-pause-press-rule")
    assert a.c.read_u32(PPLUS_PAUSE_OFF) == 2 and b.c.read_u32(PPLUS_PAUSE_OFF) != 2
    a.steps("wait 60", "tap START", "wait 40")
    assert not _paused(a) and not _paused(b), "A's tap paused"
    a.steps("hold START 30", "wait 40")
    assert not _paused(a) and not _paused(b), "A's 30-frame hold paused"
    a.steps("hold START 70")
    _both_paused(a, b, True, "A's held START to pause both")
    a.shot("01-a-held")
    a.steps("wait 30", "tap START")
    _both_paused(a, b, False, "A's tap to unpause both")
    _settle(a, b)
    b.steps("tap START")
    _both_paused(a, b, True, "B's tap to pause both")
    b.shot("02-b-pressed")
    b.steps("wait 30", "tap START")
    _both_paused(a, b, False, "B's tap to unpause both")
    _settle(a, b)
    _in_sync(host, join)


@pytest.mark.slow
def test_hold_to_pause_in_a_hold_pause_match_is_not_longer(hold_rule_backend: OnlineBackend,
                                                           dolphin: Callable[..., DolphinInstance],
                                                           gpu_backend: str) -> None:
    """Direct's pause rule is P+'s hold, so everyone holds 50 frames already. A (Hold) is not held
    twice as long: 60 frames pause both. B (Press, but the rule's hold): a tap pauses nothing,
    60 frames pause both."""
    a, b, host, join = _match(hold_rule_backend, dolphin, gpu_backend, "hold-to-pause-hold-rule")
    a.steps("wait 60", "hold START 60")
    _both_paused(a, b, True, "A's 60-frame hold to pause both")
    a.steps("wait 30", "tap START")
    _both_paused(a, b, False, "A's tap to unpause both")
    _settle(a, b)
    b.steps("tap START", "wait 40")
    assert not _paused(a) and not _paused(b), "B's tap paused under the hold rule"
    b.steps("hold START 60")
    _both_paused(a, b, True, "B's 60-frame hold to pause both")
    b.steps("wait 30", "tap START")
    _both_paused(a, b, False, "B's tap to unpause both")
    _settle(a, b)
    _in_sync(host, join)
