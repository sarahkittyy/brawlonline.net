"""High-FPS subframe visual corrections: mid-sleep rollback-only visual updates.

Runs real two-instance Vulkan sessions through netsim (tools/input_fidelity.py):
1. Same-match A/B on r110j4 delay 2 (Host enabled, Joiner PPR_SUBFRAME_VISUAL=0): verifies
   mid-sleep visual corrections fire, reduce opponent visual reaction latency without adding
   own-screen input lag, keep 0 confirmed checksum mismatches, and preserve 100% 1-field cadence.
2. 60 Hz VSync safety on r76j2 delay 2 (Joiner PPR_TEST_PRESENT_HZ=60,2): verifies 60 Hz VSync
   auto-gates subframe visual corrections off with zero FIFO stalls while Host remains active.
"""

from __future__ import annotations

import json
import os
import re
import statistics
import subprocess
import sys
from pathlib import Path

import pytest

INPUT_FIDELITY = Path(__file__).resolve().parents[1] / "tools" / "input_fidelity.py"


def _subframe_dwell_ms(trace_path: Path) -> list[float]:
    by_pic: dict[int, int] = {}
    dwell: list[float] = []
    for line in trace_path.read_text(errors="replace").splitlines():
        p = line.split()
        if p and p[0] == "P" and len(p) >= 7:
            pic, done_us = int(p[2]), int(p[6])
            if pic in by_pic:
                dwell.append((done_us - by_pic[pic]) / 1000.0)
            else:
                by_pic[pic] = done_us
    return dwell


def _log_subframe_count(log_dir: Path, role_tag: str) -> int:
    total = 0
    for p in log_dir.glob(f"*-{role_tag}-*.log"):
        for m in re.finditer(r"subframe visual corrections (\d+)", p.read_text(errors="replace")):
            total += int(m.group(1))
    return total


def _vulkan_platform() -> str:
    if sys.platform == "win32":
        return "win32"
    if not os.environ.get("DISPLAY"):
        pytest.skip("Vulkan x11 test requires DISPLAY")
    return "x11"


def _run_input_fidelity(args: list[str]) -> None:
    proc = subprocess.run([sys.executable, str(INPUT_FIDELITY), *args], check=False)
    assert proc.returncode == 0, f"input_fidelity exited with {proc.returncode}"


@pytest.mark.dolphin
@pytest.mark.slow
def test_subframe_visual_ab_lowers_opponent_latency(dolphin_exe, tmp_path):
    out = tmp_path / "ab-r110"
    logs = tmp_path / "ab-r110-logs"
    _run_input_fidelity([
        "--out", str(out), "--model", "ideal", "--seconds", "15",
        "--preset", "r110j4", "--cpu", "dc", "--delay", "2",
        "--video", "Vulkan", "--platform", _vulkan_platform(),
        "--config", "Dolphin.Core.WiiSDCardAllowWrites=False",
        "--env-b", "PPR_SUBFRAME_VISUAL=0",
        "--log-dir", str(logs),
        "--name-prefix", "sfv-test-ab",
    ])
    rep = json.loads((out / "reports.json").read_text())[0]
    assert not rep.get("error"), rep.get("error")
    assert rep["checksums"]["mismatches"] == 0
    for name, p in rep["players"].items():
        assert not p["verdict"], f"{name}: {p['verdict']}"

    run_dir = next(out.glob("*-r0"))
    dwell_a = _subframe_dwell_ms(run_dir / "trace-A.txt")
    dwell_b = _subframe_dwell_ms(run_dir / "trace-B.txt")
    assert len(dwell_a) >= 20, f"expected subframe corrections on Host, got {len(dwell_a)}"
    assert len(dwell_b) == 0, f"expected 0 subframe corrections on disabled Joiner, got {len(dwell_b)}"
    assert statistics.median(dwell_a) < 10.0, f"wrong-frame dwell too high: {statistics.median(dwell_a):.2f} ms"

    # B_oth_p50 = B's presses displayed on A (Host, ON); A_oth_p50 = A's presses displayed on B (Joiner, OFF).
    host_oth_p50 = rep["players"]["B"]["latency_ms"]["other_screen"]["p50"]
    join_oth_p50 = rep["players"]["A"]["latency_ms"]["other_screen"]["p50"]
    assert host_oth_p50 < join_oth_p50 - 3.0, (
        f"Host (ON) other_screen p50 {host_oth_p50} ms did not beat Joiner (OFF) {join_oth_p50} ms"
    )


@pytest.mark.dolphin
@pytest.mark.slow
def test_subframe_visual_gates_off_on_60hz_vsync(dolphin_exe, tmp_path):
    out = tmp_path / "vsync-60hz"
    logs = tmp_path / "vsync-60hz-logs"
    _run_input_fidelity([
        "--out", str(out), "--model", "ideal", "--seconds", "12",
        "--preset", "r76j2", "--cpu", "dc", "--delay", "2",
        "--video", "Vulkan", "--platform", _vulkan_platform(),
        "--config", "Dolphin.Core.WiiSDCardAllowWrites=False",
        "--env-b", "PPR_TEST_PRESENT_HZ=60,2",
        "--log-dir", str(logs),
        "--name-prefix", "sfv-test-60hz",
    ])
    rep = json.loads((out / "reports.json").read_text())[0]
    assert not rep.get("error"), rep.get("error")
    assert rep["checksums"]["mismatches"] == 0
    for name, p in rep["players"].items():
        assert not p["verdict"], f"{name}: {p['verdict']}"

    run_dir = next(out.glob("*-r0"))
    assert len(_subframe_dwell_ms(run_dir / "trace-A.txt")) >= 10
    assert len(_subframe_dwell_ms(run_dir / "trace-B.txt")) == 0
    assert _log_subframe_count(logs, "join") == 0
    # 60 Hz Joiner must not stall on FIFO (own_screen p50 stays near normal ~46 ms, well under 55 ms).
    assert rep["players"]["B"]["latency_ms"]["own_screen"]["p50"] < 55.0
