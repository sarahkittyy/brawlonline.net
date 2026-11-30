"""A Wii controller's input in P+'s online games is read by Dolphin at the loop top (the host decode
of Wii controllers, Gprb::WiiHostDecodeRead; the user's, 2026-11-30: "i feel like the wiimote and
classic and nunchuck controllers also need this improvement").

The decode writes the buttons, sticks and triggers the game's own pad code would make of the Wii
Remote's report, so this holds every control of each controller type in an Unranked match and
checks, on the player's own Dolphin:

- the decode was in use for the match's frames (its window lines in dolphin.log);
- every pass of the game's pad thread made while a control was held agreed with the decode (the
  decode compares them itself: "passes checked", "differed");
- each button's word and each stick direction reached the game's frames (the replay's records).

Instances are named ``wii-*`` (``ppharness clean --prefix wii-``).
"""

from __future__ import annotations

import re
import time
from pathlib import Path
from typing import Callable

import pytest

from ppharness import replay as R
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online_game import _boot, _peer_shown, online_set
from test_online_unranked import _search_unranked, backend  # noqa: F401
from test_online_wii_remote import Wii, _boot_wii, _port, _running, _search_with, _to_unranked_css

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

WIIMOTE_ALONE = [("Buttons/A", 0x200000), ("Buttons/B", 0x400040), ("Buttons/1", 0x10200),
                 ("Buttons/2", 0x20100), ("D-Pad/Up", 0x1), ("D-Pad/Down", 0x2), ("D-Pad/Left", 0x4),
                 ("D-Pad/Right", 0x8)]
WIIMOTE_NUNCHUK = [("Buttons/A", 0x200100), ("Buttons/B", 0x400200), ("Buttons/1", 0x10000),
                   ("Buttons/2", 0x20000), ("D-Pad/Up", 0x8), ("D-Pad/Down", 0x4), ("D-Pad/Left", 0x1),
                   ("D-Pad/Right", 0x2)]
# kind: (Dolphin's extension name, wiimote_input's, [(part, control, the pad's button word)],
#        [(part, {stick or trigger controls}, (offset in the pad, signed value) ...)])
KINDS = {
    "classic": ("Classic", "classic",
                [("classic", c, w) for c, w in [
                    ("Buttons/A", 0x100), ("Buttons/B", 0x200), ("Buttons/X", 0x400), ("Buttons/Y", 0x800),
                    ("Buttons/ZL", 0x4010), ("Buttons/ZR", 0x8010), ("Triggers/L", 0x40),
                    ("Triggers/R", 0x20), ("D-Pad/Up", 0x8), ("D-Pad/Down", 0x4), ("D-Pad/Left", 0x1),
                    ("D-Pad/Right", 0x2), ("Buttons/+", 0x101000)]],
                [("classic", {"Left Stick/X": 1.0}, [(0x30, 100), (0x31, 0)]),
                 ("classic", {"Left Stick/X": -1.0}, [(0x30, -100), (0x31, 0)]),
                 ("classic", {"Left Stick/Y": 1.0}, [(0x30, 0), (0x31, 100)]),
                 ("classic", {"Left Stick/X": 1.0, "Left Stick/Y": -1.0}, [(0x30, 70), (0x31, -70)]),
                 ("classic", {"Right Stick/X": 1.0}, [(0x32, 100), (0x33, 0)]),
                 ("classic", {"Right Stick/Y": -1.0}, [(0x32, 0), (0x33, -100)])]),
    "remote": ("", "none", [("wiimote", c, w) for c, w in WIIMOTE_ALONE + [("Buttons/+", 0x1000)]], []),
    "nunchuk": ("Nunchuk", "nunchuk",
                [("wiimote", c, w) for c, w in WIIMOTE_NUNCHUK] +
                [("nunchuk", "Buttons/C", 0x40400), ("nunchuk", "Buttons/Z", 0x10),
                 ("wiimote", "Buttons/+", 0x1000)],
                [("nunchuk", {"Stick/X": 1.0}, [(0x30, 100), (0x31, 0)]),
                 ("nunchuk", {"Stick/X": -1.0}, [(0x30, -100), (0x31, 0)]),
                 ("nunchuk", {"Stick/Y": 1.0}, [(0x30, 0), (0x31, 100)]),
                 ("nunchuk", {"Stick/X": -1.0, "Stick/Y": -1.0}, [(0x30, -87), (0x31, -87)])]),
}
DECODE_LINE = re.compile(r"Wii controller decoded on the host: (\d+) reads, (\d+) from the pass instead; "
                         r"behind schedule (\d+) from its past, (\d+) as it was then; (\d+) passes checked, "
                         r"(\d+) differed")


