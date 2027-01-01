import type { BracketSet, LiveSet, Tournament } from "@accounts/tournament_types";
import { describe, expect, it } from "vitest";

import { calledSets } from "@/lib/tournaments/use_tournaments";

import { clockText, dayText, roundTitle, setLook, setScore, sideForfeited, siteName } from "./shared";
import { staffAttention } from "./staff_tab";
import { TournamentsMessages as Messages } from "./tournaments.messages";

const live = (over: Partial<LiveSet> = {}): LiveSet => ({
  phase: "setup",
  calledAt: 1,
  game: 1,
  score: [0, 0],
  players: [
    { owed: "answer", deadline: 1000, absent: false },
    { owed: "answer", deadline: 1000, absent: false },
  ],
  cannotConnect: false,
  claims: [null, null],
  reportable: false,
  disputed: false,
  confirmBy: null,
  clockStopped: false,
  alteredRules: false,
  ...over,
});

const set = (over: Partial<BracketSet> = {}): BracketSet => ({
  id: 0,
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
  live: live(),
  ...over,
});

describe("a set's look", () => {
  it("follows what the set is doing", () => {
    expect(setLook(set())).toBe("called");
    expect(setLook(set({ live: live({ phase: "playing" }) }))).toBe("playing");
    expect(setLook(set({ held: true }))).toBe("held");
    // A dispute holds the set, and reads as the dispute.
    expect(setLook(set({ held: true, live: live({ disputed: true, claims: [0, 1] }) }))).toBe("problem");
    expect(setLook(set({ status: "waiting", entries: [1, null], live: null }))).toBe("waiting");
    const done = {
      status: "done" as const,
      live: null,
      result: { winner: 0 as const, score: [2, 1] as [number, number], how: "played" as const },
    };
    expect(setLook(set(done))).toBe("done");
    expect(setLook(set({ ...done, objection: { slot: 1, at: 5, later: [] } }))).toBe("problem");
    expect(setLook(set({ status: "skipped", live: null }))).toBe("skipped");
  });

  it("shows a result's games, else the games so far", () => {
    expect(setScore(set({ live: live({ score: [1, 0] }) }))).toEqual([1, 0]);
    expect(setScore(set({ status: "done", live: null, result: { winner: 1, score: [0, 2], how: "played" } }))).toEqual([
      0, 2,
    ]);
    expect(setScore(set({ status: "waiting", live: null }))).toBeNull();
  });
});

describe("clockText", () => {
  it("counts down on the server's clock and stops at zero", () => {
    // The server is 30 s ahead of this computer: a deadline 90 s away on this clock is a minute away.
    expect(clockText(1090, 30, 1_000_000)).toBe("1:00");
    expect(clockText(1000 + 3725, 0, 1_000_000)).toBe("1:02:05");
    expect(clockText(900, 0, 1_000_000)).toBe("0:00");
  });
});

describe("roundTitle", () => {
  const column = (side: "winners" | "losers", number: number, fromLast: number) => ({
    side,
    index: number - 1,
    number,
    fromLast,
    bestOf: 3,
  });
  it("names rounds as start.gg does", () => {
    expect(roundTitle(column("winners", 1, 3), true)).toBe(Messages.winnersRound(1));
    expect(roundTitle(column("winners", 3, 1), true)).toBe(Messages.winnersSemi());
    expect(roundTitle(column("losers", 6, 0), true)).toBe(Messages.losersFinal());
    expect(roundTitle({ ...column("winners", 5, 0), special: "grand-final" }, true)).toBe(Messages.grandFinal());
    // A single elimination has no winners' side to name.
    expect(roundTitle(column("winners", 3, 0), false)).toBe(Messages.final());
    expect(roundTitle(column("winners", 1, 3), false)).toBe(Messages.round(1));
  });
});

