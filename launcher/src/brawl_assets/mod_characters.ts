// Character icons of BrawlEx / P+Ex mods (Cobalt, REX, REX Raturdays TE, P+Ex): read off the player's own SD card
// of the mod. Cobalt and REX run Stockless / SingleStockIcon (no per-fighter stock icons in StockFaceTex.brres), so
// every playable fighter's art lives in `info/portrite/InfFace<cosId*50 + costume + 1>.brres` (48x56 Battle
// Portraits), mapped from `gmCharacterKind` through BrawlEx's `BrawlEx/CSSSlotConfig/CSSSlotXX.dat` and
// `BrawlEx/CosmeticConfig/CosmeticXX.dat`. When a fighter has no Battle Portrait (e.g. a build that keeps
// StockFaceTex.brres), `menu/common/StockFaceTex.brres` (`InfStc.<cosId*50 + 1>`) is tried as a fallback.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { characterStockKeys } from "@common/game_characters";

import { STOCK_CHARACTERS } from "./catalog";
import type { BrresTexture } from "./formats/brres";
import { decodeTex0, listBrresTextures, parseBrres } from "./formats/brres";
import { findTextures } from "./formats/container";
import { encodePng } from "./png";
import type { GameFileSource } from "./sources";

export type ModCharacterIcons = Record<string, { file: string; name?: string }>;

/**
 * Vanilla Brawl / Project+ `gmCharacterKind` -> Brawl cosmetic id (`InfFace<cosId*50 + 1>` / `InfStc.<cosId*50 + 1>`),
 * derived from `characterStockKeys` (common/game_characters.ts) and `STOCK_CHARACTERS` (catalog.ts).
 */
const STOCK_ID_BY_KEY = new Map(STOCK_CHARACTERS.map((c) => [c.key, c.id]));
const VANILLA_COSMETIC_ID: Readonly<Record<number, number>> = {
  ...Object.fromEntries(
    Object.entries(characterStockKeys)
      .map(([kind, key]) => [Number(kind), STOCK_ID_BY_KEY.get(key)])
      .filter((entry): entry is [number, number] => entry[1] !== undefined),
  ),
  0x1d: 27, // Pokemon Trainer (omitted from P+'s characterStockKeys, present in Brawl)
};

/** First BrawlEx-only slot id where CSSSlot/Cosmetic ids are 1:1 with `gmCharacterKind` by default. */
const FIRST_EX_SLOT = 0x3f;

type CosmeticEntry = { cosId: number; name?: string };

function parseCosmeticConfig(buf: Buffer): CosmeticEntry | null {
  if (buf.length < 0x34 || buf.subarray(0, 4).toString("latin1") !== "COSC") {
    return null;
  }
  const cosId = buf[0x10];
  const name = buf.subarray(0x20, 0x34).toString("latin1").replace(/\0.*$/, "").trim();
  return { cosId, ...(name ? { name } : {}) };
}

type CssSlotEntry = { kind: number; cosSlot: number; firstCostume?: number };

/**
 * Parses a BrawlEx `CSSSlotConfig/CSSSlotXX.dat` (`CSSC`):
 *  - +0x0C (u32 BE): edit flags; bit 0 = override primary `gmCharacterKind` (+0x10), bit 1 = override cosmetic slot (+0x13).
 *  - +0x20..: costume pairs `(colorId, costumeId)` terminated by `(0x0C, 0x00)` or `0xFF`.
 */
function parseCssSlotConfig(cssId: number, buf: Buffer): CssSlotEntry | null {
  if (buf.length < 0x20 || buf.subarray(0, 4).toString("latin1") !== "CSSC") {
    return null;
  }
  const flags = buf.readUInt32BE(0x0c);
  const hasPrimary = (flags & 1) !== 0;
  const hasCosmetic = (flags & 2) !== 0;
  if (!hasPrimary && cssId < FIRST_EX_SLOT) {
    return null;
  }
  const kind = hasPrimary ? buf[0x10] : cssId;
  const cosSlot = hasCosmetic ? buf[0x13] : cssId;
  const firstCostume = buf.length >= 0x22 && buf[0x20] !== 0x0c && buf[0x20] !== 0xff ? buf[0x21] : undefined;
  return { kind, cosSlot, firstCostume };
}

