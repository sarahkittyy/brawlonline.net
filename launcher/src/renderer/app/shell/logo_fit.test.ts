import { describe, expect, it } from "vitest";

import { fitName } from "./logo_fit";

/** 10 px a letter at 19 px, scaled with the size. */
const width = (s: string, px: number) => (s.length * 10 * px) / 19;

describe("fitName", () => {
  it("keeps a name that fits at the full size", () => {
    expect(fitName("Brawl Online", 140, width)).toEqual({ lines: ["Brawl Online"], size: 19 });
  });

  it("makes a name a little too long a little smaller, on one line", () => {
    // 13 letters = 130 px at 19; 120 px of room = 17.5 px.
    expect(fitName("Cobalt Online", 120, width)).toEqual({ lines: ["Cobalt Online"], size: 17.5 });
  });

  it("puts a name much too long on two lines at its last space", () => {
    // 16 letters would be 13.75 px on one line; "Raturdays" (90 px) fits 120 px at the full size.
    expect(fitName("Raturdays Online", 120, width)).toEqual({ lines: ["Raturdays", "Online"], size: 19 });
    expect(fitName("REX Raturdays Online", 80, width)).toEqual({ lines: ["REX Raturdays", "Online"], size: 13 });
  });
});
