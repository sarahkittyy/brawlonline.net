import type { ReplayClip, ReplayHighlight, ReplayHighlights } from "@replays/highlights/types";
import { describe, expect, it } from "vitest";

import type { HighlightEntry } from "@/pages/replays/replay_file_stats/highlights/highlight_list";

import { isOfCharacter } from "./character_rows";

const [FOX, ZELDA, SHEIK, MARTH] = [0x07, 0x0e, 0x0f, 0x13];

const game = {
  players: [
    { port: 1, characterId: FOX },
    { port: 2, characterId: ZELDA },
    { port: 3, characterId: MARTH },
  ],
} as ReplayHighlights;
const entry = (row: Partial<ReplayHighlight> | Partial<ReplayClip> | { kind: "manual" }) =>
  ({ game, row } as HighlightEntry);

describe("the Highlights page's fighter filter", () => {
  it("keeps the highlights a fighter did, not the ones done to it", () => {
    const e = entry({ kind: "highlight", attackerPort: 1, victimPort: 3 });
    expect([FOX, ZELDA, MARTH].map((c) => isOfCharacter(e, c))).toEqual([true, false, false]);
  });

  it("goes by the form the attacker was in", () => {
    const e = entry({ kind: "highlight", attackerPort: 2, victimPort: 1, forms: [{ port: 2, characterId: SHEIK }] });
    expect([ZELDA, SHEIK].map((c) => isOfCharacter(e, c))).toEqual([false, true]);
  });

  it("keeps a hotkey clip by its player, and a manual clip by anyone in it", () => {
    const clip = entry({ kind: "clip", port: 3 });
    expect([FOX, MARTH].map((c) => isOfCharacter(clip, c))).toEqual([false, true]);
    expect([FOX, ZELDA, MARTH, SHEIK].map((c) => isOfCharacter(entry({ kind: "manual" }), c))).toEqual([
      true,
      true,
      true,
      false,
    ]);
  });
});
