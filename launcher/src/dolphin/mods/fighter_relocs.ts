// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";

import type { CardFile } from "./netplay_menu";

/**
 * A fighter's move scripts with a relocation entry on a number.
 *
 * A fighter's moveset (`pf/fighter/<name>/Fit<Name>.pac`: an ARC whose first file, at 0x60, is type 1 index 0) has a
 * table of the words that hold an offset into it (header: size, table offset, entry count, sections, externals; data
 * offsets count from 0x20). When the file loads, the game adds the moveset's address in memory to each of them. Each
 * PSA event is a pair {event id, offset of its arguments}, and each argument a pair {type, value}: only a type 2
 * (pointer) value is an offset.
 *
 * Some mods' files list a number among them. REX 0.5's and Raturdays' Master Chief list the SDI multiplier (a scalar,
 * 0) and the flags (0x39033A00) of up-tilt hit 4's first hitbox (`06150F00` id 0), so in the game the SDI multiplier
 * is the moveset's address / 60000, about -30768 (P+'s ASDI then throws a victim holding a direction into the blast
 * zone), and the flags are 0x39033A00 + that address. Two machines that load the file at different addresses play
 * that hit differently: the "Chief up-tilt" desyncs (bug reports #550, #572, #621, #622, #664, #692). Bayonetta on
 * REX and Cobalt (DownAttackU's body collision `06050100`, 2) and Combo Mode's Dedede Special and Roy Ex have one each.
 *
 * Our copy of such a card has those entries off the table, and the file is otherwise as it came: the game reads the
 * values the mod's authors wrote, on every machine. Only arguments of collision events (`06xxxxxx`), none of which
 * takes a pointer: an event elsewhere whose offset argument is not typed 2 (Chief's `00090100`) still needs its entry.
 */

const ARC_MAGIC = 0x41524300; // "ARC\0"
const SUBFILE_HEADER = 0x40;
const MOVESET_AT = 0x60;
const DATA_BASE = 0x20;
const MOVESET_TYPE = 1;
const COLLISION_GROUP = 0x06;
const POINTER = 2;
const MAX_ARG_TYPE = 6;
const MAX_ARGS = 32;

type Moveset = { size: number; table: number; count: number };

function moveset(pac: Buffer): Moveset | null {
  if (pac.length < MOVESET_AT + DATA_BASE || pac.readUInt32BE(0) !== ARC_MAGIC) {
    return null;
  }
  if (pac.readUInt16BE(SUBFILE_HEADER) !== MOVESET_TYPE || pac.readUInt16BE(SUBFILE_HEADER + 2) !== 0) {
    return null;
  }
  const arcSize = pac.readUInt32BE(SUBFILE_HEADER + 4);
  if (MOVESET_AT + arcSize > pac.length) {
    return null;
  }
  const size = pac.readUInt32BE(MOVESET_AT);
  const table = pac.readUInt32BE(MOVESET_AT + 4);
  const count = pac.readUInt32BE(MOVESET_AT + 8);
  const sections = pac.readUInt32BE(MOVESET_AT + 12) + pac.readUInt32BE(MOVESET_AT + 16);
  if (size > arcSize || DATA_BASE + table + count * 4 + sections * 8 > size) {
    return null;
  }
  return { size, table, count };
}

/** Whether `pac`'s head (its first 0x48 bytes) is an ARC whose first file is a moveset. */
export function isMovesetHead(head: Buffer): boolean {
  return (
    head.length >= SUBFILE_HEADER + 4 &&
    head.readUInt32BE(0) === ARC_MAGIC &&
    head.readUInt16BE(SUBFILE_HEADER) === MOVESET_TYPE &&
    head.readUInt16BE(SUBFILE_HEADER + 2) === 0
  );
}

/**
 * The relocation entries (their indices in the table) of `pac`'s moveset that point at a collision event's argument
 * of a type other than pointer. Empty for a file that is not a moveset or has none.
 */
