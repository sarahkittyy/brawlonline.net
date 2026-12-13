import { describe, expect, it } from "vitest";

import catalog from "../../../server/config/games.json";
import {
  gameHiddenStages,
  gameKnownStages,
  gameOfBuild,
  gameStageInfo,
  gameStagePages,
  gameStages,
  knowsGameStages,
} from "./game_stages";
import { PPLUS_STAGES } from "./stages";

type CatalogGame = {
  id: string;
  folder: string;
  codes?: string[];
  starters?: number[];
  counterpicks?: number[];
  rulesets?: Record<string, { stages: number[] }>;
};
const GAMES = catalog.games as CatalogGame[];
const sorted = (list: number[]) => [...list].sort((a, b) => a - b);

describe("game stages", () => {
  it("has P+'s table for Project+ and for no game", () => {
    expect(gameStages("pplus")).toBe(PPLUS_STAGES);
    expect(gameStages("")).toBe(PPLUS_STAGES);
    expect(gameStageInfo(undefined, 0x07)?.name).toBe("Kongo Jungle");
    // An unknown build's game (gameOfBuild: null) is no game's.
    expect(gameStages(null)).toEqual([]);
    expect(gameStageInfo(null, 0x07)).toBeUndefined();
  });

  it("names a mod's stage by its own stage select, not P+'s", () => {
    expect(gameStageInfo("cobalt-1.34", 0x07)?.name).toBe("Dive to the Heart");
    expect(gameStageInfo("cobalt-1.34", 0x4a)?.name).toBe("Radical Highway");
    // A release's own names: Cobalt 1.35 renamed two (0x52 is a new stage in Venom's slot).
    expect(gameStageInfo("cobalt-1.34", 0x52)?.name).toBe("Venom");
    expect(gameStageInfo("cobalt-1.35", 0x52)?.name).toBe("Velvet Room");
    expect(gameStageInfo("cobalt-1.35", 0x29)?.name).toBe("Entrance");
    expect(gameStageInfo("cobalt-1.35", 0x07)?.name).toBe("Dive to the Heart");
    // Off Cobalt 1.35's own stage select (Switch00.rss), still one of its stages (its other presets have it).
    expect(gameStageInfo("cobalt-1.35", 0x41)?.name).toBe("Luigi Circuit");
    expect(gameStages("cobalt-1.35").some((s) => s.id === 0x41)).toBe(false);
    expect(gameKnownStages("cobalt-1.35").some((s) => s.id === 0x41)).toBe(true);
    expect(gameStageInfo("rex-0.5", 0x07)?.name).toBe("Fountain of Dreams");
    expect(gameStageInfo("rex-0.5", 0x79)?.name).toBe("Metal Cavern");
    expect(gameStageInfo("rex-raturdays-1.2.0", 0x07)?.name).toBe("Q*bert");
    expect(gameStageInfo("vbrawl-v4", 0x09)?.name).toBe("Pirate Ship");
    expect(gameStageInfo("vbrawl-v4", 0x05)?.name).toBe("Mushroomy Kingdom");
  });

  it("has every stage once, with an icon each, in each game's table", () => {
    const sizes: Record<string, number> = {
      "cobalt-1.34": 61,
      "cobalt-1.35": 60,
      "rex-0.5": 111,
      "rex-raturdays-1.2.0": 20,
      "vbrawl-v4": 41,
    };
    for (const [game, size] of Object.entries(sizes)) {
      const list = gameStages(game);
      expect(list, game).toHaveLength(size);
      expect(new Set(list.map((s) => s.id)).size, game).toBe(size);
      expect(new Set(list.map((s) => s.icon)).size, game).toBe(size);
      expect(new Set(list.map((s) => s.name)).size, game).toBe(size);
    }
  });

  it("knows every stage of every game's lists in mm's games table", () => {
    for (const g of GAMES) {
      const ids = [
        ...(g.starters ?? []),
        ...(g.counterpicks ?? []),
        ...Object.values(g.rulesets ?? {}).flatMap((r) => r.stages),
      ];
      for (const id of ids) {
        expect(gameStageInfo(g.id, id), `${g.id} 0x${id.toString(16)}`).toBeDefined();
      }
    }
  });

  it("has Cobalt 1.35's own stage select, its Switch00.rss: 27 and 33 in Cobalt's order", () => {
    const pages = gameStagePages("cobalt-1.35")!;
    expect(pages.map((p) => p.length)).toEqual([27, 33]);
    expect(gameStageInfo("cobalt-1.35", pages[0][0])?.name).toBe("Midair Stadium");
    expect(gameStageInfo("cobalt-1.35", pages[1][0])?.name).toBe("Rumble Falls");
    expect(gameStageInfo("cobalt-1.35", pages[1][32])?.name).toBe("Training Room");
    expect(gameStagePages("cobalt-1.34")!.map((p) => p.length)).toEqual([21, 21, 19]);
  });

  it("takes Combo Mode's The Pit off its stage select, keeping its name and icon", () => {
    expect(gameHiddenStages("combo-1.2.1")).toEqual([0x45]);
    expect(gameHiddenStages("pplus")).toEqual([]);
    expect(gameHiddenStages("cobalt-1.35")).toEqual([]);
    expect(gameStages("combo-1.2.1").some((s) => s.id === 0x45)).toBe(false);
    expect(gameStagePages("combo-1.2.1")!.map((p) => p.length)).toEqual([13, 14, 21]);
    expect(gameStagePages("combo-1.2.1")!.flat()).not.toContain(0x45);
    expect(gameStageInfo("combo-1.2.1", 0x45)?.name).toBe("The Pit");
    expect(gameKnownStages("combo-1.2.1").some((s) => s.id === 0x45)).toBe(true);
    // mm's games table has the same stage select.
    const combo = GAMES.find((g) => g.id === "combo-1.2.1") as CatalogGame & { stageSelect: number[] };
    expect(sorted(combo.stageSelect)).toEqual(sorted(gameStagePages("combo-1.2.1")!.flat()));
  });

  it("knows no stages of a game it has no table for", () => {
    expect(knowsGameStages("some-new-mod")).toBe(false);
    expect(gameStages("some-new-mod")).toEqual([]);
    expect(gameStageInfo("some-new-mod", 0x01)).toBeUndefined();
  });

  it("finds a recording's game by its build", () => {
    expect(gameOfBuild(null)).toBe("pplus");
    expect(gameOfBuild("")).toBe("pplus");
    expect(gameOfBuild("Project+:0123")).toBe("pplus");
    for (const g of GAMES.slice(1)) {
      for (const code of g.codes ?? []) {
        expect(gameOfBuild(`${g.folder}:${code}`)).toBe(g.id);
      }
    }
    // Another release of a mod whose folder is its own: P+ Ex's.
    expect(gameOfBuild("P+Ex:00000000000000000000000000000000")).toBe("pex-1.8");
    // Cobalt's folder has two releases in the table (1.34 retired): an unlisted one is neither.
    expect(gameOfBuild("Cobalt:00000000000000000000000000000000")).toBeNull();
    // REX and Raturdays share rex_: an unlisted release of either is neither.
    expect(gameOfBuild("rex_:00000000000000000000000000000000")).toBeNull();
    expect(gameOfBuild("SomeMod:00000000000000000000000000000000")).toBeNull();
  });
});
