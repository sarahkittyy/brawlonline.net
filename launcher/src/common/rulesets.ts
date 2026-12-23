/**
 * Rulesets (docs/rulesets-protocol.md): the page's side of `common::rules::Ruleset`
 * (server/crates/common/src/rules.rs). The same JSON, defaults and checks, so the Rulesets page
 * can say what is wrong before publishing; the server checks again and has the last word.
 */

import { mkStageClause as gameMkStageClause } from "./game_special";
import { gameAutoLCancel, gameCompetitiveLists, gameHazards, gameStageInfo, HAZARDS_NONE } from "./game_stages";

export type RuleStyle = "time" | "stock" | "coin";
export type RulePause = "normal" | "hold";
/**
 * Without a set: `loser-picks` (game 1 random, then the loser picks any stage; the list only feeds random stages),
 * `loser-picks-list` (the same, held to the list), `strike` (every game struck from the starters), `random` (every
 * game) or `anyone-picks` (every player picks at once, game 1 too, seeing each other's cursors; the first pick plays).
 */
export type StageChoice = "loser-picks" | "loser-picks-list" | "strike" | "random" | "anyone-picks";

/**
 * P+'s Special Versus box (docs/design/special-rules.md): its rows in the box's order, each OFF or one of its two
 * values (`common::rules::SpecialRules`, the set rule's +0x18..+0x1F).
 */
export const SPECIAL_ROWS = [
  { key: "stamina", values: ["300", "stamina"] },
  { key: "size", values: ["mega", "mini"] },
  { key: "attack", values: ["element", "regen"] },
  { key: "body", values: ["metal", "clear"] },
  { key: "status", values: ["turbo", "bunny"] },
  { key: "gravity", values: ["light", "heavy"] },
  { key: "speed", values: ["wild", "fast"] },
  { key: "other", values: ["meter", "all-star"] },
] as const;
export type SpecialRow = (typeof SPECIAL_ROWS)[number]["key"];
/** The rows that are on, by name (a row that is off is left out, as the server writes it). */
export type SpecialRules = Partial<Record<SpecialRow, string>>;

/** `common::rules::MatchRules`. */
export type MatchRules = {
  style: RuleStyle;
  /** 1-99. */
  stocks: number;
  /** 0-99 (0: no limit) for stock; 1-99 for time and coin. */
  timeMinutes: number;
  /** 0.5-2.0 in steps of 0.1. */
  damageRatio: number;
  teamAttack: boolean;
  pause: RulePause;
  /** 0 none, 1 low, 2 medium, 3 high, then P+'s 4 very high, 5 intense, 6 bomb rain. */
  itemFrequency: number;
  /** The item switch screen's 8 bytes. */
  itemSwitch: number[];
  /** Stage hazards, for every stage but `hazardStages` (the editor's "Stage hazards (default)"). */
  hazards: boolean;
  /**
   * The stages whose hazards are the other way from `hazards`: at most MAX_HAZARD_STAGES, each once. The server writes
   * it only when not empty, so older rulesets (and their hashes) stay the same.
   */
  hazardStages?: number[];
  autoLCancel: boolean;
  inputAssist: boolean;
  /**
   * Brawl's SCORE DISPLAY and DAMAGE GAUGE, where a game has them in place of auto L-cancel and input assist (vBrawl,
   * Combo Mode: game_special.ts lCancelRules). The server writes each only when not Brawl's default (score display
   * off, damage gauge on), so older rulesets (and their hashes) stay the same.
   */
  scoreDisplay?: boolean;
  damageGauge?: boolean;
  /**
   * The MK stage clause (vBrawl's, in its DAMAGE GAUGE line: game_special.ts mkStageClause): in a set's game (or a
   * struck game) where one side plays Meta Knight and the other has none, the other picks any of the ruleset's stages,
   * with no strikes, bans or DSR. The server writes it only when on.
   */
  mkStageClause?: boolean;
  /**
   * The Ice Climbers clause (vBrawl's Ranked: game_special.ts mkStageClause's games): in a set's game where one side
   * plays Ice Climbers and the other has none, Final Destination is never played and the Ice Climbers side's first
   * strike or ban goes to it. The server writes it only when on.
   */
  icsFdClause?: boolean;
  /**
   * The ledge grab limit (0 none): at a stock match's time-out, a player (or a team, by either player) that grabbed the
   * ledge more times than this loses to one that did not; nothing else. The server writes it only when not 0.
   */
  ledgeGrabLimit?: number;
  /**
   * P+'s STOCK CONTROL: each player picks their own stock count on their panel's STOCKS box (none picked: `stocks`).
   * Stock matches only. The server writes it only when on, so older rulesets (and their hashes) stay the same.
   */
  stockControl?: boolean;
  /**
   * P+'s Special Versus box: the rows that are on. Not written while every row is off, so older rulesets (and their
   * hashes) stay the same and an older launcher or game refuses rules that use it.
   */
  special?: SpecialRules;
  /** P+'s STAMINA TYPE 1-5 (blast zones and knockback), with `special.stamina` "stamina" only; 1 is not written. */
  staminaType?: number;
};

