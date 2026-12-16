"""Half-frame fractional input delay (docs/gameplay-rollback-status.md).

Polls and sends the local controller ``fractional_delay_ms`` early inside PacedSleepUntil
(CoreTiming::PacedSleepPoll), anchoring GekkoNet's local_adv to t_poll so time sync stays
symmetric and unilateral use smooths only the player who enabled it.

Cases:
- ``test_unilateral_smooth_profile_smooths_own_screen_only``: on ``r80j2`` (80 ms RTT, 2 ms
  jitter), A uses Normal (``2.0f``) and B uses Smooth (``2.5f`` instead of jumping to 3 frames);
  B's rollbacks drop sharply while A keeps rolling back normally, with every ``input_fidelity``
  oracle check green on both machines.
- ``test_live_profile_switch_mid_match_keeps_sync``: on ``r44j2`` (44 ms RTT, 2 ms jitter), both
  auto-pick Normal ``1.5f``; A switches mid-match through Aggressive (``1.0f``) -> fixed ``1.5f``
  -> fixed ``2.0f`` -> fixed ``2.5f`` -> Normal (``1.5f``) via ``gprb_set_delay`` while B stays
  untouched and every confirmed frame agrees on both machines.

Run: ``pytest -m dolphin tests/test_fractional_delay.py``
"""

from __future__ import annotations

import json
import sys
import threading
import time
from pathlib import Path
from typing import Any

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))

from ppharness import flows as F  # noqa: E402
from ppharness import netsim  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.slow]

netsim.PRESETS.setdefault("r44j2", netsim.NetProfile.from_rtt(44, 2, name="r44j2"))
netsim.PRESETS.setdefault("r80j2", netsim.NetProfile.from_rtt(80, 2, name="r80j2"))

DELAY_NORMAL = 0
DELAY_AGGRESSIVE = -1
DELAY_HALF_OFFSET = 10  # 11 = 1.5f, 12 = 2.5f
HALF_FIELD_MS = 1000.0 * 1001.0 / 60000.0 * 0.5  # ~8.3417 ms


def _wait_pred(what: str, pred, timeout: float = 5.0) -> Any:
    deadline = time.monotonic() + timeout
    while True:
        v = pred()
        if v:
            return v
        if time.monotonic() > deadline:
            raise AssertionError(f"timed out waiting for {what}")
        time.sleep(0.1)


