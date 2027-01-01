import type { BracketSet, Entry, Tournament, TournamentEvent } from "@accounts/tournament_types";
import { describe, expect, it } from "vitest";

import { entryFor, findPlayers, playerRun, shownSeed, tournamentPlayers } from "./find_player";

const entry = (id: number, names: string[], over: Partial<Entry> = {}): Entry => ({
  id,
  seed: id,
  whole: true,
  checkedIn: true,
  place: null,
  out: false,
  members: names.map((n) => ({
    uid: n.toLowerCase(),
    displayName: n,
    connectCode: `${n.replace(/\W/g, "").slice(0, 4).toUpperCase()}#${id}`,
    checkedIn: true,
  })),
  ...over,
});
const event = (n: number, entries: Entry[], over: Partial<TournamentEvent> = {}) =>
  ({
    event: n,
    name: `E${n}`,
    state: "running",
    settings: { players: 1 },
    entries,
    bracket: null,
    ...over,
  } as TournamentEvent);
const names = (events: TournamentEvent[], text: string) =>
  findPlayers(tournamentPlayers({ events } as Tournament), text).map((p) => p.name);

describe("finding a player of a tournament", () => {
  it("lists everyone by name, a player of two events once", () => {
    const events = [event(1, [entry(1, ["zed"]), entry(2, ["Amy"])]), event(2, [entry(1, ["Amy", "Bo"])])];
    expect(names(events, "")).toEqual(["Amy", "Bo", "zed"]);
    const amy = tournamentPlayers({ events } as Tournament)[0];
    expect(entryFor(amy, 2).event.event).toBe(2);
    expect(entryFor(amy, 9).event.event).toBe(1);
  });

  it("puts a name that starts with it first, then a word of a name, then a code, then the rest", () => {
    const code = entry(4, ["Quill"]);
    code.members[0].connectCode = "MAR#4";
    const events = [event(1, [entry(1, ["Lamar"]), code, entry(2, ["TSM | Marth"]), entry(3, ["Mario"])])];
    expect(names(events, " mar ")).toEqual(["Mario", "TSM | Marth", "Quill", "Lamar"]);
    expect(names(events, "nobody")).toEqual([]);
  });

  it("ignores accents, and knows a player by their name on start.gg", () => {
    const events = [event(1, [entry(1, ["José"]), entry(2, ["Kit"], { name: "Sparrow" })])];
    expect(names(events, "jose")).toEqual(["José"]);
    expect(names(events, "sparr")).toEqual(["Kit"]);
  });

  it("finds a linked event's entrant without an account", () => {
    const events = [event(2, [entry(5, [], { name: "Ghost" })])];
    const [ghost] = tournamentPlayers({ events } as Tournament);
    expect(ghost).toMatchObject({ key: "~2-5", name: "Ghost", person: null });
  });
});

describe("a player's run", () => {
  const set = (
    id: number,
    status: BracketSet["status"],
    entries: BracketSet["entries"],
    endedAt: number | null = null,
  ) => ({ id, status, entries, endedAt } as BracketSet);
  const amy = entry(1, ["Amy"]);

  it("is the set they are called to over the one they wait for, and their finished sets, the newest first", () => {
    const sets = [
      set(0, "done", [1, 2], 10),
      set(1, "done", [3, 1], 20),
      set(2, "done", [3, 2], 30),
      set(3, "waiting", [1, null]),
      set(4, "ready", [1, 4]),
    ];
    const run = playerRun(event(1, [amy], { bracket: { sets } }), amy);
    expect(run.now?.id).toBe(4);
    expect(run.played.map((s) => s.id)).toEqual([1, 0]);
    expect(playerRun(event(1, [amy], { bracket: { sets: sets.slice(0, 4) } }), amy).now?.id).toBe(3);
    expect(playerRun(event(1, [amy]), amy)).toEqual({ now: null, played: [] });
  });

  it("shows a seed before the start to the staff only, until the bracket is published", () => {
    const bo = entry(7, ["Bo"], { seed: null });
    const before = event(1, [amy, bo], { state: "registration" });
    expect(shownSeed(before, bo, false)).toBeNull();
    expect(shownSeed(before, bo, true)).toBe(2);
    const published = { ...before, settings: { ...before.settings, bracketPublished: true } };
    expect(shownSeed(published, bo, false)).toBe(2);
  });
});
