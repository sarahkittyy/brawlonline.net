"""Only the second player opts in. Compare each peer through Game Set.

Run against a mod_template.py template with PPHARNESS_PLUGIN=card for an installed
plugin, or point PPHARNESS_PLUGIN at PPOnline.rel. vBrawl exercises the fallback.
"""

import json
import os
from pathlib import Path

import pytest

pytestmark = [pytest.mark.dolphin, pytest.mark.slow]


@pytest.mark.parametrize("ports,teams,drop", [
    ("1,2", "", ""),
    ("1,2,3", "", ""),
    ("1,2,3,4", "", ""),
    ("1,2,3,4", "0,0,1,1", ""),
    ("1,2,3,4", "", "4:15:stop"),
])
def test_multiplayer_corrections(tmp_path, monkeypatch, ports, teams, drop):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "tools"))
    import gprb_session as session

    def sticks(rng, toward):
        # Several changes inside the dead zone, then a direction that has to be replayed.
        return [{"main": [x, 128], "hold": 2} for x in (110, 146, 112, 144, 40, 128, 216, 128)]

    key = "PPR_GPRB_INPUT_EQUIVALENCE"
    monkeypatch.setenv(key, "0")
    monkeypatch.setattr(session, "gentle_macro", sticks)
    # The session sets these globals for the duration of the match.
    monkeypatch.setattr(session.F, "_macro", session.F._macro)
    monkeypatch.setenv("PPR_GPRB_TEST_TEAMS", teams)
    folder = os.environ.get("PPHARNESS_MOD_FOLDER", "Project+")
    plugin = os.environ.get("PPHARNESS_PLUGIN", "")
    chars = "fox,falco,mario,marth"
    if folder in ("rex_", "ComboMode+/rsbe"):
        # The P+ detour through Rules assumes P+'s menus. Allow longer for the larger grids.
        def versus(c, chars, stage, notes, ports, **kwargs):
            b = session.B
            b.wait_css_ready(c, ports)
            for port, char in zip(ports, chars):
                # R+'s overlapping icons can leave a token down on an empty slot.
                # Take it back and approach from a different angle before starting the match.
                for attempt in range(4):
                    try:
                        b.css_pick_character(c, port, b.CSS_ID[char],
                                             timeout_frames=650 if folder == "rex_" else 5400)
                        break
                    except b.RecipeError as exc:
                        if folder != "rex_" or attempt == 3 or not str(exc).startswith("could not place port"):
                            raise
                        b.tap(c, port, ["B"], hold=2, release=15)
                        c.pad_script(port, [{"main": [1, 180], "hold": 10}, {"hold": 2}])
                        b.step(c, 14)
            b.css_start(c, ports[0])
            b.sss_pick_stage(c, b.STAGE_KIND[stage], ports[0])

        monkeypatch.setattr(session.G, "history_a", versus)
        monkeypatch.setattr(session.G, "history_b", versus)
        chars = "fox,falco,ike,kirby" if folder == "rex_" else "mario,mario,mario,mario"
    if folder in ("ComboMode+/rsbe", "vBrawl"):
        # Combo Mode can ignore the timer. vBrawl can go to sudden death, which restarts
        # the game frame counter. Finish on stocks so the trace covers a single match.
        fight = session.F.fight

        def finish(seats, frames, **kwargs):
            fight(seats, 1500, **kwargs)
            kwargs["mode"] = "idle" if seats[0].port == 0 else "selfdestruct"
            return fight(seats, frames, **kwargs)

        monkeypatch.setattr(session.F, "fight", finish)
    out = tmp_path / "session.json"
    session.main([
        "--ports", ports, "--chars", chars, "--plugin", plugin, "--teams", teams, "--drop", drop,
        "--preset", "typical", "--delay", "0", "--minutes", "1", "--env-b", f"{key}=1",
        "--name-prefix", f"sticks-{tmp_path.name}", "--json", str(out),
    ])
    result = json.loads(out.read_text())[0]
    assert not result.get("error"), result.get("error")
    live = len(ports.split(",")) - bool(drop)
    assert len(result["status"]) == live
    end = result["status"][0]["game_set_frame"]
    assert end > 1000
    for i, state in enumerate(result["status"]):
        assert state["end_reason"] == "game set" and state["desyncs_detected"] == 0
        assert state["game_set_frame"] == end
        assert state["frames_resimulated"] > 0
        assert (state["resimulations_skipped"] > 0) == (i == 1 and folder != "vBrawl")
    assert len(result["checksums"]) == len(result["trace"]) == live - 1
    for checks, trace in zip(result["checksums"], result["trace"]):
        assert checks["from"] == 0 and checks["to"] >= end and checks["mismatches"] == 0, checks
        assert checks["compared"] == checks["to"] + 1, checks
        # gprb_session starts rollback at game frame 120. Reject stale or partial traces.
        assert trace["game_set_frame"] == end + 120 and trace["to"] >= end + 120, trace
        assert trace["identical_through_game_set"], trace
    if drop:
        assert len(result["gone_seen"]) == live
        left = result["gone_seen"]["1"]
        assert left["skipped_at_leave"] == result["status"][1]["resimulations_skipped"]
        assert all(g["flags_max"] == [0, 0, 0, 1] for g in result["gone_seen"].values())
