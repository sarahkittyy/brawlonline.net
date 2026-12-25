import type { GameRef } from "./game_stages";
import { isPPlus } from "./game_stages";
import { tablesOf } from "./games_table";

/**
 * Each plugin game's Special Versus box (docs/design/special-rules.md), as its own card has it: the box's eight rows
 * are the same bytes on every build, but a build's own code says what they do. Read off each card's
 * `pf/menu2/mu_menumain.pac` (MenuMain_en's msbin: lines 0-31 the words, 34 + 3 * row + value the descriptions),
 * 2026-12-08:
 * - Project+, and Project+ Ex until its card is read: P+'s box (Turbo, Regen, Meter, All-Star...).
 * - Cobalt 1.34: P+'s, but OTHER's first value is War ("KO players to steal their stocks!").
 * - REX 0.5, REX Raturdays TE 1.2.0 and R+: P+'s, but OTHER's first value is "Final Smash Meter".
 * - vBrawl V4: Brawl's own Special Brawl (no P+ special codes on its card): HEAD Flower / Bunny, STATUS Curry /
 *   Reflect, SPEED Slow / Fast, CAMERA Fixed / Angled; no stamina type, no frame control, no All-Star.
 * - Combo Mode 1.2.1 (2026-12-12): Brawl's own Special Brawl, as vBrawl's (its card has no P+ special codes: no hook
 *   at P+'s "Reflect is Bunny" word, so the game code's Build::pplusSpecial is off there too).
 *
 * A ruleset keeps P+'s names for the values (`common/rulesets.ts` SPECIAL_ROWS: the box's positions); these are only
 * the words a game shows for them.
 */

/** Whether a game plays P+'s Special Versus (its stamina types, Regen's frame control, All-Star). */
export function pplusSpecial(game: GameRef): boolean {
  return !BRAWL_SPECIAL.has(tableOf(game));
}

const BRAWL_SPECIAL = new Set(["vbrawl-v4", "combo-1.2.1"]);

/**
 * Whether a game has P+'s auto L-cancel and input assist (P+'s L-Cancel.asm, which turns the rules menu's SCORE
 * DISPLAY and DAMAGE GAUGE lines into them). vBrawl, Combo Mode and Brawl Minus have neither: their lines are Brawl's, rules of
 * their own (the rules' scoreDisplay and damageGauge; Build::lCancelRules), so a ruleset of theirs shows those two
 * switches instead.
 */
export function lCancelRules(game: GameRef): boolean {
  return !NO_L_CANCEL.has(tableOf(game));
}

const NO_L_CANCEL = new Set(["vbrawl-v4", "combo-1.2.1", "minus-5.1.5"]);

/**
 * Whether a game's rules menu has the MK stage clause in place of Brawl's damage gauge (vBrawl; the server's games.json
 * layout `mkClause`): a ruleset of it shows MK Stage Clause where Combo Mode's shows Damage gauge, and a new one starts
 * with it on, as its Ranked and its rooms' default play it.
 */
export function mkStageClause(game: GameRef): boolean {
  return MK_STAGE_CLAUSE.has(tableOf(game));
}

const MK_STAGE_CLAUSE = new Set(["vbrawl-v4"]);

/**
 * Whether a game's ITEM SWITCH is P+'s (common/items.ts): Turbo, the four settings after the items, and P+'s Very High,
 * Intense and Bomb Rain. vBrawl's is Brawl's own: 49 items, Superspicy Curry where P+ has Turbo, and no settings (its
 * card's `MenMainItem.<cell + 1>` icons, and no P+ item codes in its codeset, 2026-12-23). Combo Mode's card has P+'s 53.
 */
export function pplusItems(game: GameRef): boolean {
  return !BRAWL_ITEMS.has(tableOf(game));
}

const BRAWL_ITEMS = new Set(["vbrawl-v4"]);

/** Cobalt's releases (mm's ids): its OTHER 1 is War. */
const COBALT = new Set(["cobalt-1.34", "cobalt-1.35"]);

// (a release that takes another's tables: its entry's `tables` in mm's table)
const tableOf = (game: GameRef) => (game == null || isPPlus(game) ? "pplus" : tablesOf(game));

/** Brawl's own words for P+'s values (vBrawl's box). */
const BRAWL_VALUES: Record<string, string> = {
  element: "Flower",
  regen: "Bunny",
  turbo: "Curry",
  bunny: "Reflect",
  wild: "Slow",
  meter: "Fixed",
  "all-star": "Angled",
};

const BRAWL_HELP: Record<string, string> = {
  element: "Fight wearing a flower, building up damage.",
  regen: "Wear a Bunny Hood, boosting performance.",
  turbo: "Play with spicy, flaming curry breath!",
  bunny: "Play while reflecting all projectiles.",
  wild: "Play in slow motion!",
  meter: "Keep the camera from zooming or scrolling!",
  "all-star": "Fight with the camera tilted at a slight angle.",
};

const BRAWL_ROWS: Record<string, string> = { attack: "Head", other: "Camera" };

/** A game's own word for one of P+'s values, or undefined where it is P+'s. */
export function gameSpecialValue(game: GameRef, value: string): string | undefined {
  const t = tableOf(game);
  if (BRAWL_SPECIAL.has(t)) {
    return BRAWL_VALUES[value];
  }
  if (value === "meter") {
    if (COBALT.has(t)) {
      return "War";
    }
    if (t === "rex-0.5" || t === "rex-raturdays-1.2.0" || t === "rplus") {
      return "Final Smash Meter";
    }
  }
  return undefined;
}

/** A game's own description of one of P+'s values, or undefined where it is P+'s. */
export function gameSpecialHelp(game: GameRef, value: string): string | undefined {
  const t = tableOf(game);
  if (BRAWL_SPECIAL.has(t)) {
    return BRAWL_HELP[value];
  }
  if (value === "meter") {
    if (COBALT.has(t)) {
      return "KO players to steal their stocks!";
    }
    if (t === "rex-0.5" || t === "rex-raturdays-1.2.0" || t === "rplus") {
      return "Fill your meter to unleash Final Smashes!";
    }
  }
  return undefined;
}

/** A game's own name for one of P+'s rows, or undefined where it is P+'s. */
export function gameSpecialRow(game: GameRef, row: string): string | undefined {
  return BRAWL_SPECIAL.has(tableOf(game)) ? BRAWL_ROWS[row] : undefined;
}