def _s8(v: int) -> int:
    return v - 256 if v >= 128 else v


def _decode_totals(log: str) -> dict[str, int]:
    names = ("reads", "from_pass", "late_past", "late_now", "checked", "differed")
    totals = dict.fromkeys(names, 0)
    for m in DECODE_LINE.finditer(log):
        for name, value in zip(names, m.groups()):
            totals[name] += int(value)
    return totals


@pytest.mark.slow
@pytest.mark.parametrize("kind", list(KINDS))
def test_wii_controller_is_decoded_as_the_game_reads_it(backend: OnlineBackend,  # noqa: F811
                                                         dolphin: Callable[..., DolphinInstance],
                                                         gpu_backend: str, kind: str) -> None:
    ini_ext, ext, buttons, analogs = KINDS[kind]
    test = f"wii-decode-{kind}"
    ua, ub = backend.create_user("iris", "IRIS"), backend.create_user("odo", "ODO")
    a = _boot_wii(dolphin, f"wii-d{kind[0]}a", backend, ua, gpu_backend, test, ini_ext)
    b = _boot(dolphin, f"wii-d{kind[0]}b", backend, ub, gpu_backend, test, "gameplay")
    mine = Wii(a, ext)
    mine.set()
    _to_unranked_css((a, b))
    plus = {"classic": {"Buttons/+": 1}} if kind == "classic" else {"wiimote": {"Buttons/+": 1}}
    _search_with(a, lambda: mine.press(**plus))
    time.sleep(2.2)  # the server takes one ticket per account per 2 s
    _search_unranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _running((a, b))
    a.inst.wait_for_log(r"gprb: early local input off \(the Wii controller is decoded on the host\)",
                        timeout=10)
    a.steps("wait 120")
    port = _port(a)

    for part, control, _ in buttons:
        mine.press(frames=12, release=6, **{part: {control: 1}})
    for part, controls, _ in analogs:
        mine.press(frames=12, release=6, **{part: controls})
    # The decode's lines come once a window of 600 frames: one more window after the last press.
    a.steps("wait 640")
    rec = a.c.call("replay_recording", flush=True)
    log = "".join(p.read_text(errors="replace") for p in a.inst.user_dir.rglob("dolphin.log"))
    totals = _decode_totals(log)
    print(f"wii decode {kind}: {totals}", flush=True)
    differs = [ln[:600] for ln in log.splitlines() if "differs from the pad thread's" in ln]
    assert not differs, differs[:3]
    assert totals["differed"] == 0, totals
    # A pass is checked once the controls stood still for four passes: most of each 12-frame hold.
    assert totals["checked"] >= 4 * (len(buttons) + len(analogs)), totals
    assert totals["reads"] >= 600 and totals["from_pass"] <= totals["reads"] // 50, totals

    for g in (a, b):
        g.c.mm_cancel()
    online_set.wait(lambda: not a.c.call("replay_recording")["recording"], 60, "A's recording to end")
    rep = R.read(Path(rec["path"]))
    frames = range(rep.first_frame, rep.last_frame + 1)
    pads = [rep.pad(f, port) for f in frames]
    words = {int.from_bytes(p[0:4], "big") for p in pads}
    for part, control, word in buttons:
        assert word in words, (part, control, hex(word), sorted(hex(w) for w in words))
    for part, controls, want in analogs:
        assert any(all(_s8(p[at]) == value for at, value in want) for p in pads), (part, controls, want)
