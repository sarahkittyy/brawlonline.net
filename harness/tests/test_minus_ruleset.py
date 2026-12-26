"""Brawl Minus's own rules in a match (its tournament ruleset, 2026-12-25; docs/design/brawl-minus.md).

- Lucario's "MAX aura": up taunt with the button held takes him to 999% (FitLucario.pac: status 0x115
  with LA-Bit[147] set plays 30 hits of 34% on himself). With the match's `noMaxAura` (mm's games table,
  SESSION's Special.noMaxAura) the plugin leaves him the plain taunt (final_smash.cpp stopMaxAura), and a
  down special after it is the plain one. `with-it`: the same inputs without the flag do reach it.
- The ledge grab limit: Minus counts ledge grabs where Project+ does (OWNER_LEDGE_GRABS), and at a
  time-out the player over the limit loses with more stocks than the other.

Two players in Direct on Battlefield, two minutes. Run with a Brawl Minus template (PPHARNESS_TEMPLATE,
harness/tools/mod_template.py). Screenshots: run/artifacts/game-bridge/minus-ruleset-*/.
"""
from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Any, Callable

import pytest

import mod_adapt
from ppharness import brawl as B
from ppharness import paths
from ppharness.instance import DolphinInstance

from test_online import _make_backend
from test_online_game import Game, _connected_direct, online_set, ppom

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu,
              pytest.mark.skipif(not mod_adapt.active() or mod_adapt.game_id() != "minus-5.1.5",
                                 reason="Brawl Minus's rules")]

BATTLEFIELD = 0x01
LUCARIO, MARIO = B.CSS_ID["lucario"], B.CSS_ID["mario"]
TAUNT, DOWN_SPECIAL = 0x10C, 0x115
LEDGE_GRABS = 0x8F0   # ftOwner's data
LIMIT = 1


def _games_file(tmp_path: Path, no_max_aura: bool) -> Path:
    """The repository's games table with a ledge grab limit of 1 in Direct, and the taunt's flag or not."""
    table = json.loads((paths.workspace_root() / "server" / "config" / "games.json").read_text(encoding="utf-8"))
    minus = next(g for g in table["games"] if g["id"] == "minus-5.1.5")
    assert minus["noMaxAura"] is True and minus["rulesets"]["direct"]["rules"]["ledgeGrabLimit"] == 40
    minus["noMaxAura"] = no_max_aura
    minus["rulesets"]["direct"]["rules"]["ledgeGrabLimit"] = LIMIT
    out = tmp_path / "games.json"
    out.write_text(json.dumps(table), encoding="utf-8")
    return out


def _players(g: Game) -> dict[int, Any]:
    return {p.port: p for p in B.read_players(g.c.read_mem)}


def _grabs(g: Game, port: int) -> int:
    m = B.Mem(g.c.read_mem)
    entries, count = m.ptr(B.FT_ENTRY_MANAGER), m.u32(B.FT_ENTRY_MANAGER + 4)
    for i in range(min(count, 4)):
        e = entries + i * B.FTE_SIZE
        if B.read_entry(m, e, i).port == port:
            return m.u32(m.ptr(m.ptr(e + 0x28)) + LEDGE_GRABS)
    raise AssertionError(f"no fighter on port {port}")


def _watch(g: Game, port: int, frames: int) -> list[tuple[int, float]]:
    """(status, damage) of the port's fighter over the next frames, changes only."""
    seen: list[tuple[int, float]] = []
    for _ in range(frames):
        B.step(g.c, 1)
        p = _players(g).get(port)
        if p is not None and p.action is not None and (not seen or seen[-1] != (p.action, p.damage)):
            seen.append((p.action, p.damage))
    return seen


def _grab_ledge(g: Game, port: int) -> None:
    """Runs off Battlefield's right edge and holds back to it until a catch counts, then climbs."""
    before = _grabs(g, port)
    for _ in range(6):
        g.c.pad_set(0, main=(255, 128))
        for _ in range(240):
            B.step(g.c, 1)
            p = _players(g)[port]
            if p.x is not None and p.x > 72 or (p.y is not None and p.y < -3):
                break
        g.c.pad_set(0, main=(0, 128))
        for _ in range(50):
            B.step(g.c, 1)
            if _grabs(g, port) > before:
                break
        if _grabs(g, port) == before:
            B.tap(g.c, 0, ["B"], hold=4, release=2, main=(100, 255))
            B.step(g.c, 60)
        B.neutral(g.c, 0)
        if _grabs(g, port) > before:
            B.step(g.c, 30)
            g.c.pad_set(0, main=(0, 128))   # climbs, and walks back to the middle
            B.step(g.c, 90)
            B.neutral(g.c, 0)
            B.step(g.c, 20)
            return
        B.step(g.c, 120)
    raise AssertionError(f"{g.name} caught no ledge: {_players(g)[port]}")


