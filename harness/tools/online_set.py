"""A set of online games from the game's own menus under the gameplay-only (Slippi-style) session.

Shared by ``harness/tests/test_online_game.py`` and ``harness/tools/e2e_launcher.py``. Both
players are connected (Direct, from the online character select); from there everything happens
in the game, driven with controller input only:

- game 1 starts by itself once both are connected (both locked in when they searched); the host's
  Dolphin draws a random stage from the server's list (P+'s legal list by default);
- each game is played closed-loop on each side's own port (random macros) until game set, and
  both peers' confirmed-frame checksums and per-frame traces are compared;
- after game set both games go straight back to the online CSS (no results screen, as Slippi);
- the next game: START locks in again; in Direct the loser of the last game first picks a stage
  on P+'s stage select (Slippi's loser-picks), the winner just locks in.

And through it all, that no game was rebooted: the harness frame counter, the plugin's own frame
counter and the PPOM block address only move forward / stay put (a boot resets them), and no
Dolphin netplay session ever runs.

Each player is any object with ``name``, ``c`` (a HarnessClient), ``shot(name)`` and
``steps(*drive_steps)``.
"""

from __future__ import annotations

import contextlib
import os
import sys
import threading
import time
from pathlib import Path
from typing import Any, Callable, Dict, List, Optional, Sequence

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "harness"))
sys.path.insert(0, str(ROOT / "harness" / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "gamecode"))

import ppom  # noqa: E402
from ppharness import brawl as B  # noqa: E402
from ppharness import flows as F  # noqa: E402
from ppharness.client import HarnessClient, HarnessError  # noqa: E402

CONFIRM_MARGIN = 16      # frames behind the slower peer that can no longer roll back
START_FRAME = 120        # the session's start barrier (gameplay rollback begins in the countdown, before GO)
CSS = "scSelctCharacter"
STAGE_PICK = "final_destination"   # what the Direct loser picks on the stage select
# The loser's pick by game: a new one each game (a pick is for its own game only).
STAGE_PICKS = {2: STAGE_PICK, 3: "battlefield"}
# Buttons the loser holds on the pick (P+'s alternate stages: Final Destination has a Z
# alternate, Battlefield an L one), and the alternate-stage value they make (P+'s ASL buttons).
STAGE_PICK_HELD = {2: ["Z"], 3: ["L"]}
ASL_VALUE = {"L": 0x40, "R": 0x20, "Z": 0x10, "X": 0x400, "Y": 0x800}
# The entry P+'s stage loader takes on P+'s card: the one sharing the most buttons with those held,
# and P+'s stage files have alternates only on L, R and Z (the mods' also on X and Y).
PPLUS_ALTERNATES = ("L", "R", "Z")


def pplus_loaded(held: Sequence[str]) -> int:
    """The alternate P+ loads for a pick made holding `held` (a stage with each of L/R/Z held)."""
    return sum(ASL_VALUE[b] for b in held if b in PPLUS_ALTERNATES)
# P+ (StageFiles.asm) keeps the button of the stage-file entry it loaded here (u16).
ASL_LOADED = 0x8053EFBA


def secret_asl(held: str, index: int) -> int:
    """The asl byte of a pick from P+'s secret stage list (game-code ppom.h ASL_SECRET): 0x80, 0x40
    for an L list, the entry's index."""
    return 0x80 | (0x40 if held == "L" else 0) | index


def wait(pred: Callable[[], Any], timeout: float, what: str, every: float = 0.25) -> Any:
    timeout *= float(os.environ.get("PPHARNESS_TIMEOUT_SCALE") or 1)  # tests/test_online.py _wait
    deadline = time.monotonic() + timeout
    last: Optional[BaseException] = None
    while time.monotonic() < deadline:
        try:
            v = pred()
            if v:
                return v
        except (HarnessError, OSError) as e:
            last = e
        time.sleep(every)
    raise TimeoutError(f"timed out after {timeout:.0f}s waiting for {what}"
                       + (f" (last error: {last})" if last else ""))


def both(*fns: Callable[[], Any]) -> List[Any]:
    import concurrent.futures as cf
    with cf.ThreadPoolExecutor(len(fns)) as ex:
        return [f.result() for f in [ex.submit(fn) for fn in fns]]