function infFaceName(cosId: number, costumeOffset: number): string {
  return `InfFace${String(cosId * 50 + costumeOffset).padStart(4, "0")}.brres`;
}

function stockTexName(cosId: number, costumeOffset: number): string {
  return `InfStc.${String(cosId * 50 + costumeOffset).padStart(4, "0")}`;
}

/**
 * Writes `<dir>/<kind>.png` for every fighter on a BrawlEx mod's SD card (`sd` rooted at `/<folder>/pf/`).
 * Returns an empty map when the card has no `BrawlEx/CosmeticConfig` (e.g. vanilla Brawl / vBrawl).
 */
export async function extractModCharacterIcons(
  sd: GameFileSource | null,
  writeFile: (rel: string, data: Buffer) => Promise<void>,
  dir = "characters",
): Promise<{ characters: ModCharacterIcons; missing: string[] }> {
  const characters: ModCharacterIcons = {};
  const missing: string[] = [];
  if (!sd?.list) {
    return { characters, missing };
  }

  // 1. Read BrawlEx/CosmeticConfig/CosmeticXX.dat. Non-BrawlEx builds (vBrawl) have none and keep P+/disc stocks.
  const cosEntries = (await sd.list("BrawlEx/CosmeticConfig")).sort((a, b) => a.name.localeCompare(b.name));
  const cosmetics = new Map<number, CosmeticEntry>();
  for (const e of cosEntries) {
    if (e.isDirectory) {
      continue;
    }
    const m = /^Cosmetic([0-9A-Fa-f]{2})\.dat$/i.exec(e.name);
    if (!m) {
      continue;
    }
    const buf = await sd.read(`BrawlEx/CosmeticConfig/${e.name}`);
    const parsed = buf ? parseCosmeticConfig(buf) : null;
    if (parsed) {
      cosmetics.set(parseInt(m[1], 16), parsed);
    }
  }
  if (cosmetics.size === 0) {
    return { characters, missing };
  }

  // 2. Read BrawlEx/CSSSlotConfig/CSSSlotXX.dat to map `gmCharacterKind` -> cosmetic slot & default costume.
  const cssEntries = (await sd.list("BrawlEx/CSSSlotConfig")).sort((a, b) => a.name.localeCompare(b.name));
  const kindToCosSlot = new Map<number, number>();
  const kindToCostume = new Map<number, number>();
  for (const e of cssEntries) {
    if (e.isDirectory) {
      continue;
    }
    const m = /^CSSSlot([0-9A-Fa-f]{2})\.dat$/i.exec(e.name);
    if (!m) {
      continue;
    }
    const cssId = parseInt(m[1], 16);
    const buf = await sd.read(`BrawlEx/CSSSlotConfig/${e.name}`);
    if (!buf) {
      continue;
    }
    const parsed = parseCssSlotConfig(cssId, buf);
    if (parsed) {
      if (!kindToCosSlot.has(parsed.kind)) {
        kindToCosSlot.set(parsed.kind, parsed.cosSlot);
      }
      if (parsed.firstCostume !== undefined && !kindToCostume.has(parsed.kind)) {
        kindToCostume.set(parsed.kind, parsed.firstCostume);
      }
    } else if (
      cssId < FIRST_EX_SLOT &&
      buf.length >= 0x22 &&
      buf.subarray(0, 4).toString("latin1") === "CSSC" &&
      buf[0x20] !== 0x0c &&
      buf[0x20] !== 0xff
    ) {
      // Vanilla CSS slot without edit flags (e.g. Wario CSSSlot15 / ROB CSSSlot22): record its default costume.
      const kind = buf[0x10];
      if (VANILLA_COSMETIC_ID[kind] !== undefined && !kindToCostume.has(kind)) {
        kindToCostume.set(kind, buf[0x21]);
      }
    }
  }

  // 3. Combine vanilla kinds, CSSSlotConfig overrides (e.g. 0x32..0x3A Ridley/Waluigi/Lyn/Isaac/Dr. Mario/MMX/etc.
  //    and REX Mewtwo), and direct >= 0x3F CosmeticConfig entries (Excitebike, Cloud, PAC-MAN, Joker, etc.).
  const kindToCos = new Map<number, CosmeticEntry>();
  for (const [k, cosId] of Object.entries(VANILLA_COSMETIC_ID)) {
    kindToCos.set(Number(k), { cosId });
  }
  for (const [kind, cosSlot] of kindToCosSlot) {
    const c = cosmetics.get(cosSlot);
    if (c) {
      kindToCos.set(kind, c);
    }
  }
  for (const [kind, c] of cosmetics) {
    if (kind >= FIRST_EX_SLOT && !kindToCos.has(kind)) {
      kindToCos.set(kind, c);
    }
  }

  // 4. Index `info/portrite` once (case-insensitive) for fast Battle Portrait lookups.
  const portriteMap = new Map<string, string>();
  for (const e of await sd.list("info/portrite")) {
    if (!e.isDirectory) {
      portriteMap.set(e.name.toLowerCase(), e.name);
    }
  }

  // Lazy fallback to StockFaceTex.brres only when a fighter has no Battle Portrait.
  let stockTextures: Map<string, BrresTexture> | null | undefined;
  const getStockTextures = async (): Promise<Map<string, BrresTexture> | null> => {
    if (stockTextures !== undefined) {
      return stockTextures;
    }
    const buf = await sd.read("menu/common/StockFaceTex.brres");
    if (!buf) {
      stockTextures = null;
      return null;
    }
    try {
      const m = new Map<string, BrresTexture>();
      for (const t of listBrresTextures(parseBrres(buf))) {
        if (t.tex.width >= 16 && t.tex.height >= 16) {
          m.set(t.tex.name, t);
        }
      }
      stockTextures = m;
    } catch {
      stockTextures = null;
    }
    return stockTextures;
  };

  // 5. Decode and write `<dir>/<kind>.png` for every fighter with an icon on the card.
  for (const [kind, info] of [...kindToCos.entries()].sort((a, b) => a[0] - b[0])) {
    const costume = kindToCostume.get(kind) ?? 0;
    const offsets = costume > 0 ? [costume + 1, 1] : [1];
    let tex: BrresTexture | undefined;

    for (const off of offsets) {
      const real = portriteMap.get(infFaceName(info.cosId, off).toLowerCase());
      if (!real) {
        continue;
      }
      const buf = await sd.read(`info/portrite/${real}`);
      if (!buf) {
        continue;
      }
      try {
        const found = findTextures(buf).find((t) => t.tex.width >= 16 && t.tex.height >= 16);
        if (found) {
          tex = found;
          break;
        }
      } catch {
        // Malformed portrite file: skip and try next candidate.
      }
    }

    if (!tex) {
      const stocks = await getStockTextures();
      if (stocks) {
        for (const off of offsets) {
          const found = stocks.get(stockTexName(info.cosId, off));
          if (found) {
            tex = found;
            break;
          }
        }
      }
    }

    if (!tex) {
      missing.push(`char:${kind}`);
      continue;
    }

    const img = decodeTex0(tex.tex, tex.palette);
    const file = `${dir}/${kind}.png`;
    await writeFile(file, encodePng(img.width, img.height, img.rgba));
    characters[String(kind)] = { file, ...(info.name ? { name: info.name } : {}) };
  }

  return { characters, missing };
}
