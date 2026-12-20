"""Thumbnails of library skins (docs/design/skins-library.md §5): the live preview (test_skin_live) on
a Smashville whose models draw nothing (ppo-skins thumbnails.rs, through the SD card overlay), the
background cleared to a key colour (`"previewKey"`), the fighter standing still (`"previewStill"`)
and the frames without chroma subsampling (`"previewView"`'s `"quality"`), as the launcher's
thumbnail_service.rs asks for them.

- test_thumbnails: the skins of PPHARNESS_SKIN_PACK (else two made from the card, test_skin_library)
  and two of the card's own costumes, picked in turn in one match started with Fox; the first frame
  after each swap's hold is keyed into a PNG by the launcher's code (`--example thumb_key`). Saved to
  run/artifacts/skin_thumbs/ with the time each took and the Dolphin's memory.
"""

from __future__ import annotations

import json
import os
import subprocess
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.instance import DolphinInstance, InstanceConfig

import test_skin_library as L
import test_skin_live as V
import test_skin_preview as P

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu, pytest.mark.slow]

ART = L.ROOT / "run" / "artifacts" / "skin_thumbs"
KEY = 0xFF00FF
HOLD = 0.25  # thumbnail_service.rs HOLD


def _memory_mb(pid: int) -> tuple[int, int]:
    """The process's working set and its peak (MB)."""
    out = subprocess.run(["powershell", "-NoProfile", "-Command",
                          f"$p = Get-Process -Id {pid}; \"$($p.WorkingSet64) $($p.PeakWorkingSet64)\""],
                         capture_output=True, text=True, timeout=30).stdout.split()
    return int(out[0]) >> 20, int(out[1]) >> 20


def _after_hold(port: int, timeout: float = 8.0) -> tuple[bytes, float]:
    """The first frame after a pause of HOLD in the stream (a swap's hold), and when it came."""
    watch = V._Arrivals(port)
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        times = watch.times[:]
        gaps = [b for a, b in zip(times, times[1:]) if b - a >= HOLD]
        if gaps:
            break
        time.sleep(0.01)
    watch.stop()
    return V._read_frames(port, 1)[0], time.monotonic()


def test_thumbnails(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    ART.mkdir(parents=True, exist_ok=True)
    for old in ART.glob("thumb-*"):
        old.unlink()
    rep = ART / "preview.brep"
    P.make_preview(rep, B.CHAR_KIND["mario"], minutes=99)
    comm = ART / "comm.json"
    status_file = Path(str(comm) + ".status.json")
    status_file.unlink(missing_ok=True)

    def request(kind: int, number: int) -> None:
        comm.write_text(json.dumps({
            "mode": "normal", "replay": str(rep), "commandId": "thumbs", "preview": True,
            "previewLoop": V.LOOP_FROM, "previewView": {"width": 1280, "height": 720, "fps": 60, "quality": 95},
            "previewKey": KEY, "previewStill": True,
            "previewFighter": {"port": 0, "kind": kind, "costume": number}}))

    def status() -> dict[str, Any]:
        try:
            return json.loads(status_file.read_text())
        except (OSError, ValueError):
            return {}

    cfg = InstanceConfig(cpu_thread=True, video_backend=gpu_backend, dolphin_ini={"DSP": {"Volume": 0}})
    inst = dolphin("thumbs", config=cfg, client_timeout=60.0)
    d = inst.create()
    card = d / "Wii" / "sd.raw"
    P._plugin_card(card)
    pack = os.environ.get("PPHARNESS_SKIN_PACK")
    skins = [Path(pack)] if pack else L._skins_from_card(card, ART)
    t0 = time.monotonic()
    report = L._overlay(card, ART / "thumbs.overlay", ["--blank-stage", *skins])  # type: ignore[list-item]
    print(report)
    print(f"overlay written in {time.monotonic() - t0:.1f} s")
    # (name, file number): two of the card's own Marios, then the skins.
    shots = [("card-00", 0), ("card-06", 6)]
    for line in report.splitlines():
        if " -> slot " in line:
            name = line.split(" -> ")[0].replace(" ", "-").lower()
            shots.append((name, int(line.split(" file ")[1].split()[0])))
    # The match starts with another fighter (its first seconds show "P1" over it): each shot is a swap.
    request(B.CHAR_KIND["fox"], 0)
    inst.config.extra_args = ("-C", "Dolphin.Core.EmulationSpeed=0", "-C", "Graphics.Settings.InternalResolution=2",
                              "-C", f"Dolphin.Core.WiiSDCardOverlay={ART / 'thumbs.overlay'}", "-i", str(comm))
    launched = time.monotonic()
    inst.launch()
    inst.connect()
    end = time.monotonic() + 300
    while status().get("state") != "playing" or not status().get("viewPort"):
        assert status().get("state") != "error", status()
        assert time.monotonic() < end, f"the live view never started: {status()}"
        time.sleep(0.1)
    port = int(status()["viewPort"])
    V._read_frames(port, 1)
    print(f"first picture {time.monotonic() - launched:.1f} s after launch")
    took: list[float] = []
    jpgs: list[Path] = []
    for name, number in shots:
        t = time.monotonic()
        request(B.CHAR_KIND["mario"], number)
        frame, at = _after_hold(port)
        took.append(at - t)
        jpgs.append(ART / f"thumb-{name}.jpg")
        jpgs[-1].write_bytes(frame)
        print(f"{name} (file {number}): frame {at - t:.2f} s after the pick, {len(frame)} bytes")
    assert inst.process is not None
    mem, peak = _memory_mb(inst.process.pid)
    print(f"Dolphin memory: {mem} MB now, {peak} MB at most")
    tool = os.environ.get("PPHARNESS_SKIN_KEY_TOOL")
    cmd = [tool] if tool else ["cargo", "run", "-q", "-p", "ppo-skins", "--example", "thumb_key", "--"]
    r = subprocess.run([*cmd, *map(str, jpgs)], cwd=L.LAUNCHER, capture_output=True, text=True, timeout=600)
    print(r.stdout, r.stderr)
    assert r.returncode == 0
    assert "no fighter" not in r.stdout, r.stdout
    pngs = [j.with_suffix(".png") for j in jpgs]
    assert all(p.exists() for p in pngs)
    (ART / "thumbs.txt").write_text(
        report + "\n" + "\n".join(f"{j.name}: {s:.2f} s" for j, s in zip(jpgs, took)) +
        f"\nDolphin memory {mem} MB, peak {peak} MB\n" + r.stdout)
    # Each well under the start's few seconds.
    assert max(took) < 3.0, took
