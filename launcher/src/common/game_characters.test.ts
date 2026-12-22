import { describe, expect, it } from "vitest";

import { characterStockKeys, gameCharacterStock, hasModCharacters } from "./game_characters";

describe("game characters", () => {
  it("gives Project+'s characters their own icons", () => {
    expect(gameCharacterStock(undefined, 0x13)).toBe("marth");
    expect(gameCharacterStock("", 0x32)).toBe("roy");
    expect(gameCharacterStock("pplus", 0x1d)).toBeNull(); // Pokémon Trainer: no icon of its own
  });

  it("reads a mod's kinds below 0x40 as P+'s", () => {
    expect(gameCharacterStock("rex-0.5", 0x0e)).toBe("zelda");
    expect(gameCharacterStock("cobalt-1.35", 0x33)).toBe("mewtwo");
    expect(gameCharacterStock("vbrawl-v4", 0x18)).toBe("meta_knight");
    // REX's Ridley (0x38) and Lyn (0x34): not P+'s.
    expect(gameCharacterStock("rex-0.5", 0x38)).toBeNull();
    expect(gameCharacterStock("rex-0.5", 0x34)).toBeNull();
  });

  it("gives a mod's own fighter P+'s icon only when it is a P+ character or a form of one", () => {
    expect(gameCharacterStock("rex-0.5", 0x4f)).toBeNull(); // Cloud
    expect(gameCharacterStock("rex-0.5", 0x95)).toBe("roy");
    expect(gameCharacterStock("rex-0.5", 0xa1)).toBe("mario"); // Metal Mario
    expect(gameCharacterStock("rex-raturdays-1.2.0", 0x8f)).toBe("ice_climbers");
    expect(gameCharacterStock("rex-0.5", 0x8f)).toBeNull();
    expect(gameCharacterStock("cobalt-1.34", 0x49)).toBe("ike");
    expect(gameCharacterStock("cobalt-1.35", 0x4f)).toBeNull(); // PAC-MAN
    // A game whose fighters aren't known.
    expect(gameCharacterStock("pex-1.8", 0x60)).toBeNull();
    expect(gameCharacterStock(null, 0x60)).toBeNull();
  });

  it("names only stock keys P+'s table has", () => {
    const keys = new Set(Object.values(characterStockKeys));
    for (const game of ["rex-0.5", "rex-raturdays-1.2.0", "cobalt-1.35"]) {
      for (let kind = 0x40; kind < 0x100; kind++) {
        const key = gameCharacterStock(game, kind);
        expect(key === null || keys.has(key), `${game} ${kind}`).toBe(true);
      }
    }
  });

  it("identifies BrawlEx mods that can supply their own character portraits", () => {
    expect(hasModCharacters("cobalt-1.35")).toBe(true);
    expect(hasModCharacters("cobalt-1.34")).toBe(true);
    expect(hasModCharacters("rex-0.5")).toBe(true);
    expect(hasModCharacters("rex-raturdays-1.2.0")).toBe(true);
    expect(hasModCharacters("pex-1.8")).toBe(true);
    expect(hasModCharacters("pplus")).toBe(false);
    expect(hasModCharacters("vbrawl-v4")).toBe(false);
    expect(hasModCharacters(null)).toBe(false);
    expect(hasModCharacters(undefined)).toBe(false);
    expect(hasModCharacters("../evil")).toBe(false);
  });
});
