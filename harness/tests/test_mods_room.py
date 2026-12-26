"""Other Games (Brawl Mods) rooms: a joiner's wait for the room's players (Online/ModsRoom.cpp,
Rollback/MachineSession.cpp JoinStep; docs/design/brawl-mods.md §6.7).

Two DolphinNoGUI against our local accounts + mm servers, armed from PPR_MODS_ROOM as the
launcher arms them: a host opens a room for a made-up build, a joiner joins it. They boot P+ from
the instance's own card (the same on both, so there is nothing of the card to download). No GPU
is needed: the Null video backend.
"""

from __future__ import annotations

import datetime
import json
import os
import re
import selectors
import shutil
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import paths
from ppharness.backend import OnlineBackend, OnlineUser
from ppharness.fake_igd import FakeIGD
from ppharness.instance import DolphinInstance, InstanceConfig

from test_online import _lan_address, _logged_in, _make_backend, _wait
from test_rooms import backend  # noqa: F401  (the backend fixture)

pytestmark = [pytest.mark.dolphin, pytest.mark.server]

BUILD = {"hash": "ab" * 32, "name": "Test build"}


def _boot(dolphin: Callable[..., DolphinInstance], be: OnlineBackend, name: str, user: OnlineUser,
          room: dict[str, Any], block: str = "", config_args: list[str] | None = None,
          mm_port: int | None = None, env: dict[str, str] | None = None,
          prepare: Callable[[Path], None] | None = None, **kw: Any) -> DolphinInstance:
    if be.mm_host.startswith("127."):
        ini = {"Online": {"UseDevServer": True, "MatchmakingPort": mm_port or be.mm_port,
                          "DevAccountsUrl": be.accounts_url}}
    else:
        ini = {"Online": {"MatchmakingHost": be.mm_host, "MatchmakingPort": be.mm_port,
                          "AccountsUrl": be.accounts_url}}
    env = {"PPR_MODS_ROOM": json.dumps(room), **({"PPR_TEST_P2P_BLOCK": block} if block else {}), **(env or {})}
    inst = dolphin(name, config=InstanceConfig(cpu_thread=True, video_backend="Null", dolphin_ini=ini,
                                               config_args=config_args or []),
                   client_timeout=60.0, env=env, **kw)
    user_dir = inst.create()
    user.write_user_json(user_dir)
    if prepare:
        prepare(user_dir)
    inst.launch()
    inst.connect()
    _logged_in(inst, user)
    return inst


def _host(dolphin: Callable[..., DolphinInstance], be: OnlineBackend, name: str, user: OnlineUser,
          block: str = "", env: dict[str, str] | None = None,
          config_args: list[str] | None = None) -> tuple[DolphinInstance, str]:
    host = _boot(dolphin, be, name, user, {"host": True, "build": BUILD, "public": False, "controller": "gc"},
                 block, env=env, config_args=config_args)
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the room's code")
    _wait(lambda: any(s.get("endpoint") for s in host.client.call("mods_status")["room"]["slots"]), 30,
          "the host's endpoint")
    return host, code


def _local_clock() -> float:
    """This PC's local time in seconds since 1970, as a console's clock reads it (a room's host
    starts its game on it)."""
    return time.time() + datetime.datetime.now().astimezone().utcoffset().total_seconds()


def _log(inst: DolphinInstance) -> str:
    return (inst.create() / "Logs" / "dolphin.log").read_text(errors="replace")


@pytest.mark.parametrize("sd_sync", ["yes", "ask"])
def test_joiner_says_who_it_cannot_reach(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                        sd_sync: str) -> None:
    """Bug report #149: a REX room's host never answered the joiner (30 attempts, no hello either
    way), after the player said Yes to downloading the host's SD card; the download waits for
    that link, so it never started, and the frozen game said nothing until JOIN_TIMEOUT (300 s).
    Here host and joiner drop each other's packets (PPR_TEST_P2P_BLOCK). The joiner names the
    host in its chat after 10 s (with Yes: the download starts once connected), and gives up
    after 60 s with that reason, which the launcher shows ("Could not join the game: ...")."""
    tag = "Y" if sd_sync == "yes" else "A"
    host_user = backend.create_user("hosty", "HST" + tag)
    join_user = backend.create_user("joiny", "JNY" + tag)
    host, code = _host(dolphin, backend, f"mods-nolink-host-{sd_sync}", host_user, block=join_user.connect_code)
    joiner = _boot(dolphin, backend, f"mods-nolink-join-{sd_sync}", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": sd_sync},
                   block=host_user.connect_code)
    t0 = time.monotonic()
    seen: dict[str, float] = {}
    while time.monotonic() - t0 < 100 and not any(k.startswith("error") for k in seen):
        try:
            st = joiner.client.call("mods_status", timeout=5)
            lines = joiner.client.call("chat_status", timeout=5).get("lines", [])
            osd = joiner.client.call("osd_messages", timeout=5).get("messages", [])
        except Exception:  # noqa: BLE001  (Dolphin closes after a join that failed)
            break
        for ln in lines:
            seen.setdefault(f"chat: {ln.get('text', '')}", time.monotonic() - t0)
        for text in osd:
            seen.setdefault(f"osd: {text}", time.monotonic() - t0)
        if st.get("error"):
            seen.setdefault(f"error: {st['error']}", time.monotonic() - t0)
        time.sleep(0.5)
    print({k: round(v, 1) for k, v in seen.items()})
    then = (" The SD card download starts once connected." if sd_sync == "yes" else "")
    notice = f"chat: Can't connect to hosty yet.{then}"
    assert notice in seen, seen
    assert 8 <= seen[notice] <= 20, seen
    # On screen too, whatever the chat window shows (bug report #175: folded, it showed nothing),
    # with the seconds left, and not twice (the notice itself stays in the chat).
    countdown = {k: v for k, v in seen.items() if k.startswith("osd: Can't connect to hosty yet: ")}
    assert len(countdown) >= 20, seen
    assert 8 <= min(countdown.values()) <= 20, seen
    assert "osd: Can't connect to hosty yet: 50 s left." in countdown, seen
    assert any(f"yet: {n} s left." in k for k in countdown for n in range(1, 10)), seen
    assert f"osd: Can't connect to hosty yet.{then}" not in seen, seen
    err = ("error: Could not join the game: no connection to hosty after 60 s: your network or theirs "
           "blocks a direct connection between you")
    assert err in seen, seen
    assert 55 <= seen[err] <= 75, seen
    log = _log(joiner)
    assert "no link to player 1" in log and "asked to join" not in log
    assert "Not admitted" not in log


