import { describe, expect, it } from "vitest";

import catalog from "../../../../../server/config/games.json";
import { hiddenAfter, hiddenAfterGame, replayFilterGames, replayGamesOf, replayShown } from "./replay_game_chips";

type CatalogGame = { id: string; folder: string; codes?: string[] };
const key = (id: string) => {
  const g = (catalog.games as CatalogGame[]).find((x) => x.id === id)!;
  return `${g.folder}:${g.codes![0]}`;
};

describe("the Replays tabs' game chips (card 1298)", () => {
  it("has one chip per game the replays were played on, Project+ first", () => {
    expect(replayGamesOf([key("rex-0.5"), null, key("cobalt-1.35"), null, key("rex-0.5")])).toEqual([
      "pplus",
      "cobalt-1.35",
      "rex-0.5",
    ]);
    // An older release's replays (a retired entry) are its own, after the games the client can switch to.
    expect(replayGamesOf([key("cobalt-1.34"), key("rex-0.5"), key("cobalt-1.35")])).toEqual([
      "cobalt-1.35",
      "rex-0.5",
      "cobalt-1.34",
    ]);
    // A build no game names (REX and Raturdays share rex_) has no chip.
    expect(replayGamesOf([null, "rex_:00000000000000000000000000000000"])).toEqual(["pplus"]);
  });

  it("unticks and ticks a game, never the last one ticked", () => {
    const games = ["pplus", "cobalt-1.34", "rex-0.5"];
    expect(hiddenAfter(games, [], "rex-0.5")).toEqual(["rex-0.5"]);
    expect(hiddenAfter(games, ["rex-0.5"], "rex-0.5")).toEqual([]);
    expect(hiddenAfter(games, ["rex-0.5", "pplus"], "cobalt-1.34")).toEqual(["rex-0.5", "pplus"]);
    // A game left out in another folder doesn't count as ticked here.
    expect(hiddenAfter(["pplus", "rex-0.5"], ["cobalt-1.34", "rex-0.5"], "pplus")).toEqual(["cobalt-1.34", "rex-0.5"]);
  });

  it("always lists a replay of a build no game names", () => {
    expect(replayShown(key("cobalt-1.34"), ["cobalt-1.34"])).toBe(false);
    expect(replayShown(null, ["cobalt-1.34"])).toBe(true);
    expect(replayShown(null, ["pplus"])).toBe(false);
    expect(replayShown("rex_:00000000000000000000000000000000", ["rex-0.5", "rex-raturdays-1.2.0"])).toBe(true);
  });

  it("has one icon per game: a game's releases are one", () => {
    const games = replayFilterGames(["pplus", "cobalt-1.35", "rex-0.5", "cobalt-1.34"]);
    expect(games).toEqual([
      { shown: "pplus", ids: ["pplus"] },
      { shown: "cobalt-1.35", ids: ["cobalt-1.35", "cobalt-1.34"] },
      { shown: "rex-0.5", ids: ["rex-0.5"] },
    ]);
    // Only the older release's replays: shown as it, standing for both.
    expect(replayFilterGames(["pplus", "cobalt-1.34"])[1]).toEqual({
      shown: "cobalt-1.34",
      ids: ["cobalt-1.34", "cobalt-1.35"],
    });
  });

  it("leaves out or brings back every release of a game, never the last game ticked", () => {
    const games = replayFilterGames(["pplus", "cobalt-1.35", "cobalt-1.34"]);
    const [pplus, cobalt] = games;
    const hidden = hiddenAfterGame(games, [], cobalt);
    expect(hidden).toEqual(["cobalt-1.35", "cobalt-1.34"]);
    expect(replayShown(key("cobalt-1.34"), hidden)).toBe(false);
    expect(replayShown(key("cobalt-1.35"), hidden)).toBe(false);
    expect(hiddenAfterGame(games, hidden, cobalt)).toEqual([]);
    // P+ is the one ticked left: it stays.
    expect(hiddenAfterGame(games, hidden, pplus)).toEqual(hidden);
    // Another folder's game left out stays left out.
    expect(hiddenAfterGame(games, ["rex-0.5"], pplus)).toEqual(["rex-0.5", "pplus"]);
  });
});