def scene(c: HarnessClient) -> str:
    return B.read_scene(c.read_mem).name


def gstatus(c: HarnessClient) -> Dict[str, Any]:
    return c.call("gprb_status")


def block(c: HarnessClient) -> ppom.Block:
    return ppom.find_block(c)


def session(c: HarnessClient) -> Dict[str, Any]:
    return ppom.read_session(c, block(c))


def local(c: HarnessClient) -> Dict[str, Any]:
    return ppom.read_local(c, block(c))


def css_panel(c: HarnessClient) -> Dict[str, int]:
    """The local player's panel on the CSS (muSelCharPlayerArea, port 0): the character the coin
    is on (0x28 = none), the costume, the name tag (save index, 0xFFFFFFFF none) and whether the
    coin is in the hand (hand+0xA0 != 0) or placed."""
    u = c.read_u32
    area = u(u(u(u(0x805A0060) + 4) + 0x400) + 0x44)
    hand = u(area + 0x1A8)
    return {"char": u(area + 0x1B8), "costume": u(area + 0x1BC), "tag": u(area + 0x1C8),
            "coin_in_hand": int(u(hand + 0xA0) != 0)}


def check_css_remembers(p: Any, before: Dict[str, int], where: str) -> Dict[str, int]:
    """Slippi: back on the CSS (after a match or the stage select) the character is still
    selected: the coin on it, the same costume and name tag."""
    now = wait(lambda: (lambda x: x if x["coin_in_hand"] == 0 else None)(css_panel(p.c)), 10,
               f"{p.name}: the coin placed again {where}")
    assert (now["char"], now["costume"], now["tag"]) == (before["char"], before["costume"],
                                                         before["tag"]), (p.name, where, before, now)
    return now


def struck(c) -> bytes:
    """P+'s stage striking (5 pages x 6 bytes; all zero = nothing struck), where the build keeps it
    (P+ v3.2's 0x8042C822, P+'s older design's or Project M's)."""
    return B.read_stage_strikes(c.read_mem)


# --------------------------------------------------------------------------- no reboot


def boot_marks(c: HarnessClient) -> Dict[str, Any]:
    """What a reboot would reset: the emulated frame count, the plugin's own per-frame counter
    (PPOM DEBUG.frames, in the plugin's .data) and where the plugin's block is."""
    b = block(c)
    return {"frame": c.status().frame, "plugin_frames": ppom.read_debug(c, b)["frames"],
            "block": b.addr, "game_id": c.status().game_id,
            "netplay": bool(c.netplay_status().game_running)}


def check_no_reboot(before: Dict[str, Any], after: Dict[str, Any], who: str) -> None:
    assert after["game_id"] == before["game_id"] == "RSBE01", (who, before, after)
    assert after["frame"] > before["frame"], (who, "emulated frames went back", before, after)
    assert after["plugin_frames"] > before["plugin_frames"], (who, "the plugin restarted", before, after)
    assert after["block"] == before["block"], (who, "the plugin was loaded again", before, after)
    assert not after["netplay"], (who, "a netplay session ran")


# --------------------------------------------------------------------------- one game


def roles(players: Sequence[Any]) -> tuple:
    st = [gstatus(p.c) for p in players]
    host = players[0] if st[0]["role"] == "host" else players[1]
    join = players[1] if host is players[0] else players[0]
    return host, join


# Colour clash (PPOnline online_match.cpp): in port order, each player with the same character and
# costume as an earlier one gets the next of Brawl's team-battle shades, in Slippi's order (lighter,
# darker, grey). So does one who wears the same skin on that machine (SKINS looks), whatever the costumes:
# each gets the first shade no earlier player they clash with has.
SHADES = (0, 3, 1, 2)
SHADE_SUB_COLOR = {1: "00000080", 2: "80808080", 3: "ffffff80"}


