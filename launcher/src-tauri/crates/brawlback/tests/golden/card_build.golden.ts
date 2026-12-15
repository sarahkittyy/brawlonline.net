/**
 * What card_build.ts does with many cards: blockRuns over index lists and block sizes, and
 * buildCardFromLocal over player's cards changed in different blocks, with the release file
 * changed, cut short, missing, hash lists of other lengths and a cancelled signal (the answer or
 * the error, the requests made, the progress, the log and the card written).
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/card_build.golden.ts > src-tauri/crates/brawlback/tests/golden/card_build.json
 *
 * (Scratch folder E:\brawl-online-testing\tauri-launcher\brawlback\golden-card, removed at the end.)
 */
import { createHash } from "crypto";
import fs from "fs";
import path from "path";
import { pathToFileURL } from "url";

import type { CardBlocks } from "../../../../../src/dolphin/brawlback/card_build";
import { blockRuns, buildCardFromLocal } from "../../../../../src/dolphin/brawlback/card_build";
import { withLocalFiles } from "../../../../../src/dolphin/brawlback/local_fetch";

const DIR = process.env.PPO_GOLDEN_SCRATCH
  ? path.join(process.env.PPO_GOLDEN_SCRATCH, "brawlback", "golden-card")
  : "E:\\brawl-online-testing\\tauri-launcher\\brawlback\\golden-card";

type Scenario = {
  name: string;
  blockBytes: number;
  bytes: number;
  changed: number[];
  hashBytes?: number;
  /** What happens to the release file. */
  release?: { changed?: number[]; cut?: number; missing?: boolean };
  local?: "missing" | "short";
  hashesExtra?: number;
  aborted?: boolean;
};

function cardOf(bytes: number): Buffer {
  const card = Buffer.alloc(bytes);
  for (let i = 0; i < card.length; i++) {
    card[i] = (i * 31 + (i >> 8) * 7) & 0xff;
  }
  return card;
}

function blocksOf(card: Buffer, blockBytes: number, hashBytes: number, url: string): CardBlocks {
  const hashes: Buffer[] = [];
  for (let at = 0; at < card.length; at += blockBytes) {
    hashes.push(
      createHash("sha256")
        .update(card.subarray(at, at + blockBytes))
        .digest()
        .subarray(0, hashBytes),
    );
  }
  return {
    sha256: createHash("sha256").update(card).digest("hex"),
    bytes: card.length,
    blockBytes,
    hashBytes,
    url,
    hashes: Buffer.concat(hashes),
  };
}

const range = (from: number, to: number) => Array.from({ length: to - from }, (_, i) => from + i);
const K = 1024;
const M = 1024 * 1024;

const scenarios: Scenario[] = [
  { name: "seven blocks", blockBytes: K, bytes: 40 * K + 300, changed: [0, 1, 2, 7, 19, 20, 40] },
  { name: "never played on", blockBytes: K, bytes: 40 * K + 300, changed: [] },
  { name: "half", blockBytes: K, bytes: 40 * K + 300, changed: range(0, 20) },
  { name: "more than half", blockBytes: K, bytes: 40 * K + 300, changed: range(0, 21) },
  { name: "whole blocks only", blockBytes: 4 * K, bytes: 12 * K, changed: [2] },
  { name: "odd block size", blockBytes: 1000, bytes: 9999, changed: [0, 4, 9] },
  { name: "runs longer than a request", blockBytes: M, bytes: 20 * M, changed: range(0, 10) },
  { name: "small blocks, long runs", blockBytes: 512 * K, bytes: 40 * M, changed: [...range(1, 19), 30] },
  { name: "release replaced", blockBytes: K, bytes: 40 * K + 300, changed: [3, 5], release: { changed: [3] } },
  { name: "release replaced elsewhere", blockBytes: K, bytes: 40 * K + 300, changed: [5], release: { changed: [3] } },
  { name: "release cut short", blockBytes: K, bytes: 40 * K + 300, changed: [3], release: { cut: 3 * K + 100 } },
  { name: "release cut before the block", blockBytes: K, bytes: 40 * K + 300, changed: [3], release: { cut: 2 * K } },
  { name: "release missing", blockBytes: K, bytes: 40 * K + 300, changed: [3], release: { missing: true } },
  { name: "no local card", blockBytes: K, bytes: 40 * K + 300, changed: [], local: "missing" },
  { name: "local card short", blockBytes: K, bytes: 40 * K + 300, changed: [], local: "short" },
  { name: "hash list too long", blockBytes: K, bytes: 40 * K + 300, changed: [1], hashesExtra: 8 },
  { name: "hash list too short", blockBytes: K, bytes: 40 * K + 300, changed: [1], hashesExtra: -8 },
  { name: "4-byte hashes", blockBytes: K, bytes: 10 * K, changed: [1, 2], hashBytes: 4 },
  { name: "32-byte hashes", blockBytes: K, bytes: 10 * K, changed: [9], hashBytes: 32 },
  { name: "cancelled", blockBytes: K, bytes: 40 * K + 300, changed: [3], aborted: true },
  { name: "one block card", blockBytes: K, bytes: 700, changed: [0] },
  { name: "one block card unchanged", blockBytes: K, bytes: 700, changed: [] },
];

