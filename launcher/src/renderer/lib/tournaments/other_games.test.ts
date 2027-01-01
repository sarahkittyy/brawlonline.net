import type { BracketSet, EventGame, Tournament } from "@accounts/tournament_types";
import type { ModBuild, ModsState } from "@dolphin/mods/types";
import { describe, expect, it } from "vitest";

import { eventStanding, parseSetKey, roomIsSets, setKey, setRoomCode } from "./other_games";

const DISC = "cd".repeat(20);
const CARD = "ef".repeat(32);
const game: EventGame = {
  build: { hash: "ab".repeat(32), name: "REX", disc: DISC, discLabel: "RSBE01", sd: CARD },
  codes: [{ name: "Unlock everything", kind: "gecko", lines: ["E0000000 80008000"] }],
};

const build = (over: Partial<ModBuild>): ModBuild => ({
  id: "b1",
  name: "My REX",
  discPath: "brawl.iso",
  launcherPath: "rex.dol",
  sdPath: "sd.raw",
  gameId: "RSBE01",
  hash: "11".repeat(32),
  hashKey: "k",
  parts: { disc: DISC, launcher: "22".repeat(32), sd: true, sdCard: CARD },
  ...over,
});

const mods = (builds: ModBuild[]): ModsState => ({
  builds,
  running: false,
  status: null,
  lastError: null,
  controller: "gc",
  controllers: { gc: [], wiimote: [] },
  hashing: {},
});

const set = (over: Partial<BracketSet> = {}): BracketSet => ({
  id: 12,
  side: "winners",
  round: 1,
  from: [{ seed: 1 }, { seed: 2 }],
  top: 0,
  bestOf: 3,
  status: "ready",
  entries: [1, 2],
  result: null,
  games: null,
  held: false,
  endedAt: null,
  objection: null,
  live: null,
  ...over,
});

const view = (sets: BracketSet[]): Tournament =>
  ({
    code: "ABCDEF",
    events: [{ event: 1, bracket: { sets }, you: null }],
  } as unknown as Tournament);

describe("a set's key", () => {
  it("is the tournament's code, the event and the set, as mm names the room", () => {
    expect(setKey("ABCDEF", 1, 12)).toBe("ABCDEF/1/12");
    expect(parseSetKey("ABCDEF/1/12")).toEqual({ code: "ABCDEF", event: 1, set: 12 });
    expect(parseSetKey("abcdef/1/12")).toBeNull();
    expect(parseSetKey("ABCDEF/1")).toBeNull();
  });
});

describe("where a player stands with an event's game", () => {
  it("has it, with the event's card or one that differs; not without a game on the disc", () => {
    expect(eventStanding(game, null)).toBeNull();
    const same = eventStanding(game, mods([build({})]))!;
    expect([same.joinable, same.disc, same.sd]).toEqual([true, "same", "same"]);
    const other = eventStanding(
      game,
      mods([build({ parts: { disc: DISC, launcher: null, sd: true, sdCard: "0f".repeat(32) } })]),
    )!;
    // A different card is fine: the host's card is the room's.
    expect([other.joinable, other.disc, other.sd]).toEqual([true, "same", "differs"]);
    const none = eventStanding(
      game,
      mods([build({ parts: { disc: "00".repeat(20), launcher: null, sd: true, sdCard: CARD } })]),
    )!;
    expect([none.joinable, none.disc]).toEqual([false, "wrong"]);
    expect(eventStanding(game, mods([]))!.joinable).toBe(false);
  });
});

describe("a set's room", () => {
  it("is the player's own, or the staff's", () => {
    const event = view([set()]).events[0]!;
    expect(setRoomCode(event, set())).toBeNull();
    expect(setRoomCode({ ...event, you: { set: { id: 12, slot: 0, room: "QWER" } } } as never, set())).toBe("QWER");
    // Another set's room is not this one's.
    expect(setRoomCode({ ...event, you: { set: { id: 3, slot: 0, room: "QWER" } } } as never, set())).toBeNull();
    expect(setRoomCode(event, set({ live: { room: "ZXCV" } as never }))).toBe("ZXCV");
  });

  it("is the set's while the set is being played, and an ordinary room after its result", () => {
    expect(roomIsSets(null, {})).toBe(false);
    expect(roomIsSets("not a key", {})).toBe(false);
    // Not read yet: opened as the set's.
    expect(roomIsSets("ABCDEF/1/12", {})).toBe(true);
    expect(roomIsSets("ABCDEF/1/12", { ABCDEF: { view: view([set()]) } })).toBe(true);
    expect(roomIsSets("ABCDEF/1/12", { ABCDEF: { view: view([set({ status: "done" })]) } })).toBe(false);
  });
});