def expected_shades(setup: B.MatchSetup, looks: Sequence[int] = (0, 0, 0, 0)) -> List[int]:
    out: List[int] = []
    players = setup.players[:setup.num_players]
    for i, pl in enumerate(players):
        taken = {out[j] for j, q in enumerate(players[:i])
                 if pl.present and q.present and pl.character == q.character
                 and (pl.color == q.color or (looks[i] and looks[i] == looks[j]))}
        out.append(next(s for s in SHADES if s not in taken))
    return out


def skin_looks(c: Any) -> List[int]:
    """SKINS looks: the skin each port shows on this machine, 0 none (an older plugin: none)."""
    skins = ppom.read_skins(c, ppom.find_block(c))
    return skins["looks"] if skins else [0, 0, 0, 0]


def anyone_picks(players: Sequence[Any]) -> bool:
    """Every player picks every game's stage at once (Direct since 2026-10-29: SESSION's flag)."""
    try:
        return any(session(p.c).get("anyone_picks") for p in players)
    except Exception:  # noqa: BLE001 - an older plugin, or the block not there yet
        return False


def random_pick_where_anyone_picks(players: Sequence[Any], game: int, log: Callable[[str], None] = print,
                                   timeout: float = 120) -> Optional[str]:
    """Direct (every player picks, game 1 too): the players wait on the stage select until one
    picks. For a test that picks nothing itself, the first player there presses START: a random
    stage of the match's (the server's list, as Slippi's game 1 draw). Returns who pressed it."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if all(gstatus(p.c)["phase"] in ("running", "error", "ended") for p in players):
            return None
        on = [p for p in players if scene(p.c) == "scSelStage"]
        if on and anyone_picks(players) and not any(session(p.c)["state"] == 2 for p in players):
            on[0].steps("wait 40", "tap START 8")
            log(f"game {game}: {on[0].name} pressed START on the stage select (a random stage)")
            return on[0].name
        time.sleep(0.5)
    return None


def play_game(players: Sequence[Any], game: int, timeout: float = 900,
              log: Callable[[str], None] = print, winner: Optional[Any] = None,
              modes: Optional[Sequence[str]] = None) -> Dict[str, Any]:
    """Wait for the match to run under rollback on both, play it to game set closed-loop (each
    side drives its own in-game port with its own controller, port 0), and compare. With
    `winner` (one of `players`), that player stands still and the other walks off the stage.
    `modes`: the host's and the joiner's flows.fight modes instead (e.g. upsmash, idle).
    Where every player picks the stage (Direct) and nobody has, the first player's START picks a
    random one."""
    random_pick_where_anyone_picks(players, game, log)
    wait(lambda: all(gstatus(p.c)["phase"] in ("running", "error", "ended") for p in players), 240,
         f"game {game}: both sessions running")
    st = [gstatus(p.c) for p in players]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    host, join = roles(players)
    setups = [B.read_match_setup(p.c.read_mem) for p in (host, join)]
    rep: Dict[str, Any] = {"game": game, "host": host.name, "join": join.name,
                           "setup": str(setups[0]), "stage": setups[0].stage_kind if setups[0] else None,
                           "match_index": [s["match_index"] for s in st],
                           "setup_hash": [s.get("setup_hash") for s in st]}
    # The alternate stage: SESSION's ASL buttons and the stage-file entry P+ loaded, on both.
    rep["asl"] = [session(p.c)["asl"] for p in (host, join)]
    rep["asl_loaded"] = [int.from_bytes(p.c.read_mem(ASL_LOADED, 2), "big") for p in (host, join)]
    assert setups[0] == setups[1], ("the two games set up different matches", setups)
    assert rep["setup_hash"][0] == rep["setup_hash"][1], rep
    assert len({s["match_index"] for s in st}) == 1, rep
    wants = [expected_shades(setups[0], skin_looks(p.c)) for p in (host, join)]
    rep["shades"] = [B.read_shades(p.c.read_mem) for p in (host, join)]
    for want, got in zip(wants, rep["shades"]):
        assert got["init"][:len(want)] == want, ("colour clash shades", want, rep["shades"])
        for port, shade in enumerate(want):
            if port in got["sub"]:
                assert got["sub"][port] == SHADE_SUB_COLOR.get(shade), ("colour clash", want, rep["shades"])
    for p in players:
        p.c.call("game_pads", record=True)
        p.shot(f"g{game}-match")
    log(f"game {game}: running on both, stage {rep['stage']:#x}, host {host.name}, shades {wants}")
    F._macro = _gentle_macro()
    seats = [F.Seat(host.c, 0, 0, "H"), F.Seat(join.c, 1, 0, "J")]
    stop_flag = threading.Event()
    stop_at = time.monotonic() + timeout

    def stop() -> bool:
        return stop_flag.is_set() or time.monotonic() > stop_at

    def play(seat: Any, seed: str, mode: str) -> None:
        with contextlib.suppress(HarnessError):
            F.fight([seat], 60 * 60 * 9, mode=mode, seed=seed,
                    stage_kind=rep["stage"], stop=stop)
        stop_flag.set()

    def mode_of(p: Any) -> str:
        if modes:
            return modes[0] if p is host else modes[1]
        return "random" if winner is None else "idle" if p is winner else "selfdestruct"

    th = [threading.Thread(target=play, args=(s, f"{game}-{s.name}", mode_of(p)))
          for s, p in zip(seats, (host, join))]
    for t in th:
        t.start()
    while any(t.is_alive() for t in th):
        time.sleep(1)
        with contextlib.suppress(HarnessError):
            if any(gstatus(p.c)["phase"] != "running" for p in (host, join)):
                stop_flag.set()
    for t in th:
        t.join()
    wait(lambda: all(gstatus(p.c)["phase"] != "running" for p in players), 60, f"game {game} to end")
    st = [gstatus(p.c) for p in (host, join)]
    rep.update(frames=[s["current_frame"] for s in st], end=[s["end_reason"] for s in st],
               rollbacks=[s["rollbacks"] for s in st], max_rollback=[s["max_rollback_frames"] for s in st])
    # The sound bookkeeping of the match (the sound hooks: Gprb::Session::OnSoundAlloc and the rest).
    rep["sound"] = [{k: s.get(k) for k in SOUND_COUNTERS} for s in st]
    limit = min(s["current_frame"] for s in st) - CONFIRM_MARGIN
    cks = [p.c.call("gprb_checksums", since=0)["rows"] for p in (host, join)]
    ma = {r[0]: r[1] for r in cks[0] if r[0] <= limit}
    mb = {r[0]: r[1] for r in cks[1] if r[0] <= limit}
    common = sorted(set(ma) & set(mb))
    bad = [f for f in common if ma[f] != mb[f]]
    rep["checksums"] = {"compared": len(common), "mismatches": len(bad), "first_mismatch": bad[0] if bad else None}
    tr = [p.c.call("frame_trace", since=0)["rows"] for p in (host, join)]
    gf_limit = limit + START_FRAME
    # Never past the session's own end (gprb_status end_game_frame, the game frame it ended at): after it each
    # machine runs alone. START_FRAME is P+'s start barrier; another build's session can start a few frames
    # earlier (vBrawl V4: its trace "diverged" at the end frame itself, the RNG of a frame no one shared).
    ends = [int(s.get("end_game_frame") or 0) for s in st]
    if all(ends):
        gf_limit = min(gf_limit, min(ends) - 1)
    from gprb_ab import compare_traces
    rep["trace"] = compare_traces([r for r in tr[0] if r[0] <= gf_limit], [r for r in tr[1] if r[0] <= gf_limit])
    log(f"game {game}: {rep['frames']} frames, end {rep['end']}, rollbacks {rep['rollbacks']}, "
        f"confirmed checksums {rep['checksums']}, trace diverged at {rep['trace'].get('diverged_at')}")
    return rep


SOUND_COUNTERS = ("sound_allocs", "resim_sound_allocs", "suppressed_sound_allocs", "sound_reattached",
                  "sound_reattach_gone", "sound_stopped", "sound_stop_gone", "sound_moved", "sound_stops_ignored")


def _gentle_macro():
    from gprb_ab import gentle_macro
    return gentle_macro


def back_on_css(players: Sequence[Any], game: int,
                panels: Optional[Dict[str, Dict[str, int]]] = None) -> Dict[str, Any]:
    """After game set: both straight back on the online CSS, still connected, lobby at the next
    game (Slippi: no results screen, connection kept), each with the character still selected
    (`panels`: what each panel showed before the set)."""
    wait(lambda: all(scene(p.c) == CSS for p in players), 120, f"after game {game}: both on the CSS")
    for p in players:
        p.steps("wait 60")
        p.shot(f"g{game}-back-on-css")
        if panels and p.name in panels:
            check_css_remembers(p, panels[p.name], f"after game {game}")
    out = {}
    for p in players:
        lo, se, mm = local(p.c), session(p.c), p.c.mm_status()
        assert mm["state"] == "connection_success" and mm["handoff"] == "started", (p.name, mm["state"])
        assert lo["state"] == 2 and not lo["disconnected"], (p.name, lo)
        assert se["state"] == 1 and se["game"] == game + 1, (p.name, se)
        out[p.name] = {"local_port": lo["local_port"], "last_winner": se["last_winner"]}
    winners = {v["last_winner"] for v in out.values()}
    assert len(winners) == 1, ("the two games disagree on who won", out)
    return out


def lock_in_next(players: Sequence[Any], game: int, mode: str = "direct",
                 log: Callable[[str], None] = print,
                 panels: Optional[Dict[str, Dict[str, int]]] = None,
                 random_stage: bool = False,
                 stage_picks: Optional[Dict[int, str]] = None,
                 secret_picks: Optional[Dict[int, tuple]] = None) -> Dict[str, Any]:
    """START on both CSSs. Every player locks in with the character first, and until their own
    START the character can change (the CSS is not locked). Direct: then the loser of the last
    game (SESSION picks_stage; a draw: the lower port) goes to P+'s stage select by itself, picks
    STAGE_PICKS[game] and comes back to the CSS locked in with it (the match then starts at once).
    The winner locks in first here, so the loser's lock-in is what opens the stage select. In game
    2 the loser first leaves the stage select with B: back on the CSS unlocked, the character still
    selected, and START again opens the stage select again. `random_stage` (where everyone
    picks): the loser's pick is A on the stage select's RANDOM instead. `stage_picks` (where
    everyone picks): the loser's pick by game instead of STAGE_PICKS, with no button held.
    `secret_picks` (where everyone picks): {game: (stage, "L" / "R", index)}, the loser's pick is
    that entry of the stage's secret list (L / R + START on the stage)."""
    info: Dict[str, Any] = {}
    if mode == "direct" and anyone_picks(players):
        return _lock_in_anyone_picks(players, game, log, panels, random_stage, stage_picks, secret_picks)
    se = session(players[0].c)
    # (Between games SESSION's `present` is 0: Dolphin fills the players in with the setup.)
    picker = next((i for i, pl in enumerate(se["players"]) if pl.get("picks_stage")), None)         if mode == "direct" else None
    # Nobody is locked in before their own START (a stage pick from an earlier game used to lock
    # its player in again at once, with that stage), and every character can still change.
    for p in players:
        lo = local(p.c)
        assert not (lo["lock"]["ready"] and lo["lock"]["game"] == game), (p.name, "locked in before START", lo["lock"])
        assert ppom.read_debug(p.c, block(p.c))["scratch"][1] & 1 == 0, (p.name, "the CSS is locked before START")
    order = sorted(players, key=lambda p: local(p.c)["local_port"] == picker)
    for p in order:   # the stage picker last: its stage select opens once everyone is locked in
        lo = local(p.c)
        picks = picker is not None and lo["local_port"] == picker
        n = lo["lock"]["seq"]
        p.steps("tap START 8", "wait 30")
        if picks:
            wait(lambda: scene(p.c) == "scSelStage", 60, f"{p.name}: the stage select (loser picks)")
            p.steps("wait 40")
            if game == 2:
                p.steps("tap B 8")
                wait(lambda: scene(p.c) == CSS, 60, f"{p.name}: back from the stage select with B")
                p.steps("wait 30")
                lo = local(p.c)
                assert not lo["lock"]["ready"], (p.name, "still locked in after B on the stage select", lo["lock"])
                assert ppom.read_debug(p.c, block(p.c))["scratch"][1] & 1 == 0, (p.name, "CSS locked after B")
                if panels and p.name in panels:
                    info["after_sss"] = check_css_remembers(p, panels[p.name], "after B on the stage select")
                p.shot(f"g{game}-back-from-stage-select")
                p.steps("tap START 8", "wait 30")
                wait(lambda: scene(p.c) == "scSelStage", 60, f"{p.name}: the stage select again")
                p.steps("wait 40")
            p.shot(f"g{game}-loser-stage-select")
            for q in players:   # the others wait for the pick: nothing is set up before it
                assert not (session(q.c)["state"] == 2 and session(q.c)["game"] == game), (q.name, "set up before the pick")
            # Slippi parity: Direct's loser may pick any stage, nothing is struck.
            assert struck(p.c) == bytes(30), (p.name, "stages struck on the SSS")
            stage = STAGE_PICKS.get(game, STAGE_PICK)
            held = STAGE_PICK_HELD.get(game, [])
            B.sss_pick_stage(p.c, B.STAGE_KIND[stage], 0, held=held)
            wait(lambda: scene(p.c) in (CSS, "scMemoryChange", "scMelee"), 60, f"{p.name}: back from the stage select")
            info["picked_by"] = p.name
            info["picked"] = stage
            info["asl"] = sum(ASL_VALUE[b] for b in held)
            info["asl_loaded"] = pplus_loaded(held)
            log(f"game {game}: {p.name} lost the last game and picked {stage}")
        else:
            wait(lambda: local(p.c)["lock"]["seq"] > n and local(p.c)["lock"]["ready"]
                 and local(p.c)["lock"]["game"] == game, 30, f"{p.name}: locked in for game {game}")
            if scene(p.c) == CSS:
                p.shot(f"g{game}-locked-in")
    return info


