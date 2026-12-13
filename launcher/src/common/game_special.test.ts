import { describe, expect, it } from "vitest";

import {
  gameSpecialHelp,
  gameSpecialRow,
  gameSpecialValue,
  lCancelRules,
  mkStageClause,
  pplusSpecial,
} from "./game_special";

describe("each game's auto L-cancel and input assist", () => {
  it("are P+'s on Project+ and its mods with P+'s L-cancel code; Brawl's score display and damage gauge on vBrawl and Combo Mode", () => {
    for (const game of [undefined, "", "pplus", "pex-1.8", "cobalt-1.35", "rex-0.5", "rplus"]) {
      expect(lCancelRules(game)).toBe(true);
    }
    expect(lCancelRules("vbrawl-v4")).toBe(false);
    expect(lCancelRules("combo-1.2.1")).toBe(false);
  });
});

describe("each game's Special Versus words", () => {
  it("are P+'s on Project+ and its own on a mod whose box differs", () => {
    for (const game of [undefined, "", "pplus", "pex-1.8"]) {
      expect(pplusSpecial(game)).toBe(true);
      expect(gameSpecialValue(game, "meter")).toBeUndefined();
    }
    // Cobalt's OTHER is War, REX's the Final Smash Meter (their cards' msbins).
    expect(gameSpecialValue("cobalt-1.34", "meter")).toBe("War");
    expect(gameSpecialHelp("cobalt-1.34", "meter")).toBe("KO players to steal their stocks!");
    expect(gameSpecialValue("rex-raturdays-1.2.0", "meter")).toBe("Final Smash Meter");
    expect(gameSpecialValue("cobalt-1.34", "all-star")).toBeUndefined();
    expect(pplusSpecial("cobalt-1.34")).toBe(true);
  });

  it("are Brawl's own Special Brawl on vBrawl", () => {
    expect(pplusSpecial("vbrawl-v4")).toBe(false);
    expect(gameSpecialRow("vbrawl-v4", "attack")).toBe("Head");
    expect(gameSpecialRow("vbrawl-v4", "other")).toBe("Camera");
    expect(
      ["element", "regen", "turbo", "bunny", "wild", "meter", "all-star"].map((v) => gameSpecialValue("vbrawl-v4", v)),
    ).toEqual(["Flower", "Bunny", "Curry", "Reflect", "Slow", "Fixed", "Angled"]);
    // The rows Brawl and P+ share keep P+'s words.
    expect(gameSpecialValue("vbrawl-v4", "metal")).toBeUndefined();
    expect(gameSpecialRow("vbrawl-v4", "size")).toBeUndefined();
  });
});

describe("the MK stage clause", () => {
  it("is only vBrawl's DAMAGE GAUGE line", () => {
    expect(mkStageClause("vbrawl-v4")).toBe(true);
    for (const game of [undefined, "", "pplus", "combo-1.2.1", "cobalt-1.35"]) {
      expect(mkStageClause(game)).toBe(false);
    }
  });
});
