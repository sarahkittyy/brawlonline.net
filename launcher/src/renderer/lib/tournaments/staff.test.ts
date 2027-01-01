import type { BracketSet, Entry, Tournament, TournamentEvent } from "@accounts/tournament_types";
import { describe, expect, it } from "vitest";

import { checkedIn, playingElsewhere, startOutcome } from "./staff";

const entry = (id: number, players: string[], here: string[] = players, whole = true) =>
  ({
    id,
    whole,
    members: players.map((uid) => ({ uid, displayName: uid, checkedIn: here.includes(uid) })),
  } as unknown as Entry);

const event = (number: number, over: Partial<TournamentEvent>) =>
  ({
    event: number,
    name: `Event ${number}`,
    state: "running",
    entries: [],
    bracket: null,
    ...over,
  } as TournamentEvent);

describe("what a start does", () => {
  const entries = [entry(1, ["ann", "bob"]), entry(2, ["cat", "dan"], ["cat"]), entry(3, ["eve"], ["eve"], false)];

  it("takes out who is not checked in and who has no partner", () => {
    const { stay, dropped } = startOutcome(event(1, { state: "check-in", entries }));
    expect(stay.map((e) => e.id)).toEqual([1]);
    expect(dropped.map((d) => [d.entry.id, d.why, d.missing.map((m) => m.uid)])).toEqual([
      [2, "check-in", ["dan"]],
      [3, "partner", []],
    ]);
    expect(checkedIn(event(1, { state: "check-in", entries }))).toEqual([4, 5]);
  });

  it("asks nobody to check in when check-in was never opened", () => {
    const { stay, dropped } = startOutcome(event(1, { state: "registration", entries }));
    expect(stay.map((e) => e.id)).toEqual([1, 2]);
    expect(dropped.map((d) => d.why)).toEqual(["partner"]);
  });
});

describe("a player who is absent here", () => {
  const set = (id: number, sides: [number, number], owed: string, absent = false) =>
    ({
      id,
      entries: sides,
      status: "ready",
      held: false,
      live: {
        players: [
          { owed, absent },
          { owed: "none", absent: false },
        ],
      },
    } as unknown as BracketSet);
  const bracket = (sets: BracketSet[]) => ({ sets } as TournamentEvent["bracket"]);
  const singles = event(1, { entries: [entry(1, ["ann"]), entry(2, ["bob"])], bracket: bracket([]) });
  const missed = set(1, [1, 2], "answer", true);
  const doubles = (theirs: BracketSet) =>
    event(2, { entries: [entry(7, ["cat", "ann"]), entry(8, ["dan", "eve"])], bracket: bracket([theirs]) });
  const names = (theirs: BracketSet) =>
    playingElsewhere({ events: [singles, doubles(theirs)] } as unknown as Tournament, singles, missed, 0);

  it("is playing the other event's set, or is not there either", () => {
    expect(names(set(1, [7, 8], "none"))).toEqual(["Event 2"]);
    expect(names(set(1, [7, 8], "answer"))).toEqual([]);
    expect(names(set(1, [7, 8], "none", true))).toEqual([]);
  });
});