async function run(s: Scenario) {
  const dir = path.join(DIR, "case");
  await fs.promises.rm(dir, { recursive: true, force: true });
  await fs.promises.mkdir(dir, { recursive: true });
  const card = cardOf(s.bytes);
  const releaseFile = path.join(dir, "release.raw");
  const blocks = blocksOf(card, s.blockBytes, s.hashBytes ?? 8, pathToFileURL(releaseFile).toString());
  if (s.hashesExtra && s.hashesExtra > 0) {
    blocks.hashes = Buffer.concat([blocks.hashes, Buffer.alloc(s.hashesExtra)]);
  } else if (s.hashesExtra) {
    blocks.hashes = blocks.hashes.subarray(0, blocks.hashes.length + s.hashesExtra);
  }
  if (!s.release?.missing) {
    let release = Buffer.from(card);
    for (const index of s.release?.changed ?? []) {
      release.fill(1, index * s.blockBytes, Math.min(release.length, (index + 1) * s.blockBytes));
    }
    if (s.release?.cut !== undefined) {
      release = release.subarray(0, s.release.cut);
    }
    await fs.promises.writeFile(releaseFile, release);
  }
  const local = path.join(dir, "local.raw");
  const out = path.join(dir, "out.raw");
  if (s.local !== "missing") {
    const mine = Buffer.from(card);
    for (const index of s.changed) {
      mine.fill(0xee, index * s.blockBytes, Math.min(mine.length, (index + 1) * s.blockBytes));
    }
    await fs.promises.writeFile(local, s.local === "short" ? mine.subarray(0, mine.length - 1) : mine);
  }
  const requests: string[] = [];
  const files = withLocalFiles(fetch);
  const fetchFn = ((input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
    requests.push(new Headers(init?.headers).get("range") ?? "");
    return files(input, init);
  }) as typeof fetch;
  const copy: string[] = [];
  const download: string[] = [];
  const log: string[] = [];
  const abort = new AbortController();
  if (s.aborted) {
    abort.abort();
  }
  let answer: number | null | undefined;
  let error: string | undefined;
  try {
    answer = await buildCardFromLocal(local, out, blocks, {
      fetch: fetchFn,
      signal: abort.signal,
      onProgress: (phase, current, total) => (phase === "copy" ? copy : download).push(`${current}/${total}`),
      log: (m) => log.push(m),
    });
  } catch (err) {
    error = String((err as Error).message)
      .split(dir)
      .join("<dir>");
  }
  const written = fs.existsSync(out) ? createHash("sha256").update(fs.readFileSync(out)).digest("hex") : null;
  return {
    name: s.name,
    scenario: s,
    answer: answer === undefined ? "threw" : answer,
    error: error ?? null,
    requests: [...requests].sort(),
    requestCount: requests.length,
    copy,
    downloadFirst: download[0] ?? null,
    downloadLast: download[download.length - 1] ?? null,
    downloadCount: download.length,
    log: log.map((m) => m.split(blocks.url).join("<url>")),
    written,
    isCard: written === blocks.sha256,
  };
}

async function main() {
  const runs = [
    { indexes: [1, 2, 3, 9, 11, 12], blockBytes: K },
    { indexes: range(0, 70), blockBytes: 256 * K },
    { indexes: range(0, 70), blockBytes: 8 * M },
    { indexes: range(0, 5), blockBytes: 8 * M + 1 },
    { indexes: range(0, 5), blockBytes: 16 * M },
    { indexes: range(0, 20), blockBytes: 3 * M },
    { indexes: range(0, 20), blockBytes: 4 * M - 1 },
    { indexes: [5, 4, 3, 3, 4, 5, 6, 0, 1], blockBytes: K },
    { indexes: [], blockBytes: K },
    { indexes: range(0, 9000), blockBytes: 1 },
    { indexes: [...range(0, 40), ...range(41, 100)], blockBytes: 300 * K },
  ].map((c) => ({ ...c, indexes: c.indexes, runs: blockRuns(c.indexes, c.blockBytes) }));
  const builds = [];
  for (const s of scenarios) {
    builds.push(await run(s));
  }
  await fs.promises.rm(DIR, { recursive: true, force: true });
  console.log(JSON.stringify({ runs, builds }, null, 1));
}

void main();