export function strayCollisionRelocs(pac: Buffer): number[] {
  const m = moveset(pac);
  if (!m) {
    return [];
  }
  const data = MOVESET_AT + DATA_BASE;
  const u32 = (offset: number) => pac.readUInt32BE(data + offset);
  const targets = new Map<number, number>();
  for (let i = 0; i < m.count; i++) {
    const t = u32(m.table + 4 * i);
    if (t % 4 !== 0 || t + 4 > m.table) {
      return [];
    }
    targets.set(t, i);
  }
  const out = new Set<number>();
  for (const at of targets.keys()) {
    if (at < 4) {
      continue;
    }
    const event = u32(at - 4);
    const args = u32(at);
    const n = (event >>> 8) & 0xff;
    if (event >>> 24 !== COLLISION_GROUP || (event & 0xff) !== 0 || n < 1 || n > MAX_ARGS) {
      continue;
    }
    if (args % 4 !== 0 || args + 8 * n > m.table) {
      continue;
    }
    const types = Array.from({ length: n }, (_, j) => u32(args + 8 * j));
    if (types.some((t) => t > MAX_ARG_TYPE)) {
      continue;
    }
    types.forEach((type, j) => {
      const entry = targets.get(args + 8 * j + 4);
      if (type !== POINTER && entry !== undefined) {
        out.add(entry);
      }
    });
  }
  return [...out].sort((a, b) => a - b);
}

/**
 * `pac` with relocation entries `entries` taken off its moveset's table: the entries after them and the sections and
 * names that follow move up, the bytes freed at the end are zero, and every size is as it was.
 */
export function withoutRelocs(pac: Buffer, entries: number[]): Buffer {
  const m = moveset(pac);
  if (!m || entries.length === 0) {
    return pac;
  }
  const drop = new Set(entries);
  const tableAt = MOVESET_AT + DATA_BASE + m.table;
  const end = MOVESET_AT + m.size;
  const kept: Buffer[] = [];
  for (let i = 0; i < m.count; i++) {
    if (!drop.has(i)) {
      kept.push(pac.subarray(tableAt + 4 * i, tableAt + 4 * i + 4));
    }
  }
  const body = Buffer.concat([...kept, pac.subarray(tableAt + 4 * m.count, end)]);
  const out = Buffer.from(pac);
  out.fill(0, tableAt, end);
  body.copy(out, tableAt);
  out.writeUInt32BE(kept.length, MOVESET_AT + 8);
  return out;
}

const MOVESET_NAME = /^fit.*\.pac$/i;
// A costume (FitMario00.pac, FitMarioEtc05.pac) or an animation file: never the moveset.
const NOT_MOVESET = /(\d\d\.pac$|motion)/i;

/**
 * The fighter files our copy of a mod's card needs in place of its own: each moveset with a relocation entry on a
 * collision event's number, without it. Nothing on a card that has none; a card it cannot read gets nothing.
 */
export async function fighterRelocFix(image: string, folder: string, log?: (m: string) => void): Promise<CardFile[]> {
  let fat: FatImage | null = null;
  try {
    fat = await FatImage.open(image);
    // The card's own spelling (REX: pf/Fighter), so that what is written goes over its file.
    const pf = `/${folder}/pf`;
    const fighters = (await fat.exists(pf))
      ? (await fat.readdir(pf)).find((e) => e.isDirectory && e.name.toLowerCase() === "fighter")
      : undefined;
    if (!fighters) {
      return [];
    }
    const root = `${pf}/${fighters.name}`;
    const out: CardFile[] = [];
    const dirs = (await fat.readdir(root)).filter((e) => e.isDirectory).map((e) => e.name);
    for (const dir of dirs.sort()) {
      const names = (await fat.readdir(`${root}/${dir}`))
        .filter((e) => !e.isDirectory && MOVESET_NAME.test(e.name) && !NOT_MOVESET.test(e.name))
        .map((e) => e.name)
        .sort();
      for (const name of names) {
        const sdPath = `${root}/${dir}/${name}`;
        if (!isMovesetHead(await fat.readFileHead(sdPath, SUBFILE_HEADER + 4))) {
          continue;
        }
        const pac = await fat.readFile(sdPath);
        const stray = strayCollisionRelocs(pac);
        if (stray.length === 0) {
          continue;
        }
        out.push({ sdPath, data: withoutRelocs(pac, stray) });
        const data = MOVESET_AT + DATA_BASE;
        const table = pac.readUInt32BE(MOVESET_AT + 4);
        const at = stray.map((i) => `0x${pac.readUInt32BE(data + table + 4 * i).toString(16)}`);
        log?.(`${folder}'s ${dir}/${name} relocated ${stray.length} collision value(s) (${at.join(", ")}): taken off`);
      }
    }
    return out;
  } catch (err) {
    log?.(`Could not check ${folder}'s fighter files on ${image}: ${err instanceof Error ? err.message : String(err)}`);
    return [];
  } finally {
    await fat?.close().catch(() => undefined);
  }
}
