import { describe, expect, it } from "vitest";

import catalog from "../../../../../server/config/games.json";
import {
  filterGamesWithPicked,
  gamePicked,
  pickedAfterGame,
  replayFilterGames,
  replayGamesOf,
  replayShown,
} from "./replay_game_chips";

type CatalogGame = { id: string; folder: string; codes?: string[] };
const key = (id: string) => {
  const g = (catalog.games as CatalogGame[]).find((x) => x.id === id)!;
  return `${g.folder}:${g.codes![0]}`;
};

describe("the Replays tabs' game chips (card 1298)", () => {
  it("has one chip per game the replays were played on, Project+ first", () => {
    expect(replayGamesOf([key("rex-0.5"), null, key("cobalt-1.35.2"), null, key("rex-0.5")])).toEqual([
      "pplus",
      "cobalt-1.35.2",
      "rex-0.5",
    ]);
    // An older release's replays (a retired entry) are its own, after the games the client can switch to.
    expect(replayGamesOf([key("cobalt-1.34"), key("rex-0.5"), key("cobalt-1.35.2")])).toEqual([
      "cobalt-1.35.2",
      "rex-0.5",
      "cobalt-1.34",
    ]);
    // A build no game names (REX and Raturdays share rex_) has no chip.
    expect(replayGamesOf([null, "rex_:00000000000000000000000000000000"])).toEqual(["pplus"]);
  });

  it("lists every replay with no game picked, else only the picked games' (no build no game names)", () => {
    expect(replayShown(key("cobalt-1.34"), [])).toBe(true);
    expect(replayShown(null, [])).toBe(true);
    expect(replayShown("rex_:00000000000000000000000000000000", [])).toBe(true);
    expect(replayShown(key("cobalt-1.34"), ["cobalt-1.34"])).toBe(true);
    expect(replayShown(null, ["cobalt-1.34"])).toBe(false);
    expect(replayShown(null, ["pplus"])).toBe(true);
    expect(replayShown("rex_:00000000000000000000000000000000", ["rex-0.5", "rex-raturdays-1.2.0"])).toBe(false);
  });

  it("has one icon per game: a game's releases are one", () => {
    const games = replayFilterGames(["pplus", "cobalt-1.35.2", "rex-0.5", "cobalt-1.34"]);
    expect(games).toEqual([
      { shown: "pplus", ids: ["pplus"] },
      { shown: "cobalt-1.35.2", ids: ["cobalt-1.35.2", "cobalt-1.35", "cobalt-1.34"] },
      { shown: "rex-0.5", ids: ["rex-0.5"] },
    ]);
    // Only the older release's replays: shown as it, standing for both.
    expect(replayFilterGames(["pplus", "cobalt-1.34"])[1]).toEqual({
      shown: "cobalt-1.34",
      ids: ["cobalt-1.34", "cobalt-1.35.2", "cobalt-1.35"],
    });
  });

  it("picks or unpicks every release of a game, several games too", () => {
    const games = replayFilterGames(["pplus", "cobalt-1.35.2", "cobalt-1.34"]);
    const [pplus, cobalt] = games;
    const picked = pickedAfterGame([], cobalt);
    expect(picked).toEqual(["cobalt-1.35.2", "cobalt-1.35", "cobalt-1.34"]);
    expect(gamePicked(picked, cobalt)).toBe(true);
    expect(gamePicked(picked, pplus)).toBe(false);
    expect(replayShown(key("cobalt-1.34"), picked)).toBe(true);
    expect(replayShown(key("cobalt-1.35.2"), picked)).toBe(true);
    expect(replayShown(null, picked)).toBe(false);
    expect(pickedAfterGame(picked, pplus)).toEqual(["cobalt-1.35.2", "cobalt-1.35", "cobalt-1.34", "pplus"]);
    expect(pickedAfterGame(picked, cobalt)).toEqual([]);
  });

  it("keeps a picked game's icon when the tab has none of its replays", () => {
    expect(filterGamesWithPicked(["pplus", "rex-0.5"], ["cobalt-1.35.2", "cobalt-1.35", "cobalt-1.34"])).toEqual([
      { shown: "pplus", ids: ["pplus"] },
      { shown: "cobalt-1.35.2", ids: ["cobalt-1.35.2", "cobalt-1.35", "cobalt-1.34"] },
      { shown: "rex-0.5", ids: ["rex-0.5"] },
    ]);
    // A picked game the tab has replays of is its icon once.
    expect(filterGamesWithPicked(["pplus", "cobalt-1.34"], ["cobalt-1.35.2", "cobalt-1.35", "cobalt-1.34"])).toEqual([
      { shown: "pplus", ids: ["pplus"] },
      { shown: "cobalt-1.34", ids: ["cobalt-1.34", "cobalt-1.35.2", "cobalt-1.35"] },
    ]);
  });
});
