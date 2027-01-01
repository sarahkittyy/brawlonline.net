import type { BracketSet } from "@accounts/tournament_types";
import fs from "fs";
import path from "path";
import { describe, expect, it } from "vitest";

import { layoutBracket, setLetter } from "./bracket_layout";

/**
 * The website's tournament page (website/t/tournament.js, docs/design/tournaments-ui.md §8) draws the same bracket
 * the launcher does, with its own copy of the layout and the names (a static page shares no code with the
 * launcher). These tests run the page's script without a page and hold its arithmetic to the launcher's.
 */
type PageApi = {
  setLetter: (id: number) => string;
  sourceLabel: (source: unknown) => string;
  layoutBracket: (sets: BracketSet[]) => ReturnType<typeof layoutBracket>;
  roundTitle: (column: object, double: boolean) => string;
  setRoundName: (sets: BracketSet[], set: BracketSet, double: boolean) => string;
  lookOf: (set: BracketSet) => string;
  sideForfeited: (set: BracketSet, slot: 0 | 1) => boolean;
  sideScore: (set: BracketSet, slot: 0 | 1) => string;
  placeText: (n: number) => string;
  lengthText: (settings: object) => string;
  codeFromLocation: (loc: { pathname: string; search: string; hash: string }) => string | null;
  bracketOf: (event: object) => { sets: BracketSet[]; order: number[] | null } | null;
  pollSeconds: (view: object | null) => number | null;
  profileHref: (code: string) => string;
};

function loadPage(): PageApi {
  const file = path.resolve(process.cwd(), "..", "website", "t", "tournament.js");
  const source = fs.readFileSync(file, "utf8");
  const win: { BrawlTournament?: PageApi } = {};
  // No document: the script stops after its arithmetic (it only draws where its page is).
  new Function("window", "document", source)(win, undefined);
  return win.BrawlTournament!;
}

const page = loadPage();

const set = (over: Partial<BracketSet>): BracketSet =>
  ({
    id: 0,
    side: "winners",
    round: 1,
    from: [{ seed: 1 }, { seed: 2 }],
    top: 0,
    bestOf: 3,
    status: "waiting",
    entries: [null, null],
    result: null,
    games: null,
    held: false,
    endedAt: null,
    objection: null,
    live: null,
    ...over,
  } as BracketSet);

// Four players, double elimination with a reset: A, B; C winners final; D losers round 1; E losers final; F, G.
const double: BracketSet[] = [
  set({ id: 0, from: [{ seed: 1 }, { seed: 4 }] }),
  set({ id: 1, from: [{ seed: 2 }, { seed: 3 }] }),
  set({ id: 2, round: 2, bestOf: 5, from: [{ winnerOf: 0 }, { winnerOf: 1 }] }),
  set({ id: 3, side: "losers", from: [{ loserOf: 0 }, { loserOf: 1 }] }),
  set({ id: 4, side: "losers", round: 2, bestOf: 5, from: [{ loserOf: 2 }, { winnerOf: 3 }] }),
  set({ id: 5, side: "grand-final", bestOf: 5, from: [{ winnerOf: 2 }, { winnerOf: 4 }] }),
  set({ id: 6, side: "grand-final-reset", bestOf: 5, status: "skipped", from: [{ winnerOf: 5 }, { loserOf: 5 }] }),
];
// Four players, single elimination with a third place set.
const single: BracketSet[] = [
  set({ id: 0, from: [{ seed: 1 }, { seed: 4 }] }),
  set({ id: 1, from: [{ seed: 2 }, { seed: 3 }] }),
  set({ id: 2, round: 2, from: [{ winnerOf: 0 }, { winnerOf: 1 }] }),
  set({ id: 3, side: "third-place", from: [{ loserOf: 0 }, { loserOf: 1 }] }),
];

