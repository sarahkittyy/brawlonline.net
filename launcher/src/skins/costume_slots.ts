// Project+'s costume files (docs/design/skins.md §2): which file each CSS costume of a fighter loads.
//
// A costume is `pf/fighter/<folder>/Fit<Name><NN>.pac`. Masquerade's lists
// (`pf/info/costumeslots/<cosmetic id>.masq`, 102 bytes, read into RAM at boot) give each CSS slot its
// file: pairs of (team colour, file number), the first slot first, up to the pair whose colour is
// 0x0C. File numbers are written in decimal ("FitMario15.pac" for 0x0F). Game & Watch has one model
// file per range of numbers (P+'s LoadFlags.asm), his colours being in the file's animations.

/** gmCharacterKind -> [Masquerade's cosmetic id, fighter folder, file name]. P+'s playable fighters. */
const FIGHTERS: Record<number, readonly [number, string, string]> = {
  0x00: [0, "mario", "Mario"],
  0x01: [1, "donkey", "Donkey"],
  0x02: [2, "link", "Link"],
  0x03: [3, "samus", "Samus"],
  0x04: [4, "szerosuit", "SZerosuit"],
  0x05: [5, "yoshi", "Yoshi"],
  0x06: [6, "kirby", "Kirby"],
  0x07: [7, "fox", "Fox"],
  0x08: [8, "pikachu", "Pikachu"],
  0x09: [9, "luigi", "Luigi"],
  0x0a: [10, "captain", "Captain"],
  0x0b: [11, "ness", "Ness"],
  0x0c: [12, "koopa", "Koopa"],
  0x0d: [13, "peach", "Peach"],
  0x0e: [14, "zelda", "Zelda"],
  0x0f: [15, "sheik", "Sheik"],
  0x10: [16, "popo", "Popo"],
  0x13: [17, "marth", "Marth"],
  0x14: [18, "gamewatch", "GameWatch"],
  0x15: [19, "falco", "Falco"],
  0x16: [20, "ganon", "Ganon"],
  0x17: [21, "wario", "Wario"],
  0x18: [22, "metaknight", "MetaKnight"],
  0x19: [23, "pit", "Pit"],
  0x1a: [24, "pikmin", "Pikmin"],
  0x1b: [25, "lucas", "Lucas"],
  0x1c: [26, "diddy", "Diddy"],
  0x1e: [28, "pokelizardon", "PokeLizardon"],
  0x20: [29, "pokezenigame", "PokeZenigame"],
  0x22: [30, "pokefushigisou", "PokeFushigisou"],
  0x23: [31, "dedede", "Dedede"],
  0x24: [32, "lucario", "Lucario"],
  0x25: [33, "ike", "Ike"],
  0x26: [34, "robot", "Robot"],
  0x27: [35, "purin", "Purin"],
  0x28: [36, "toonlink", "ToonLink"],
  0x29: [37, "wolf", "Wolf"],
  0x2a: [38, "snake", "Snake"],
  0x2b: [39, "sonic", "Sonic"],
  0x32: [41, "roy", "Roy"],
  0x33: [40, "mewtwo", "Mewtwo"],
  0x35: [42, "knuckles", "Knuckles"],
};

const MASQ_END = 0x0c;
/** Masquerade's most costumes a fighter (Masquerade.asm: 50). */
export const MAX_SLOTS = 50;

/** The fighters a preview can show (gmCharacterKind), in kind order. */
export const PREVIEW_KINDS: readonly number[] = Object.keys(FIGHTERS)
  .map(Number)
  .sort((a, b) => a - b);

export function knowsFighter(kind: number): boolean {
  return FIGHTERS[kind] !== undefined;
}

/** A fighter's Masquerade list on a card whose game folder is `root` ("/Project+"). */
export function masqPath(root: string, kind: number): string | null {
  const f = FIGHTERS[kind];
  return f ? `${root}/pf/info/costumeslots/${String(f[0]).padStart(2, "0")}.masq` : null;
}

/** The file numbers of a Masquerade list, slot by slot. */
export function parseMasq(data: Buffer): number[] {
  const out: number[] = [];
  for (let i = 0; i + 1 < data.length && out.length < MAX_SLOTS; i += 2) {
    if (data[i] === MASQ_END) {
      break;
    }
    out.push(data[i + 1]);
  }
  return out;
}

/** The file Game & Watch's costume number `n` loads (LoadFlags.asm: 0-19, 20-29, 30-39, 40 on). */
function gameWatchFile(n: number): number {
  return n < 20 ? 0 : n < 30 ? 1 : n < 40 ? 2 : 3;
}

/** The costume file of a fighter's file number `n` on a card whose game folder is `root`. */
export function costumeFilePath(root: string, kind: number, n: number): string | null {
  const f = FIGHTERS[kind];
  if (!f || n < 0 || n > 99) {
    return null;
  }
  const file = kind === 0x14 ? gameWatchFile(n) : n;
  return `${root}/pf/fighter/${f[1]}/Fit${f[2]}${String(file).padStart(2, "0")}.pac`;
}
