import type { ModBuild } from "@dolphin/mods/types";
import { describe, expect, it } from "vitest";

import { gameArtSources, gameTdbCoverUrl, isPlayersOwn } from "./game_art";
import type { GameItem } from "./game_items";

const item = (over: Partial<GameItem> = {}): GameItem => ({
  key: "game:tvc",
  name: "TvC",
  pplus: false,
  inQueue: 0,
  inGame: 0,
  starred: false,
  lastPlayed: 0,
  ...over,
});
const disc = (gameId: string) => ({ build: { id: "tvc", gameId } as ModBuild });
const COVERS = "https://brawlonline.net/downloads/games/covers/";

describe("gameArtSources", () => {
  it("tries our cover, then GameTDB's", () => {
    expect(gameArtSources(item(disc("STKE08")), COVERS).map((s) => s.url)).toEqual([
      `${COVERS}STKE08.png`,
      "https://art.gametdb.com/wii/cover/US/STKE08.png",
    ]);
  });

  it("asks GameTDB alone without a store", () => {
    expect(gameArtSources(item(disc("STKE08")), null)).toEqual([
      { url: "https://art.gametdb.com/wii/cover/US/STKE08.png", cover: true },
    ]);
  });

  it("keeps the catalog's picture and Project+'s logo first and alone", () => {
    const art = { url: "https://x/art/rex.png", cover: false };
    expect(gameArtSources(item({ ...disc("RSBE01"), art }), COVERS)).toEqual([art]);
    expect(gameArtSources(item({ ...disc("RSBE01"), pplus: true }), COVERS)).toHaveLength(1);
  });

  it("has none without a game ID", () => {
    expect(gameArtSources(item(), COVERS)).toEqual([]);
    expect(gameArtSources(item(disc("bad")), COVERS)).toEqual([]);
  });
});

describe("gameTdbCoverUrl", () => {
  it("picks the region's folder", () => {
    expect(gameTdbCoverUrl("STKJ08")).toContain("/JA/");
    expect(gameTdbCoverUrl("RSBP01")).toContain("/EN/");
    expect(gameTdbCoverUrl("RSBK01")).toContain("/KO/");
    expect(gameTdbCoverUrl("GALE01")).toContain("/US/");
  });
});

describe("isPlayersOwn", () => {
  it("is a game the player added, not a built-in game or a catalog download", () => {
    expect(isPlayersOwn(item({ build: { id: "rat" } as ModBuild }))).toBe(true);
    expect(isPlayersOwn(item({ build: { id: "pplus", builtIn: true } as ModBuild }))).toBe(false);
    expect(isPlayersOwn(item({ build: { id: "rat", builtIn: true, catalogId: "rex-raturdays-te" } as ModBuild }))).toBe(
      false,
    );
    expect(isPlayersOwn(item())).toBe(false);
  });
});