def test_unilateral_smooth_profile_smooths_own_screen_only(
    dolphin_exe, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    import input_fidelity as IF

    monkeypatch.delenv("PPR_GPRB_FRAC_DELAY_MS", raising=False)
    out = tmp_path / "r80j2-unilateral"
    code = IF.main([
        "--out", str(out), "--model", "ideal", "--seconds", "35",
        "--preset", "r80j2", "--cpu", "dc",
        "--delay", "auto", "--delay-level-a", "normal", "--delay-level-b", "smooth",
        "--name-prefix", "frac-uni",
    ])
    assert code == 0, f"input_fidelity exited {code}"
    reports = json.loads((out / "reports.json").read_text())
    assert reports, "no report"
    rep = reports[0]
    assert not rep.get("error"), rep.get("error")
    for pname, p in rep["players"].items():
        assert p["frames"] > 1500, f"{pname}: too few frames"
        assert not p["verdict"], f"{pname}: {p['verdict']}"

    st = json.loads((out / "r80j2-dc-r0" / "pads.json").read_text())["status"]
    a, b = st["A"], st["B"]
    assert a["desyncs_detected"] == 0 and b["desyncs_detected"] == 0, st
    assert a["input_delay"] == 2 and a["fractional_delay_ms"] == 0.0 and a["frac_sent"] == 0, a
    assert b["input_delay"] == 2 and b["fractional_delay_ms"] == pytest.approx(HALF_FIELD_MS, abs=0.05), b
    assert b["frac_sent"] > 1500, b
    assert a["rollbacks"] >= 40, f"A should keep rolling back on Normal at 80 ms ({a['rollbacks']})"
    assert b["rollbacks"] < 0.4 * a["rollbacks"], (
        f"B's Smooth fractional delay did not smooth B's screen ({a['rollbacks']} vs {b['rollbacks']})"
    )


def test_live_profile_switch_mid_match_keeps_sync(
    dolphin_exe, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    import gprb_session

    monkeypatch.delenv("PPR_GPRB_FRAC_DELAY_MS", raising=False)

    orig_fight = F.fight
    clients: dict[str, Any] = {}
    both_ready = threading.Event()
    transitions_done = threading.Event()
    switch_errors: list[str] = []
    b_snapshots: list[tuple[int, float]] = []

    def run_switches() -> None:
        try:
            assert both_ready.wait(timeout=180), "both seats did not enter fight"
            ca, cb = clients["A"], clients["B"]
            time.sleep(2.5)
            st_a0 = ca.call("gprb_status")
            st_b0 = cb.call("gprb_status")
            assert st_a0["input_delay"] == 1 and abs(st_a0["fractional_delay_ms"] - HALF_FIELD_MS) < 0.05, st_a0
            b_snapshots.append((st_b0["input_delay"], round(st_b0["fractional_delay_ms"], 2)))

            steps = [
                ("aggressive", DELAY_AGGRESSIVE, lambda s: s["input_delay"] == 1 and s["fractional_delay_ms"] == 0.0),
                ("fixed-1.5", DELAY_HALF_OFFSET + 1, lambda s: s["input_delay"] == 1 and abs(s["fractional_delay_ms"] - HALF_FIELD_MS) < 0.05),
                ("fixed-2", 2, lambda s: s["input_delay"] == 2 and s["fractional_delay_ms"] == 0.0),
                ("fixed-2.5", DELAY_HALF_OFFSET + 2, lambda s: s["input_delay"] == 2 and abs(s["fractional_delay_ms"] - HALF_FIELD_MS) < 0.05),
                ("normal", DELAY_NORMAL, lambda s: s["input_delay"] == 1 and abs(s["fractional_delay_ms"] - HALF_FIELD_MS) < 0.05),
            ]
            for label, setting, check in steps:
                ca.call("gprb_set_delay", setting=setting)
                _wait_pred(f"A delay transition to {label}", lambda: check(ca.call("gprb_status")), timeout=5.0)
                time.sleep(2.5)
                sb = cb.call("gprb_status")
                b_snapshots.append((sb["input_delay"], round(sb["fractional_delay_ms"], 2)))
        except Exception as exc:  # noqa: BLE001
            switch_errors.append(f"{type(exc).__name__}: {exc}")
        finally:
            transitions_done.set()

    switcher = threading.Thread(target=run_switches, daemon=True)
    switcher.start()

    def wrapped_fight(seats, frames, **kw):
        seat = seats[0] if isinstance(seats, (list, tuple)) else seats
        clients[seat.name] = seat.client
        if "A" in clients and "B" in clients:
            both_ready.set()
        return orig_fight(seats, frames, **kw)

    monkeypatch.setattr(F, "fight", wrapped_fight)

    out = tmp_path / "r44j2-live-switch.json"
    rc = gprb_session.main([
        "--preset", "r44j2", "--cpu", "dc",
        "--p1", "fox", "--p2", "falco", "--stage", "battlefield",
        "--frames", "2400", "--timeout", "600",
        "--delay", "auto", "--delay-level", "normal",
        "--name-prefix", "frac-live", "--json", str(out),
    ])
    switcher.join(timeout=30)
    assert transitions_done.is_set(), "switcher did not finish"
    assert not switch_errors, switch_errors
    assert rc == 0

    rep = json.loads(out.read_text())[0]["matches"][0]
    assert not rep.get("error"), rep.get("error")
    assert rep["checksums"]["compared"] > 1000 and rep["checksums"]["mismatches"] == 0, rep["checksums"]
    assert rep["pads"]["compared"] > 1000 and rep["pads"]["mismatches"] == 0, rep["pads"]
    a, b = rep["status"]
    assert a["desyncs_detected"] == 0 and b["desyncs_detected"] == 0, rep["status"]
    assert len(set(b_snapshots)) == 1, f"B's delay changed when only A switched: {b_snapshots}"
