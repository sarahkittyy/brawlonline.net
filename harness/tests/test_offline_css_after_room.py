"""Offline Versus after a room: every port is as it was before going online (board card, 2026-12-31).

A room's character select marks the player records of ports 2-4 human, for four full panels
(room_css.cpp prepareRecords). Leaving the room left them so, and offline Versus then opened with
all four ports on, PLAYER 1-4 in their colours, where Brawl starts with every port off.

One instance, Dolphin's half of the room played by tools/gamecode/roomsim.py.
Screenshots: run/artifacts/game-code/rooms/offline-after-room/.
"""

from __future__ import annotations

import pytest

from test_rooms_ui import FOX, GMKIND_MARIO, ROOT, Game, create_room

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

ART = ROOT / "run" / "artifacts" / "game-code" / "rooms" / "offline-after-room"
OFF = 3   # a record's state: 0 human, 1 CPU, 3 nobody
NOBODY, HUMAN = 0, 1   # a panel's kind (muSelCharPlayerArea+0x1B4; 2 CPU)


@pytest.fixture
def game(dolphin_exe):
    g = Game("offline-after-room", art=ART)
    yield g
    g.close()


def ports(g: Game) -> list[tuple[int, int, int]]:
    """Each port's record: (state, character kind, the CSS id on its coin)."""
    sel = g.u32(g.u32(0x805A00E0) + 0x10)
    out = []
    for i in range(4):
        rec = g.c.read_mem(sel + 0xB8 + 0x5C * i, 2)
        out.append((rec[1], rec[0], g.c.read_mem(sel + 0x0A + 4 * i, 1)[0]))
    return out


def panels(g: Game) -> list[int]:
    """What each port's panel shows on the character select (muSelCharPlayerArea+0x1B4)."""
    return [g.u32(g.area(i) + 0x1B4) for i in range(4)]


def offline_versus(g: Game, backs: int) -> None:
    for _ in range(backs):
        g.tap("B")
        g.wait(60)
    for button in ("DUP", "A", "A"):   # GROUP, BRAWL
        g.tap(button, 4)
        g.wait(60)
    g.sim.service(1200, until=lambda: g.scene() == "scSelctCharacter")
    g.wait(90)


def leave_css(g: Game) -> None:
    g.hold("B", 120)
    g.sim.service(900, until=lambda: g.scene() == "muMenuMain")
    g.wait(90)


def in_and_out_of_a_room(g: Game, shot: str) -> None:
    """On a new room's character select: a second player, our Fox, and out."""
    g.sim.add_player(1, "alice")
    g.wait(40)
    g.sim.set_ready(1, GMKIND_MARIO, 2)
    g.hand_to(*FOX)
    g.tap("A")
    g.wait(30)
    assert panels(g) == [HUMAN] * 4, panels(g)
    g.shot(shot)
    leave_css(g)


def test_offline_versus_after_a_room_has_its_ports_off(game: Game) -> None:
    g = game
    g.c.game_bridge_config(enabled=False)
    create_room(g)
    in_and_out_of_a_room(g, "1-room")
    # In again (its character remembered), and out.
    g.tap("A")
    g.sim.service(400, until=lambda: g.scene() == "scSelctCharacter" and g.sim.room is not None)
    g.wait(90)
    in_and_out_of_a_room(g, "2-room-again")
    offline_versus(g, backs=2)
    g.shot("3-offline-after-the-rooms")
    assert [p[0] for p in ports(g)] == [OFF] * 4 and panels(g) == [NOBODY] * 4, (ports(g), panels(g))
