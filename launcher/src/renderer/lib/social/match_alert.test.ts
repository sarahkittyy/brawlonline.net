import type { QueueState, SocialModsRoom, SocialRoom } from "@social/types";
import { describe, expect, it } from "vitest";

import { type AlertState, awayFromGame, matchAlert } from "./match_alert";

const searching = (mode: QueueState["mode"] = "unranked"): QueueState => ({
  state: "searching",
  mode,
  since: "2026-12-21T10:00:00.000Z",
});
const playing = (mode: QueueState["mode"] = "unranked", game = 1, wins: [number, number] = [0, 0]): QueueState => ({
  state: "playing",
  mode,
  opponents: [],
  game,
  wins,
});
const room = (players: number, extra: Partial<SocialRoom> = {}): SocialRoom => ({
  code: "KFQB",
  players,
  openSlots: 4 - players,
  mode: "1v1",
  status: "waiting",
  joinable: players < 4,
  ...extra,
});
const modsRoom = (players: number): SocialModsRoom => ({ code: "M1", game: "Minus", players, open: 2, joinable: true });
const state = (s: Partial<AlertState>): AlertState => ({ status: "online", room: null, queue: null, ...s });

describe("matchAlert", () => {
  it("sounds when an Unranked, Ranked or 2v2 search finds a match", () => {
    for (const mode of ["unranked", "ranked", "twos"] as const) {
      expect(matchAlert(state({ queue: searching(mode) }), state({ queue: playing(mode) }))).toBe("match-found");
    }
  });

  it("sounds for a set's first game found between two reads, with no search seen", () => {
    expect(matchAlert(state({}), state({ queue: playing("unranked") }))).toBe("match-found");
    expect(matchAlert(state({}), state({ queue: playing("ranked", 2, [1, 0]) }))).toBe(null);
  });

  it("does not sound again during a set, for Direct, or off a fresh connection", () => {
    expect(matchAlert(state({ queue: playing("ranked") }), state({ queue: playing("ranked", 2, [0, 1]) }))).toBe(null);
    expect(matchAlert(state({ queue: searching("direct") }), state({ queue: playing("direct") }))).toBe(null);
    expect(matchAlert(state({ status: "connecting" }), state({ queue: playing("ranked") }))).toBe(null);
    expect(matchAlert(state({ status: "reconnecting", queue: searching() }), state({ queue: playing() }))).toBe(null);
  });

  it("sounds when another player joins the player's waiting room, 2v2 party or Other Games room", () => {
    expect(matchAlert(state({ room: room(1) }), state({ room: room(2) }))).toBe("room-joined");
    expect(matchAlert(state({ room: room(1, { twos: true }) }), state({ room: room(2, { twos: true }) }))).toBe(
      "room-joined",
    );
    expect(matchAlert(state({ modsRoom: modsRoom(1) }), state({ modsRoom: modsRoom(2) }))).toBe("room-joined");
  });

  it("does not sound for the player's own join, a leave, a game being played, or while matched", () => {
    expect(matchAlert(state({}), state({ room: room(2) }))).toBe(null);
    expect(matchAlert(state({ room: room(2) }), state({ room: room(3, { code: "ZZZZ" }) }))).toBe(null);
    expect(matchAlert(state({ room: room(3) }), state({ room: room(2) }))).toBe(null);
    expect(matchAlert(state({ room: room(2) }), state({ room: room(3, { status: "in-game" }) }))).toBe(null);
    const matched = playing("ranked", 2, [1, 0]);
    expect(matchAlert(state({ queue: matched, room: room(1) }), state({ queue: matched, room: room(2) }))).toBe(null);
  });
});

describe("awayFromGame", () => {
  const game = (focused: boolean | null) => () => Promise.resolve(focused);

  it("is so while the game's window isn't in front, or no game is open", async () => {
    expect(await awayFromGame(game(false), false)).toBe(true);
    expect(await awayFromGame(game(true), false)).toBe(false);
  });

  it("takes a game that doesn't say as looked at, unless the launcher is", async () => {
    expect(await awayFromGame(game(null), false)).toBe(false);
    expect(await awayFromGame(game(null), true)).toBe(true);
  });
});
