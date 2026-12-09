import { describe, expect, it } from "vitest";

import type { PlayerStatSummary } from "../types";
import { buildSections } from "./build_sections";

const player = (over: Partial<PlayerStatSummary> = {}): PlayerStatSummary => ({
  kills: 0,
  totalDamage: 0,
  successfulConversions: { count: 0, total: 0, ratio: 0 },
  openingsPerKill: 0,
  damagePerOpening: 0,
  rollCount: 0,
  airDodgeCount: 0,
  spotDodgeCount: 0,
  neutralWinRatio: { count: 0, ratio: 0 },
  counterHitRatio: { count: 0, ratio: 0 },
  beneficialTradeRatio: { count: 0, ratio: 0 },
  wavedashCount: 0,
  wavelandCount: 0,
  dashDanceCount: 3,
  ledgegrabCount: 2,
  inputsPerMinute: 0,
  digitalInputsPerMinute: 0,
  lCancelRate: { rate: 0, success: 0, fail: 0 },
  ...over,
});

const labels = (sections: ReturnType<typeof buildSections>) => sections.flatMap((s) => s.rows.map((r) => r.label));

describe("the Stats tab's overall table", () => {
  it("always has the L-cancel row and wavedashes in Project+", () => {
    const rows = labels(buildSections(player(), player()));
    expect(rows).toContain("L-Cancel Success Rate");
    expect(rows).toContain("Actions (Wavedash / Waveland / Dash Dance / Ledgegrab)");
  });

  it("leaves them out of a mod's game where nobody did one (vBrawl)", () => {
    const sections = buildSections(player(), player(), { pplus: false });
    const rows = labels(sections);
    expect(rows).not.toContain("L-Cancel Success Rate");
    expect(rows).toContain("Actions (Dash Dance / Ledgegrab)");
    const actions = sections.flatMap((s) => s.rows).find((r) => r.label === "Actions (Dash Dance / Ledgegrab)");
    expect(actions?.player.value).toBe("3 / 2");
  });

  it("keeps them in a mod's game where someone did one (Cobalt)", () => {
    const rows = labels(
      buildSections(player({ lCancelRate: { rate: 0.5, success: 1, fail: 1 } }), player({ wavelandCount: 1 }), {
        pplus: false,
      }),
    );
    expect(rows).toContain("L-Cancel Success Rate");
    expect(rows).toContain("Actions (Wavedash / Waveland / Dash Dance / Ledgegrab)");
  });
});
