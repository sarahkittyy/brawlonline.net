// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";

import type { CardFile } from "./netplay_menu";

/**
 * The online waiting room's stage on a card without its Training Room.
 *
 * Unranked's and Ranked's waiting room is Brawl's own: a one-player match on stage kind 0x37 (Online Training), which
 * P+'s stage files (`StageFiles.asm`) load as the card has it: `pf/stage/stageslot/37.asl` names a param file for each
 * held button (`Training`, `Training_L`, ...), and each `pf/stage/stageinfo/<name>.param` (STEX) names the stage's
 * file (`pf/stage/melee/STG<name>[_<substage>].pac`), module and tracklist. P+, REX 0.5 and Cobalt have the Training
 * Room's files there. REX Raturdays TE 1.2.0 took the stage out of its stage select and its files off the card but kept
 * its ASL and params (`TRAININGROOM`): the room loaded no stage and was a black void (board card, 2026-12-09).
 *
 * Our copy of such a card plays the room on a stand-in instead: each param the room's ASL names is the stand-in's. The
 * stand-in is the card's own Online Training when it ships one (`stageinfo/Online_Training.param` naming a stage file
 * the card has: R+ added `STGONLINETRAINING.pac`, its own Online Training stage, 2026-12-10), else Hammer Express (the
 * board card's pick for Raturdays). The room is still stage kind 0x37, which is what Dolphin, EmissaryRecomp and the
 * plugin know it by (GameplayRollback.cpp IsWaitingRoom), so only the card changes, and the plugin's Sandbag comes on
 * either stage (training_room.cpp). Kind 0x37 is nothing else on such a card: its stage select has no Training Room.
 * Nothing for a card whose room has its files, has no ASL for it (vBrawl: the disc's Online Training), or has neither
 * stand-in.
 */

const ROOM_ASL = "pf/stage/stageslot/37.asl";
const ROOM_STAGE = "Training";
/** The stand-ins, first choice first: the card's own Online Training, then Hammer Express. */
const STAND_INS = ["Online_Training", "Hammer_Express"];
// Brawl's own Online Training, on the disc (never on a card).
const DISC_ROOM_FILE = "ONLINETRAINING";

/** The param names an ASL (stage slot) file lists: "ASLS", u16 count, u16 names' offset, then {u16 buttons, u16 name}. */
export function aslNames(asl: Buffer): string[] {
  if (asl.length < 8 || asl.toString("latin1", 0, 4) !== "ASLS") {
    return [];
  }
  const count = asl.readUInt16BE(4);
  const names = asl.readUInt16BE(6);
  const out: string[] = [];
  for (let i = 0; i < count && 8 + 4 * i + 4 <= asl.length; i++) {
    const at = names + asl.readUInt16BE(8 + 4 * i + 2);
    if (at >= asl.length) {
      continue;
    }
    const end = asl.indexOf(0, at);
    const name = asl.toString("latin1", at, end < 0 ? asl.length : end);
    if (name && !out.includes(name)) {
      out.push(name);
    }
  }
  return out;
}

/** The stage file's name a STEX param names (its +0x1C, from the strings at its +0x04), or null. */
export function stexStageFile(param: Buffer): string | null {
  if (param.length < 0x2c || param.toString("latin1", 0, 4) !== "STEX") {
    return null;
  }
  const at = param.readUInt32BE(4) + param.readUInt32BE(0x1c);
  if (at >= param.length) {
    return null;
  }
  const end = param.indexOf(0, at);
  return param.toString("latin1", at, end < 0 ? param.length : end) || null;
}

/** Whether the card's stage files have `name`'s (`STG<name>.pac`, or one of its substages' `STG<name>_<sub>.pac`). */
function hasStageFile(files: string[], name: string): boolean {
  const stem = `STG${name}`.toUpperCase();
  return files.some((f) => {
    const n = f.toUpperCase();
    return n.startsWith(stem) && (n[stem.length] === "." || n[stem.length] === "_");
  });
}

/**
 * The files our copy of a mod's card needs so that its waiting room has a stage: the stand-in's param (the card's own
 * Online Training, else Hammer Express) in place of each the room's ASL names, on a card without the Training Room's
 * stage files. Nothing on any other card; a card it
 * cannot read gets nothing.
 */
export async function roomStageFix(image: string, folder: string, log?: (m: string) => void): Promise<CardFile[]> {
  let fat: FatImage | null = null;
  try {
    fat = await FatImage.open(image);
    const root = `/${folder}/pf/stage`;
    const aslPath = `/${folder}/${ROOM_ASL}`;
    if (!(await fat.exists(aslPath)) || !(await fat.exists(`${root}/melee`))) {
      return [];
    }
    const params = aslNames(await fat.readFile(aslPath));
    const roomParam = `${root}/stageinfo/${ROOM_STAGE}.param`;
    if (params.length === 0 || !(await fat.exists(roomParam))) {
      return [];
    }
    const roomFile = stexStageFile(await fat.readFile(roomParam));
    const melee = (await fat.readdir(`${root}/melee`)).filter((e) => !e.isDirectory).map((e) => e.name);
    if (!roomFile || roomFile.toUpperCase() === DISC_ROOM_FILE || hasStageFile(melee, roomFile)) {
      return [];
    }
    let standInName: string | null = null;
    let standIn: Buffer | null = null;
    for (const name of STAND_INS) {
      const standInPath = `${root}/stageinfo/${name}.param`;
      if (!(await fat.exists(standInPath))) {
        continue;
      }
      const data = await fat.readFile(standInPath);
      const standInFile = stexStageFile(data);
      if (standInFile && hasStageFile(melee, standInFile)) {
        standInName = name;
        standIn = data;
        break;
      }
    }
    if (!standIn || !standInName) {
      log?.(
        `${folder}'s card has no files for the waiting room's stage (${roomFile}) and no ${STAND_INS.join(
          " or ",
        )}: left as it is`,
      );
      return [];
    }
    const out: CardFile[] = [];
    for (const name of params) {
      const p = `${root}/stageinfo/${name}.param`;
      if (await fat.exists(p)) {
        out.push({ sdPath: p, data: standIn });
      }
    }
    log?.(
      `${folder}'s card has no files for the waiting room's stage (${roomFile}): the online card plays the room on ${standInName} (${out
        .map((f) => f.sdPath)
        .join(", ")})`,
    );
    return out;
  } catch (err) {
    log?.(
      `Could not check ${folder}'s waiting room stage on ${image}: ${err instanceof Error ? err.message : String(err)}`,
    );
    return [];
  } finally {
    await fat?.close().catch(() => undefined);
  }
}
