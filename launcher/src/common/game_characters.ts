import type { GameRef } from "./game_stages";
import { isPPlus } from "./game_stages";
import { tablesOf } from "./games_table";

/**
 * Character IDs in our replays (Brawl's gmCharacterKind, as the replay's INFO and the online
 * lock-ins carry them) -> stock icon keys of the extracted asset manifest (brawl_assets/catalog.ts).
 */
export const characterStockKeys: Record<number, string> = {
  0x00: "mario",
  0x01: "donkey_kong",
  0x02: "link",
  0x03: "samus",
  0x04: "zero_suit_samus",
  0x05: "yoshi",
  0x06: "kirby",
  0x07: "fox",
  0x08: "pikachu",
  0x09: "luigi",
  0x0a: "captain_falcon",
  0x0b: "ness",
  0x0c: "bowser",
  0x0d: "peach",
  0x0e: "zelda",
  0x0f: "sheik",
  0x10: "ice_climbers",
  0x11: "ice_climbers",
  0x13: "marth",
  0x14: "mr_game_and_watch",
  0x15: "falco",
  0x16: "ganondorf",
  0x17: "wario",
  0x18: "meta_knight",
  0x19: "pit",
  0x1a: "olimar",
  0x1b: "lucas",
  0x1c: "diddy_kong",
  0x1e: "charizard",
  0x20: "squirtle",
  0x22: "ivysaur",
  0x23: "king_dedede",
  0x24: "lucario",
  0x25: "ike",
  0x26: "rob",
  0x27: "jigglypuff",
  0x28: "toon_link",
  0x29: "wolf",
  0x2a: "snake",
  0x2b: "sonic",
  0x2c: "giga_bowser",
  0x2d: "wario_man",
  0x32: "roy",
  0x33: "mewtwo",
  0x35: "knuckles",
};

/**
 * A mod's own fighters (kinds 0x40 and up) that are a P+ character or a form of one, by kind -> P+'s stock key
 * (docs/design/game-stage-tables.md, characters). Below 0x40 a mod's kinds are P+'s: each card's BrawlEx
 * `SlotConfig` puts the vanilla kinds on the vanilla fighters and 0x32, 0x33 and 0x35 on Roy, Mewtwo and Knuckles,
 * as P+ does; its other kinds there (Lyn, Ridley, Waluigi...) P+ has not. From 0x40 a kind's name is its
 * `CosmeticConfig/CosmeticXX.dat` (what the character select shows; the kind is also the cosmetic's id there, as
 * prod's REX games confirm: a player's 79/92/139/151 are Cloud, Squall, Sephiroth and Zack), and a fighter is on
 * this list when that name is a P+ character's, or a form of one (Metal Mario, Mega Lucario, Giant D.K.). Read off
 * each build's card, 2026-12-09; Cobalt 1.34's cosmetics are 1.35's. vBrawl V4 has no BrawlEx fighters.
 */
const REX: Record<number, string> = {
  0x80: "zero_suit_samus", // Zero Suit Samus
  0x88: "wolf",
  0x8a: "sonic", // Super Sonic
  0x94: "charizard", // Mega Charizard X
  0x95: "roy",
  0x9b: "meta_knight",
  0x9c: "jigglypuff", // Big Jigglypuff
  0x9f: "mewtwo", // Mega Mewtwo Y
  0xa1: "mario", // Metal Mario
  0xa3: "lucario", // Mega Lucario
  0xa4: "ganondorf",
  0xa5: "zero_suit_samus", // Suitless Samus
  0xa6: "donkey_kong", // Giant D.K.
  0xa7: "falco",
  0xa8: "lucas",
  0xb2: "king_dedede",
};

/** REX Raturdays TE 1.2.0: REX's, and an Ice Climber of its own. */
const RATURDAYS: Record<number, string> = { ...REX, 0x8f: "ice_climbers" };

