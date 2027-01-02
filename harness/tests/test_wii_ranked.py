"""Ranked on a Wii, against the PC's: test_wii_online.py's two games (its settings apply here too) and this PC's servers.

The rules are the server's own but for one stock. A game is won by walking off the stage.
"""
from __future__ import annotations

import json
import struct
import threading
import time
from pathlib import Path
from typing import Any, Callable, Iterator

import pytest

from ppharness import brawl as B
from ppharness import flows as F
from ppharness.backend import OnlineBackend, OnlineUser
from ppharness.client import HarnessError
from ppharness.instance import DolphinInstance

from test_online import _make_backend, _wait
import test_online_game as T
from test_online_ranked import SSS, _log, _paused, _ranked, _search_ranked, _view
from test_wii_online import MM_PORT, WiiGame, boot_wii, stopped

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow]

G = T.online_set.gstatus
RULES = Path(__file__).resolve().parents[2] / "server" / "config" / "rulesets.json"
STRIKE, PICK, CHARACTER, PING = 1, 2, 3, 6        # the PC's setup steps (ranked_setup's view)


@pytest.fixture(scope="module")
def backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    rules = json.loads(RULES.read_text(encoding="utf-8"))
    rules["ranked"]["rules"]["stocks"] = 1
    f = tmp_path_factory.mktemp("rules") / "rulesets.json"
    f.write_text(json.dumps(rules), encoding="utf-8")
    be = _make_backend(keep=True, mm_port=MM_PORT, rulesets_file=f)
    try:
        yield be
    finally:
        be.stop()


class Pair:
    """A Wii and a PC, both on Ranked's character select."""

    def __init__(self, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu: str, test: str,
                 names: tuple[str, str], pc_env: dict[str, str] | None = None,
                 files: dict[str, bytes] | None = None) -> None:
        self.backend = backend
        self.uw, self.up = (backend.create_user(n, n.upper()[:4]) for n in names)
        self.wii: WiiGame = boot_wii(dolphin, "wii", self.uw, gpu, test, files=files)
        self.pc = T._boot(dolphin, "wii-pc", backend, self.up, gpu, test, "gameplay", env=pc_env)
        T._both(self.wii.to_main_menu, self.pc.to_main_menu)
        T._both(self.wii.to_online_page, self.pc.to_online_page)
        T._both(lambda: self.wii.to_css("ranked"), lambda: self.pc.to_css("ranked"))
        self.match_id = ""

    def until(self, cond: Callable[[], Any], seconds: float, what: str) -> Any:
        def check() -> Any:
            assert not stopped(self.wii), stopped(self.wii)
            return cond()
        try:
            return _wait(check, seconds, what)
        except BaseException:
            for name, g in (("wii", self.wii), ("pc", self.pc)):
                try:
                    g.shot("99-stopped")
                except HarnessError as e:
                    print(name, "has no picture:", e)
            print("the console said:", *self.said(40), sep="\n  ")
            print("the PC's set:", json.dumps(_ranked(self.pc), default=str)[:3000])
            raise

    def said(self, n: int) -> list[str]:
        return [line.split("N[OSREPORT]: ")[-1] for line in self.wii.log().splitlines()
                if "[BO-" in line][-n:]

    def search(self) -> None:
        self.wii.steps("tap START 8", "wait 60")
        self.wii.shot("04-searching")
        _search_ranked(self.pc)
        T._peer_shown(self.pc, self.uw)
        self.match_id = self.pc.c.mm_status()["match"]["match_id"]
        assert self.match_id.startswith("mode.ranked-"), self.match_id

    def to_match(self, game: int) -> None:
        """Characters, strikes or bans, and the pick, each by whoever's turn it is, until the match runs on both."""
        shown: set[tuple[Any, ...]] = set()
        missed: list[str] = []
        t0 = time.monotonic()
        before = self.wii.match()["frames"]

        def step() -> bool:
            r = _ranked(self.pc)
            assert not r["peer_gone"] and not r["left_reported"], "a player is gone"
            v = r["setup"]["view"]
            running = G(self.pc.c)["phase"] == "running"
            if running and v["game"] == game or not v["active"]:
                return running and 30 < self.wii.match()["frames"] and (game == 1 or self.wii.match()["frames"] < before)
            pc_turn = v["my_turn"]
            key = (v["type"], pc_turn, v["count"])
            if key not in shown and v["type"] in (STRIKE, PICK, CHARACTER):
                time.sleep(0.7)
                shown.add(key)
                for g in (self.wii, self.pc):
                    g.shot(f"g{game}-{len(shown):02}-{'pc' if pc_turn else 'wii'}-turn")
            if v["type"] == CHARACTER:
                if pc_turn and v["may_lock"]:
                    self.pc.steps("tap START 8", "wait 20")
                elif not pc_turn:
                    self.wii.steps("tap START 8", "wait 20")
            elif v["type"] in (STRIKE, PICK):
                actor = self.pc if pc_turn else self.wii
                if T.online_set.scene(actor.c) == SSS and B.read_sss(actor.c.read_mem) and v["selectable"]:
                    try:
                        B.sss_pick_stage(actor.c, v["selectable"][0], 0, button="X" if v["type"] == STRIKE else "A")
                    except B.RecipeError as e:  # the turn's time ran out on the way: again with what is left
                        missed.append(str(e))
                        assert len(missed) < 4, missed
                    # The press counts once it has been to the other player and back: aimed again at a stage that is
                    # struck by then, the cursor looks for it until the turn's time is up.
                    end = time.monotonic() + 3
                    while time.monotonic() < end and _ranked(self.pc)["setup"]["view"]["selectable"] == v["selectable"]:
                        time.sleep(0.05)
            return False
        self.until(step, 240, f"game {game}'s match")
        print(f"game {game} runs after {time.monotonic() - t0:.0f} s")

    def play(self, game: int, wii_wins: bool) -> dict[str, Any]:
        """One walks off the stage; what both measured of the match."""
        F._macro = T.online_set._gentle_macro()
        pc_port = _ranked(self.pc)["local_port"]
        stop = threading.Event()
        stage = B.read_match_setup(self.pc.c.read_mem).stage_kind
        seats = [(F.Seat(self.pc.c, pc_port, 0, "PC"), "selfdestruct" if wii_wins else "idle"),
                 (F.Seat(self.wii.c, 1 - pc_port, 0, "Wii"), "idle" if wii_wins else "selfdestruct")]

        def run(seat: Any, mode: str) -> None:
            try:
                F.fight([seat], 60 * 60 * 3, mode=mode, seed=f"{game}{seat.name}", stage_kind=stage, stop=stop.is_set)
            except HarnessError:
                pass
        th = [threading.Thread(target=run, args=s) for s in seats]
        for t in th:
            t.start()
        try:
            self.wii.shot(f"g{game}-match")
            self.until(lambda: G(self.pc.c)["phase"] != "running", 120, f"game {game}'s end")
        finally:
            stop.set()
            for t in th:
                t.join()
        # The PC may be the first to play the last frame.
        g, m, t0 = G(self.pc.c), self.wii.match(), time.time()
        while m["frames"] < g["current_frame"] and time.time() - t0 < 2:
            time.sleep(0.05)
            m = self.wii.match()
        rep = {"game": game, "stage": stage, "pc": {k: g.get(k) for k in ("current_frame", "end_reason", "desync")},
               "wii": {k: m[k] for k in ("frames", "checks", "desyncs", "rollbacks", "reason")}}
        print(rep)
        assert g["end_reason"] == "game set" and m["desyncs"] == 0 and m["frames"] == g["current_frame"], rep
        return rep

    def result(self, user: OnlineUser, seconds: float = 60) -> dict[str, Any]:
        """The set as the server settled it, for `user`."""
        def asked() -> Any:
            r = self.backend._http("GET", f"/v1/ranked/result?matchId={self.match_id}&uid={user.uid}")
            return r if r["status"] != "ASSIGNED" else None
        return self.until(asked, seconds, "the set settled")


