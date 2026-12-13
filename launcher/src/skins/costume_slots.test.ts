import { describe, expect, it } from "vitest";

import { costumeFilePath, masqPath, parseMasq, PREVIEW_KINDS } from "./costume_slots";

describe("costume slots", () => {
  it("reads a Masquerade list up to its end pair", () => {
    // Project+ 3.2.1's 00.masq (Mario), its first slots.
    const masq = Buffer.alloc(102);
    Buffer.from("0000090601030302080502040" + "50f09140c00", "hex").copy(masq);
    expect(parseMasq(masq)).toEqual([0x00, 0x06, 0x03, 0x02, 0x05, 0x04, 0x0f, 0x14]);
  });

  it("names files in decimal, by Masquerade's cosmetic id", () => {
    expect(masqPath("/Project+", 0x14)).toBe("/Project+/pf/info/costumeslots/18.masq");
    expect(masqPath("/Project+", 0x33)).toBe("/Project+/pf/info/costumeslots/40.masq");
    expect(costumeFilePath("/Project+", 0x00, 0x0f)).toBe("/Project+/pf/fighter/mario/FitMario15.pac");
    expect(costumeFilePath("/Project+", 0x04, 3)).toBe("/Project+/pf/fighter/szerosuit/FitSZerosuit03.pac");
  });

  it("gives Game & Watch his model file by range", () => {
    expect(costumeFilePath("/Project+", 0x14, 7)).toBe("/Project+/pf/fighter/gamewatch/FitGameWatch00.pac");
    expect(costumeFilePath("/Project+", 0x14, 21)).toBe("/Project+/pf/fighter/gamewatch/FitGameWatch01.pac");
  });

  it("knows only P+'s fighters", () => {
    expect(PREVIEW_KINDS).toHaveLength(42);
    expect(costumeFilePath("/Project+", 0x2c, 0)).toBeNull();
    expect(masqPath("/Project+", 0x11)).toBeNull();
  });
});
