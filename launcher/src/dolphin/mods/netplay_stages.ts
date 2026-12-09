// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";
import { gameCasualStages, gameStagePages } from "@common/game_stages";

import type { CardFile } from "./netplay_menu";

/**
 * A mod's random stage switch online is its own casual list.
 *
 * When the game boots for netplay (P+'s Netplay Launcher and `NETPLAY.GCT`, as every online game and the plugin's own
 * offline play do), P+'s design loads `pf/stage/switch/SwitchFF.rss` as the random stage switch (`RSS_EXDATA`: per
 * page 6 bytes, byte 1 positions 31.., then a u32 of positions 0..30; the rules menu's RANDOM STAGE SWITCH shows it,
 * P+'s random draws from it), and never writes it back. Cobalt X ships P+'s SwitchFF.rss byte for byte, so its switch
 * had P+'s 15 legal stages' places on, which are other stages there (Bowser's Castle, Wario Land, Sectonia's Gem...;
 * board card, 2026-12-09). vBrawl's had its first five on, REX's and Raturdays' nearly all. P+'s own (its 15 legal
 * stages) is its casual list.
 *
 * Our copy of a mod's card gets the file with the mod's casual list on (mm's games table, `gameCasualStages`: the
 * list its rooms' random stages are drawn from), each stage at its place on the mod's pages (`gameStagePages`). The
 * rest of the file (the pages' toggle bytes, the hazard switch after them, P+'s design's own page and slot tables) is
 * the card's. Offline play reads the player's own switch and the card's presets, as before.
 */

const SWITCH = "pf/stage/switch/SwitchFF.rss";
const PAGES = 5;
const PAGE_BYTES = 6;
const MAIN_BITS = 31;
const SLOTS = 39;
// P+ v3.2's design keeps its page table in the file (0x3C: 5 pages of {count, 39 slots}) and its slot table after it
// (0x104: {stage id, cosmetic} per slot); P+'s older design (REX, Raturdays) has a 0x40-byte file without them.
const PAGE_TABLE = 0x3c;
const PAGE_TABLE_STRIDE = 0x28;
const SLOT_TABLE = 0x104;

/** The stage ids of a P+ v3.2 design switch file's own pages; null for a file without them. */
export function switchFilePages(rss: Buffer): number[][] | null {
  if (rss.length < SLOT_TABLE + 2 * 0x100) {
    return null;
  }
  const pages: number[][] = [];
  for (let p = 0; p < PAGES; p++) {
    const at = PAGE_TABLE + PAGE_TABLE_STRIDE * p;
    const count = Math.min(rss[at], SLOTS);
    if (count === 0) {
      break;
    }
    pages.push([...rss.subarray(at + 1, at + 1 + count)].map((slot) => rss[SLOT_TABLE + 2 * slot]));
  }
  return pages;
}

/**
 * The switch file with exactly `stages` on (each at its place on `pages`), or null when it already has them or is too
 * short to be one.
 */
export function randomSwitch(
  rss: Buffer,
  pages: readonly (readonly number[])[],
  stages: readonly number[],
): Buffer | null {
  if (rss.length < PAGES * PAGE_BYTES || pages.length > PAGES) {
    return null;
  }
  const on = new Set(stages);
  const out = Buffer.from(rss);
  for (let p = 0; p < PAGES; p++) {
    let main = 0;
    let ext = 0;
    (pages[p] ?? []).slice(0, SLOTS).forEach((id, pos) => {
      if (!on.has(id)) {
        return;
      }
      if (pos < MAIN_BITS) {
        main |= 1 << pos;
      } else {
        ext |= 1 << (pos - MAIN_BITS);
      }
    });
    out[p * PAGE_BYTES + 1] = ext;
    out.writeUInt32BE(main >>> 0, p * PAGE_BYTES + 2);
  }
  return out.equals(rss) ? null : out;
}

const sameStages = (a: readonly (readonly number[])[], b: readonly (readonly number[])[]) =>
  a.length === b.length && a.every((page, i) => page.length === b[i].length && page.every((id, k) => id === b[i][k]));

/**
 * The netplay random switch our copy of a mod's card needs (`game`: mm's id): its casual list on. Nothing for Project+,
 * a game whose pages or lists the launcher doesn't know, a card without the file, a card whose own page table is not
 * the launcher's (another release: the places would be other stages), or a card whose switch is that list already.
 */
export async function netplayStageSwitchFix(
  image: string,
  folder: string,
  game: string,
  log?: (m: string) => void,
): Promise<CardFile[]> {
  const pages = gameStagePages(game);
  const stages = gameCasualStages(game);
  if (!pages || !stages) {
    return [];
  }
  let fat: FatImage | null = null;
  try {
    fat = await FatImage.open(image);
    const sdPath = `/${folder}/${SWITCH}`;
    if (!(await fat.exists(sdPath))) {
      return [];
    }
    const rss = await fat.readFile(sdPath);
    const own = switchFilePages(rss);
    if (own && !sameStages(own, pages)) {
      log?.(`${folder}'s stage select is not ${game}'s as the launcher knows it: its netplay stage switch is kept`);
      return [];
    }
    const missing = stages.filter((id) => !pages.some((page) => page.includes(id)));
    if (missing.length) {
      log?.(`${game}'s stages ${missing.join(", ")} are not on its stage select: its netplay stage switch is kept`);
      return [];
    }
    const fixed = randomSwitch(rss, pages, stages);
    if (!fixed) {
      return [];
    }
    log?.(`${folder}'s netplay stage switch: ${game}'s casual list on (${stages.length} stages, ${sdPath})`);
    return [{ sdPath, data: fixed }];
  } catch (err) {
    log?.(`Could not check ${folder}'s stage switch on ${image}: ${err instanceof Error ? err.message : String(err)}`);
    return [];
  } finally {
    await fat?.close().catch(() => undefined);
  }
}
