"""Only B skips corrections. A sends small stick changes, then presses outside the dead zone.
Check every confirmed frame against A, which still rolls back as before."""

from __future__ import annotations

import os
from typing import Callable

import pytest

from ppharness import crossplay
from ppharness.client import PadInput
from ppharness.instance import DolphinInstance
from ppharness.recomp import recomp_build, wsl_build
from test_online_game import _connected_direct, backend, online_set  # noqa: F401

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]


def _exercise(a, b) -> None:
    def advance(frames):
        target = online_set.gstatus(b.c)["current_frame"] + frames
        online_set.wait(lambda: online_set.gstatus(b.c)["current_frame"] >= target,
                        90, f"frame {target} on the receiving peer")

    def changes(xs):
        a.c.pad_script(a.pad, [PadInput(main=(x, 128), hold=2) for x in xs] * 120)
        advance(30)  # leave the last input of the preceding phase behind
        before = online_set.gstatus(b.c)
        advance(450)
        after = online_set.gstatus(b.c)
        skipped, ran = (after[k] - before[k] for k in ("resimulations_skipped", "frames_resimulated"))
        assert skipped + ran > 0, ("no late corrections during stick changes", xs, before, after)
        return skipped, ran

    start = online_set.gstatus(b.c)["current_frame"]
    skipped, ran = changes((110, 146, 112, 144))
    if os.environ.get("PPHARNESS_MOD_FOLDER") == "vBrawl":
        assert skipped == 0 and ran > 0, (skipped, ran)
    else:
        assert skipped > 0, (skipped, ran)
    # A direction change must still resimulate even after a successful skip.
    skipped, ran = changes((40, 216, 40, 216))
    assert ran > 0, (skipped, ran)
    states = [online_set.gstatus(g.c) for g in (a, b)]
    assert all(s["phase"] == "running" and s["desyncs_detected"] == 0 for s in states), states
    assert states[0]["resimulations_skipped"] == 0, states[0]
    if os.environ.get("PPHARNESS_MOD_FOLDER") == "vBrawl":
        assert states[1]["resimulations_skipped"] == 0, states[1]
    last = min(s["current_frame"] for s in states) - online_set.CONFIRM_MARGIN
    assert last >= start + 900, (start, last)
    checks = [dict((r[0], r[1]) for r in g.c.call("gprb_checksums", since=0)["rows"]) for g in (a, b)]
    for frame in range(start, last + 1):
        assert checks[0][frame] == checks[1][frame], frame


def _c_stick_jumps(a, b) -> None:
    """Bug report #1274: jumps out of shield with the C-stick, let go as the fighter leaves the ground. Its height then
    decides between a short and a full hop (26 and up), far below where it counts as pressed."""
    start = online_set.gstatus(b.c)["current_frame"]
    jump = [PadInput(buttons=["L"], l=255, c=(128, 128 + y)) for y in (5, 26, 57, 62, 41, 12, 1)]
    # 64 frames a jump and a hitch every 61: each frame of the jump gets to be the guessed one.
    a.c.pad_script(a.pad, [*jump, PadInput(buttons=["L"], l=255, hold=57)] * 70)

    def done():
        states = [online_set.gstatus(g.c) for g in (a, b)]
        assert all(s["phase"] == "running" and s["desyncs_detected"] == 0 for s in states), states
        return states[1]["current_frame"] >= start + 64 * 64

    online_set.wait(done, 150, "the C-stick jumps")
    assert online_set.gstatus(b.c)["frames_resimulated"] > 0


def _play(backend, dolphin: Callable[..., DolphinInstance], gpu_backend: str, name: str,
          exercise=_exercise) -> None:
    # Auto delay can absorb the entire link latency. Hitch the sender every 61 displayed
    # frames instead, walking through the stick cycle on both Dolphin and EmissaryRecomp.
    key = "PPR_GPRB_INPUT_EQUIVALENCE"
    ini = {"Online": {"InputDelay": 1}}
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, name, ("exact", "trim"),
                                   inst_names=(f"{name}-a", f"{name}-b"), stocks=99,
                                   dolphin_ini=(ini, ini),
                                   env=({key: "0", "PPR_GPRB_TEST_HITCH": "61:120"}, {}))
    try:
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)),
                        240, "both players in the match")
        exercise(a, b)
    finally:
        for g in (a, b):
            g.c.mm_cancel()


def test_equivalent_inputs(backend, dolphin, gpu_backend, monkeypatch) -> None:
    monkeypatch.delenv("PPR_GPRB_INPUT_EQUIVALENCE", raising=False)
    # A configured recomp otherwise replaces both players, even in the Dolphin control.
    monkeypatch.setenv("PPHARNESS_RECOMP_NAMES", "(?!)")
    _play(backend, dolphin, gpu_backend, "equivalent")


def test_c_stick_jumps_let_go_late(backend, dolphin, gpu_backend, monkeypatch) -> None:
    monkeypatch.delenv("PPR_GPRB_INPUT_EQUIVALENCE", raising=False)
    monkeypatch.setenv("PPHARNESS_RECOMP_NAMES", "(?!)")
    _play(backend, dolphin, gpu_backend, "c-stick-jumps", _c_stick_jumps)


@pytest.mark.parametrize("recomp", ["a", "b", "both"])
def test_equivalent_inputs_crossplay(recomp, backend, dolphin, gpu_backend, monkeypatch) -> None:
    monkeypatch.delenv("PPR_GPRB_INPUT_EQUIVALENCE", raising=False)
    if not (recomp_build() or wsl_build()):
        pytest.skip("set PPHARNESS_RECOMP or PPHARNESS_RECOMP_WSL")
    variant = "vs_recomp" if recomp == "both" else "vs_dolphin"
    crossplay.run(variant, f"-{recomp}$", "-[ab]$", monkeypatch, backend, dolphin,
                  lambda factory: _play(backend, factory, gpu_backend, f"equivalent-{recomp}"),
                  game_reports=False)