@pytest.mark.slow
@pytest.mark.parametrize("off", [True, False], ids=["off", "with-it"])
def test_max_aura_and_the_ledge_grab_limit(dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                                           tmp_path: Path, monkeypatch: pytest.MonkeyPatch, off: bool) -> None:
    test = f"minus-ruleset-{'off' if off else 'with-it'}"
    monkeypatch.setenv("PPHARNESS_GAMES_FILE", str(_games_file(tmp_path, off)))
    backend = _make_backend(rulesets_file=paths.workspace_root() / "server" / "config" / "rulesets.json")
    try:
        def pick(css_id: int) -> Callable[[Game], None]:
            def on_css(g: Game) -> None:
                B.css_pick_character(g.c, 0, css_id, timeout_frames=5400)
                B.write_rules(g.c, stocks=4, minutes=2, items_off=True)
                ppom.allow_test_rules(g.c)
            return on_css
        names = ("mrla", "mrlb") if off else ("mrwa", "mrwb")
        a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, test, names, pick_game_1=False,
                                       on_css=(pick(LUCARIO), pick(MARIO)), inst_names=(f"{names[0]}-a", f"{names[1]}-b"))
        players = [a, b]
        online_set.wait(lambda: all(online_set.scene(g.c) == "scSelStage" for g in players), 120, "the stage select")
        a.steps("wait 40")
        B.sss_pick_stage(a.c, BATTLEFIELD, 0)
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240, "the match")
        online_set.wait(lambda: min(online_set.gstatus(g.c)["current_frame"] for g in players) > 260, 60, "GO")
        host, _join = online_set.roles(players)
        port_a, port_b = (0, 1) if host is a else (1, 0)

        # Lucario: up taunt, held.
        a.c.pad_set(0, buttons=["DUP"])
        seen = _watch(a, port_a, 110)
        a.shot("taunt")
        B.neutral(a.c, 0)
        seen += _watch(a, port_a, 60)
        print("the held up taunt:", [(hex(s), round(d, 1)) for s, d in seen])
        assert any(s == TAUNT for s, _ in seen), seen
        worst = max(d for _, d in seen)
        if not off:
            assert any(s == DOWN_SPECIAL for s, _ in seen) and worst > 900, seen
            assert _players(b)[port_a].damage > 900   # the other machine has it too
            return
        assert worst == 0 and all(s != DOWN_SPECIAL for s, _ in seen), seen
        # Then his down special is the plain one.
        a.c.pad_set(0, buttons=["B"], main=(128, 0))
        seen = _watch(a, port_a, 6)
        B.neutral(a.c, 0)
        seen += _watch(a, port_a, 90)
        print("down special:", [(hex(s), round(d, 1)) for s, d in seen])
        assert any(s == DOWN_SPECIAL for s, _ in seen) and max(d for _, d in seen) == 0, seen

        # Mario grabs the ledge twice: over the limit of 1.
        for n in range(LIMIT + 1):
            _grab_ledge(b, port_b)
            assert _grabs(b, port_b) == n + 1
        b.shot("after-the-ledge")
        assert (_grabs(a, port_a), _grabs(a, port_b)) == (0, LIMIT + 1)   # the same count on the other machine
        # Lucario falls until he has fewer stocks: without the limit he would lose the time-out.
        a.c.pad_set(0, main=(255, 128))
        online_set.wait(lambda: _players(a)[port_a].stocks < _players(a)[port_b].stocks, 60, "Lucario behind")
        B.neutral(a.c, 0)
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in players), 180, "the time-out")
        for g in players:
            log = (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
            result = re.findall(r"game 1 winner (\d) .*stocks/damage: P1 (\d+)/\d+ P2 (\d+)/\d+; time-out, ledge grabs"
                                r" \(limit 1\): (.*)\)", log)
            print(g.name, result)
            assert len(result) == 1, (g.name, re.findall(r".*(?:time-out|sudden death|game set).*", log)[-5:])
            winner, *stocks, grabs = result[0]
            assert int(winner) == port_a and int(stocks[port_a]) < int(stocks[port_b]), result
            assert f"P{port_b + 1} {LIMIT + 1} over" in grabs and f"P{port_a + 1} 0" in grabs, result
            assert online_set.gstatus(g.c).get("end_reason") == "game set", online_set.gstatus(g.c)
            assert "checksum mismatch" not in log
    finally:
        backend.stop()
