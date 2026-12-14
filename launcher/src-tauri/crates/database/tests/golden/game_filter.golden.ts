/* eslint-disable */
/**
 * What filters/game_filter.test.ts takes from outside the database: the builds its replays are of
 * (from server/config/games.json) and the filter `gameFilterOf` (@common/game_stages) makes for
 * each list of games the cases ask for.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/game_filter.golden.ts
 *
 * Writes game_filter.json here.
 */
import fs from "fs";
import path from "path";

import { gameFilterOf } from "@common/game_stages";

import { goldenDir, launcher } from "./support";

type CatalogGame = { id: string; folder: string; codes?: string[] };
const catalog = JSON.parse(fs.readFileSync(path.join(launcher, "..", "server", "config", "games.json"), "utf8"));
const GAMES = catalog.games as CatalogGame[];
const key = (id: string, i = 0) => {
  const g = GAMES.find((x) => x.id === id)!;
  return `${g.folder}:${g.codes![i]}`;
};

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

const lists = [
  ["pplus"],
  ["cobalt-1.35"],
  ["pex-1.8"],
  ["cobalt-1.34"],
  ["rex-0.5"],
  ["rex-raturdays-1.2.0"],
  ["pplus", "rex-0.5"],
  ["cobalt-1.35", "rex-0.5"],
  ["vbrawl-v4"],
  ["no-such-game"],
];

const filters: Record<string, unknown> = {};
for (const games of lists) {
  filters[games.join(",")] = gameFilterOf(games);
}
fs.writeFileSync(path.join(goldenDir, "game_filter.json"), JSON.stringify({ files, filters }, null, 1) + "\n");
console.log(`game_filter.json: ${files.length} files, ${lists.length} filters`);
