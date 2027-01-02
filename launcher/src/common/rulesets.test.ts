import { describe, expect, it } from "vitest";

import type { MatchRules, Ruleset, SpecialRules } from "./rulesets";
import {
  defaultRuleset,
  hazardsOn,
  newRuleset,
  normalizeRuleset,
  parseRulesetCode,
  rulesetForServer,
  rulesetFromJson,
  rulesetProblem,
  rulesetToJson,
  stageName,
  suggestStrikes,
  validateRuleset,
  withStageHazards,
} from "./rulesets";

/** The Bo3 of the server's tests (server/crates/common/src/rules.rs `weekly`). */
const weekly = (over: Partial<Ruleset> = {}): Ruleset => ({
  ...defaultRuleset(),
  name: "NorCal Weekly",
  bestOf: 3,
  strikes: [1, 2, 1],
  bans: 2,
  dsr: true,
  ...over,
});

describe("rulesets", () => {
  it("has the server's defaults", () => {
    const r = defaultRuleset();
    expect(validateRuleset(r)).toBeNull();
    // As `Ruleset::default()` serializes (rules.rs canonical JSON test).
    expect(r.stages).toEqual({
      starters: [1, 4, 9, 33, 46],
      counterpicks: [12, 31, 35, 45],
    });
    expect(r.rules).toEqual({
      style: "stock",
      stocks: 4,
      timeMinutes: 8,
      damageRatio: 1,
      teamAttack: true,
      pause: "normal",
      itemFrequency: 0,
      itemSwitch: [0, 4, 0, 0, 0, 0, 0, 0],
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
    });
    expect(validateRuleset(weekly())).toBeNull();
  });

  it("refuses what the server refuses", () => {
    const three = { starters: [1, 2, 33], counterpicks: [] };
    const bad: [Ruleset, string][] = [
      [weekly({ format: 2 }), "newer"],
      [weekly({ name: "" }), "empty"],
      [weekly({ name: " x" }), "space"],
      [weekly({ name: "x".repeat(33) }), "longer"],
      [weekly({ name: "emoji 🎮" }), "letters"],
      [weekly({ rules: { ...defaultRuleset().rules, stocks: 0 } }), "stocks"],
      [weekly({ rules: { ...defaultRuleset().rules, damageRatio: 1.05 } }), "damageRatio"],
      [weekly({ stages: { starters: [], counterpicks: [1] } }), "starter"],
      [weekly({ stages: { starters: [1], counterpicks: [1] }, strikes: [] }), "twice"],
      [weekly({ bestOf: 2 }), "bestOf"],
      [weekly({ strikes: [1, 2] }), "exactly one"],
      [weekly({ strikes: [0, 1, 2, 1] }), "at least one"],
      [weekly({ stages: three }), "exactly one"],
      [{ ...defaultRuleset(), strikes: [1, 2, 1] }, "doesn't strike"],
      [weekly({ bans: 4 }), "bans"],
      [{ ...defaultRuleset(), dsr: true }, "for sets"],
      [{ ...defaultRuleset(), stageChoice: "random", alternateStages: true }, "Alternate stages"],
      [
        weekly({
          stages: { starters: [1, 2, 3], counterpicks: [] },
          strikes: [1, 1],
          bans: 3,
        }),
        "no stage",
      ],
    ];
    for (const [r, why] of bad) {
      expect(validateRuleset(r), why).toContain(why);
    }
    expect(validateRuleset(weekly({ stages: three, strikes: [1, 1] }))).toBeNull();
    expect(validateRuleset(weekly({ name: "スマブラ カップ" }))).toBeNull();
    // Rulesets are for any room: no player count, so a set and striking are always allowed.
    expect(validateRuleset({ ...defaultRuleset(), stageChoice: "strike", strikes: [1, 2, 1] })).toBeNull();
  });

  it("normalizes like the server", () => {
    const n = normalizeRuleset({
      ...defaultRuleset(),
      name: "  Bo1 ",
      stageChoice: "strike",
      strikes: [1, 2, 1],
      bans: 2,
      dsr: true,
    });
    expect([n.name, n.bans, n.dsr, n.strikes]).toEqual(["Bo1", 0, false, [1, 2, 1]]);
    expect(normalizeRuleset({ ...n, stageChoice: "random" }).strikes).toEqual([]);
    expect(normalizeRuleset(weekly({ stageChoice: "random" })).stageChoice).toBe("loser-picks");
    expect(rulesetProblem({ ...defaultRuleset(), bans: 2 })).toBeNull();
    expect(normalizeRuleset(weekly())).toEqual(weekly());
    // Alternate stages: kept with a pick (a set, the loser), cleared where nobody picks.
    expect(defaultRuleset().alternateStages).toBe(false);
    expect(normalizeRuleset(weekly({ alternateStages: true })).alternateStages).toBe(true);
    expect(
      normalizeRuleset({ ...defaultRuleset(), stageChoice: "loser-picks-list", alternateStages: true }).alternateStages,
    ).toBe(true);
    expect(normalizeRuleset({ ...n, alternateStages: true }).alternateStages).toBe(false);
    expect(rulesetProblem({ ...defaultRuleset(), stageChoice: "random", alternateStages: true })).toBeNull();
    // Anyone picks: a pick too; a set makes it the loser's.
    const anyone = normalizeRuleset({ ...defaultRuleset(), stageChoice: "anyone-picks", alternateStages: true });
    expect([anyone.stageChoice, anyone.alternateStages]).toEqual(["anyone-picks", true]);
    expect(validateRuleset(anyone)).toBeNull();
    expect(normalizeRuleset(weekly({ stageChoice: "anyone-picks" })).stageChoice).toBe("loser-picks");
  });

  it("suggests strike patterns that leave one stage", () => {
    expect(suggestStrikes(5)).toEqual([1, 2, 1]);
    expect(suggestStrikes(7)).toEqual([1, 2, 2, 1]);
    expect(suggestStrikes(3)).toEqual([1, 1]);
    expect(suggestStrikes(2)).toEqual([1]);
    expect(suggestStrikes(1)).toEqual([]);
    for (let n = 1; n <= 15; n++) {
      expect(suggestStrikes(n).reduce((a, b) => a + b, 0)).toBe(n - 1);
    }
  });

  it("parses codes", () => {
    expect(parseRulesetCode(" kfqbtr ")).toBe("KFQBTR");
    expect(parseRulesetCode("ＫＦＱＢＴＲ")).toBe("KFQBTR");
    for (const bad of ["", "KFQB", "KFQBTRX", "AFQBTR", "KFQ BT"]) {
      expect(parseRulesetCode(bad)).toBeNull();
    }
  });

  it("imports and exports files", () => {
    const r = weekly({ version: 3, by: "sarah" });
    const text = rulesetToJson(r);
    expect(JSON.parse(text).by).toBeUndefined();
    expect(rulesetFromJson(text)).toEqual(weekly());
    // An API answer imports too; missing fields are the defaults.
    expect(rulesetFromJson(JSON.stringify({ code: "KFQBTR", ruleset: r, hash: "x" }))).toEqual(weekly());
    expect(rulesetFromJson(`{"name": "x", "rules": {"stocks": 3}}`)).toEqual({
      ...defaultRuleset(),
      name: "x",
      rules: { ...defaultRuleset().rules, stocks: 3 },
    });
    expect(() => rulesetFromJson("nope")).toThrow("not JSON");
    expect(() => rulesetFromJson("[1]")).toThrow("isn't a ruleset");
    expect(() => rulesetFromJson(`{"bestof": 3}`)).toThrow("doesn't know (bestof)");
    expect(() => rulesetFromJson(`{"rules": {"stonks": 3}}`)).toThrow("stonks");
    expect(() => rulesetFromJson(`{"format": 2}`)).toThrow("newer version");
    expect(() => rulesetFromJson(`{"stageChoice": "rps"}`)).toThrow("bad value");
    // An older file's player count is dropped.
    expect(rulesetFromJson(`{"name": "x", "players": "ffa"}`)).toEqual({ ...defaultRuleset(), name: "x" });
    expect("players" in rulesetFromJson(`{"players": "1v1"}`)).toBe(false);
    expect(() => rulesetFromJson(`{"rules": {"itemSwitch": [1]}}`)).toThrow("itemSwitch");
    // Stock control is written only when on (as the server writes it), and read back.
    expect(JSON.parse(text).rules.stockControl).toBeUndefined();
    const sc = weekly({ rules: { ...defaultRuleset().rules, stockControl: true } });
    expect(JSON.parse(rulesetToJson(sc)).rules.stockControl).toBe(true);
    expect(rulesetFromJson(rulesetToJson(sc))).toEqual(sc);
    expect(() => rulesetFromJson(`{"rules": {"stockControl": 1}}`)).toThrow("bad value");
    // Brawl's score display and damage gauge (vBrawl, Combo Mode): written only when not Brawl's default, read back.
    expect("scoreDisplay" in JSON.parse(text).rules || "damageGauge" in JSON.parse(text).rules).toBe(false);
    const brawl = weekly({ rules: { ...defaultRuleset().rules, scoreDisplay: true, damageGauge: false } });
    expect(JSON.parse(rulesetToJson(brawl)).rules).toMatchObject({ scoreDisplay: true, damageGauge: false });
    expect(rulesetForServer(brawl).rules).toMatchObject({ scoreDisplay: true, damageGauge: false });
    expect(rulesetFromJson(rulesetToJson(brawl))).toEqual(brawl);
    expect("damageGauge" in rulesetForServer(weekly()).rules).toBe(false);
    expect(() => rulesetFromJson(`{"rules": {"damageGauge": "off"}}`)).toThrow("bad value");
    // The MK stage clause (vBrawl): written only when on, read back; a new vBrawl ruleset starts with it on.
    expect("mkStageClause" in rulesetForServer(weekly()).rules).toBe(false);
    const mk = weekly({ rules: { ...defaultRuleset().rules, mkStageClause: true } });
    expect(rulesetForServer(mk).rules.mkStageClause).toBe(true);
    expect(rulesetFromJson(rulesetToJson(mk))).toEqual(mk);
    expect(() => rulesetFromJson(`{"rules": {"mkStageClause": 1}}`)).toThrow("bad value");
    expect(newRuleset("vbrawl-v4").rules.mkStageClause).toBe(true);
    expect(newRuleset("combo-1.2.1").rules.mkStageClause).toBe(false);
    // The Ice Climbers clause and the ledge grab limit, the same; a new vBrawl ruleset has both (its Ranked's).
    expect("icsFdClause" in rulesetForServer(weekly()).rules).toBe(false);
    expect("ledgeGrabLimit" in rulesetForServer(weekly()).rules).toBe(false);
    const vb = weekly({ rules: { ...defaultRuleset().rules, icsFdClause: true, ledgeGrabLimit: 30 } });
    expect(rulesetForServer(vb).rules).toMatchObject({ icsFdClause: true, ledgeGrabLimit: 30 });
    expect(rulesetFromJson(rulesetToJson(vb))).toEqual(vb);
    expect(() => rulesetFromJson(`{"rules": {"icsFdClause": 1}}`)).toThrow("bad value");
    expect(() => rulesetFromJson(`{"rules": {"ledgeGrabLimit": 300}}`)).toThrow("bad value");
    expect(() => rulesetFromJson(`{"rules": {"ledgeGrabLimit": 1.5}}`)).toThrow("bad value");
    expect(newRuleset("vbrawl-v4").rules).toMatchObject({ icsFdClause: true, ledgeGrabLimit: 30 });
    expect(newRuleset("combo-1.2.1").rules).toMatchObject({ icsFdClause: false, ledgeGrabLimit: 0 });
    // Alternate stages too: written only when on, read back.
    expect("alternateStages" in JSON.parse(text)).toBe(false);
    const alts = weekly({ alternateStages: true });
    expect(JSON.parse(rulesetToJson(alts)).alternateStages).toBe(true);
    expect(rulesetFromJson(rulesetToJson(alts))).toEqual(alts);
    expect(rulesetFromJson(`{"name": "x", "alternateStages": true}`).alternateStages).toBe(true);
    expect(() => rulesetFromJson(`{"alternateStages": "yes"}`)).toThrow("bad value");
    // Per-stage hazards: written only when a stage has its own, read back.
    expect("hazardStages" in JSON.parse(text).rules).toBe(false);
    const fod = weekly({ rules: { ...defaultRuleset().rules, hazardStages: [0x1f] } });
    expect(JSON.parse(rulesetToJson(fod)).rules.hazardStages).toEqual([31]);
    expect(rulesetFromJson(rulesetToJson(fod))).toEqual(fod);
    expect(() => rulesetFromJson(`{"rules": {"hazardStages": [true]}}`)).toThrow("bad value");
  });

  it("starts a new ruleset with Fountain of Dreams' hazards on", () => {
    const r = newRuleset();
    expect([r.name, r.rules.hazards, r.rules.hazardStages]).toEqual(["", false, [0x1f]]);
    expect(hazardsOn(r.rules, 0x1f)).toBe(true);
    expect(rulesetProblem({ ...r, name: "x" })).toBeNull();
    // A missing key stays no stages: published rulesets without it keep FoD's hazards off.
    expect(defaultRuleset().rules.hazardStages).toEqual([]);
    expect(rulesetFromJson(`{"name": "x"}`).rules.hazardStages).toEqual([]);
  });

  it("has per-stage hazards", () => {
    const m = withStageHazards(defaultRuleset().rules, 0x1f);
    expect(m.hazardStages).toEqual([0x1f]);
    expect([hazardsOn(m, 0x1f), hazardsOn(m, 0x01)]).toEqual([true, false]);
    // The default flipped: the stage with its own stays the other way.
    expect([hazardsOn({ ...m, hazards: true }, 0x1f), hazardsOn({ ...m, hazards: true }, 0x01)]).toEqual([false, true]);
    // Kept sorted; a second click gives the stage back to the default.
    expect(withStageHazards(m, 0x01).hazardStages).toEqual([0x01, 0x1f]);
    expect(withStageHazards(m, 0x1f).hazardStages).toEqual([]);
    // As the server: at most 8, each once, in range; a ruleset keeps them sorted.
    const rules = (hazardStages: number[]) => weekly({ rules: { ...defaultRuleset().rules, hazardStages } });
    expect(rulesetProblem(rules([1, 2, 3, 4, 5, 6, 7, 8]))).toBeNull();
    expect(rulesetProblem(rules([1, 2, 3, 4, 5, 6, 7, 8, 9]))).toContain("At most 8");
    expect(validateRuleset(rules([31, 31]))).toContain("twice");
    expect(validateRuleset(rules([0]))).toContain("range");
    expect(normalizeRuleset(rules([31, 1, 31])).rules.hazardStages).toEqual([1, 31]);
  });

  it("has P+'s special modes", () => {
    const rules = (over: Partial<MatchRules>) => weekly({ rules: { ...defaultRuleset().rules, ...over } });
    // Off (every ruleset from before them): nothing written, so their files and hashes stay the same.
    const off = JSON.parse(rulesetToJson(weekly())).rules;
    expect("special" in off || "staminaType" in off).toBe(false);
    // On: the rows that are on by name, the stamina type with stamina only, read back the same.
    const sp = rules({ special: { stamina: "stamina", status: "turbo", other: "all-star" }, staminaType: 3 });
    expect(validateRuleset(sp)).toBeNull();
    const json = JSON.parse(rulesetToJson(sp)).rules;
    expect(json.special).toEqual({ stamina: "stamina", status: "turbo", other: "all-star" });
    expect(json.staminaType).toBe(3);
    expect(rulesetFromJson(rulesetToJson(sp))).toEqual(sp);
    // As the server refuses: an unknown row or value, a stamina type outside stamina or past 5, items past 6.
    expect(validateRuleset(rules({ special: { size: "huge" } }))).toContain("special.size");
    expect(validateRuleset(rules({ special: { colour: "red" } as SpecialRules }))).toContain("not a special row");
    expect(validateRuleset(rules({ staminaType: 2 }))).toContain("stamina matches");
    expect(validateRuleset(rules({ special: { stamina: "stamina" }, staminaType: 6 }))).toContain("staminaType");
    expect(validateRuleset(rules({ itemFrequency: 6 }))).toBeNull();
    expect(validateRuleset(rules({ itemFrequency: 7 }))).toContain("itemFrequency");
    // Normalized as the server: "off" rows left out, the stamina type back to 1 without stamina.
    const n = normalizeRuleset(rules({ special: { size: "off", body: "metal", stamina: "300" }, staminaType: 4 }));
    expect([n.rules.special, n.rules.staminaType]).toEqual([{ body: "metal", stamina: "300" }, 1]);
    expect(rulesetProblem(rules({ special: { stamina: "300" }, staminaType: 4 }))).toBeNull();
    expect(() => rulesetFromJson(`{"rules": {"special": ["stamina"]}}`)).toThrow("bad value");
  });

  it("has a mod's rulesets: its game and its stages (card 1298)", () => {
    // New for a mod: its game and mm's lists of it.
    const rex = newRuleset("rex-0.5");
    expect(rex.game).toBe("rex-0.5");
    expect(rex.stages).toEqual({ starters: [1, 4, 41, 33, 46], counterpicks: [12, 7, 35, 45] });
    // REX's stages always play their hazards (no switch: game_stages.ts gameHazards): on, none of their own.
    expect([rex.rules.hazards, rex.rules.hazardStages]).toEqual([true, []]);
    // Its Ranked lists, as P+'s new ruleset starts from P+'s Ranked nine, not a room's default (its casual list).
    expect(newRuleset("cobalt-1.34").stages).toEqual({
      starters: [25, 33, 1, 46, 74],
      counterpicks: [35, 12, 2, 30],
    });
    expect(newRuleset("vbrawl-v4").stages).toEqual({ starters: [1, 2, 33, 13, 19], counterpicks: [46, 12, 14, 3] });
    // Auto L-cancel as mm plays the game: on for Cobalt 1.35, off elsewhere (P+ default's).
    expect(newRuleset("cobalt-1.35").rules.autoLCancel).toBe(true);
    for (const game of ["rex-0.5", "vbrawl-v4", "pplus", undefined]) {
      expect(newRuleset(game).rules.autoLCancel).toBe(false);
    }
    // Project+ (and a game without lists) as before: no `game`.
    expect("game" in newRuleset()).toBe(false);
    expect("game" in newRuleset("pplus")).toBe(false);
    // Names are the game's: Cobalt's 0x07 is Dive to the Heart, P+'s Kongo Jungle.
    expect(stageName(0x07, "cobalt-1.34")).toBe("Dive to the Heart");
    expect(stageName(0x07)).toBe("Kongo Jungle");
    // A file with `game` imports (it was refused: "fields this launcher doesn't know (game)") and exports back.
    const cobalt = weekly({ game: "cobalt-1.34" });
    const json = rulesetToJson(cobalt);
    expect(JSON.parse(json).game).toBe("cobalt-1.34");
    expect(rulesetFromJson(json)).toEqual(cobalt);
    // P+'s writes none, so its files and hashes stay the same.
    expect("game" in JSON.parse(rulesetToJson(weekly({ game: "" })))).toBe(false);
    expect("game" in rulesetForServer(weekly({ game: "" }))).toBe(false);
    expect(() => rulesetFromJson(`{"game": "Cobalt 1.34"}`)).toThrow("bad value");
    expect(() => rulesetFromJson(`{"game": 3}`)).toThrow("bad value");
  });
});
