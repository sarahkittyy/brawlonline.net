// Writes launcher/src/dolphin/brawlback/pplus_card_blocks.ts: the block list of Project+'s
// unchanged sd.raw that the launcher builds Brawlback's card with (card_build.ts), from a player's
// own card and only the blocks that differ.
//
//   node tools/brawlback_card_blocks.mjs <Project+'s unchanged sd.raw> <its download address>
//
// The address is the plain sd.raw of Project+'s release for that card (a file of its own on
// https://github.com/Project-Plus-Development-Team/PPlusReleases/releases, readable in parts), e.g.
// https://github.com/Project-Plus-Development-Team/PPlusReleases/releases/download/v3.2.1/sd.raw
//
// Run it again when Brawlback moves to another Project+ card (protocol.ts BRAWLBACK_PPLUS_CARD).

import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const [file, url] = process.argv.slice(2);
if (!file || !url) {
  console.error("usage: brawlback_card_blocks.mjs <sd.raw> <download address>");
  process.exit(2);
}
const BLOCK = 256 * 1024;
const HASH_BYTES = 8;
const size = fs.statSync(file).size;
const whole = createHash("sha256");
const hashes = [];
const handle = fs.openSync(file, "r");
const buffer = Buffer.alloc(BLOCK);
for (let at = 0; at < size; at += BLOCK) {
  const read = fs.readSync(handle, buffer, 0, Math.min(BLOCK, size - at), at);
  const block = buffer.subarray(0, read);
  whole.update(block);
  hashes.push(createHash("sha256").update(block).digest().subarray(0, HASH_BYTES));
}
fs.closeSync(handle);
const sha256 = whole.digest("hex");
const base64 = Buffer.concat(hashes).toString("base64");
const lines = base64.match(/.{1,112}/g).map((line) => `  "${line}",`);
const out = path.join(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
  "launcher",
  "src",
  "dolphin",
  "brawlback",
  "pplus_card_blocks.ts",
);
fs.writeFileSync(
  out,
  [
    "// Written by tools/brawlback_card_blocks.mjs: do not edit. The block list of Project+'s unchanged",
    "// sd.raw (card_build.ts): the first 8 bytes of each 256 KiB block's SHA-256, in order.",
    "",
    'import type { CardBlocks } from "./card_build";',
    "",
    "const HASHES = [",
    ...lines,
    "];",
    "",
    "export const PPLUS_CARD_BLOCKS: CardBlocks = {",
    `  sha256: "${sha256}",`,
    `  bytes: ${size},`,
    `  blockBytes: ${BLOCK},`,
    `  hashBytes: ${HASH_BYTES},`,
    `  url: ${JSON.stringify(url)},`,
    '  hashes: Buffer.from(HASHES.join(""), "base64"),',
    "};",
    "",
  ].join("\n"),
);
console.log(`${out}: ${hashes.length} blocks of ${sha256}`);