def test_joiner_with_a_link_joins(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance]) -> None:
    """The same room with nothing blocked: the joiner joins and plays, with no such notice."""
    host_user = backend.create_user("hostc", "HSTC")
    join_user = backend.create_user("joinc", "JNYC")
    host, code = _host(dolphin, backend, "mods-link-host", host_user)
    joiner = _boot(dolphin, backend, "mods-link-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    _wait(lambda: "machine: running" in _log(joiner), 90, "the joiner's session running", interval=1)
    st = joiner.client.call("mods_status")
    lines = joiner.client.call("chat_status").get("lines", [])
    assert not st.get("error"), st
    assert not any("Can't connect" in ln.get("text", "") for ln in lines), lines
    # The room's game runs on its host's clock, this PC's (so its random draws differ from room to
    # room), and the joiner takes it from the players' hello.
    host_rtc = int(host.client.call("machine_status")["rtc"])
    assert abs(host_rtc - _local_clock()) < 600, host_rtc
    assert int(joiner.client.call("machine_status")["rtc"]) == host_rtc
    assert f"machine: the session's clock: {host_rtc} (player 1's)" in _log(joiner), _log(joiner)[-3000:]


def test_a_room_on_manually_forwarded_ports(backend: OnlineBackend,
                                            dolphin: Callable[..., DolphinInstance]) -> None:
    """"Manual Port Forward" in an Other Games room: once the server's packet got through to the
    port, the session is on it and the room is given it; the two link and play."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as a, \
            socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as b:
        a.bind(("0.0.0.0", 0))
        b.bind(("0.0.0.0", 0))
        ports = [s.getsockname()[1] for s in (a, b)]
    args = [["-C", "Dolphin.Online.ForceNetplayPort=True", "-C", f"Dolphin.Online.NetplayPort={p}"]
            for p in ports]
    host, code = _host(dolphin, backend, "mods-manual-host", backend.create_user("hostm", "HSTM"),
                       config_args=args[0])
    slot = host.client.call("mods_status")["room"]["slots"][0]
    assert slot["endpoint"] == f"127.0.0.1:{ports[0]}", slot
    joiner = _boot(dolphin, backend, "mods-manual-join", backend.create_user("joinm", "JNYM"),
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"},
                   config_args=args[1])
    _wait(lambda: "machine: running" in _log(joiner), 90, "the joiner's session running", interval=1)
    for inst, port in ((host, ports[0]), (joiner, ports[1])):
        assert f"on the manually forwarded UDP port {port}" in _log(inst)


def test_a_joiner_whose_router_shows_the_server_another_port_joins(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #724: a player whose router gives each destination its own port never linked
    with a REX room's host, though their P+ rooms played. The server saw one port, the player sent
    to the host from another; both keep the lower slot's (the host's) connection, so the host's
    attempts to the server's port went unanswered and the player's own connection, which came in,
    was never kept. Here the host takes the joiner's port as one more than the server gave
    (PPR_TEST_ROOM_WRONG_PORT). The host connects to where the joiner's connection came from, and
    the joiner joins and plays."""
    host_user = backend.create_user("hostw", "HSTW")
    join_user = backend.create_user("joinw", "JNYW")
    host, code = _host(dolphin, backend, "mods-wrongport-host", host_user,
                       env={"PPR_TEST_ROOM_WRONG_PORT": join_user.connect_code})
    joiner = _boot(dolphin, backend, "mods-wrongport-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    _wait(lambda: "machine: running" in _log(joiner), 90, "the joiner's session running", interval=1)
    log = _log(host)
    m = re.search(r"player 2's own connection comes from \S+:(\d+), not \S+:(\d+) .*: connecting there", log)
    assert m, log[-3000:]
    assert int(m.group(2)) == int(m.group(1)) + 1, m.group(0)
    assert not (joiner.client.call("mods_status").get("error")), joiner.client.call("mods_status")


def test_joiners_stop_when_nobody_in_the_room_plays(backend: OnlineBackend,
                                                   dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #203: DRAC#759 was joining DAN#707's REX room when DAN#707 closed their game;
    mm made DRAC#759 the room's host while their game still waited for its first frame, and
    DAN#707 joined the room again and asked a game that was not running to let them in. Both
    stood still until they closed them. Here two joiners wait for a host they cannot reach
    (PPR_TEST_P2P_BLOCK), the second linked to the first (a joiner, by its hello), and the host
    closes: both say so and leave at once, long before the no-link limit (60 s)."""
    host_user = backend.create_user("hostg", "HSTG")
    one_user = backend.create_user("joing", "JNYG")
    two_user = backend.create_user("joinh", "JNYH")
    host, code = _host(dolphin, backend, "mods-gone-host", host_user,
                       block=f"{one_user.connect_code},{two_user.connect_code}")
    # Its session running first: a host stalled while booting (a busy test PC) can lose mm and
    # open a new room under another code.
    _wait(lambda: "machine: running" in _log(host), 90, "the host's session running", interval=1)
    code = host.client.call("mods_status")["room"]["code"]
    joiners = [_boot(dolphin, backend, f"mods-gone-join{i}", u,
                     {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"},
                     block=host_user.connect_code)
               for i, u in enumerate((one_user, two_user), 1)]
    _wait(lambda: sum(1 for s in host.client.call("mods_status")["room"]["slots"] if s.get("code")) == 3, 30,
          "both joiners in the room")
    _wait(lambda: all(re.search(r"machine: peer \d connected", _log(j)) for j in joiners), 30,
          "the joiners' link to each other")
    for j in joiners:
        assert not j.client.call("mods_status").get("error")
    host.stop()
    t0 = time.monotonic()
    errors = []
    for j in joiners:
        def gone() -> str | None:
            try:
                return j.client.call("mods_status", timeout=5).get("error")
            except Exception:  # noqa: BLE001  (Dolphin closes after a join that failed)
                return "closed"
        errors.append(_wait(gone, 30, "the joiner to give up"))
    took = time.monotonic() - t0
    print(errors, round(took, 1))
    # What the launcher shows (mods-room.json), or Dolphin had closed already.
    assert all(e in ("closed", "Could not join the game: nobody in the room plays the game any more (its "
                               "players left), so nobody can let you in") for e in errors), errors
    assert took < 15, took
    for j in joiners:
        log = _log(j)
        assert ("machine: nobody in the room plays the game any more (its players left), so nobody can let "
                "you in") in log, log[-3000:]
        assert "Not admitted" not in log and "no connection to" not in log


def test_a_join_while_the_players_games_differ_says_why(backend: OnlineBackend,
                                                         dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #214: in a TvC room whose host and one player had desynced, every joiner got the
    25 MB machine image and then refused it ("player 2 does not vouch for this machine"); the
    players saw "could not join" and nothing more, until that player left. Here the first joiner's
    game is made to differ from the host's (a word of free RAM written on it only), and a second
    joiner is refused at the epoch with why, before any image is sent. With PPR_MACHINE_OWN_GAMES=0
    on the host: by default a player whose game is its own does not keep a joiner out (the next
    test), so this is what a room does when two sides differ or the joiner's build is older."""
    host_user = backend.create_user("hostd", "HSTD")
    one_user = backend.create_user("joind", "JNYD")
    two_user = backend.create_user("joine", "JNYE")
    host, code = _host(dolphin, backend, "mods-differ-host", host_user, env={"PPR_MACHINE_OWN_GAMES": "0"})
    one = _boot(dolphin, backend, "mods-differ-join1", one_user,
                {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    _wait(lambda: "machine: running" in _log(one), 90, "the first joiner's session running", interval=1)
    assert "machine image for player 2" in _log(host)
    # Free RAM above Dolphin's code list (test_host_codes_run_on_every_machine), on one machine only.
    one.client.call("write_mem", addr=0x80002F10, hex="0badf00d")
    _wait(lambda: host.client.call("machine_status").get("desyncs"), 30, "the host to see the desync")
    two = _boot(dolphin, backend, "mods-differ-join2", two_user,
                {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    _wait(lambda: "cannot join: the game of" in _log(host), 120, "the host to refuse the second joiner",
          interval=1)
    host_log = _log(host)
    assert "machine image for player 3" not in host_log, host_log[-3000:]
    assert re.search(r"notice: joine could not join: joind's game differs from .+'s \(a desync\)\. joind can "
                     r"leave the room and join it again to get .+'s game\.", host_log), host_log[-3000:]
    _wait(lambda: "Could not join: the players' games differ (a desync between" in _log(two), 30,
          "the second joiner's reason")
    assert "Getting the game" not in _log(two)
    # The first joiner was told too, and the two players play on.
    _wait(lambda: "could not join: " in _log(one), 30, "the first joiner's notice")
    for inst in (host, one):
        _wait(lambda: inst.client.call("machine_status").get("phase") == "running", 30, "the game going on")
        assert inst.client.call("machine_status").get("players") == 3
    # One line for the epoch's checksum, not one per wait loop iteration; and the desynced frames
    # are not a line each (60 between two notices).
    assert len(re.findall(r"machine: player 2 is at epoch \d+ with checksum", host_log)) == 1, host_log[-3000:]
    assert len(re.findall(r"machine: desync at frame", host_log)) <= 60 * (host_log.count("notice: Desync with") + 1)


def test_a_player_whose_game_is_its_own_does_not_keep_a_joiner_out(backend: OnlineBackend,
                                                                    dolphin: Callable[..., DolphinInstance]) -> None:
    """A report of 2026-11-23 (a TvC room): while one player ran Continuo's music or win counter, a
    tool outside Dolphin that writes into the game's memory, no third player could join until that
    player left the room and joined again. Those writes are in no per-frame checksum, so the two
    players play on, but that player's machine image differs. Now the joiner takes the host's game
    without that player's word and plays with it as the host does. Here the first joiner's game
    differs by a word of free RAM written as such a tool writes (no rollback dirty marks: only the
    sweep of all memory every 360 frames sees it, as a desync)."""
    host_user = backend.create_user("hosto", "HSTO")
    one_user = backend.create_user("joino", "JNYO")
    two_user = backend.create_user("joinp", "JNYP")
    host, code = _host(dolphin, backend, "mods-own-host", host_user)
    one = _boot(dolphin, backend, "mods-own-join1", one_user,
                {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    _wait(lambda: "machine: running" in _log(one), 90, "the first joiner's session running", interval=1)
    host_word = host.client.call("read_mem", addr=0x80002F10, len=4)["hex"]
    assert host_word != "0badf00d"
    one.client.call("write_mem", addr=0x80002F10, hex="0badf00d", dirty=False)
    two = _boot(dolphin, backend, "mods-own-join2", two_user,
                {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    _wait(lambda: "machine: running" in _log(two), 180, "the second joiner's session running", interval=1)
    host_log, two_log = _log(host), _log(two)
    assert re.search(r"player 3 joins: the game of .+ differs from this one, each its own", host_log), \
        host_log[-3000:]
    assert "cannot join" not in host_log, host_log[-3000:]
    assert "player 2's game is its own" in two_log, two_log[-3000:]
    # The first joiner keeps its own game; the second has the host's.
    assert one.client.call("read_mem", addr=0x80002F10, len=4)["hex"] == "0badf00d"
    assert two.client.call("read_mem", addr=0x80002F10, len=4)["hex"] == host_word
    for inst in (host, one, two):
        _wait(lambda: inst.client.call("machine_status").get("phase") == "running", 30, "the game going on")
        assert inst.client.call("machine_status").get("players") == 7
    # The checksum that sweeps all of memory every 360 frames sees that word: the host and the first
    # joiner desync there, and the second joiner with the first just as the host does. With the word
    # put back on the first joiner, the three machines are one: no more desyncs over two sweeps.
    one.client.call("write_mem", addr=0x80002F10, hex=host_word, dirty=False)
    time.sleep(1)
    before = [inst.client.call("machine_status").get("desyncs") or 0 for inst in (host, one, two)]
    time.sleep(13)
    after = [inst.client.call("machine_status").get("desyncs") or 0 for inst in (host, one, two)]
    assert after == before, (before, after)


def test_a_join_goes_on_when_the_deciding_players_game_is_its_own(backend: OnlineBackend,
                                                                  dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #410 (an SRTE room): the host left and came back, and every join of theirs was
    refused, "the players' games differ". The player who then let joiners in had a game of its own
    (its image digest no other player's), the two other players had the same game, and that
    player told those two to leave and join again. Now that player steps aside and the next one
    decides and sends its game, with the first one's game its own to the joiner. Here the host's
    game differs from its two joiners' (a word of free RAM, written as an outside tool writes it)
    and a third joiner comes."""
    host_user = backend.create_user("hostl", "HSTL")
    users = [backend.create_user(f"joinl{c}", f"JNL{c}") for c in "ABC"]
    host, code = _host(dolphin, backend, "mods-lone-host", host_user)
    joiners: list[DolphinInstance] = []
    for i, user in enumerate(users[:2]):
        inst = _boot(dolphin, backend, f"mods-lone-join{i + 1}", user,
                     {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
        _wait(lambda: "machine: running" in _log(inst), 180, f"joiner {i + 1}'s session running", interval=1)
        joiners.append(inst)
    one, two = joiners
    _wait(lambda: host.client.call("machine_status").get("players") == 7, 30, "three players")
    word = host.client.call("read_mem", addr=0x80002F10, len=4)["hex"]
    assert word != "0badf00d"
    host.client.call("write_mem", addr=0x80002F10, hex="0badf00d", dirty=False)
    three = _boot(dolphin, backend, "mods-lone-join3", users[2],
                  {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    _wait(lambda: "machine: running" in _log(three), 180, "the third joiner's session running", interval=1)
    host_log, one_log, three_log = _log(host), _log(one), _log(three)
    assert "player 4 joins: this machine's game differs from the others'" in host_log, host_log[-3000:]
    assert "cannot join" not in host_log, host_log[-3000:]
    # Where: the word is in the state's memory, nothing else.
    assert re.search(r"player 2's image differs from this one's: state 0x[0-9a-f]+-0x[0-9a-f]+\n", host_log), \
        host_log[-3000:]
    assert re.search(r"epoch \d+: player 1's game differs from the others'; player 2 decides it", one_log), \
        one_log[-3000:]
    assert re.search(r"player 4 joins: the game of .+ differs from this one, each its own", one_log), one_log[-3000:]
    assert "machine image coming from player 2" in three_log, three_log[-3000:]
    assert "player 1's game is its own" in three_log, three_log[-3000:]
    # The third joiner has the game the two joiners have; the host keeps its own.
    assert three.client.call("read_mem", addr=0x80002F10, len=4)["hex"] == word
    assert host.client.call("read_mem", addr=0x80002F10, len=4)["hex"] == "0badf00d"
    for inst in (host, one, two, three):
        _wait(lambda: inst.client.call("machine_status").get("phase") == "running", 30, "the game going on")
        assert inst.client.call("machine_status").get("players") == 15


def _watch(inst: DolphinInstance, seen: dict[str, float], t0: float) -> None:
    """What `inst` shows now, on screen and in its chat window, kept with when it first showed."""
    try:
        osd = inst.client.call("osd_messages", timeout=5).get("messages", [])
        lines = inst.client.call("chat_status", timeout=5).get("lines", [])
    except Exception:  # noqa: BLE001  (a Dolphin that closed)
        return
    for text in osd:
        seen.setdefault(f"osd: {text}", time.monotonic() - t0)
    for ln in lines:
        seen.setdefault(f"chat: {ln.get('text', '')}", time.monotonic() - t0)


@pytest.mark.parametrize("how", ["quits", "crashes"])
def test_a_join_goes_on_when_the_player_sending_the_game_leaves(backend: OnlineBackend,
                                                               dolphin: Callable[..., DolphinInstance],
                                                               how: str) -> None:
    """Sarah's board, 2026-11-14: NEST#120 left their REX room 11 s into sending SARA#694 the game
    (37.5 MB); SARA#694's download stood at 20% and KENO#349's game stood still, waiting for
    NEST#120 to say who plays, until both gave up (they would have waited 300 s and 120 s). Here a
    host and a player play, the host sends a second joiner the game slowly
    (PPR_MACHINE_IMAGE_KBPS), and leaves partway: by quitting, or by its process dying (its links
    then time out). The player decides the join in its place, sends the image again, and both
    play on. While the game stands still the players see "Sending <joiner> the game state... N%"
    at the top left (a toast, not a chat line), and the chat
    window has no such lines."""
    tag = "Q" if how == "quits" else "K"
    host_user = backend.create_user("hostt" + tag.lower(), "HT" + tag)
    one_user = backend.create_user("onet" + tag.lower(), "OT" + tag)
    two_user = backend.create_user("twot" + tag.lower(), "WT" + tag)
    hname, two = host_user.display_name, two_user.display_name
    host, code = _host(dolphin, backend, f"mods-takeover-host-{how}", host_user,
                       env={"PPR_MACHINE_IMAGE_KBPS": "1500"})
    one = _boot(dolphin, backend, f"mods-takeover-one-{how}", one_user,
                {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    _wait(lambda: "machine: running" in _log(one), 180, "the first joiner's session running", interval=1)
    joiner = _boot(dolphin, backend, f"mods-takeover-two-{how}", two_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    t0 = time.monotonic()
    seen: dict[str, float] = {}
    sending = re.compile(r"notice: Getting the game: [2-9]0%")

    def under_way() -> bool:
        for inst in (host, one):
            _watch(inst, seen, t0)
        return bool(sending.search(_log(joiner)))
    _wait(under_way, 120, "the image on its way to the second joiner", interval=0.3)
    before = dict(seen)
    assert "machine image for player 3" in _log(host)
    assert "machine image for player 3" not in _log(one)
    if how == "quits":
        host.stop()
    else:
        host.kill()
    left = time.monotonic() - t0

    def joined() -> bool:
        _watch(one, seen, t0)
        log = _log(joiner)
        return "machine: running" in log[log.find("machine image from player 1"):]
    _wait(joined, 150, "the second joiner in the game", interval=0.3)
    took = time.monotonic() - t0 - left
    print(f"{how}: in the game {took:.1f} s after the host left; {[k for k in seen if 'game state' in k]}")
    one_log, two_log = _log(one), _log(joiner)
    assert re.search(r"epoch \d+: player 1 left before it said who plays; player 2 decides it now", one_log), \
        one_log[-4000:]
    assert "machine image for player 3" in one_log, one_log[-4000:]
    assert re.search(r"machine image from player 1 (stopped|dropped) at [\d.]+ of [\d.]+ MB", two_log), two_log[-4000:]
    assert "machine image from player 2 (" in two_log, two_log[-4000:]
    # Both play on, the second joiner in the game.
    for inst in (one, joiner):
        _wait(lambda: inst.client.call("machine_status").get("phase") == "running", 30, "the game going on")
        assert inst.client.call("machine_status").get("players") == 0b110
    assert not joiner.client.call("mods_status").get("error")
    # The top left said why the game stood still, with the joiner's progress: the host's sending,
    # then the player's own.
    assert f"osd: {hname} is sending {two} the game state..." in before, before
    assert any(re.fullmatch(rf"osd: {hname} is sending {two} the game state\.\.\. [1-9]0%", k) for k in before), before
    assert any(re.fullmatch(rf"osd: Sending {two} the game state\.\.\.( [1-9]0%| 100%)?", k) for k in seen), seen
    assert not any(k.startswith("chat:") and ("getting the game" in k or "Sending the game" in k
                                             or "The game waits" in k) for k in seen), seen
    assert f"chat: {two} is in the game." in seen, seen
    assert "Not admitted" not in two_log and "did not agree" not in one_log


def _flip_card_byte(user_dir: Path) -> None:
    """The instance's card differs from the room's in one byte, in the middle of its used part (a
    chunk the session's list holds)."""
    card = user_dir / "Wii" / "sd.raw"
    with card.open("r+b") as f:
        f.seek(200 << 20)
        b = f.read(1)
        f.seek(200 << 20)
        f.write(bytes([b[0] ^ 0x5A]))


@pytest.mark.parametrize("listing", ["room", "other"])
def test_a_joiner_takes_the_room_cards_list_from_the_launcher(backend: OnlineBackend,
                                                             dolphin: Callable[..., DolphinInstance],
                                                             tmp_path: Path, listing: str) -> None:
    """Sarah's board, 2026-11-14: joining a REX room, SARA#694's game waited 70 s for the players to
    send the 2.3 MB list of the room's SD card (34 KB/s, the pace of an upload beside two players'
    game), right after the launcher had fetched the same list from the accounts server for its
    question. The launcher now hands Dolphin that listing (`sd_listing`). Here a joiner whose card
    differs in one byte gets the room card's listing (DolphinTool sdhash --listing of the host's
    card), downloads only the difference and asks the players for no list. A listing of another
    card (the joiner's own) is not taken: the players' list comes as before."""
    tool = paths.binaries_dir() / ("DolphinTool.exe" if os.name == "nt" else "dolphin-tool")
    if not tool.exists():
        pytest.skip(f"no {tool}")
    card = paths.template_user_dir() / "Wii" / "sd.raw"
    if listing == "other":
        (tmp_path / "other" / "Wii").mkdir(parents=True)
        shutil.copyfile(card, tmp_path / "other" / "Wii" / "sd.raw")
        _flip_card_byte(tmp_path / "other")
        card = tmp_path / "other" / "Wii" / "sd.raw"
    listing_file = tmp_path / "room-sd-listing.bin"
    cache = tmp_path / "tool-user"
    cache.mkdir()
    out = subprocess.run([str(tool), "sdhash", "-i", str(card), "-u", str(cache), "-l", str(listing_file)],
                         capture_output=True, text=True, timeout=600)
    assert out.returncode == 0, out.stderr
    tag = "R" if listing == "room" else "O"
    host_user = backend.create_user("hostl" + tag.lower(), "HL" + tag)
    join_user = backend.create_user("joinl" + tag.lower(), "JL" + tag)
    host, code = _host(dolphin, backend, f"mods-listing-host-{listing}", host_user)
    joiner = _boot(dolphin, backend, f"mods-listing-join-{listing}", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes",
                    "sd_listing": str(listing_file)}, prepare=_flip_card_byte)
    _wait(lambda: "machine: running" in _log(joiner), 240, "the joiner's session running", interval=1)
    log, host_log = _log(joiner), _log(host)
    assert re.search(r"SD card: got [\d.]+ MB of the host's card", log), log[-4000:]
    if listing == "room":
        assert re.search(r"SD card: the room card's list from the launcher \([\d.]+ MB, \d+ files\): no list "
                         r"asked of the players", log), log[-4000:]
        assert "Getting the host's SD card list" not in log and "got the host's list" not in log, log[-4000:]
        assert "the card's list" not in host_log, host_log[-3000:]
    else:
        assert "SD card: the launcher's list is of another card: asking the players" in log, log[-4000:]
        assert "SD card: got the host's list" in log, log[-4000:]


def test_room_sessions_map_their_port_with_upnp(dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #183: TEST#709 and AIR#23 played five Unranked games, then never connected in
    AIR's Other Games room (no packet either way), nor did OHM#217, who plays AIR in P+ rooms.
    Unranked asks the router over UPnP to forward its port before it talks to mm
    (test_online.py::test_direct_match_maps_the_port_with_upnp), so a router that gives every
    destination its own port uses that one toward the peers too; a room's session made no
    mapping. Now each session maps its socket's port before its probe to mm, mm sees that port,
    the join still works, and leaving removes the mapping. mm on the LAN address: with mm on
    127.0.0.1 (the other tests here) no mapping is made. The fake IGD takes leases, so each port
    is mapped once with the 2 h lease."""
    lan = _lan_address()
    if lan.startswith("127."):
        pytest.skip("no LAN address")
    try:
        igd = FakeIGD(lan).start()
    except OSError as e:
        pytest.skip(f"cannot listen for SSDP on {lan}: {e}")
    be = _make_backend(mm_host=lan)
    try:
        host_user = be.create_user("hostu", "HSTU")
        join_user = be.create_user("joinu", "JNYU")
        host, code = _host(dolphin, be, "mods-upnp-host", host_user)
        joiner = _boot(dolphin, be, "mods-upnp-join", join_user,
                       {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
        _wait(lambda: "machine: running" in _log(joiner), 90, "the joiner's session running", interval=1)
        ports: dict[DolphinInstance, str] = {}
        for inst in (host, joiner):
            log = _log(inst)
            seen = re.search(rf"room: the server sees this player at {re.escape(lan)}:(\d+) "
                             rf"\(UDP port (\d+), UPnP-mapped\)", log)
            assert seen and seen.group(1) == seen.group(2), log[-4000:]
            port = seen.group(2)
            ports[inst] = port
            mapped = log.find(f"UPnP: mapped UDP port {port} to {lan}")
            probe = log.find("machine: endpoint probe answered")
            assert 0 <= mapped < probe, (mapped, probe)
        # Other programs on this machine may find the fake router too: only these UDP ports count.
        adds = [c for c in igd.mapping_calls() if c.action == "AddPortMapping" and
                c.args.get("NewProtocol") == "UDP" and c.args.get("NewExternalPort") in ports.values()]
        assert sorted((c.args.get("NewExternalPort"), c.args.get("NewInternalPort"),
                       c.args.get("NewInternalClient"), c.args.get("NewLeaseDuration"), c.error)
                      for c in adds) == sorted((p, p, lan, "7200", 0) for p in ports.values()), adds
        for inst in (joiner, host):
            inst.stop()
            assert f"UPnP: removed the mapping of UDP port {ports[inst]}" in _log(inst)
        deletes = [c for c in igd.mapping_calls() if c.action == "DeletePortMapping" and
                   c.args.get("NewExternalPort") in ports.values()]
        assert sorted(c.args.get("NewExternalPort") for c in deletes) == sorted(ports.values()), deletes
    finally:
        be.stop()
        igd.stop()


class _ForgetfulNat:
    """A UDP NAT between one player's Dolphin and mm (127.0.0.1): each of the player's sockets gets
    a "public" socket of its own toward mm, forgotten once nothing went out on it for `idle`
    seconds, as a router or carrier-grade NAT forgets a mapping; the socket's next datagram gets a
    new one, with a new port. Only what the player sends keeps a mapping (mm's answers do not).
    While `deaf`, mm's answers to every socket but the first one (the room's connection to mm) are
    dropped: a router whose way back from mm is closed to the session's socket (bug report #296)."""

    def __init__(self, mm_port: int, idle: float) -> None:
        self.mm = ("127.0.0.1", mm_port)
        self.idle = idle
        self.inner = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.inner.bind(("127.0.0.1", 0))
        self.port = self.inner.getsockname()[1]
        self.sel = selectors.DefaultSelector()
        self.sel.register(self.inner, selectors.EVENT_READ, None)
        self.maps: dict[tuple[str, int], list[Any]] = {}  # player's address -> [socket, last sent]
        self.lock = threading.Lock()
        self.run = True
        self.deaf = False
        self.first: tuple[str, int] | None = None
        self.dropped = 0
        self.thread = threading.Thread(target=self._loop, daemon=True)

    def start(self) -> "_ForgetfulNat":
        self.thread.start()
        return self

    def stop(self) -> None:
        self.run = False
        self.thread.join(5)
        for sock, _ in self.maps.values():
            sock.close()
        self.inner.close()

    def live_ports(self) -> set[int]:
        with self.lock:
            return {m[0].getsockname()[1] for m in self.maps.values()}

    def _loop(self) -> None:
        while self.run:
            for key, _ in self.sel.select(0.1):
                try:
                    data, src = key.fileobj.recvfrom(65536)  # type: ignore[union-attr]
                except OSError:
                    continue
                with self.lock:
                    if key.data is None:
                        m = self.maps.get(src)
                        if m is None:
                            sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
                            sock.bind(("127.0.0.1", 0))
                            self.sel.register(sock, selectors.EVENT_READ, src)
                            m = self.maps[src] = [sock, 0.0]
                            self.first = self.first or src
                        m[1] = time.monotonic()
                        m[0].sendto(data, self.mm)
                    elif key.data in self.maps and src == self.mm:
                        if self.deaf and key.data != self.first:
                            self.dropped += 1
                            continue
                        self.inner.sendto(data, key.data)
            with self.lock:
                now = time.monotonic()
                for src, (sock, last) in list(self.maps.items()):
                    if now - last > self.idle:
                        self.sel.unregister(sock)
                        sock.close()
                        del self.maps[src]


@pytest.mark.parametrize("idle", [25, 8])
def test_the_room_keeps_the_hosts_endpoint_open(backend: OnlineBackend,
                                                dolphin: Callable[..., DolphinInstance], idle: int) -> None:
    """Bug report #255: a Mario Party 6 room's host behind a carrier-grade NAT; every friend who
    joined from 2 min after the room opened got no link ("0 hellos"). The session probed mm once,
    when the room opened, and a host alone sends nothing else from its socket, so the NAT forgot
    the mapping mm passes to joiners. Now the probe goes every 15 s: with a NAT that forgets after
    25 s, the endpoint mm has stays one the NAT still maps, after a minute alone; with one that
    forgets after 8 s, each probe comes from a new port, and mm passes it on."""
    nat = _ForgetfulNat(backend.mm_port, idle).start()
    try:
        user = backend.create_user(f"hostn{idle}", "HSNA" if idle == 25 else "HSNB")
        host = _boot(dolphin, backend, f"mods-nat-host-{idle}", user,
                     {"host": True, "build": BUILD, "public": False, "controller": "gc"}, mm_port=nat.port)

        def endpoint() -> str:
            room = host.client.call("mods_status").get("room") or {}
            return next((s["endpoint"] for s in room.get("slots", []) if s.get("endpoint")), "")

        first = _wait(endpoint, 60, "the host's endpoint")
        seen = [first]
        t0 = time.monotonic()
        while time.monotonic() - t0 < 65:
            ep = endpoint()
            if ep and ep != seen[-1]:
                seen.append(ep)
            time.sleep(0.5)
        last = endpoint()
        print(idle, seen, nat.live_ports())
        if idle == 25:
            assert seen == [first], seen
            assert int(last.rsplit(":", 1)[1]) in nat.live_ports(), (last, nat.live_ports())
        else:
            assert len(seen) >= 3, seen
            assert len(re.findall(r"room: the server sees this player at", _log(host))) >= 3
        assert _log(host).count("machine: endpoint probe answered") == 1
    finally:
        nat.stop()


def test_a_room_whose_probe_went_unanswered_takes_joiners_once_it_is(backend: OnlineBackend,
                                                                     dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #296: SAUZ#378's REX room got no answer from mm to its endpoint probe for its
    first 2 min (their router had just given the session's socket the public port the session
    closed 7 s before had used toward mm), so mm had no endpoint of the host to pass on and ONYX#210's
    two joins in that time got "no link ... 0 hellos". The probe gave up after 15 attempts; only
    a change in the room started it again. Now it goes on every 15 s: here mm's answers to the
    host's session socket are lost until after that give-up, then get through, and with nobody
    joining in between, mm gets the host's endpoint and the next joiner joins."""
    nat = _ForgetfulNat(backend.mm_port, 3600).start()
    nat.deaf = True
    try:
        host_user = backend.create_user("hostd", "HSDF")
        join_user = backend.create_user("joind", "JNDF")
        host = _boot(dolphin, backend, "mods-deaf-host", host_user,
                     {"host": True, "build": BUILD, "public": False, "controller": "gc"}, mm_port=nat.port)
        code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the room's code")

        def endpoint() -> str:
            room = host.client.call("mods_status").get("room") or {}
            return next((s["endpoint"] for s in room.get("slots", []) if s.get("endpoint")), "")

        _wait(lambda: "machine: endpoint probe: the server did not answer" in _log(host), 240,
              "the probe's give-up", interval=2)
        assert not endpoint() and nat.dropped > 0, nat.dropped
        nat.deaf = False
        _wait(endpoint, 40, "the host's endpoint", interval=1)
        m = re.search(r"machine: endpoint probe answered \(attempt (\d+)\)", _log(host))
        assert m and int(m.group(1)) > 15, _log(host)[-3000:]
        joiner = _boot(dolphin, backend, "mods-deaf-join", join_user,
                       {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
        _wait(lambda: "machine: running" in _log(joiner), 90, "the joiner's session running", interval=1)
        st = joiner.client.call("mods_status")
        assert not st.get("error"), st
    finally:
        nat.stop()


# A GameCube game for the codes (a mod's launcher, P+'s here, has its own Gecko code handler where
# Dolphin's goes). E: is a USB disk that stalls sessions: a copy on D:.
GC_DISC = Path(os.environ.get("PPHARNESS_GC_DISC", r"D:\Roms\GCN\Mario Party 6 (USA).nkit.iso"))
# As the launcher starts a game without an SD card (mods_args.ts).
GC_CONFIG = ["Dolphin.Core.WiiSDCard=False"]


def _room_log(inst: DolphinInstance) -> list[str]:
    return list(inst.client.call("mods_status").get("log") or [])


def test_a_lobby_boots_its_players_together(backend: OnlineBackend,
                                            dolphin: Callable[..., DolphinInstance]) -> None:
    """docs/design/room-lobby.md: a lobby's game waits for its host's Start, nobody's Dolphin
    boots before it; then the host and the member who said it can start boot the game together,
    with no saves, and only inputs go between them: no machine image, no join."""
    host_user = backend.create_user("lobbyh", "LBYH")
    join_user = backend.create_user("lobbyj", "LBYJ")
    host = _boot(dolphin, backend, "mods-lobby-host", host_user,
                 {"host": True, "lobby": True, "build": BUILD, "public": False, "controller": "gc"})
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    st = host.client.call("mods_status")
    assert st["room"]["lobby"] and not st["room"]["started"], st
    assert st["deferred"] and not st["armed"], st
    joiner = _boot(dolphin, backend, "mods-lobby-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes", "starter": True})
    _wait(lambda: ((host.client.call("mods_status").get("room") or {}).get("slots") or [{}, {}])[1].get("starter"), 60,
          "the starter in the lobby")
    time.sleep(3)
    for inst in (host, joiner):
        assert "Booting from" not in _log(inst), _log(inst)[-2000:]
    # Only the host starts it.
    with pytest.raises(Exception, match="only the room's host"):
        joiner.client.call("mods_request", op="start")
    host.client.call("mods_request", op="start")
    for inst in (host, joiner):
        _wait(lambda: "machine: running" in _log(inst), 120, f"{inst.name}'s session running", interval=1)
    time.sleep(10)
    for inst in (host, joiner):
        log = _log(inst)
        assert "the lobby started: booting with 1 other player(s), no save" in _room_log(inst), _room_log(inst)
        assert "Wii Save Init: a lobby's start, no save of" in log, log[-3000:]
        assert "asked to join" not in log and "player 2 asks to join" not in log, log[-3000:]
        status = inst.client.call("machine_status")
        assert status.get("desyncs") == 0, status
        assert status.get("players") == 3, status
    assert host.client.call("mods_status")["room"]["start"] == [1, 2]
    # Both boot on the start's clock: the host's, this PC's.
    clocks = {int(inst.client.call("machine_status")["rtc"]) for inst in (host, joiner)}
    assert len(clocks) == 1 and abs(clocks.pop() - _local_clock()) < 600, clocks


def _lobby_start(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], tag: str,
                 host_kw: dict[str, Any], join_kw: dict[str, Any]) -> tuple[DolphinInstance, DolphinInstance]:
    """A lobby of two starters (users <tag>h and <tag>j; a 3-letter tag), started by its host."""
    host_user = backend.create_user(f"{tag}h", f"{tag.upper()}H")
    join_user = backend.create_user(f"{tag}j", f"{tag.upper()}J")
    host = _boot(dolphin, backend, f"mods-{tag}-host", host_user,
                 {"host": True, "lobby": True, "build": BUILD, "public": False, "controller": "gc"},
                 **{k: v(join_user) if callable(v) else v for k, v in host_kw.items()})
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    joiner = _boot(dolphin, backend, f"mods-{tag}-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes", "starter": True},
                   **{k: v(host_user) if callable(v) else v for k, v in join_kw.items()})
    _wait(lambda: ((host.client.call("mods_status").get("room") or {}).get("slots") or [{}, {}])[1].get("starter"), 60,
          "the starter in the lobby")
    host.client.call("mods_request", op="start")
    return host, joiner


def test_lobby_starters_say_who_they_cannot_reach(backend: OnlineBackend,
                                                  dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #525 (and #527): a lobby's starters each wait at the game's first frame (Brawl's
    scBoot) for a link to the others; one whose link never came (or dropped during the boot) stood
    still on the boot's last frame, black, saying nothing until "Session ended: Could not connect
    to the players" 60 s later. Here the two drop each other's packets (PPR_TEST_P2P_BLOCK). Each
    names the other on screen from a second into the wait, with the seconds left, as a joiner does
    (test_joiner_says_who_it_cannot_reach). Then, as before, the first to reach its limit ends its
    session and leaves the room, and the other starts without it."""
    host, joiner = _lobby_start(backend, dolphin, "nlk", {"block": lambda u: u.connect_code},
                                {"block": lambda u: u.connect_code})
    seen: dict[str, dict[str, float]] = {"host": {}, "join": {}}
    for inst in (host, joiner):
        _wait(lambda: "first boundary" in _log(inst), 120, f"{inst.name} at its first frame", interval=1)
    t0 = time.monotonic()
    while time.monotonic() - t0 < 90 and not (
            any(k.startswith("osd: Session ended") for s in seen.values() for k in s)
            and any("machine: running" in _log(inst) for inst in (host, joiner))):
        _watch(host, seen["host"], t0)
        _watch(joiner, seen["join"], t0)
        time.sleep(0.5)
    print({who: {k: round(v, 1) for k, v in s.items()} for who, s in seen.items()})
    for who, other in (("host", "nlkj"), ("join", "nlkh")):
        s = seen[who]
        countdown = {k: v for k, v in s.items() if k.startswith(f"osd: Can't connect to {other} yet: ")}
        assert len(countdown) >= 30, s
        assert min(countdown.values()) <= 5, s
        assert any(f"yet: {n} s left." in k for k in countdown for n in range(50, 59)), s
        assert any(f"yet: {n} s left." in k for k in countdown for n in range(1, 10)), s
        assert not any(k.startswith("osd: Waiting for") for k in s), s
    assert any("osd: Session ended: Could not connect to the players" in s for s in seen.values()), seen
    assert any("left before its game connected; starting without it" in _log(inst) for inst in (host, joiner))


def test_lobby_starters_start_on_a_path_that_loses_large_datagrams(backend: OnlineBackend,
                                                                  dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #904: on a path that carries small datagrams but loses large ones, the lobby's
    starters linked, GekkoNet's handshake ran, and both then stood still at the first frame, each
    "Waiting for" the other: the first frame's checksums (boot_sums, ~3 KB) went in full-size
    datagrams that never came, and the start barrier's "started" and "go" waited behind them on the
    reliable control channel. Here each drops every datagram over 1150 bytes (PPR_TEST_MAX_DATAGRAM,
    the size #574's path lost). The links' datagrams are small (MachineSession.cpp LINK_MTU), so
    the checksums come, both start, and they play. PPR_MACHINE_LINK_MTU=1392 (ENet's default, as
    before) on both fails as the report did."""
    env = {"env": {"PPR_TEST_MAX_DATAGRAM": "1150", **({"PPR_MACHINE_LINK_MTU": os.environ["PPR_MACHINE_LINK_MTU"]}
                                                      if os.environ.get("PPR_MACHINE_LINK_MTU") else {})}}
    host, joiner = _lobby_start(backend, dolphin, "big", env, env)
    for inst in (host, joiner):
        _wait(lambda: "machine: running" in _log(inst), 90, f"{inst.name}'s session running", interval=1)
    time.sleep(10)
    for inst, other in ((host, 2), (joiner, 1)):
        log = _log(inst)
        assert f"player {other}'s first frame is the same as this one's" in log, log[-3000:]
        assert "Could not connect to the players" not in log, log[-3000:]
        status = inst.client.call("machine_status")
        assert status.get("desyncs") == 0, status
        assert status.get("players") == 3, status


def test_a_lobby_starter_says_who_still_loads(backend: OnlineBackend,
                                              dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #525: a lobby's starters linked, and one waited at its first frame for the
    other's game, still loading, to come to the handshake (32 s, until the player closed it). Here
    the starter's emulation is paused once the two have linked, until the host has waited 10 s at
    its first frame. The host names it on screen while it waits ("Waiting for <name> (N)", N
    counting down to the limit), and the session then starts."""
    host, joiner = _lobby_start(backend, dolphin, "slw", {}, {})
    _wait(lambda: "peer 0 connected" in _log(joiner), 60, "the starter linked", interval=0.2)

    def paused() -> bool:
        try:
            joiner.client.call("pause")
            return True
        except Exception:  # noqa: BLE001  (its emulation has not started yet)
            return False
    _wait(paused, 60, "the starter's emulation paused", interval=0.2)
    _wait(lambda: "first boundary" in _log(host), 120, "the host at its first frame", interval=0.5)
    seen: dict[str, float] = {}
    t0 = time.monotonic()
    while time.monotonic() - t0 < 10:
        _watch(host, seen, t0)
        time.sleep(0.5)
    assert "first boundary" not in _log(joiner)
    joiner.client.call("resume")
    while time.monotonic() - t0 < 90 and "machine: running" not in _log(host):
        _watch(host, seen, t0)
        time.sleep(0.5)
    print({k: round(v, 1) for k, v in seen.items()})
    waiting = {k: v for k, v in seen.items() if k.startswith("osd: Waiting for slwj (")}
    assert len(waiting) >= 5, seen
    assert any(f"slwj ({n})" in k for k in waiting for n in range(50, 59)), seen
    assert not any(k.startswith("osd: Can't connect") for k in seen), seen
    _wait(lambda: "machine: running" in _log(joiner), 60, "the starter's session running", interval=1)


def _sram(flash_id_a: bytes) -> bytes:
    """A GC/SRAM.raw (Core/HW/Sram.h, 0x44 bytes): Dolphin's own template with this slot A memory
    card flash ID and its checksum, as SetCardFlashID leaves them after a boot with a card in slot
    A (Dolphin's default GCI folder: the ID comes from the card header's format time)."""
    settings = bytes.fromhex("002cffd0" "00000000" "00000000" "00000000" "00" "00" "00" "2c")
    assert len(flash_id_a) == 12
    flash_id_b = b"DOLPHINSLOTB"
    checksums = bytes([(sum(flash_id_a) & 0xFF) ^ 0xFF, (sum(flash_id_b) & 0xFF) ^ 0xFF])
    ex = flash_id_a + flash_id_b + bytes(4) + bytes(8) + bytes(2) + checksums + bytes(4)
    sram = bytes(4) + settings + ex
    assert len(sram) == 0x44
    return sram


def test_starters_with_other_srams_boot_the_same(backend: OnlineBackend,
                                                 dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #524 (a Brawl lobby whose two starters desynced from their first frame, in every
    room they started together, and played in sync once a third player loaded one's machine): a
    session took each PC's own GC/SRAM.raw, which Dolphin writes back after every game (a boot with
    a card in slot A rewrites the card's flash ID there) and the game's OS copies into RAM at boot.
    Here the host's is Dolphin's template and the starter's has another flash ID, as on two players'
    PCs. Starters whose files differ now boot the same: 0 desyncs."""
    def sram(data: bytes) -> Callable[[Path], None]:
        def write(user_dir: Path) -> None:
            (user_dir / "GC").mkdir(parents=True, exist_ok=True)
            (user_dir / "GC" / "SRAM.raw").write_bytes(data)
        return write

    host_user = backend.create_user("sramh", "SRMH")
    join_user = backend.create_user("sramj", "SRMJ")
    host = _boot(dolphin, backend, "mods-sram-host", host_user,
                 {"host": True, "lobby": True, "build": BUILD, "public": False, "controller": "gc"},
                 prepare=sram(_sram(b"DOLPHINSLOTA")))
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    joiner = _boot(dolphin, backend, "mods-sram-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes", "starter": True},
                   prepare=sram(_sram(bytes.fromhex("c3 5e 07 9a 41 e8 2d 70 b6 19 f4 8b"))))
    _wait(lambda: ((host.client.call("mods_status").get("room") or {}).get("slots") or [{}, {}])[1].get("starter"), 60,
          "the starter in the lobby")
    host.client.call("mods_request", op="start")
    for inst in (host, joiner):
        _wait(lambda: "machine: running" in _log(inst), 120, f"{inst.name}'s session running", interval=1)
    time.sleep(10)
    for inst in (host, joiner):
        assert "notice: Desync" not in _log(inst), _log(inst)[-3000:]
        status = inst.client.call("machine_status")
        assert status.get("desyncs") == 0, status
        assert status.get("players") == 3, status


def test_starters_in_other_languages_boot_the_same(backend: OnlineBackend,
                                                   dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #529 (a player whose Brawl lobbies desynced from the first frame with every
    opponent, each opponent's first frame the same as the others'): a session took the Wii's
    language and country from Dolphin's defaults, which come from the PC's locale, so a Spanish
    system booted Brawl in Spanish (its HOME Menu from home_spa.pac) where an English one booted it
    in English. Here the starter's system is Spanish (Argentina): both starters now boot the same
    first frame and play with 0 desyncs."""
    host_user = backend.create_user("langh", "LNGH")
    join_user = backend.create_user("langj", "LNGJ")
    host = _boot(dolphin, backend, "mods-lang-host", host_user,
                 {"host": True, "lobby": True, "build": BUILD, "public": False, "controller": "gc"})
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    joiner = _boot(dolphin, backend, "mods-lang-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes", "starter": True},
                   env={"PPR_TEST_LOCALES": "es-AR,es"})
    _wait(lambda: ((host.client.call("mods_status").get("room") or {}).get("slots") or [{}, {}])[1].get("starter"), 60,
          "the starter in the lobby")
    host.client.call("mods_request", op="start")
    for inst in (host, joiner):
        _wait(lambda: "machine: running" in _log(inst), 120, f"{inst.name}'s session running", interval=1)
    time.sleep(10)
    for inst, other in ((host, 2), (joiner, 1)):
        log = _log(inst)
        assert f"player {other}'s first frame is the same as this one's" in log, log[-3000:]
        assert "notice: Desync" not in log, log[-3000:]
        status = inst.client.call("machine_status")
        assert status.get("desyncs") == 0, status


def test_desync_diagnostics_name_the_memory(backend: OnlineBackend,
                                           dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #518 (a Cobalt room whose two starters differed for good in memory the game never
    wrote again; the log said only that the checksums differed): the starters say their first
    frames are the same and which Dolphin each runs; then a write into the starter's memory from
    outside (no dirty mark, as a tool's) differs only in its checksum slice, and both logs name
    the granule with both machines' bytes, in a few lines."""
    host_user = backend.create_user("diagh", "DGH")
    join_user = backend.create_user("diagj", "DGJ")
    host = _boot(dolphin, backend, "mods-diag-host", host_user,
                 {"host": True, "lobby": True, "build": BUILD, "public": False, "controller": "gc"})
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    joiner = _boot(dolphin, backend, "mods-diag-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes", "starter": True})
    _wait(lambda: ((host.client.call("mods_status").get("room") or {}).get("slots") or [{}, {}])[1].get("starter"), 60,
          "the starter in the lobby")
    host.client.call("mods_request", op="start")
    for inst in (host, joiner):
        _wait(lambda: "machine: running" in _log(inst), 120, f"{inst.name}'s session running", interval=1)
    for inst, other in ((host, 2), (joiner, 1)):
        log = _log(inst)
        assert re.search(r"first boundary \(\w+\): this machine's first frame [0-9a-f]{8}", log), log[-3000:]
        assert f"player {other}'s first frame is the same as this one's" in log, log[-3000:]
        assert f"player {other} runs the same Dolphin" in log, log[-3000:]
    # The end of MEM2's Network heap, which nothing uses while nobody pauses.
    addr = 0x90FD0040
    poke = bytes.fromhex("deadbeef") * 4
    joiner.client.write_mem(addr, poke)
    for inst in (host, joiner):
        _wait(lambda: f"{addr:08X} player" in _log(inst), 90, f"{inst.name}'s bytes of the other", interval=1)
    host_log, join_log = _log(host), _log(joiner)
    for log, other in ((host_log, 2), (join_log, 1)):
        assert re.search(r"desync at frame \d+ \(local [0-9a-f]{8}, remote [0-9a-f]{8}; slice 9[0-9A-F]{7}-", log), \
            log[-3000:]
        assert re.search(rf"memory differs from player {other}'s in 1 of 64 blocks: 9[0-9A-F]{{7}}-", log), log[-3000:]
        assert f"{addr:08X} player {other}: " in log, log[-3000:]
        assert f"{addr:08X} here:" in log, log[-3000:]
        # A few lines, not one a frame.
        assert sum("desync diagnostics" in line for line in log.splitlines()) < 12, log[-3000:]
    assert f"{addr:08X} player 2: deadbeef deadbeef deadbeef deadbeef" in host_log, host_log[-3000:]
    assert f"{addr:08X} here:     deadbeef deadbeef deadbeef deadbeef" in join_log, join_log[-3000:]
    # Left alone, it is the same difference every slice round, said once.
    for inst in (host, joiner):
        _wait(lambda: "desync diagnostics: the same difference" in _log(inst), 60, f"{inst.name}'s static note",
              interval=1)
        assert _log(inst).count("desync diagnostics: the same difference") == 1


def test_a_lobby_starts_from_the_hosts_save(backend: OnlineBackend,
                                            dolphin: Callable[..., DolphinInstance]) -> None:
    """docs/design/room-lobby.md decision 5, bug report #461 ("Still forced to toggle items off
    every time I boot up a room"): a lobby starts from the host's save on every starter, not from
    none (Brawl's own rules, items on). The launchers give every machine the same folder (the
    host's save from the server, P+'s empty collect.vff); here the template's own Brawl save. 0
    desyncs; at the end the host's save goes back to its store with its own collect.vff kept, and
    the starter's store is left alone."""
    save = paths.template_user_dir() / "Wii" / "title" / "00010000" / "52534245" / "data"
    if not (save / "autosv0.bin").is_file():
        pytest.skip(f"no Brawl save in the template at {save}")
    build = {**BUILD, "save": "5a" * 32}
    store = Path("Saves") / BUILD["hash"][:16] / "title" / "00010000" / "52534245" / "data"

    def own_stages(user_dir: Path) -> None:
        (user_dir / store).mkdir(parents=True, exist_ok=True)
        (user_dir / store / "collect.vff").write_bytes(b"the host's own stages")

    host_user = backend.create_user("lobbysh", "LBSH")
    join_user = backend.create_user("lobbysj", "LBSJ")
    host = _boot(dolphin, backend, "mods-lobbysave-host", host_user,
                 {"host": True, "lobby": True, "build": build, "public": False, "controller": "gc",
                  "start_save": str(save)}, prepare=own_stages)
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    joiner = _boot(dolphin, backend, "mods-lobbysave-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes", "starter": True,
                    "start_save": str(save)})
    _wait(lambda: ((host.client.call("mods_status").get("room") or {}).get("slots") or [{}, {}])[1].get("starter"), 60,
          "the starter in the lobby")
    host.client.call("mods_request", op="start")
    for inst in (host, joiner):
        _wait(lambda: "machine: running" in _log(inst), 120, f"{inst.name}'s session running", interval=1)
    time.sleep(10)
    files = len([p for p in save.iterdir() if p.is_file()])
    for inst in (host, joiner):
        log = _log(inst)
        assert "the lobby started: booting with 1 other player(s), from the host's save" in _room_log(inst),             _room_log(inst)
        assert f"Wii Save Init: a lobby's start, 0001000052534245 from the game's save {save} ({files} files)"             in log, log[-3000:]
        assert "no save of 0001000052534245" not in log, log[-3000:]
        status = inst.client.call("machine_status")
        assert status.get("desyncs") == 0, status
        assert status.get("players") == 3, status
    for inst in (joiner, host):
        inst.stop(timeout=60)
    assert "its collect.vff as it was" in _log(host), _log(host)[-3000:]
    kept = host.user_dir / store
    assert (kept / "autosv0.bin").read_bytes() == (save / "autosv0.bin").read_bytes()
    assert (kept / "collect.vff").read_bytes() == b"the host's own stages"
    assert not (joiner.user_dir / store / "autosv0.bin").exists()


def test_a_lobby_member_who_cannot_start_joins_after_the_start(backend: OnlineBackend,
                                                               dolphin: Callable[..., DolphinInstance]) -> None:
    """docs/design/room-lobby.md: a member whose join did not say it can start (another card, codes
    it does not have) waits in the lobby with the others, and joins the running game after the
    start, from the players' machine, as any joiner of a running game."""
    host_user = backend.create_user("lobbyh2", "LBYK")
    join_user = backend.create_user("lobbyj2", "LBYL")
    host = _boot(dolphin, backend, "mods-lobby2-host", host_user,
                 {"host": True, "lobby": True, "build": BUILD, "public": False, "controller": "gc"})
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    joiner = _boot(dolphin, backend, "mods-lobby2-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"})
    _wait(lambda: ((host.client.call("mods_status").get("room") or {}).get("slots") or [{}, {}])[1].get("name"), 60,
          "the member in the lobby")
    assert not host.client.call("mods_status")["room"]["slots"][1].get("starter")
    host.client.call("mods_request", op="start")
    _wait(lambda: "machine: running" in _log(joiner), 150, "the joiner's session running", interval=1)
    assert host.client.call("mods_status")["room"]["start"] == [1]
    assert "the room's game runs: joining it" in _room_log(joiner), _room_log(joiner)
    assert "asked to join" in _log(joiner)
    # The host started alone: its own saves (bug report #485), which the joiner plays from its machine.
    assert "the lobby started: booting with 0 other player(s), from its own saves" in _room_log(host),         _room_log(host)
    assert "Wii Save Init: a lobby's start" not in _log(host)
    assert joiner.client.call("machine_status").get("players") == 3


def test_a_host_alone_plays_its_own_saves(backend: OnlineBackend,
                                         dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #485 (TAY#4, launcher 0.2.32: "save files in other games are being ignored"): a
    host who starts its lobby alone, with no save from the launcher to start from (every game but
    Brawl), plays the build's own save, as a room's host did before lobbies, and keeps what its
    game wrote. 0.2.32 started it with no save and threw the game's away."""
    save = paths.template_user_dir() / "Wii" / "title" / "00010000" / "52534245" / "data"
    if not (save / "autosv0.bin").is_file():
        pytest.skip(f"no Brawl save in the template at {save}")
    store = Path("Saves") / BUILD["hash"][:16] / "title" / "00010000" / "52534245" / "data"

    def own_save(user_dir: Path) -> None:
        shutil.copytree(save, user_dir / store, dirs_exist_ok=True)

    host_user = backend.create_user("lobbyah", "LBAH")
    host = _boot(dolphin, backend, "mods-lobbyalone-host", host_user,
                 {"host": True, "lobby": True, "build": BUILD, "public": False, "controller": "gc"},
                 prepare=own_save)
    _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    assert "Booting from" not in _log(host), _log(host)[-2000:]
    host.client.call("mods_request", op="start")
    _wait(lambda: "machine: running" in _log(host), 120, "the host's session running", interval=1)
    time.sleep(5)
    assert "the lobby started: booting with 0 other player(s), from its own saves" in _room_log(host),         _room_log(host)
    log = _log(host)
    assert "Wii Save Init: machine session, 0001000052534245 from the build's save in" in log, log[-3000:]
    assert "Wii Save Init: a lobby's start" not in log, log[-3000:]
    assert host.client.call("mods_status")["room"]["start"] == [1]
    host.stop(timeout=60)
    log = _log(host)
    assert "Wii FS Cleanup: 0001000052534245 kept in the build's save" in log, log[-3000:]
    assert (host.user_dir / store / "autosv0.bin").is_file()


def test_a_lobby_starts_any_wii_games_whole_save(backend: OnlineBackend,
                                                dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #485 (games other than Brawl send the whole save to everyone too): a lobby's start save goes into the game's NAND whole, its sub-folders and
    Dolphin's escaped host names too (`__3a__` is ':'), as the build's store has them. Here a
    host alone with a start save that is not its store's (so it is played as with others)."""
    save = paths.template_user_dir() / "Wii" / "title" / "00010000" / "52534245" / "data"
    if not (save / "autosv0.bin").is_file():
        pytest.skip(f"no Brawl save in the template at {save}")
    start = backend.run_dir / "start-save-any"
    shutil.rmtree(start, ignore_errors=True)
    shutil.copytree(save, start)
    (start / "sub" / "deeper").mkdir(parents=True)
    (start / "sub" / "deeper" / "x.dat").write_bytes(b"nested")
    (start / "UPPER.bin").write_bytes(b"upper case")
    (start / "a__3a__b").write_bytes(b"escaped")
    files = sum(1 for p in start.rglob("*") if p.is_file())
    host_user = backend.create_user("lobbywh", "LBWH")
    host = _boot(dolphin, backend, "mods-lobbywhole-host", host_user,
                 {"host": True, "lobby": True, "build": {**BUILD, "save": "6b" * 32}, "public": False,
                  "controller": "gc", "start_save": str(start)})
    _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    host.client.call("mods_request", op="start")
    _wait(lambda: "machine: running" in _log(host), 120, "the host's session running", interval=1)
    time.sleep(3)
    assert "the lobby started: booting with 0 other player(s), from the host's save" in _room_log(host), \
        _room_log(host)
    log = _log(host)
    assert f"Wii Save Init: a lobby's start, 0001000052534245 from the game's save {start} ({files} files)" \
        in log, log[-3000:]
    assert host.client.call("machine_status").get("desyncs") == 0


# A GameCube game with a memory card save of its own (run/scratch/bug200's Mario Kart: Double Dash!!).
GC_SAVE_DISC = Path(os.environ.get("PPHARNESS_GC_SAVE_DISC", r"D:\WIIDRIVE\games\Mario Kart - Double Dash!! (USA).iso"))
GC_SAVE = Path(os.environ.get("PPHARNESS_GC_SAVE",
                              str(paths.workspace_root() / "run" / "scratch" / "bug200" / "card" /
                                  "01-GM4E-MarioKart Double Dash!!.gci")))


def test_a_lobby_starts_a_gamecube_game_from_the_hosts_card(backend: OnlineBackend,
                                                            dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #485: a GameCube game's lobby starts every starter's card from the host's .gci
    files (the launcher's start save folder), 0 desyncs, and the host's card goes back to its
    build's store at the end under the files' own names."""
    if not GC_SAVE_DISC.is_file() or not GC_SAVE.is_file():
        pytest.skip(f"no GameCube disc and save at {GC_SAVE_DISC}, {GC_SAVE}")
    starts = []
    for who in ("host", "starter"):
        folder = backend.run_dir / f"gc-start-{who}"
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir(parents=True)
        shutil.copy2(GC_SAVE, folder / GC_SAVE.name)
        starts.append(folder)
    build = {**BUILD, "save": "7c" * 32}
    # The memory card's lines (EXPANSIONINTERFACE), off in the harness's Logger.ini.
    config = [*GC_CONFIG, "Logger.Logs.EXI=True"]

    host_user = backend.create_user("lobbygh", "LBGH")
    join_user = backend.create_user("lobbygj", "LBGJ")
    host = _boot(dolphin, backend, "mods-lobbygc-host", host_user,
                 {"host": True, "lobby": True, "build": build, "public": False, "controller": "gc",
                  "start_save": str(starts[0])}, boot=GC_SAVE_DISC, config_args=config)
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    joiner = _boot(dolphin, backend, "mods-lobbygc-join", join_user,
                   {"join": code, "build": build, "controller": "gc", "sd_sync": "yes", "starter": True,
                    "start_save": str(starts[1])}, boot=GC_SAVE_DISC, config_args=config)
    _wait(lambda: ((host.client.call("mods_status").get("room") or {}).get("slots") or [{}, {}])[1].get("starter"), 60,
          "the starter in the lobby")
    host.client.call("mods_request", op="start")
    for inst in (host, joiner):
        _wait(lambda: "machine: running" in _log(inst), 120, f"{inst.name}'s session running", interval=1)
    time.sleep(20)
    store = Path("Saves") / BUILD["hash"][:16] / "GC"
    for inst in (host, joiner):
        log = _log(inst)
        assert ": a lobby's start, 1 save file(s) of the room's" in log, log[-3000:]
        status = inst.client.call("machine_status")
        assert status.get("desyncs") == 0, status
    def card_line(inst: DolphinInstance) -> str:
        return next(line for line in _log(inst).splitlines() if ": a lobby's start, 1 save file(s)" in line)

    assert "kept in" in card_line(host) and "kept in" not in card_line(joiner)
    for inst in (joiner, host):
        inst.stop(timeout=60)
    # Whatever the game wrote went back under the save's own name: never a second copy of it.
    kept = sorted(p.name for p in (host.user_dir / store).glob("*.gci"))
    assert kept in ([], [GC_SAVE.name]), kept
    assert not list((joiner.user_dir / store).glob("*.gci"))


def test_a_gamecube_hosts_card_with_no_save_yet_is_kept(backend: OnlineBackend,
                                                        dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #725 (Kirby Air Ride hosted with 3 others kept no save): a host whose store has no
    save yet (the launcher's start_save_is_store with no start_save) starts from an empty card like
    every starter, and its card still goes back to its build's store at the end; a starter's not."""
    if not GC_SAVE_DISC.is_file():
        pytest.skip(f"no GameCube disc at {GC_SAVE_DISC}")
    config = [*GC_CONFIG, "Logger.Logs.EXI=True"]
    host_user = backend.create_user("lobbyge", "LBGE")
    join_user = backend.create_user("lobbygf", "LBGF")
    host = _boot(dolphin, backend, "mods-lobbygcnew-host", host_user,
                 {"host": True, "lobby": True, "build": BUILD, "public": False, "controller": "gc",
                  "start_save_is_store": True}, boot=GC_SAVE_DISC, config_args=config)
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
    joiner = _boot(dolphin, backend, "mods-lobbygcnew-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes", "starter": True},
                   boot=GC_SAVE_DISC, config_args=config)
    _wait(lambda: ((host.client.call("mods_status").get("room") or {}).get("slots") or [{}, {}])[1].get("starter"), 60,
          "the starter in the lobby")
    host.client.call("mods_request", op="start")
    for inst in (host, joiner):
        _wait(lambda: "machine: running" in _log(inst), 120, f"{inst.name}'s session running", interval=1)
    time.sleep(10)
    assert "the lobby started: booting with 1 other player(s), no save" in _room_log(host), _room_log(host)

    def card_line(inst: DolphinInstance) -> str:
        return next(line for line in _log(inst).splitlines() if ": a lobby's start, 0 save file(s)" in line)

    assert "kept in" in card_line(host), card_line(host)
    assert "kept in" not in card_line(joiner), card_line(joiner)
    for inst in (host, joiner):
        assert inst.client.call("machine_status").get("desyncs") == 0
    for inst in (joiner, host):
        inst.stop(timeout=60)
    store = Path("Saves") / BUILD["hash"][:16] / "GC"
    assert not list((joiner.user_dir / store).glob("*.gci"))


def test_host_codes_run_on_every_machine(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance]) -> None:
    """docs/design/room-codes.md: the host's Gecko and Action Replay codes run on the host and, from
    the machine image, on the joiner, and the room lists their names. Marker codes write words
    into free RAM above Dolphin's code list; a counter goes up each frame on both machines (one
    machine without it would desync)."""
    if not GC_DISC.is_file():
        pytest.skip(f"no GameCube disc at {GC_DISC} (PPHARNESS_GC_DISC)")
    codes = [
        {"name": "Marker (Gecko)", "kind": "gecko", "lines": ["04002F00 12345678"]},
        {"name": "Counter (Gecko)", "kind": "gecko",
         "lines": ["82200000 80002F08", "86000000 00000001", "84200000 80002F08"]},
        {"name": "Marker (AR)", "kind": "ar", "lines": ["04002F04 CAFEBABE"]},
    ]
    host_user = backend.create_user("hostk", "HSTK")
    join_user = backend.create_user("joink", "JNYK")
    host = _boot(dolphin, backend, "mods-codes-host", host_user,
                 {"host": True, "build": BUILD, "public": False, "controller": "gc", "codes": codes},
                 boot=GC_DISC, config_args=GC_CONFIG)
    code = _wait(lambda: (host.client.call("mods_status").get("room") or {}).get("code"), 60, "the room's code")
    _wait(lambda: any(s.get("endpoint") for s in host.client.call("mods_status")["room"]["slots"]), 30,
          "the host's endpoint")
    joiner = _boot(dolphin, backend, "mods-codes-join", join_user,
                   {"join": code, "build": BUILD, "controller": "gc", "sd_sync": "yes"},
                   boot=GC_DISC, config_args=GC_CONFIG)
    _wait(lambda: "machine: running" in _log(joiner), 120, "the joiner's session running", interval=1)
    # The names, as mm gives them to every member, in the room file the launcher shows.
    names = [c["name"] for c in codes]
    room_file = json.loads((joiner.create() / "Online" / "mods-room.json").read_text(encoding="utf-8"))
    assert room_file["room"]["build"].get("codes") == names, room_file["room"]
    assert "codes: running the session's 2 Gecko and 1 Action Replay code(s)" in _log(joiner)
    time.sleep(10)
    counters = []
    for inst in (host, joiner):
        word = lambda a: int(inst.client.call("read_u32", addr=a)["value"]) & 0xFFFFFFFF  # noqa: E731
        assert word(0x80002F00) == 0x12345678
        assert word(0x80002F04) == 0xCAFEBABE
        counters.append(word(0x80002F08))
        status = inst.client.call("machine_status")
        assert status.get("desyncs") == 0, status
    # Running since the host's boot: about as many as frames, on both.
    assert min(counters) > 600 and abs(counters[0] - counters[1]) < 300, counters



def test_a_refused_join_leaves_the_players_nand_alone(backend: OnlineBackend,
                                                    dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #212: after Other Games, P+ said at every boot that the Wii System Memory is full;
    the player's P+ save had every file but banner.bin. A join mm refuses ("Room not found.")
    before the game's saves are set up (on the reporter's PC mm answered about 2 s before that)
    stops the session while the game still boots on the session's temporary NAND, and the cleanup
    took that NAND for a TAS movie's and copied every save in it over the player's own (bug #175's
    log: "Wii FS Cleanup: Copying 0001000052534245"). Since docs/design/room-lobby.md a joiner's
    game boots only once the room says how it plays, so a refused join never boots at all (the
    3 s boot delay, PPR_TEST_BOOT_DELAY_MS, stays from the earlier form of this test); the
    player's own save stays byte for byte."""
    user = backend.create_user("refused", "RFSD")
    if backend.mm_host.startswith("127."):
        ini = {"Online": {"UseDevServer": True, "MatchmakingPort": backend.mm_port,
                          "DevAccountsUrl": backend.accounts_url}}
    else:
        ini = {"Online": {"MatchmakingHost": backend.mm_host, "MatchmakingPort": backend.mm_port,
                          "AccountsUrl": backend.accounts_url}}
    room = {"join": "ZZZZ", "build": BUILD, "controller": "gc", "sd_sync": "yes"}
    inst = dolphin("mods-refused", config=InstanceConfig(cpu_thread=True, video_backend="Null", dolphin_ini=ini),
                   client_timeout=60.0,
                   env={"PPR_MODS_ROOM": json.dumps(room), "PPR_TEST_BOOT_DELAY_MS": "3000"})
    user_dir = inst.create()
    user.write_user_json(user_dir)
    save = user_dir / "Wii" / "title" / "00010000" / "52534245" / "data"
    save.mkdir(parents=True, exist_ok=True)
    (save / "autosv0.bin").write_bytes(b"the player's own")
    mine = {p.name: p.read_bytes() for p in save.iterdir()}
    assert "banner.bin" in mine, sorted(mine)
    inst.launch()

    def log_text() -> str:
        try:
            return _log(inst)
        except FileNotFoundError:
            return ""
    _wait(lambda: not inst.is_running() or "Room not found" in log_text(), 60, "the refused join")
    # The game boots on regardless, then stops (the room closed this Dolphin): wait for it to go.
    t0 = time.monotonic()
    while inst.is_running() and time.monotonic() - t0 < 60:
        time.sleep(0.5)
    if inst.is_running():
        inst.stop()
    log = log_text()
    assert "Room not found" in log, log[-3000:]
    assert "Booting from" not in log, log[-3000:]
    assert "Copying from temporary FS" not in log, log[-3000:]
    after = {p.name: p.read_bytes() for p in save.iterdir()}
    assert sorted(after) == sorted(mine)
    assert all(after[n] == mine[n] for n in mine), [n for n in mine if after[n] != mine[n]]


@pytest.mark.skipif(sys.platform != "win32", reason="Dolphin.exe, whose window reads the launcher's files")
def test_a_waiting_lobby_closes_when_the_launcher_asks(backend: OnlineBackend) -> None:
    """Bug report #1031: a lobby's Dolphin (its game waits for the room's start) that the launcher
    asked to close (quit-if-idle.json) booted the game that waited while it exited, and crashed in
    it ("invalid vector subscript": the controllers were gone). It closes without booting."""
    from test_chat_key import QtInstance
    user = backend.create_user("lobbyq", "LBYQ")
    ini = {"Online": {"UseDevServer": True, "MatchmakingPort": backend.mm_port,
                      "DevAccountsUrl": backend.accounts_url}}
    room = {"host": True, "lobby": True, "build": BUILD, "public": False, "controller": "gc"}
    inst = QtInstance(os.environ.get("PPHARNESS_INSTANCE_PREFIX", "") + "mods-lobby-quit",
                      exe=paths.dolphin_gui(), client_timeout=60.0,
                      config=InstanceConfig(cpu_thread=True, video_backend="Null", dolphin_ini=ini),
                      env={"PPR_MODS_ROOM": json.dumps(room)})
    try:
        user_dir = inst.create()
        user.write_user_json(user_dir)
        inst.launch()
        inst.connect()
        _logged_in(inst, user)
        _wait(lambda: (inst.client.call("mods_status").get("room") or {}).get("code"), 60, "the lobby's code")
        assert "Booting from" not in _log(inst), _log(inst)[-2000:]
        assert inst.process
        online = user_dir / "Online"
        (online / "quit-if-idle.json").write_text(json.dumps({"version": 1, "id": "t1031"}))
        inst.process.wait(timeout=30)
        log = _log(inst)
        assert "which has no game, to close" in log, log[-3000:]
        assert "Starting core" not in log and "Booting from" not in log, log[-3000:]
        assert inst.process.returncode == 0, inst.process.returncode
    finally:
        inst.stop()
