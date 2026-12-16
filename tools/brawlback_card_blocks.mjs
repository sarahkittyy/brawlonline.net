// Writes launcher/src-tauri/crates/brawlback/src/pplus_card_blocks.bin and pplus_card_blocks.rs: the
// block list of Project+'s unchanged sd.raw that the launcher builds Brawlback's card with
// (card_build.rs), from a player's own card and only the blocks that differ.
//
//   node tools/brawlback_card_blocks.mjs <Project+'s unchanged sd.raw> <its download address>
//
// The address is the plain sd.raw of Project+'s release for that card (a file of its own on
// https://github.com/Project-Plus-Development-Team/PPlusReleases/releases, readable in parts), e.g.
// https://github.com/Project-Plus-Development-Team/PPlusReleases/releases/download/v3.2.1/sd.raw
//
// Run it again when Brawlback moves to another Project+ card (the brawlback crate's protocol.rs).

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
const all = Buffer.concat(hashes);
const allSha256 = createHash("sha256").update(all).digest("hex");
const dir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "launcher", "src-tauri", "crates", "brawlback", "src");
const group = (n) => String(n).replace(/\B(?=(\d{3})+(?!\d))/g, "_");
const comma = (n) => String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
fs.writeFileSync(path.join(dir, "pplus_card_blocks.bin"), all);
fs.writeFileSync(
  path.join(dir, "pplus_card_blocks.rs"),
  [
    "//! The block list of Project+'s unchanged sd.raw (card_build.rs), the first 8 bytes of each 256 KiB",
    `//! block's SHA-256 in order. pplus_card_blocks.bin holds them (${comma(all.length)} bytes, SHA-256`,
    `//! ${allSha256}).`,
    "//! Written by tools/brawlback_card_blocks.mjs.",
    "",
    "use crate::card_build::CardBlocks;",
    "use std::borrow::Cow;",
    "",
    'static HASHES: &[u8] = include_bytes!("pplus_card_blocks.bin");',
    "",
    "pub fn pplus_card_blocks() -> CardBlocks {",
    "    CardBlocks {",
    `        sha256: Cow::Borrowed("${sha256}"),`,
    `        bytes: ${group(size)},`,
    `        block_bytes: ${group(BLOCK)},`,
    `        hash_bytes: ${HASH_BYTES},`,
    `        url: Cow::Borrowed(${JSON.stringify(url)}),`,
    "        hashes: Cow::Borrowed(HASHES),",
    "    }",
    "}",
    "",
  ].join("\n"),
);
console.log(`${dir}: ${hashes.length} blocks of ${sha256}`);