describe("the website's tournament page", () => {
  it("lays a bracket out as the launcher does", () => {
    for (const sets of [double, single]) {
      expect(page.layoutBracket(sets)).toEqual(layoutBracket(sets));
    }
  });

  it("names sets and rounds as the launcher does", () => {
    for (const id of [0, 1, 25, 26, 27, 51, 52, 701, 702]) {
      expect(page.setLetter(id)).toBe(setLetter(id));
    }
    expect(page.sourceLabel({ winnerOf: 9 })).toBe("Winner of J");
    expect(page.sourceLabel({ loserOf: 26 })).toBe("Loser of AA");
    expect(double.map((s) => page.setRoundName(double, s, true))).toEqual([
      "Winners semifinal",
      "Winners semifinal",
      "Winners final",
      "Losers semifinal",
      "Losers final",
      "Grand final",
      "Grand final reset",
    ]);
    expect(single.map((s) => page.setRoundName(single, s, false))).toEqual([
      "Semifinal",
      "Semifinal",
      "Final",
      "Third place",
    ]);
    expect(page.roundTitle({ side: "winners", number: 1, fromLast: 4 }, true)).toBe("Winners round 1");
    expect(page.roundTitle({ side: "losers", number: 2, fromLast: 3 }, true)).toBe("Losers round 2");
    expect([1, 2, 3, 4, 11, 12, 13, 21, 22, 33].map(page.placeText)).toEqual([
      "1st",
      "2nd",
      "3rd",
      "4th",
      "11th",
      "12th",
      "13th",
      "21st",
      "22nd",
      "33rd",
    ]);
  });

  it("gives a set a spectator's state: waiting, called, held, being played, done", () => {
    const live = (over: object) => ({ phase: "setup", game: 1, score: [0, 0], ...over } as BracketSet["live"]);
    expect(page.lookOf(set({}))).toBe("wait");
    expect(page.lookOf(set({ held: true }))).toBe("held");
    expect(page.lookOf(set({ status: "ready", live: live({}) }))).toBe("called");
    expect(page.lookOf(set({ status: "ready", held: true, live: live({ phase: "playing" }) }))).toBe("held");
    expect(page.lookOf(set({ status: "ready", live: live({ phase: "playing" }) }))).toBe("live");
    // Between two games of a set it is still being played.
    expect(page.lookOf(set({ status: "ready", live: live({ game: 2, score: [1, 0] }) }))).toBe("live");
    // A dispute is the staff's business: a spectator sees a set being played.
    expect(page.lookOf(set({ status: "ready", live: live({ game: 2, score: [0, 1], disputed: true }) }))).toBe("live");
    expect(page.lookOf(set({ status: "done", result: { winner: 0, score: [2, 0], how: "played" } }))).toBe("done");
    expect(page.lookOf(set({ status: "skipped" }))).toBe("skipped");
  });

  it("shows the games each side has, Forfeit for a forfeit, and nothing before a game", () => {
    const played = set({ status: "done", result: { winner: 1, score: [1, 2], how: "played" } });
    expect([page.sideScore(played, 0), page.sideScore(played, 1)]).toEqual(["1", "2"]);
    const forfeit = set({ status: "done", result: { winner: 1, score: [0, 0], how: "forfeit" } });
    expect([page.sideScore(forfeit, 0), page.sideScore(forfeit, 1)]).toEqual(["Forfeit", "0"]);
    const both = set({ status: "done", result: { winner: 0, score: [0, 0], how: "both-forfeit" } });
    expect([page.sideScore(both, 0), page.sideScore(both, 1)]).toEqual(["Forfeit", "Forfeit"]);
    expect([page.sideForfeited(both, 0), page.sideForfeited(played, 0)]).toEqual([true, false]);
    const called = set({ status: "ready", live: { phase: "setup", game: 1, score: [0, 0] } as BracketSet["live"] });
    expect(page.sideScore(called, 0)).toBe("");
    const going = set({ status: "ready", live: { phase: "playing", game: 2, score: [1, 0] } as BracketSet["live"] });
    expect([page.sideScore(going, 0), page.sideScore(going, 1)]).toEqual(["1", "0"]);
  });

  it("reads its tournament's code from the address, and nothing that is not one", () => {
    const at = (pathname: string, search = "", hash = "") => page.codeFromLocation({ pathname, search, hash });
    expect(at("/t/GKCLRV")).toBe("GKCLRV");
    expect(at("/t/gkclrv")).toBe("GKCLRV");
    expect(at("/t/", "?code=GKCLRV")).toBe("GKCLRV");
    expect(at("/t/", "", "#GKCLRV")).toBe("GKCLRV");
    for (const bad of ["/t/", "/t/AEIOUY", "/t/GKCL", "/t/GKCLRVX", "/t/tournament.js"]) {
      expect(at(bad), bad).toBeNull();
    }
    expect(page.profileHref("SARA#001")).toBe("/profile/sara-001");
  });

  it("shows the real bracket, or before the start the published one, and reads again while something can change", () => {
    const sets = double;
    expect(page.bracketOf({ bracket: { sets }, preview: null })).toEqual({ sets, order: null });
    expect(page.bracketOf({ bracket: null, preview: { sets, order: [4, 2, 9] } })).toEqual({ sets, order: [4, 2, 9] });
    expect(page.bracketOf({ bracket: null })).toBeNull();
    const view = (phase: string, states: string[]) => ({ phase, events: states.map((state) => ({ state })) });
    expect(page.pollSeconds(view("running", ["running"]))).toBe(15);
    expect(page.pollSeconds(view("check-in", ["check-in", "registration"]))).toBe(15);
    expect(page.pollSeconds(view("registration", ["registration"]))).toBe(60);
    expect(page.pollSeconds(view("complete", ["complete"]))).toBeNull();
    expect(page.pollSeconds(view("cancelled", ["registration"]))).toBeNull();
    expect(page.pollSeconds(null)).toBeNull();
    expect(page.lengthText({ bestOf: 3, finalsBestOf: 5, finalsFrom: 8 })).toBe("Bo3, Bo5 top 8");
    expect(page.lengthText({ bestOf: 3, finalsBestOf: 3, finalsFrom: 8 })).toBe("Bo3");
    expect(page.lengthText({ bestOf: 5, finalsBestOf: 5, finalsFrom: 0 })).toBe("Bo5");
  });
});
