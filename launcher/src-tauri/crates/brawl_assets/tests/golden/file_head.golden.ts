/**
 * fat32.ts' FatImage.readFileHead (main's 7518f791f): the first bytes of files on images that testing/fat_image.ts
 * builds (FAT32 with and without a partition table, FAT16), for lengths around the files' sizes and the cluster's;
 * folders, missing paths, other spellings of a name, and a file whose cluster chain was cut short.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/file_head.golden.ts > src-tauri/crates/brawl_assets/tests/golden/file_head.json
 */
/* eslint-disable no-await-in-loop */
import { BufferReader, FatImage } from "../../../../../src/brawl_assets/fat32";
import type { Node as FatNode } from "../../../../../src/brawl_assets/testing/fat_image";
import { buildFat, pattern } from "../../../../../src/brawl_assets/testing/fat_image";
import { digest } from "./lib";

/** A file of `size` bytes of `pattern(size, seed)`. */
type Spec = { name: string; size?: number; seed?: number; fragment?: boolean; lowerCase?: boolean; children?: Spec[] };

const TREE: Spec[] = [
  { name: "empty.dat", size: 0, seed: 1 },
  { name: "one.bin", size: 1, seed: 2 },
  { name: "sector.bin", size: 512, seed: 3 },
  { name: "over.bin", size: 513, seed: 4 },
  { name: "big.pac", size: 5000, seed: 5, fragment: true },
  { name: "readme.txt", size: 70, seed: 6, lowerCase: true },
  {
    name: "pf",
    children: [
      {
        name: "Fighter",
        children: [
          {
            name: "chief",
            children: [
              { name: "FitChief.pac", size: 0x44, seed: 7 },
              { name: "FitChief00.pac", size: 1500, seed: 8 },
            ],
          },
          { name: "Long File Name With Spaces.pac", size: 2049, seed: 9, fragment: true },
        ],
      },
    ],
  },
];

function node(s: Spec): FatNode {
  if (s.children) {
    return { name: s.name, children: s.children.map(node), ...(s.lowerCase ? { lowerCase: true } : {}) };
  }
  return {
    name: s.name,
    data: pattern(s.size!, s.seed!),
    ...(s.fragment ? { fragment: true } : {}),
    ...(s.lowerCase ? { lowerCase: true } : {}),
  };
}

const PATHS = [
  "/empty.dat",
  "/one.bin",
  "/sector.bin",
  "/over.bin",
  "/big.pac",
  "/BIG.PAC",
  "\\big.pac",
  "/readme.txt",
  "/pf/Fighter/chief/FitChief.pac",
  "/pf/fighter/chief/fitchief00.pac",
  "/pf/Fighter/Long File Name With Spaces.pac",
  "/pf/Fighter",
  "/pf/Fighter/chief",
  "/",
  "",
  "/missing.bin",
  "/pf/Fighter/chief/FitChief.pac/x",
  "/no/such/folder/file.pac",
];
const LENGTHS = [-1, 0, 1, 3, 0x44, 511, 512, 513, 1024, 1500, 2048, 2049, 4999, 5000, 5001, 1000000];

async function reads(img: Buffer): Promise<unknown[]> {
  const fat = await FatImage.fromReader(new BufferReader(img));
  const out: unknown[] = [];
  for (const p of PATHS) {
    for (const length of LENGTHS) {
      try {
        out.push([p, length, { ok: digest(await fat.readFileHead(p, length)) }]);
      } catch (e) {
        out.push([p, length, { error: e instanceof Error ? e.message : String(e) }]);
      }
    }
  }
  return out;
}

async function main() {
  const cases: unknown[] = [];
  for (const [fat, partitioned] of [
    [32, true],
    [32, false],
    [16, true],
  ] as const) {
    const img = buildFat({ fat, partitioned, tree: TREE.map(node) });
    cases.push({ fat, partitioned, patch: null, reads: await reads(img) });
    // big.pac's chain cut after its first cluster (an end-of-chain mark in the first FAT).
    const e = (await (await FatImage.fromReader(new BufferReader(img))).stat("/big.pac"))!;
    const reserved = fat === 32 ? 32 : 1;
    const at = ((partitioned ? 8 : 0) + reserved) * 512 + e.firstCluster * (fat === 32 ? 4 : 2);
    const mark = fat === 32 ? Buffer.from([0xff, 0xff, 0xff, 0x0f]) : Buffer.from([0xff, 0xff]);
    const cut = Buffer.from(img);
    mark.copy(cut, at);
    cases.push({ fat, partitioned, patch: { at, hex: mark.toString("hex") }, reads: await reads(cut) });
  }
  process.stdout.write(`${JSON.stringify({ tree: TREE, cases }, null, 1)}\n`);
}

void main();