export type StageLists = {
  /** Game 1 of a set (and every `strike` game) strikes from these. */
  starters: number[];
  /** The extra stages of games 2+ (none of the starters). */
  counterpicks: number[];
};

/** `common::rules::Ruleset`. */
export type Ruleset = {
  format: number;
  name: string;
  /** Assigned when published; 0 in drafts and files. */
  version: number;
  /** The publisher, filled by the server. */
  by: string;
  rules: MatchRules;
  stages: StageLists;
  /**
   * 0 (no set), 3, 5 or 7. A ruleset is for any room: a set (and striking) applies when the room makes two sides
   * (1v1, or two teams of two); otherwise the room plays single games on a random stage from the lists.
   */
  bestOf: number;
  stageChoice: StageChoice;
  /**
   * P+'s alternate stages: every stage pick (a loser's, a set's counterpick) plays the layout the picker's held L, R or
   * Z selects; off, every stage on its normal layout. Only with a pick (`picksUsed`). The server writes it only when
   * on, so older rulesets (and their hashes) stay the same.
   */
  alternateStages?: boolean;
  strikes: number[];
  bans: number;
  dsr: boolean;
  /**
   * The game whose stage ids it holds: mm's id of a mod of P+ (`cobalt-1.34`); absent or empty for Project+. A stage id
   * names another stage on another build, so a room plays only rulesets of its own game. The server writes it only
   * when set (`common::rules::Ruleset::game`).
   */
  game?: string;
};

export const RULESET_FORMAT = 1;
export const MAX_RULESET_NAME_LEN = 32;
export const MAX_BANS = 3;
/** P+'s item frequencies (`common::rules::MAX_ITEM_FREQUENCY`): Brawl's four, then very high, intense, bomb rain. */
export const MAX_ITEM_FREQUENCY = 6;
/** P+'s stamina types (`common::rules::STAMINA_TYPES`). */
export const STAMINA_TYPES = 5;
/** The most stages whose hazards can differ from the default (the game keeps 8: `common::rules::MAX_HAZARD_STAGES`). */
export const MAX_HAZARD_STAGES = 8;
export const BEST_OF_CHOICES = [0, 3, 5, 7] as const;

