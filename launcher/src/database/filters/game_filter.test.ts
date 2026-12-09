import { gameFilterOf } from "@common/game_stages";
import { initTestDb } from "@database/tests/init_test_db";
import type { Kysely } from "kysely";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import catalog from "../../../../server/config/games.json";
import type { Database as DatabaseSchema } from "../schema";
import { applyFilters } from "./apply";

type CatalogGame = { id: string; folder: string; codes?: string[] };
const GAMES = catalog.games as CatalogGame[];
const key = (id: string, i = 0) => {
  const g = GAMES.find((x) => x.id === id)!;
  return `${g.folder}:${g.codes![i]}`;
};

describe("Game filter", () => {
  let db: Kysely<DatabaseSchema>;

  // Each file is named for the game it was played on.
  const files: [string, string | null][] = [
    ["old-pplus", null],
    ["pplus", "Project+:0123456789abcdef0123456789abcdef"],
    ["cobalt", key("cobalt-1.35")],
    ["cobalt-offline", key("cobalt-1.35", 1)],
    ["cobalt-1.34", key("cobalt-1.34")],
    ["cobalt-older", "Cobalt:00000000000000000000000000000000"],
    ["pex", key("pex-1.8")],
    ["pex-older", "P+Ex:00000000000000000000000000000000"],
    ["rex", key("rex-0.5")],
    ["raturdays", key("rex-raturdays-1.2.0")],
    ["rex-older", "rex_:00000000000000000000000000000000"],
  ];

  beforeEach(async () => {
    db = await initTestDb();
    for (const [name, build] of files) {
      const { _id } = await db
        .insertInto("file")
        .values({ name, folder: "/test", size_bytes: 1, birth_time: null })
        .returning("_id")
        .executeTakeFirstOrThrow();
      await db.insertInto("game").values({ file_id: _id, game_build: build }).execute();
    }
  });

  afterEach(async () => {
    await db.destroy();
  });

  const listed = async (games: string[]) => {
    const query = applyFilters(db.selectFrom("file").innerJoin("game", "game.file_id", "file._id"), [
      gameFilterOf(games),
    ]);
    return (await query.select("file.name").execute()).map((r) => r.name).sort();
  };

  it("lists Project+'s replays, with those from before builds were recorded", async () => {
    expect(await listed(["pplus"])).toEqual(["old-pplus", "pplus"]);
  });

  it("lists a mod's replays of every boot file, and its other releases when its folder is its own", async () => {
    expect(await listed(["cobalt-1.35"])).toEqual(["cobalt", "cobalt-offline"]);
    expect(await listed(["pex-1.8"])).toEqual(["pex", "pex-older"]);
  });

  it("keeps a mod's releases in mm's table apart (Cobalt 1.34, retired)", async () => {
    expect(await listed(["cobalt-1.34"])).toEqual(["cobalt-1.34"]);
  });

  it("keeps two games of one folder apart (REX and Raturdays: rex_)", async () => {
    expect(await listed(["rex-0.5"])).toEqual(["rex"]);
    expect(await listed(["rex-raturdays-1.2.0"])).toEqual(["raturdays"]);
  });

  it("lists several games' replays at once", async () => {
    expect(await listed(["pplus", "rex-0.5"])).toEqual(["old-pplus", "pplus", "rex"]);
  });

  it("leaves a game's replays out when negated", async () => {
    const query = applyFilters(db.selectFrom("file").innerJoin("game", "game.file_id", "file._id"), [
      { ...gameFilterOf(["cobalt-1.35", "rex-0.5"]), negate: true },
    ]);
    const names = (await query.select("file.name").execute()).map((r) => r.name).sort();
    expect(names).toEqual([
      "cobalt-1.34",
      "cobalt-older",
      "old-pplus",
      "pex",
      "pex-older",
      "pplus",
      "raturdays",
      "rex-older",
    ]);
  });

  it("lists nothing for a game no replay is of", async () => {
    expect(await listed(["vbrawl-v4"])).toEqual([]);
    expect(await listed(["no-such-game"])).toEqual([]);
  });
});
