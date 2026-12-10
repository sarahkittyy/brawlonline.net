// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";

import type { CardFile } from "./netplay_menu";

/**
 * A random stage variant whose file the card does not have.
 *
 * P+'s stage files (`StageFiles.asm`, "Stage Roster Expansion System") build a stage's file name from its STEX param
 * (`pf/stage/stageinfo/<name>.param`): `STG<file>_<substage>.pac`. A param whose operation type (+0x16) is random
 * (anything but 0 and 0xFF) picks the substage with `randi(range)` (+0x17), 0 to range-1, from the suffixes listed at
 * +0x2C, each time the stage loads. When one of those files is not on the card, nor on the disc, the stage loads
 * nothing and the game crashes in the match's loading (Dolphin and EmissaryRecomp alike). Cobalt X 1.35's
 * Shadow Moses (right alternate, `Shadow_Moses_R.param`) lists six (Gekko, Ray, Rex, Mesa Gekko, Mesa Ray, Mesa Rex)
 * and ships five: `STGSHADOWMOSES_R_CS_05_Mesa_Rex.PAC` is missing, so one load in six crashed (bug report #559).
 *
 * Our copy of such a card has the nearest variant before the missing one (else after it) under the missing one's
 * name. The pick is the game's as before (`randi` is called the same), so a match between two copies loads the
 * same file on both; a copy without the fix crashed on that pick anyway. Only for a stage that has some of its
 * variants on the card: one with none of them is not on the build's stage select (REX Raturdays took stages off its
 * card and kept their params) or plays them from the disc. A param that keeps the game's substage (+0x14 bit 0x20)
 * or loads two files (0x08) names no suffix this way and is left alone, as are Brawl's own stages with variants on
 * the disc.
 */

// Brawl's stage files with substages on the disc (`STG<stem>_<n>.pac`): a card may hold some of them and leave the
// rest to the disc.
const DISC_STEMS = new Set(["METALGEAR", "EMBLEM", "VILLAGE", "MARIOPAST", "TENGAN", "STARFOX", "EDIT", "TARGETLV"]);

const KEEP_SUBSTAGE = 0x20;
const DUAL_PAC = 0x08;

export type StexSubstages = { file: string; random: boolean; range: number; substages: string[] };

function stexString(param: Buffer, at: number): string | null {
  if (at >= param.length) {
    return null;
  }
  const end = param.indexOf(0, at);
  return param.toString("latin1", at, end < 0 ? param.length : end);
}

/** A STEX param's stage file and its random substages (`random` false: it picks none), or null when it is not one. */
export function stexSubstages(param: Buffer): StexSubstages | null {
  if (param.length < 0x2c || param.toString("latin1", 0, 4) !== "STEX") {
    return null;
  }
  const strings = param.readUInt32BE(4);
  const file = stexString(param, strings + param.readUInt32BE(0x1c));
  if (!file || strings < 0x2c || strings > param.length) {
    return null;
  }
  const flags = param.readUInt16BE(0x14);
  const type = param.readUInt8(0x16);
  const range = param.readUInt8(0x17);
  const substages: string[] = [];
  for (let at = 0x2c; at + 4 <= strings; at += 4) {
    substages.push(stexString(param, strings + param.readUInt32BE(at)) ?? "");
  }
  const random = (flags & (KEEP_SUBSTAGE | DUAL_PAC)) === 0 && type !== 0 && type !== 0xff && range > 0;
  return { file, random, range, substages };
}

/**
 * The files our copy of a mod's card needs so that every random stage variant it can pick loads: a stand-in under
 * each missing variant's name, for a stage with some of its variants on the card. Nothing on any other card; a card
 * it cannot read gets nothing.
 */
export async function substageFix(image: string, folder: string, log?: (m: string) => void): Promise<CardFile[]> {
  let fat: FatImage | null = null;
  try {
    fat = await FatImage.open(image);
    const root = `/${folder}/pf/stage`;
    if (!(await fat.exists(`${root}/stageinfo`)) || !(await fat.exists(`${root}/melee`))) {
      return [];
    }
    const melee = new Map<string, string>();
    for (const e of await fat.readdir(`${root}/melee`)) {
      if (!e.isDirectory) {
        melee.set(e.name.toUpperCase(), e.name);
      }
    }
    const params = (await fat.readdir(`${root}/stageinfo`))
      .filter((e) => !e.isDirectory && e.name.toLowerCase().endsWith(".param"))
      .map((e) => e.name)
      .sort();
    const out: CardFile[] = [];
    const added = new Set<string>();
    for (const name of params) {
      const stex = stexSubstages(await fat.readFile(`${root}/stageinfo/${name}`));
      if (!stex?.random || stex.range > stex.substages.length || DISC_STEMS.has(stex.file.toUpperCase())) {
        continue;
      }
      const files = stex.substages.slice(0, stex.range).map((s) => `STG${stex.file}_${s}.pac`);
      const have = files.map((f) => melee.get(f.toUpperCase()) ?? null);
      if (have.every((f) => f === null) || have.every((f) => f !== null)) {
        continue;
      }
      for (let i = 0; i < files.length; i++) {
        if (have[i] !== null || added.has(files[i].toUpperCase())) {
          continue;
        }
        let from = -1;
        for (let d = 1; from < 0 && d < files.length; d++) {
          from = have[i - d] ? i - d : have[i + d] ? i + d : -1;
        }
        const standIn = have[from] as string;
        const sdPath = `${root}/melee/${files[i].toUpperCase().replace(/\.PAC$/, ".pac")}`;
        out.push({ sdPath, data: await fat.readFile(`${root}/melee/${standIn}`) });
        added.add(files[i].toUpperCase());
        log?.(
          `${folder}'s ${name} can pick ${files[i]}, which the card does not have: the copy has ${standIn} under its name`,
        );
      }
    }
    return out;
  } catch (err) {
    log?.(
      `Could not check ${folder}'s stage variants on ${image}: ${err instanceof Error ? err.message : String(err)}`,
    );
    return [];
  } finally {
    await fat?.close().catch(() => undefined);
  }
}