def _lock_in_anyone_picks(players: Sequence[Any], game: int, log: Callable[[str], None],
                          panels: Optional[Dict[str, Dict[str, int]]],
                          random_stage: bool = False,
                          stage_picks: Optional[Dict[int, str]] = None,
                          secret_picks: Optional[Dict[int, tuple]] = None) -> Dict[str, Any]:
    """Direct since 2026-10-29: every player's START opens their stage select once all are locked
    in; the last game's loser picks STAGE_PICKS[game] there (holding STAGE_PICK_HELD[game]), and
    the others' stage selects leave by themselves with it. In game 2 the picker's B first does
    nothing (no way back to the CSS where everyone picks)."""
    info: Dict[str, Any] = {}
    for p in players:
        lo = local(p.c)
        assert not (lo["lock"]["ready"] and lo["lock"]["game"] == game), (p.name, "locked in before START", lo["lock"])
    for p in players:
        p.steps("tap START 8", "wait 10")
    wait(lambda: all(scene(p.c) == "scSelStage" for p in players), 60, f"game {game}: everyone on the stage select")
    for p in players:
        p.steps("wait 40")
    for q in players:   # nothing is set up before a pick
        assert not (session(q.c)["state"] == 2 and session(q.c)["game"] == game), (q.name, "set up before a pick")
    winner = session(players[0].c)["last_winner"]
    losers = [p for p in players if local(p.c)["local_port"] != winner]
    picker = losers[0] if len(losers) == 1 else players[0]
    if game == 2:
        picker.steps("tap B 8", "wait 40")
        assert scene(picker.c) == "scSelStage" and local(picker.c)["lock"]["ready"], (
            picker.name, "B left the stage select where everyone picks", scene(picker.c), local(picker.c)["lock"])
    picker.shot(f"g{game}-stage-select")
    assert struck(picker.c) == bytes(30), (picker.name, "stages struck on the SSS")
    if random_stage:
        # A on the stage select's RANDOM: P+ draws a stage on the picker's machine, sent as the pick.
        B.sss_hover_item(picker.c, B.SSS_ITEM_RANDOM)
        picker.steps("wait 10", "tap A 8")
        for p in players:
            wait(lambda p=p: scene(p.c) != "scSelStage", 60, f"{p.name}: the stage select left with the pick")
        info["picked_by"] = picker.name
        info["random"] = True
        log(f"game {game}: {picker.name} (the last game's loser) picked RANDOM on the stage select")
        return info
    if secret_picks and game in secret_picks:
        stage, held_list, index = secret_picks[game]
        loaded = B.sss_pick_secret(picker.c, B.STAGE_KIND[stage], held_list, index, 0)
        for p in players:
            wait(lambda p=p: scene(p.c) != "scSelStage", 60, f"{p.name}: the stage select left with the pick")
        info.update(picked_by=picker.name, picked=stage, asl=secret_asl(held_list, index), asl_loaded=loaded)
        log(f"game {game}: {picker.name} picked entry {index} of {stage}'s {held_list} list ({loaded:#x})")
        return info
    stage = (stage_picks or STAGE_PICKS).get(game, STAGE_PICK)
    held = [] if stage_picks else STAGE_PICK_HELD.get(game, [])
    B.sss_pick_stage(picker.c, B.STAGE_KIND[stage], 0, held=held)
    for p in players:
        wait(lambda p=p: scene(p.c) != "scSelStage", 60, f"{p.name}: the stage select left with the pick")
    info["picked_by"] = picker.name
    info["picked"] = stage
    info["asl"] = sum(ASL_VALUE[b] for b in held)
    info["asl_loaded"] = pplus_loaded(held)
    log(f"game {game}: {picker.name} (the last game's loser) picked {stage}; everyone's stage select left")
    return info


