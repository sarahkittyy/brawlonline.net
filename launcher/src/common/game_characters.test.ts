import { describe, expect, it } from "vitest";

import { characterStockKeys, gameCharacterStock, isCharacter, kindsOfCharacter } from "./game_characters";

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

  it("finds a character in every game, as the kinds a search asks for and as each game's own", () => {
    expect(kindsOfCharacter(0x10)).toEqual([0x10, 0x11, 0x8f]); // Ice Climbers: two kinds, and Raturdays' own
    expect(kindsOfCharacter(0x25)).toEqual([0x25, 0x49]);
    expect(isCharacter("cobalt-1.35", 0x49, 0x25)).toBe(true);
    expect(isCharacter("rex-0.5", 0x49, 0x25)).toBe(false); // Someone else there
    expect(isCharacter(undefined, 0x11, 0x10)).toBe(true);
    expect(isCharacter(undefined, 0x13, 0x10)).toBe(false);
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
});
