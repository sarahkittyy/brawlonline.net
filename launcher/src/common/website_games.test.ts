import { expect, it } from "vitest";

import catalog from "../../../server/config/games.json";
import {
  gameSpecialRow,
  gameSpecialValue,
  lCancelRules,
  mkStageClause,
  pplusItems,
  pplusSpecial,
} from "./game_special";
import { gameKnownStages, knowsGameStages } from "./game_stages";
import { tablesOf } from "./games_table";
import { gameItemName, ITEM_SWITCH_ITEMS } from "./items";
import { SPECIAL_ROWS } from "./rulesets";

/** The words that a game has of its own, by key. */
function words<K extends string | number>(keys: readonly K[], word: (key: K) => string | undefined) {
  return Object.fromEntries(keys.map((key) => [key, word(key)]).filter(([, w]) => w !== undefined));
}

/**
 * website/r/games.js: what the website's ruleset page (brawlonline.net/r/<code>) shows of each game, from the launcher's
 * tables, by the id whose tables they are (GET /v1/games names it for a release that uses another's).
 */
function websiteGames(): string {
  const ids = catalog.games.map((g) => g.id).filter((id) => tablesOf(id) === id && knowsGameStages(id));
  const entries = ids.map((id) => {
    const stages = [...gameKnownStages(id)].sort((a, b) => a.id - b.id);
    const rows = {
      lCancelRules: lCancelRules(id),
      mkStageClause: mkStageClause(id),
      pplusItems: pplusItems(id),
      items: words(
        ITEM_SWITCH_ITEMS.map((e) => e.bit),
        (bit) => gameItemName(id, bit),
      ),
      pplusSpecial: pplusSpecial(id),
      specialRows: words(
        SPECIAL_ROWS.map((r) => r.key),
        (key) => gameSpecialRow(id, key),
      ),
      specialValues: words(
        SPECIAL_ROWS.flatMap((r): string[] => [...r.values]),
        (value) => gameSpecialValue(id, value),
      ),
      stages: Object.fromEntries(stages.map((s) => [s.id, s.name])),
    };
    return `  ${JSON.stringify(id)}: ${JSON.stringify(rows, null, 2).replace(/\n/g, "\n  ")},\n`;
  });
  return [
    "// Each game's stage names, items and Special words, for ruleset.js. Written from the launcher's tables by\n",
    "// launcher/src/common/website_games.test.ts; don't edit it: `npx vitest --run website_games -u` in launcher/.\n",
    `"use strict";\n\nwindow.BrawlOnlineGames = {\n${entries.join("")}};\n`,
  ].join("");
}

it("the website's ruleset page has the launcher's tables (website/r/games.js; update it with -u)", async () => {
  await expect(websiteGames()).toMatchFileSnapshot("../../../website/r/games.js");
});