def play_set(players: Sequence[Any], games: int = 2, mode: str = "direct",
             log: Callable[[str], None] = print,
             panels: Optional[Dict[str, Dict[str, int]]] = None,
             random_stage: bool = False,
             stage_picks: Optional[Dict[int, str]] = None,
             secret_picks: Optional[Dict[int, tuple]] = None) -> Dict[str, Any]:
    """Games 1..`games` on the session the players are connected in; returns the report.
    Raises AssertionError / TimeoutError on the first thing that is not as expected.
    `random_stage`: games 2.. are picked with A on the stage select's RANDOM (where everyone picks).
    `stage_picks`: the stage the loser picks by game (2..), instead of STAGE_PICKS.
    `secret_picks`: {game: (stage, "L" / "R", index)}, an entry of the stage's secret list instead."""
    rep: Dict[str, Any] = {"games": []}
    marks = {p.name: boot_marks(p.c) for p in players}
    # What each player's panel showed before game 1 (css_panel after picking): the CSS must show
    # it again after every game and after the stage select.
    panels = panels or {}
    rep["panels"] = panels
    rep["marks_start"] = marks
    for game in range(1, games + 1):
        if game > 1:
            rep.setdefault("lock_ins", []).append(lock_in_next(players, game, mode, log, panels, random_stage,
                                                               stage_picks, secret_picks))
        g = play_game(players, game, log=log)
        rep["games"].append(g)
        assert g["checksums"]["mismatches"] == 0 and g["checksums"]["compared"] > 300, g
        assert g["trace"].get("diverged_at") is None, g["trace"]
        assert all(e == "game set" for e in g["end"]), g
        g["after"] = back_on_css(players, game, panels)
        if game > 1 and mode == "direct" and rep["lock_ins"][-1].get("picked_by") and \
                not rep["lock_ins"][-1].get("random"):
            want = B.STAGE_KIND[rep["lock_ins"][-1]["picked"]]
            assert g["stage"] == want, ("the loser's pick was not played", g)
            asl = rep["lock_ins"][-1]["asl"]
            loaded = rep["lock_ins"][-1].get("asl_loaded", asl)   # (a secret stage: 0x8000 / 0x4000 + index)
            # (ASL_LOADED is P+'s stage loader's; Brawl Minus's keeps it elsewhere)
            own_loader = B.project_m_stage_design(players[0].c.read_mem)
            assert g["asl"] == [asl, asl] and (own_loader or g["asl_loaded"] == [loaded, loaded]), (
                "the loser's alternate stage was not played", g["asl"], g["asl_loaded"], asl, loaded)
    for p in players:
        m = boot_marks(p.c)
        check_no_reboot(marks[p.name], m, p.name)
        rep.setdefault("marks_end", {})[p.name] = m
    return rep