const COBALT: Record<number, string> = {
  0x46: "ganondorf", // Mage Ganondorf
  0x47: "roy",
  0x49: "ike",
  0x4c: "falco",
  0x60: "knuckles",
  0x6a: "ganondorf",
  0x7a: "wolf",
  0x7e: "pit",
  0x8a: "sonic", // Super Sonic
  0x94: "charizard", // Mega Charizard X
  0x9b: "meta_knight",
  0x9c: "jigglypuff", // Giant Jigglypuff
  0x9e: "mario", // Metal Mario
  0x9f: "mewtwo", // Mega Mewtwo Y
  0xa3: "lucario", // Mega Lucario
  0xa4: "ganondorf",
  0xa5: "zero_suit_samus", // Suitless Samus
  0xa6: "donkey_kong", // Giant D.K.
};

/**
 * Combo Mode 1.2.1 (2026-12-12): its CosmeticConfig names from 0x40. Its own fighters there (Dr. Mario, Ven, Little
 * Mac, Greninja, Shadow, Lucina, King K. Rool, Geno, Sub-Zero, Dark Samus, Sephiroth, PAC-MAN, Heihachi, Cloud,
 * Incineroar, Isabelle, Kumatora, Car, Daisy, Kazuya Mishima, Goemon) P+ has not. Its L-loads of P+ characters are
 * forms of them: Fox (Melee), Roy (Melee), Ganon and Mage Ganondorf, King Dedede (Ultimate), Falco (Melee), Wolf
 * (Ultimate), Lucario (Brawl), Lucario (P+), Snake (P+).
 */
const COMBO: Record<number, string> = {
  0x43: "mewtwo",
  0x47: "knuckles",
  0x55: "fox", // Fox (Melee)
  0x56: "roy", // Roy (Melee)
  0x5a: "ganondorf", // Ganon
  0x5b: "king_dedede", // King Dedede (Ultimate)
  0x5c: "ganondorf", // Mage Ganondorf
  0x5d: "falco", // Falco (Melee)
  0x5e: "wolf", // Wolf (Ultimate)
  0x5f: "lucario", // Lucario (Brawl)
  0x60: "lucario", // Lucario (P+)
  0x61: "snake", // Snake (P+)
};

/** Brawl Minus 5.1.5 (2026-12-24). Its others there (Pichu 0x3f, Waluigi, Dr. Mario, Ridley) P+ has not. */
const MINUS: Record<number, string> = {
  0x40: "roy",
  0x41: "mewtwo",
};

/** The mods' fighters past P+'s kinds, by mm's id (server/config/games.json). */
const EX_FIGHTERS: Record<string, Record<number, string>> = {
  "cobalt-1.34": COBALT,
  "cobalt-1.35": COBALT,
  "rex-0.5": REX,
  "rex-raturdays-1.2.0": RATURDAYS,
  rplus: RATURDAYS,
  "vbrawl-v4": {},
  "combo-1.2.1": COMBO,
  "minus-5.1.5": MINUS,
};

/** The first kind past P+'s range: BrawlEx's own fighters. */
const FIRST_EX_KIND = 0x40;

/**
 * The P+ stock icon key for a character of a game (mm's id; "" or undefined for Project+): its own in P+, the same
 * character's in a mod (a mod's kinds below 0x40 are P+'s), a mod fighter's when it is a P+ character or a form of
 * one; null when P+ has no such character (a mod's own fighter, or one of a game whose fighters aren't known).
 */
export function gameCharacterStock(game: GameRef, kind: number): string | null {
  if (kind < FIRST_EX_KIND || isPPlus(game)) {
    return characterStockKeys[kind] ?? null;
  }
  return (game && EX_FIGHTERS[tablesOf(game)]?.[kind]) ?? null;
}

/** Whether a game's character is this Project+ one (its kind there), or a mod's form of it. */
export function isCharacter(game: GameRef, kind: number, character: number): boolean {
  const key = characterStockKeys[character];
  return key !== undefined && gameCharacterStock(game, kind) === key;
}

/** Every kind that is this Project+ character in some game: in another game one can be someone else (isCharacter). */
export function kindsOfCharacter(character: number): number[] {
  const key = characterStockKeys[character];
  const kinds = [characterStockKeys, ...Object.values(EX_FIGHTERS)].flatMap((table) =>
    Object.keys(table)
      .map(Number)
      .filter((kind) => table[kind] === key),
  );
  return [...new Set(kinds)].sort((a, b) => a - b);
}