/** P+ v3.2's item switch after a fresh boot: Stage Items and EX Items on. */
export const PPLUS_ITEM_SWITCH = [0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

/**
 * Our default item switch: P+'s with Stage Items off (the user's decision, 2026-10-13), so a ruleset
 * that turns an item or two on does not also get the stages' items. EX Items stays on.
 */
export const DEFAULT_ITEM_SWITCH = [0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

/** P+ v3.2's legal stages (srStageKind) with their names, in the order the editor lists them. */
export const PPLUS_LEGAL_STAGES: readonly { id: number; name: string }[] = [
  { id: 0x01, name: "Battlefield" },
  { id: 0x02, name: "Final Destination" },
  { id: 0x21, name: "Smashville" },
  { id: 0x2d, name: "Dream Land" },
  { id: 0x2e, name: "Pokémon Stadium 2" },
  { id: 0x1f, name: "Fountain of Dreams" },
  { id: 0x23, name: "Green Hill Zone" },
  { id: 0x0d, name: "Yoshi's Island" },
  { id: 0x03, name: "Delfino's Secret" },
  { id: 0x0c, name: "Frigate Husk" },
  { id: 0x04, name: "Luigi's Mansion" },
  { id: 0x05, name: "Metal Cavern" },
  { id: 0x06, name: "Bowser's Castle" },
  { id: 0x09, name: "Temple of Time" },
  { id: 0x1c, name: "Wario Land" },
];

/**
 * Ranked's starters, the default ruleset's (the user's list, 2026-10-12): Battlefield, Luigi's
 * Mansion, Temple of Time, Smashville, Pokémon Stadium 2.
 */
export const PPLUS_STARTERS = [0x01, 0x04, 0x09, 0x21, 0x2e];

/**
 * Ranked's counterpicks, the default ruleset's: Frigate Husk, Fountain of Dreams, Green Hill Zone,
 * Dream Land. Unranked draws its random stages from all nine and Final Destination, Metal Cavern,
 * Bowser's Castle, Yoshi's Island and Wario Land; Direct picks any stage.
 */
export const PPLUS_COUNTERPICKS = [0x0c, 0x1f, 0x23, 0x2d];

/** A stage's name in its game's stage select (none: Project+'s), or its number for a stage the launcher doesn't know. */
export function stageName(id: number, game?: string): string {
  return gameStageInfo(game, id)?.name ?? `Stage ${id}`;
}

export function defaultMatchRules(): MatchRules {
  return {
    style: "stock",
    stocks: 4,
    timeMinutes: 8,
    damageRatio: 1.0,
    teamAttack: true,
    pause: "normal",
    itemFrequency: 0,
    itemSwitch: [...DEFAULT_ITEM_SWITCH],
    // Off by default (the user's decision, 2026-10-12), as the server's MatchRules::default.
    hazards: false,
    hazardStages: [],
    autoLCancel: false,
    inputAssist: false,
    scoreDisplay: false,
    damageGauge: true,
    mkStageClause: false,
    icsFdClause: false,
    ledgeGrabLimit: 0,
    stockControl: false,
    special: {},
    staminaType: 1,
  };
}

/** The rows of `special` that are on, keyed by row (an unknown or "off" value dropped). */
export function specialOn(special: SpecialRules | undefined): SpecialRules {
  const out: SpecialRules = {};
  for (const row of SPECIAL_ROWS) {
    const v = special?.[row.key];
    if (v && (row.values as readonly string[]).includes(v)) {
      out[row.key] = v;
    }
  }
  return out;
}

/** Whether stage `id` plays with its hazards (`MatchRules::hazards_on`). */
export function hazardsOn(m: MatchRules, id: number): boolean {
  return m.hazards !== (m.hazardStages ?? []).includes(id);
}

/** Stage `id`'s hazards the other way: in or out of `hazardStages` (kept sorted). */
export function withStageHazards(m: MatchRules, id: number): MatchRules {
  const list = m.hazardStages ?? [];
  const hazardStages = list.includes(id) ? list.filter((s) => s !== id) : [...list, id].sort((a, b) => a - b);
  return { ...m, hazardStages };
}

/**
 * The stages whose hazards a new ruleset has the other way from its default (off): Fountain of Dreams, as Unranked,
 * Ranked and Direct play it (server config/rulesets.json, the user's, 2026-10-26).
 */
export const NEW_RULESET_HAZARD_STAGES = [0x1f];

/**
 * What New ruleset starts from: P+ default with Fountain of Dreams' hazards on (2026-10-27: a new ruleset showed them
 * off). Only here, not in `defaultRuleset`: that is also the value of
 * a missing key, and every published ruleset without `hazardStages` must keep playing FoD without hazards.
 */
export function newRuleset(game?: string): Ruleset {
  const r = defaultRuleset();
  // A mod's: its own game, starting from mm's lists of it (card 1298).
  const lists = gameCompetitiveLists(game);
  if (game && lists) {
    return {
      ...r,
      name: "",
      game,
      stages: { starters: lists.starters, counterpicks: lists.counterpicks },
      // (a game whose stages always play their hazards has them on: game_stages.ts gameHazards)
      rules: {
        ...r.rules,
        hazards: gameHazards(game) === HAZARDS_NONE || r.rules.hazards,
        hazardStages: lists.hazardStages,
        // (Cobalt plays auto L-cancel on by default: mm's rules of it)
        autoLCancel: gameAutoLCancel(game),
        // (vBrawl's Ranked and rooms play the MK stage clause)
        mkStageClause: gameMkStageClause(game),
        // (and its Ranked the Ice Climbers clause and a ledge grab limit of 30)
        icsFdClause: gameMkStageClause(game),
        ledgeGrabLimit: gameMkStageClause(game) ? 30 : 0,
      },
    };
  }
  return { ...r, name: "", rules: { ...r.rules, hazardStages: [...NEW_RULESET_HAZARD_STAGES] } };
}

/**
 * `Ruleset::default()`: the value of a missing key (New ruleset starts from `newRuleset`). A room without a
 * ruleset plays it with alternate stages on (mm `RoomBook::pplus_default`, 2026-10-27).
 */
export function defaultRuleset(): Ruleset {
  return {
    format: RULESET_FORMAT,
    name: "P+ default",
    version: 0,
    by: "",
    rules: defaultMatchRules(),
    stages: {
      starters: [...PPLUS_STARTERS],
      counterpicks: [...PPLUS_COUNTERPICKS],
    },
    bestOf: 0,
    stageChoice: "loser-picks",
    alternateStages: false,
    strikes: [],
    bans: 0,
    dsr: false,
  };
}

/** Whether the ruleset strikes (game 1 of a set, or every game with `strike`), in rooms with two sides. */
export function strikesUsed(r: Ruleset): boolean {
  return r.bestOf > 0 || r.stageChoice === "strike";
}

/** Whether a player picks a stage in some game: a set's games 2+, a loser without a set, or anyone. */
export function picksUsed(r: Ruleset): boolean {
  return (
    r.bestOf > 0 ||
    r.stageChoice === "loser-picks" ||
    r.stageChoice === "loser-picks-list" ||
    r.stageChoice === "anyone-picks"
  );
}

/**
 * The usual strike pattern for a starter count: 1, then 2s, then what is left (5: 1-2-1,
 * 7: 1-2-2-1, 3: 1-1). It leaves exactly one stage.
 */
export function suggestStrikes(starters: number): number[] {
  let left = starters - 1;
  if (left <= 0) {
    return [];
  }
  const pattern = [1];
  left -= 1;
  while (left >= 2) {
    pattern.push(2);
    left -= 2;
  }
  if (left > 0) {
    pattern.push(left);
  }
  return pattern;
}

/** `Ruleset::normalize`: clears what the set format leaves unused. Returns a new ruleset. */
export function normalizeRuleset(r: Ruleset): Ruleset {
  const n: Ruleset = { ...r, name: r.name.trim(), strikes: [...r.strikes] };
  if (n.bestOf > 0) {
    n.stageChoice = "loser-picks";
  } else {
    n.bans = 0;
    n.dsr = false;
  }
  if (!strikesUsed(n)) {
    n.strikes = [];
  }
  if (!picksUsed(n)) {
    n.alternateStages = false;
  }
  const hazardStages = [...new Set(n.rules.hazardStages ?? [])].sort((a, b) => a - b);
  // `MatchRules::normalize`: the stamina type only in stamina matches; a row that is off is left out.
  const special = Object.fromEntries(Object.entries(n.rules.special ?? {}).filter(([, v]) => v !== "off"));
  const staminaType = special.stamina === "stamina" ? n.rules.staminaType ?? 1 : 1;
  n.rules = { ...n.rules, hazardStages, special, staminaType };
  return n;
}

/** A display name's characters (common::codes::is_name_char): printable ASCII, Hiragana, Katakana, ・ and ー. */
function isNameChar(c: string): boolean {
  const code = c.codePointAt(0) ?? 0;
  const ascii = code >= 0x20 && code <= 0x7e && c !== "\\" && c !== "`";
  const kana = (code >= 0x3041 && code <= 0x3093) || (code >= 0x30a1 && code <= 0x30f4);
  return ascii || kana || code === 0x30fb || code === 0x30fc;
}

/** `MatchRules::validate`. */
export function validateMatchRules(m: MatchRules): string | null {
  if (!Number.isInteger(m.stocks) || m.stocks < 1 || m.stocks > 99) {
    return `stocks ${m.stocks} is not 1-99`;
  }
  const minTime = m.style === "stock" ? 0 : 1;
  if (!Number.isInteger(m.timeMinutes) || m.timeMinutes < minTime || m.timeMinutes > 99) {
    return `timeMinutes ${m.timeMinutes} is not ${minTime}-99`;
  }
  const tenths = m.damageRatio * 10;
  if (
    !Number.isFinite(m.damageRatio) ||
    Math.round(tenths) < 5 ||
    Math.round(tenths) > 20 ||
    Math.abs(tenths - Math.round(tenths)) > 1e-6
  ) {
    return `damageRatio ${m.damageRatio} is not 0.5-2.0 in steps of 0.1`;
  }
  if (!Number.isInteger(m.itemFrequency) || m.itemFrequency < 0 || m.itemFrequency > MAX_ITEM_FREQUENCY) {
    return `itemFrequency ${m.itemFrequency} is not 0-${MAX_ITEM_FREQUENCY}`;
  }
  const staminaType = m.staminaType ?? 1;
  if (!Number.isInteger(staminaType) || staminaType < 1 || staminaType > STAMINA_TYPES) {
    return `staminaType ${staminaType} is not 1-${STAMINA_TYPES}`;
  }
  if (staminaType !== 1 && m.special?.stamina !== "stamina") {
    return "The stamina type is for stamina matches";
  }
  for (const [k, v] of Object.entries(m.special ?? {})) {
    const row = SPECIAL_ROWS.find((r) => r.key === k);
    if (!row) {
      return `special.${k} is not a special row`;
    }
    if (v !== "off" && !(row.values as readonly string[]).includes(v ?? "")) {
      return `special.${k} ${v} is not off, ${row.values.join(" or ")}`;
    }
  }
  const hazardStages = m.hazardStages ?? [];
  if (hazardStages.length > MAX_HAZARD_STAGES) {
    return `At most ${MAX_HAZARD_STAGES} stages can have their own hazards`;
  }
  for (const [i, s] of hazardStages.entries()) {
    if (!Number.isInteger(s) || s < 1 || s > 255) {
      return `Stage id ${s} is out of range`;
    }
    if (hazardStages.indexOf(s) !== i) {
      return `Stage id ${s} is listed twice`;
    }
  }
  return null;
}

/**
 * `Ruleset::validate`, for a normalized ruleset: null when it can be published, else why not (the
 * server's wording).
 */
export function validateRuleset(r: Ruleset): string | null {
  if (r.format !== RULESET_FORMAT) {
    return r.format > RULESET_FORMAT
      ? "This ruleset was made by a newer version. Update to use it."
      : `format ${r.format} is not a ruleset format`;
  }
  const chars = Array.from(r.name);
  if (chars.length === 0 || r.name.trim() !== r.name) {
    return "The name can't be empty or start or end with a space";
  }
  if (chars.length > MAX_RULESET_NAME_LEN) {
    return `The name is longer than ${MAX_RULESET_NAME_LEN} characters`;
  }
  if (!chars.every(isNameChar)) {
    return "The name can only have letters, numbers, Hiragana, Katakana and punctuation";
  }
  const rules = validateMatchRules(r.rules);
  if (rules) {
    return rules;
  }
  if (r.stages.starters.length === 0) {
    return "There are no starter stages";
  }
  const seen = new Set<number>();
  for (const s of [...r.stages.starters, ...r.stages.counterpicks]) {
    if (!Number.isInteger(s) || s < 1 || s > 0xff) {
      return `Stage id ${s} is out of range`;
    }
    if (seen.has(s)) {
      return `Stage id ${s} is listed twice`;
    }
    seen.add(s);
  }
  if (!(BEST_OF_CHOICES as readonly number[]).includes(r.bestOf)) {
    return `bestOf ${r.bestOf} is not 0 (no set), 3, 5 or 7`;
  }
  if (r.bestOf > 0 && r.stageChoice !== "loser-picks") {
    return "The stage choice is for rulesets without a set";
  }
  if (r.alternateStages && !picksUsed(r)) {
    return "Alternate stages need a stage pick: a set, the loser or anyone picks";
  }
  if (strikesUsed(r)) {
    const left = r.stages.starters.length - 1;
    if (r.strikes.some((n) => !Number.isInteger(n) || n < 1)) {
      return "A strike turn strikes at least one stage";
    }
    const total = r.strikes.reduce((a, b) => a + b, 0);
    if (total !== left) {
      return `The strike pattern strikes ${total} of ${r.stages.starters.length} starters; it has to leave exactly one (${left} strikes)`;
    }
  } else if (r.strikes.length > 0) {
    return "This ruleset doesn't strike, so it has no strike pattern";
  }
  if (!Number.isInteger(r.bans) || r.bans < 0 || r.bans > MAX_BANS) {
    return `bans ${r.bans} is not 0-${MAX_BANS}`;
  }
  if (r.bestOf === 0 && (r.bans > 0 || r.dsr)) {
    return "Bans and DSR are for sets";
  }
  if (r.bans >= seen.size) {
    return "The winner's bans would leave no stage to pick";
  }
  return null;
}

/** Why the ruleset can't be published as it is (after normalizing), or null. */
export function rulesetProblem(r: Ruleset): string | null {
  return validateRuleset(normalizeRuleset(r));
}

/** Normalizes a ruleset code typed anywhere (case, full width, spaces); null unless it is one. */
export function parseRulesetCode(input: string): string | null {
  const code = input.normalize("NFKC").trim().toUpperCase();
  return /^[BCDFGHJKLMNPQRSTVWXZ]{6}$/.test(code) ? code : null;
}

// (`game` too: a mod's ruleset has it, and a P+ one doesn't.)
const RULESET_KEYS = [...Object.keys(defaultRuleset()), "game"];
/** Keys older rulesets had that are dropped on import: `players` (rulesets were for one player count until 2026-10-11). */
const LEGACY_RULESET_KEYS = ["players"];
const RULES_KEYS = Object.keys(defaultMatchRules());

/**
 * A ruleset from an imported JSON file (the API's format, as Export writes it): missing fields are
 * the defaults; unknown fields, a newer format or values of the wrong type are refused. `version`
 * and `by` are dropped (a published ruleset's file imports as a new draft). Throws with the reason.
 */
export function rulesetFromJson(text: string): Ruleset {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new Error("This file isn't a ruleset (not JSON).");
  }
  // A whole API answer (`{code, ruleset, ...}`) carries the ruleset inside.
  const obj = isObject(parsed) && isObject(parsed.ruleset) && "code" in parsed ? parsed.ruleset : parsed;
  if (!isObject(obj)) {
    throw new Error("This file isn't a ruleset.");
  }
  const unknown = Object.keys(obj).filter((k) => !RULESET_KEYS.includes(k) && !LEGACY_RULESET_KEYS.includes(k));
  if (unknown.length > 0) {
    throw new Error(`This ruleset has fields this launcher doesn't know (${unknown.join(", ")}). Update to use it.`);
  }
  const base = defaultRuleset();
  const rules = obj.rules ?? {};
  const stages = obj.stages ?? {};
  if (!isObject(rules) || !isObject(stages)) {
    throw new Error("This file isn't a ruleset.");
  }
  const unknownRules = Object.keys(rules).filter((k) => !RULES_KEYS.includes(k));
  if (unknownRules.length > 0) {
    throw new Error(
      `This ruleset has rules this launcher doesn't know (${unknownRules.join(", ")}). Update to use it.`,
    );
  }
  const known = Object.fromEntries(Object.entries(obj).filter(([k]) => RULESET_KEYS.includes(k)));
  const r: Ruleset = {
    ...base,
    ...(known as Partial<Ruleset>),
    version: 0,
    by: "",
    rules: { ...base.rules, ...(rules as Partial<MatchRules>) },
    stages: { ...base.stages, ...(stages as Partial<StageLists>) },
  };
  const typeError = checkTypes(r);
  if (typeError) {
    throw new Error(`This ruleset has a bad value: ${typeError}.`);
  }
  if (r.format > RULESET_FORMAT) {
    throw new Error("This ruleset was made by a newer version. Update to use it.");
  }
  return r;
}

/**
 * The ruleset as sent to the server (a draft, a publish): P+'s special rows only when one is on and the stamina type
 * only when not 1, as the server writes them, so that a server from before them (which refuses rules fields it does not
 * know) still takes every ruleset that does not use them.
 */
export function rulesetForServer(r: Ruleset): Ruleset {
  const { special, staminaType, scoreDisplay, damageGauge, mkStageClause, icsFdClause, ledgeGrabLimit, ...rules } =
    r.rules;
  const on = specialOn(special);
  // (`game` only when set, as the server writes it: P+'s rulesets and their hashes stay the same)
  const { game, ...rest } = r;
  return {
    ...rest,
    ...(game ? { game } : {}),
    rules: {
      ...rules,
      ...(Object.keys(on).length ? { special: on } : {}),
      ...(staminaType !== undefined && staminaType !== 1 ? { staminaType } : {}),
      // (Brawl's score display and damage gauge, the same: only when not Brawl's default)
      ...(scoreDisplay ? { scoreDisplay } : {}),
      ...(damageGauge === false ? { damageGauge } : {}),
      ...(mkStageClause ? { mkStageClause } : {}),
      ...(icsFdClause ? { icsFdClause } : {}),
      ...(ledgeGrabLimit ? { ledgeGrabLimit } : {}),
    },
  };
}

/** The JSON Export writes: the ruleset without `by` (the server fills it), indented. */
export function rulesetToJson(r: Ruleset): string {
  const { by: _by, alternateStages, ...rest } = rulesetForServer(r);
  // Stock control, alternate stages, per-stage hazards and the special rows only when used, as the server writes them:
  // a file without them still opens in an older launcher.
  const { stockControl, hazardStages, ...rules } = rest.rules;
  const out = { ...rest, ...(alternateStages ? { alternateStages } : {}) };
  const outRules = {
    ...rules,
    ...(hazardStages?.length ? { hazardStages } : {}),
    ...(stockControl ? { stockControl } : {}),
  };
  return JSON.stringify({ ...out, rules: outRules }, null, 2) + "\n";
}

function isObject(v: unknown): v is Record<string, any> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function checkTypes(r: Ruleset): string | null {
  const isInt = (v: unknown) => typeof v === "number" && Number.isInteger(v);
  const isIntArray = (v: unknown) => Array.isArray(v) && v.every(isInt);
  if (!isInt(r.format)) {
    return "format";
  }
  if (typeof r.name !== "string") {
    return "name";
  }
  if (!["loser-picks", "loser-picks-list", "strike", "random", "anyone-picks"].includes(r.stageChoice)) {
    return "stageChoice";
  }
  if (!isInt(r.bestOf) || !isInt(r.bans) || typeof r.dsr !== "boolean") {
    return "the set";
  }
  if (typeof (r.alternateStages ?? false) !== "boolean") {
    return "alternateStages";
  }
  if (!isIntArray(r.strikes) || !isIntArray(r.stages.starters) || !isIntArray(r.stages.counterpicks)) {
    return "a list";
  }
  const m = r.rules;
  if (!["time", "stock", "coin"].includes(m.style) || !["normal", "hold"].includes(m.pause)) {
    return "a rule";
  }
  if (![m.stocks, m.timeMinutes, m.itemFrequency].every(isInt) || typeof m.damageRatio !== "number") {
    return "a rule";
  }
  if (
    ![
      m.teamAttack,
      m.hazards,
      m.autoLCancel,
      m.inputAssist,
      m.stockControl ?? false,
      m.scoreDisplay ?? false,
      m.damageGauge ?? true,
      m.mkStageClause ?? false,
      m.icsFdClause ?? false,
    ].every((b) => typeof b === "boolean")
  ) {
    return "a rule";
  }
  if (!isIntArray(m.itemSwitch) || m.itemSwitch.length !== 8 || m.itemSwitch.some((b) => b < 0 || b > 255)) {
    return "itemSwitch";
  }
  if (!isInt(m.ledgeGrabLimit ?? 0) || (m.ledgeGrabLimit ?? 0) < 0 || (m.ledgeGrabLimit ?? 0) > 255) {
    return "ledgeGrabLimit";
  }
  if (!isIntArray(m.hazardStages ?? [])) {
    return "hazardStages";
  }
  if (!isObject(m.special ?? {}) || Object.values(m.special ?? {}).some((v) => typeof v !== "string")) {
    return "special";
  }
  if (!isInt(m.staminaType ?? 1)) {
    return "staminaType";
  }
  // `common::rules::Ruleset::validate`'s game id: lowercase letters, digits, "-", "." and "_", at most 32.
  if (r.game !== undefined && (typeof r.game !== "string" || !/^[a-z0-9._-]{0,32}$/.test(r.game))) {
    return "game";
  }
  return null;
}