def test_wii_ranked_set(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A best of three, 2-1 for the Wii: found by the queue, characters first, strikes and bans, both sides' games
    reported (the Wii's through mm), both rated, and the Wii's character select shows its new rating."""
    p = Pair(backend, dolphin, gpu_backend, "wii-ranked", ("Wanda", "Piet"))
    p.search()
    for game, wii_wins in ((1, True), (2, False), (3, True)):
        p.to_match(game)
        p.play(game, wii_wins)
    rw, rp = p.result(p.uw), p.result(p.up)
    print(rw, rp, sep="\n")
    p.until(lambda: T.online_set.scene(p.wii.c) == T.online_set.CSS, 60, "the Wii's character select")
    time.sleep(6)
    for g in (p.wii, p.pc):
        g.shot("90-after-the-set")
    log = backend.log_text("accounts")
    for line in [x for x in log.splitlines() if p.match_id in x]:
        print(line[:400])
    print(*p.said(40), sep="\n")
    assert rw["status"] == rp["status"] == "COMPLETE" and rw["winner"] == p.uw.uid, (rw, rp)
    assert rw["rating"]["change"] > 0 > rp["rating"]["change"], (rw, rp)
    r = _ranked(p.pc)
    assert r["set_over"] and not r["left_reported"] and not r["peer_gone"], r
    # The next search works from here.
    p.wii.steps("tap START 8", "wait 120")
    p.wii.shot("91-searching-again")
    assert backend.log_text("mm").count(p.uw.uid) and not stopped(p.wii)


def test_wii_ranked_opponent_disappears(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                        gpu_backend: str) -> None:
    """The PC's game is gone in the middle of game 1: the set is the Wii's."""
    p = Pair(backend, dolphin, gpu_backend, "wii-ranked-gone", ("Willa", "Paul"))
    p.search()
    p.to_match(1)
    time.sleep(3)
    p.pc.inst.kill()

    def asked() -> Any:
        assert not stopped(p.wii), stopped(p.wii)
        try:
            r = backend._http("GET", f"/v1/ranked/result?matchId={p.match_id}&uid={p.uw.uid}")
        except OSError as e:                  # one connection on this PC that got no answer: asked again
            print("no answer:", e)
            return None
        return r if r["status"] != "ASSIGNED" else None
    try:
        r = _wait(asked, 240, "the set settled")
    finally:
        p.wii.shot("90-after")
        print(*p.said(40), sep="\n")
    print(r)
    assert r["status"] == "ABANDONED" and r["winner"] == p.uw.uid and r["rating"]["change"] > 0, r


def test_wii_ranked_high_ping(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                              gpu_backend: str) -> None:
    """Both are asked at a high ping; the Wii says no: nobody is rated and both search again."""
    p = Pair(backend, dolphin, gpu_backend, "wii-ranked-ping", ("Wolke", "Pina"), {"PPR_PING_CHECK_TEST_MS": "230"})
    p.search()
    p.until(lambda: (lambda v: v["active"] and v["type"] == PING)(_view(p.pc)), 40, "the PC is asked")
    finds = p.pc.finds()
    time.sleep(2)
    p.wii.shot("05-asked")
    p.pc.shot("05-asked")
    p.wii.steps("tap B 8", "wait 40")
    p.wii.shot("06-cancelled")
    p.until(lambda: p.pc.finds() > finds, 30, "the PC searches again")
    p.until(lambda: "not played: high ping" in backend.log_text("accounts"), 30, "the set voided")
    time.sleep(4)
    p.wii.shot("07-searching-again")
    print(*p.said(30), sep="\n")
    # Both search again, and the server does not pair the same two.
    mm = backend.log_text("mm")
    assert "ranked pair kept apart: the set ended in its ping check" in mm, mm[-2000:]
    r = p.pc.c.mm_status()
    assert r["state"] in ("matchmaking", "initializing"), r


def test_wii_ranked_poor_quality(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                 gpu_backend: str) -> None:
    """The PC measures a bad connection and ends the match: nobody is rated, and the Wii says why."""
    p = Pair(backend, dolphin, gpu_backend, "wii-ranked-quality", ("Wim", "Pelle"),
             {"PPR_GPRB_TEST_POOR_QUALITY": "1"})
    p.search()
    p.to_match(1)
    p.until(lambda: G(p.pc.c)["quality_aborted"], 60, "the PC ends it")
    r = p.result(p.uw, 90)
    p.until(lambda: T.online_set.scene(p.wii.c) == T.online_set.CSS, 60, "the Wii's character select")
    time.sleep(3)
    p.wii.shot("90-after")
    print(r, *p.said(30), sep="\n")
    assert r["status"] == "TERMINATED" and r["reason"] == "match quality low" and r["rating"] is None, r
    assert "aborting the match" in _log(p.pc), _log(p.pc)[-2000:]


def test_wii_ranked_desync(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """The two games differ: a console can't play the game again as two PCs do, so the set is off, and nobody is rated."""
    p = Pair(backend, dolphin, gpu_backend, "wii-ranked-desync", ("Wessel", "Pam"))
    p.search()
    p.to_match(1)
    p.pc.steps("wait 200")
    for _ in range(6):                      # a rollback may load a state from before a write
        p.pc.c.write_mem(T._p1_damage_addr(p.pc), struct.pack(">f", 77.0))
        p.pc.steps("wait 5")
    p.until(lambda: "desync: " in "\n".join(p.said(20)), 30, "the Wii sees it")
    for g in (p.wii, p.pc):
        g.shot("06-desync")
    r = p.result(p.uw, 90)
    p.until(lambda: T.online_set.scene(p.wii.c) == T.online_set.CSS, 60, "the Wii's character select")
    time.sleep(3)
    for g in (p.wii, p.pc):
        g.shot("90-after")
    print(r, *p.said(30), json.dumps(_ranked(p.pc), default=str)[:1500], sep="\n")
    print(*[x[:400] for x in backend.log_text("accounts").splitlines() if p.match_id in x], sep="\n")
    assert r["status"] == "TERMINATED" and r["rating"] is None, r
    assert p.result(p.up)["rating"] is None


def test_wii_ranked_no_pause(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Ranked has no pause and no quit, on either side: START held, then L+R+A+START, and the game goes on."""
    p = Pair(backend, dolphin, gpu_backend, "wii-ranked-no-pause", ("Wouter", "Pip"))
    p.search()
    p.to_match(1)
    for who in (p.wii, p.pc):
        who.steps("wait 60", "hold START 120")
        assert not _paused(p.wii) and not _paused(p.pc), who.inst.name
        who.steps("hold L+R+A+START 90", "wait 60")
        at = p.wii.match()["frames"]
        time.sleep(2)
        m, g = p.wii.match(), G(p.pc.c)
        print(who.inst.name, at, m["frames"], g["phase"], g["current_frame"])
        assert not _paused(p.wii) and not _paused(p.pc), who.inst.name
        assert m["on"] == 1 and m["frames"] > at + 60 and m["desyncs"] == 0 and g["phase"] == "running", (at, m, g)
    p.wii.shot("06-still-running")
    p.play(1, True)
