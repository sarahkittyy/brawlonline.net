/**
 * A Wii WAD's part in a build, as rooms compare games (docs/design/disc-images.md §6): what Dolphin
 * installs and runs, whatever else the file holds.
 *
 * Two WADs of one title often differ as files: the ticket (a console's own, or one made for the
 * WAD), the certificate chain, the footer, a fakesigned TMD's padding. None of it is what the game
 * runs. The TMD says what it runs: the title, its version, the IOS it asks for, its access rights,
 * and every content's ID, index, type, size and SHA-1. Dolphin checks each content against that
 * SHA-1 when it installs the WAD at boot (ES ImportContentEnd), so a WAD whose contents do not
 * match its TMD does not boot at all, and two WADs with the same TMD fields install the same bytes.
 */

import { createHash } from "crypto";
import { open } from "fs/promises";

/** The WAD's header (Dolphin's DiscIO/VolumeWad.cpp): eight u32s, big endian. */
const HEADER_SIZE = 0x20;
/** Each part of a WAD starts at a multiple of 0x40. */
const ALIGN = 0x40;
/** The TMD's fields (Dolphin's Core/IOS/ES/Formats.h TMDHeader), from its start. */
const TMD_IOS_ID = 0x184;
const TMD_TITLE_ID = 0x18c;
const TMD_TITLE_TYPE = 0x194;
const TMD_GROUP_ID = 0x198;
const TMD_ACCESS_RIGHTS = 0x1d8;
const TMD_TITLE_VERSION = 0x1dc;
const TMD_NUM_CONTENTS = 0x1de;
const TMD_BOOT_INDEX = 0x1e0;
const TMD_CONTENTS = 0x1e4;
/** A content's record: u32 ID, u16 index, u16 type, u64 size, its SHA-1. */
const CONTENT_SIZE = 0x24;
/** No WAD's TMD is near this (512 contents). */
const MAX_TMD_SIZE = TMD_CONTENTS + 512 * CONTENT_SIZE;

const NOT_A_WAD = "This file is not a Wii WAD Dolphin can read.";

function align(n: number): number {
  return Math.ceil(n / ALIGN) * ALIGN;
}

/** The TMD of the WAD at `wadPath`. */
export async function readWadTmd(wadPath: string): Promise<Buffer> {
  const file = await open(wadPath, "r");
  try {
    const header = Buffer.alloc(HEADER_SIZE);
    const { bytesRead } = await file.read(header, 0, HEADER_SIZE, 0);
    if (bytesRead < HEADER_SIZE) {
      throw new Error(NOT_A_WAD);
    }
    // Dolphin's own test (DiscIO/Volume.cpp TryCreateWAD): a header of 0x20 bytes, type "Is" or "ib".
    const magic = header.readUInt32BE(0x02);
    const headerSize = header.readUInt32BE(0x00);
    const certSize = header.readUInt32BE(0x08);
    const ticketSize = header.readUInt32BE(0x10);
    const tmdSize = header.readUInt32BE(0x14);
    if ((magic !== 0x00204973 && magic !== 0x00206962) || tmdSize < TMD_CONTENTS || tmdSize > MAX_TMD_SIZE) {
      throw new Error(NOT_A_WAD);
    }
    const tmdOffset = align(align(align(headerSize) + certSize) + ticketSize);
    const tmd = Buffer.alloc(tmdSize);
    const read = await file.read(tmd, 0, tmdSize, tmdOffset);
    if (read.bytesRead < tmdSize) {
      throw new Error(NOT_A_WAD);
    }
    if (tmdSize < TMD_CONTENTS + tmd.readUInt16BE(TMD_NUM_CONTENTS) * CONTENT_SIZE) {
      throw new Error(NOT_A_WAD);
    }
    return tmd;
  } finally {
    await file.close();
  }
}

/** The part of a TMD that decides what the machine runs (not its signature or padding). */
export function wadIdentityOfTmd(tmd: Buffer): string {
  const count = tmd.readUInt16BE(TMD_NUM_CONTENTS);
  const hash = createHash("sha1");
  hash.update("wad-contents-v1\n");
  hash.update(tmd.subarray(TMD_IOS_ID, TMD_IOS_ID + 8));
  hash.update(tmd.subarray(TMD_TITLE_ID, TMD_TITLE_ID + 8));
  hash.update(tmd.subarray(TMD_TITLE_TYPE, TMD_TITLE_TYPE + 4));
  hash.update(tmd.subarray(TMD_GROUP_ID, TMD_GROUP_ID + 2));
  hash.update(tmd.subarray(TMD_ACCESS_RIGHTS, TMD_ACCESS_RIGHTS + 4));
  hash.update(tmd.subarray(TMD_TITLE_VERSION, TMD_TITLE_VERSION + 2));
  hash.update(tmd.subarray(TMD_NUM_CONTENTS, TMD_NUM_CONTENTS + 2));
  hash.update(tmd.subarray(TMD_BOOT_INDEX, TMD_BOOT_INDEX + 2));
  hash.update(tmd.subarray(TMD_CONTENTS, TMD_CONTENTS + count * CONTENT_SIZE));
  return hash.digest("hex");
}

/** The WAD's part in a build (above). */
export async function wadIdentity(wadPath: string): Promise<string> {
  return wadIdentityOfTmd(await readWadTmd(wadPath));
}

export function isWadPath(p: string): boolean {
  return /\.wad$/i.test(p);
}
