// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";
import { gameCasualStages, gameHiddenStages, gameStagePages } from "@common/game_stages";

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
 * the card's.
 *
 * A mod whose stage select is one of its own presets (OWN_SELECT: Cobalt 1.35's default, Switch00.rss; bug report #606,
 * 2026-12-11) gets that preset as the file, its page table, hazard switch and all, with the casual list on: the netplay
 * boot shows its pages (online, and offline play in the same Dolphin) where it showed P+'s. The slot table is the same
 * in both files. The netplay boot's presets (L/R in the STAGE SWITCH) are the card's: FF (this file), then 01..06.
 *
 * A game with stages that are not played online (`gameHiddenStages`: Combo Mode's The Pit) gets them off the pages of
 * this file and of the card's other presets (each loads its own page table into the game with its switch), the
 * positions after them one down with their bits: the netplay boot's stage select never shows them.
 */

const SWITCH_DIR = "pf/stage/switch";
const SWITCH = `${SWITCH_DIR}/SwitchFF.rss`;
/** The preset whose stage select a game's netplay boot shows, by mm's id; P+'s design files only. */
const OWN_SELECT: Record<string, string> = {
  "cobalt-1.35": "pf/stage/switch/Switch00.rss",
};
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

const isOn = (rss: Buffer, page: number, pos: number) =>
  pos < MAIN_BITS
    ? (rss.readUInt32BE(page * PAGE_BYTES + 2) >>> pos) & 1
    : (rss[page * PAGE_BYTES + 1] >> (pos - MAIN_BITS)) & 1;

/**
 * A P+ v3.2 design switch file with `hide`'s stages off its own pages: their slots out of the page table, the stages
 * after them one place on, each with its random switch bit; null when no page has one (or the file has no pages).
 */
export function withoutStages(rss: Buffer, hide: readonly number[]): Buffer | null {
  const pages = switchFilePages(rss);
  if (!pages || !pages.some((page) => page.some((id) => hide.includes(id)))) {
    return null;
  }
  const out = Buffer.from(rss);
  pages.forEach((page, p) => {
    const at = PAGE_TABLE + PAGE_TABLE_STRIDE * p;
    const kept = page.map((id, pos) => ({ id, pos })).filter(({ id }) => !hide.includes(id));
    const slots = kept.map(({ pos }) => rss[at + 1 + pos]);
    out.fill(0, at, at + PAGE_TABLE_STRIDE);
    out[at] = slots.length;
    out.set(slots, at + 1);
    let main = 0;
    let ext = 0;
    kept.forEach(({ pos }, to) => {
      if (!isOn(rss, p, pos)) {
        return;
      }
      if (to < MAIN_BITS) {
        main |= 1 << to;
      } else {
        ext |= 1 << (to - MAIN_BITS);
      }
    });
    out[p * PAGE_BYTES + 1] = ext;
    out.writeUInt32BE(main >>> 0, p * PAGE_BYTES + 2);
  });
  return out;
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

const sortedIds = (pages: readonly (readonly number[])[]) => pages.flat().sort((a, b) => a - b);

/**
 * The netplay random switch our copy of a mod's card needs (`game`: mm's id): its casual list on, in its own stage
 * select's file (OWN_SELECT) where it has one. Nothing for Project+, a game whose pages or lists the launcher doesn't
 * know, a card without the file (or the preset), a card whose page table is not the launcher's (another release: the
 * places would be other stages), or a card whose switch is that already. With hidden stages, also the card's other
 * presets without them.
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
    const presetPath = OWN_SELECT[game] ? `/${folder}/${OWN_SELECT[game]}` : null;
    if (presetPath && !(await fat.exists(presetPath))) {
      log?.(`${folder} has no ${presetPath}: its netplay stage switch is kept`);
      return [];
    }
    const hide = gameHiddenStages(game);
    const card = presetPath ? await fat.readFile(presetPath) : rss;
    // The launcher's pages are the card's without its hidden stages.
    const base = (hide.length && withoutStages(card, hide)) || card;
    const own = switchFilePages(base);
    // A preset may order its stages otherwise from release to release (Cobalt 1.35's Switch00 has Training Room on
    // page 1 and 1.35.1's on page 2): its own pages place the list, as long as they hold the build's stages.
    const fits = (o: number[][]) =>
      presetPath ? sameStages([sortedIds(o)], [sortedIds(pages)]) : sameStages(o, pages);
    if ((own && !fits(own)) || (presetPath && (!own || base.length !== rss.length)) || (hide.length && !own)) {
      log?.(`${folder}'s stage select is not ${game}'s as the launcher knows it: its netplay stage switch is kept`);
      return [];
    }
    const missing = stages.filter((id) => !pages.some((page) => page.includes(id)));
    if (missing.length) {
      log?.(`${game}'s stages ${missing.join(", ")} are not on its stage select: its netplay stage switch is kept`);
      return [];
    }
    const fixed = randomSwitch(base, presetPath && own ? own : pages, stages) ?? base;
    const out: CardFile[] = [];
    if (!fixed.equals(rss)) {
      const from = presetPath ? `${presetPath}'s stage select, ` : "";
      const off = hide.length ? `, without ${hide.join(", ")}` : "";
      log?.(
        `${folder}'s netplay stage switch: ${from}${game}'s casual list on (${stages.length} stages${off}, ${sdPath})`,
      );
      out.push({ sdPath, data: fixed });
    }
    // The card's other presets: their own switches, without the hidden stages.
    if (hide.length) {
      for (const e of await fat.readdir(`/${folder}/${SWITCH_DIR}`)) {
        const presetFile = `/${folder}/${SWITCH_DIR}/${e.name}`;
        if (e.isDirectory || !/^Switch.*\.rss$/i.test(e.name) || presetFile.toLowerCase() === sdPath.toLowerCase()) {
          continue;
        }
        const data = withoutStages(await fat.readFile(presetFile), hide);
        if (data) {
          log?.(`${folder}'s stage switch preset ${e.name}: without ${hide.join(", ")}`);
          out.push({ sdPath: presetFile, data });
        }
      }
    }
    return out;
  } catch (err) {
    log?.(`Could not check ${folder}'s stage switch on ${image}: ${err instanceof Error ? err.message : String(err)}`);
    return [];
  } finally {
    await fat?.close().catch(() => undefined);
  }
}