const tournament = (sets: BracketSet[], you: Tournament["events"][0]["you"] = null): Tournament => ({
  code: "ABCDEF",
  name: "Test",
  description: "",
  startsAt: null,
  state: "open",
  phase: "running",
  listed: true,
  featured: false,
  createdBy: null,
  staffless: false,
  now: 1000,
  you: { role: "mod" },
  staff: [],
  events: [
    {
      event: 1,
      name: "Singles",
      state: "running",
      settings: {
        players: 1,
        format: { type: "double-elimination", grandFinalReset: true },
        ruleset: null,
        bestOf: 3,
        finalsBestOf: 5,
        finalsFrom: 8,
        cap: 64,
        absenceSeconds: 300,
        absenceForfeits: false,
        confirmSeconds: 60,
        objectSeconds: 120,
      },
      you,
      entries: [],
      bracket: { sets },
    },
  ],
});

describe("what needs a TO", () => {
  it("lists disputes first, then objections, absences, reports and holds; nothing for a quiet set", () => {
    const absent = live();
    absent.players[0].absent = true;
    const sets = [
      set({ id: 0 }),
      set({ id: 1, held: true }),
      set({ id: 2, live: absent }),
      set({ id: 3, live: live({ claims: [0, null] }) }),
      set({ id: 4, status: "done", live: null, objection: { slot: 0, at: 1, later: [] } }),
      set({ id: 5, held: true, live: live({ disputed: true, claims: [0, 1] }) }),
    ];
    expect(staffAttention(tournament(sets)).map((a) => a.set.id)).toEqual([5, 4, 2, 3, 1]);
  });
});

describe("the player's called sets", () => {
  it("are the sets the server says they are called to, while the tournament is open", () => {
    const you = {
      entry: 2,
      checkedIn: true,
      set: { id: 0, slot: 1 as const, room: "ABCD" },
      next: null,
      askedBy: [],
      asking: [],
      note: null,
    };
    const view = tournament([set({ id: 0 })], you);
    const called = calledSets({ ABCDEF: { view, skew: 0, loading: false } });
    expect(called.map((c) => [c.set.id, c.slot])).toEqual([[0, 1]]);
    expect(calledSets({ ABCDEF: { view: { ...view, state: "cancelled" }, skew: 0, loading: false } })).toEqual([]);
    expect(calledSets({ ABCDEF: { view: tournament([set({ id: 0 })]), skew: 0, loading: false } })).toEqual([]);
  });
});

describe("a side that forfeited", () => {
  const done = (result: BracketSet["result"]) => ({ result } as BracketSet);
  it("is the loser of a forfeit, both sides of a set neither came to, and nobody of a played set", () => {
    const forfeit = done({ winner: 1, score: [0, 0], how: "forfeit" });
    expect([sideForfeited(forfeit, 0), sideForfeited(forfeit, 1)]).toEqual([true, false]);
    // The server sends one of them on by a coin's toss; both forfeited all the same.
    const both = done({ winner: 0, score: [0, 0], how: "both-forfeit" });
    expect([sideForfeited(both, 0), sideForfeited(both, 1)]).toEqual([true, true]);
    const played = done({ winner: 0, score: [2, 1], how: "played" });
    expect([sideForfeited(played, 0), sideForfeited(played, 1)]).toEqual([false, false]);
    expect(sideForfeited(done(null), 0)).toBe(false);
  });
});

describe("a promoted tournament", () => {
  it("says its own day in every time zone, or its first and last", () => {
    expect(dayText("2027-01-09", "2027-01-09", "en-US")).toBe("Sat, Jan 9");
    expect(dayText("2027-01-09", "2027-01-10", "en-US")?.replace(/\s/g, " ")).toBe("Jan 9 – 10");
    expect(dayText("2027-01-30", "2027-02-01", "en-US")?.replace(/\s/g, " ")).toBe("Jan 30 – Feb 1");
    expect(dayText("soon", "soon")).toBeNull();
  });

  it("names the site it is on, and is no link when that is no web page", () => {
    expect(siteName("https://www.start.gg/tournament/catfight")).toBe("start.gg");
    expect(siteName("https://parry.gg/catfight")).toBe("parry.gg");
    expect(siteName("https://cashbox.example/52")).toBe("cashbox.example");
    expect(siteName("file:///C:/Windows/notepad.exe")).toBeNull();
    expect(siteName("start.gg/catfight")).toBeNull();
  });
});
