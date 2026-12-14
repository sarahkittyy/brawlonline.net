/* eslint-disable */
// disc_info.ts: DolphinTool's header read, plain disc images, the contents' SHA-1 (with a stand-in exec) and a
// build's disc part.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import {
  discContentSha1,
  discContentSha1WithProgress,
  discIdentity,
  isBrawlGameId,
  isPlainDiscImage,
  parseHeaderJson,
  readDiscInfo,
} from "../../../../../src/dolphin/mods/disc_info";

const random = rng(59);
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));

const HEADERS = [
  '{"country":"USA","game_id":"SMNE01","internal_name":"New SUPER MARIO BROS. Wii","region":"NTSC-U","revision":2,"title_id":281476374285893}',
  '{"game_id":"GALE01","internal_name":"Super Smash Bros Melee","revision":2}',
  "Error: Unable to open input file",
  '{"game_id":"../x"}',
  "",
  "null",
  "[]",
  "5",
  '"RSBE01"',
  '{"game_id":"RSB"}',
  '{"game_id":"RSBE"}',
  '{"game_id":"RSBE012"}',
  '{"game_id":"rsbe01"}',
  '{"game_id":"RSBE0_"}',
  '{"game_id":"ＲSBE01"}',
  '{"game_id":5}',
  '{"game_id":"RSBE01","internal_name":"  "}',
  '{"game_id":"RSBE01","internal_name":"\\u00a0Brawl\\ufeff\\n"}',
  '{"game_id":"RSBE01","internal_name":5}',
  '{"game_id":"RSBE01","revision":1.5}',
  '{"game_id":"RSBE01","revision":-3}',
  '{"game_id":"RSBE01","revision":-0}',
  '{"game_id":"RSBE01","revision":1e300}',
  '{"game_id":"RSBE01","revision":"2"}',
  '{"game_id":"RSBE01","title_id":"1"}',
  '{"game_id":"RSBE01","title_id":0}',
  '{"game_id":"RSBE01","title_id":1.5}',
  '{"game_id":"RSBE01","title_id":9007199254740991}',
  '{"game_id":"RSBE01","title_id":9007199254740992}',
  '{"game_id":"RSBE01","title_id":-1}',
  '{"game_id":"RSBE01","title_id":-9007199254740991}',
  '{"game_id":"RSBE01","title_id":1e400}',
  '{"game_id":"RSBE01","title_id":null}',
  '{"game_id":"RSBE01","game_id":"GALE01"}',
  '{"game_id":"RSBE01"} ',
  ' \n{"game_id":"RSBE01"}',
  '\ufeff{"game_id":"RSBE01"}',
  '{"game_id":"RSBE01",}',
  '{"__proto__":{"game_id":"RSBE01"}}',
];
for (let i = 0; i < 60; i++) {
  const o: Record<string, unknown> = {};
  for (const k of ["game_id", "internal_name", "revision", "title_id", "region"]) {
    if (random() < 0.8) o[k] = pick(random, ["RSBE01", "SMNE", "x", "", " Name ", 0, 1, 2.5, -7, 281476374285893, null, true, [], {}]);
  }
  HEADERS.push(JSON.stringify(o));
}

async function main() {
  const headers = HEADERS.map((text) => {
    try {
      return { text, info: parseHeaderJson(text) };
    } catch (err) {
      return { text, error: message(err) };
    }
  });

  const root = fs.mkdtempSync(path.join(os.tmpdir(), "golden-discs-"));
  const mask = (t: string) => t.split(root).join("<root>");
  const files: [string, string, number][] = [];
  // Written as the hex, then `fill` bytes of 9.
  const add = (name: string, data: Buffer, fill = 0) => {
    fs.writeFileSync(path.join(root, name), Buffer.concat([data, Buffer.alloc(fill, 9)]));
    files.push([name, data.toString("hex"), fill]);
  };
  const wii = Buffer.alloc(0x20);
  wii.writeUInt32BE(0x5d1c9ea3, 0x18);
  const gc = Buffer.alloc(0x20);
  gc.writeUInt32BE(0xc2339f3d, 0x1c);
  add("wii.iso", wii);
  add("gc.gcm", gc);
  add("both.iso", Buffer.concat([wii.subarray(0, 0x1c), gc.subarray(0x1c)]));
  add("short.iso", wii.subarray(0, 0x1f));
  add("empty.iso", Buffer.alloc(0));
  add("rvz.rvz", Buffer.concat([Buffer.from("RVZ\x01", "latin1"), wii]));
  add("Brawl.part0.iso", wii);
  add("Brawl.PART12.ISO", wii);
  add("Brawl.part.iso", wii);
  add("Brawl.partX.iso", wii);
  add("Brawl.part0.iso.bak", wii);
  add("Brawl.part1.iso2", wii);
  add("Brawl.part१.iso", wii);
  add("wiiBE.iso", Buffer.from(wii).reverse());
  add("big.iso", wii, 0x30000);
  fs.mkdirSync(path.join(root, "folder.iso"));
  const plain: unknown[] = [];
  for (const name of [...files.map(([n]) => n), "folder.iso", "missing.iso", "missing.part3.iso"]) {
    try {
      plain.push({ name, plain: await isPlainDiscImage(path.join(root, name)) });
    } catch (err) {
      plain.push({ name, error: mask(message(err)), code: (err as any)?.code ?? null });
    }
  }

  const OUTS = ["9AC7242A5FEEBE1D0A6E2775C21F482C471B2240\n", " 9ac7242a5feebe1d0a6e2775c21f482c471b2240 ", "Error: no hash", "", "9ac7242a5feebe1d0a6e2775c21f482c471b224", "9ac7242a5feebe1d0a6e2775c21f482c471b2240x", "x".repeat(300), "\ufeff9ac7242a5feebe1d0a6e2775c21f482c471b2240", "9AC7242A5FEEBE1D0A6E2775C21F482C471B2240\n\n"];
  const sha1s: unknown[] = [];
  for (const out of OUTS) {
    const calls: string[][] = [];
    const exec = async (file: string, args: string[], timeout: number) => {
      calls.push([file, ...args.map((a, i) => (args[i - 1] === "-u" ? "<user>" : a)), String(timeout)]);
      return out;
    };
    try {
      sha1s.push({ out, hash: await discContentSha1("tool", "C:/Games/My Games (USA)/Brawl.rvz", exec as any), calls });
    } catch (err) {
      sha1s.push({ out, error: message(err), calls });
    }
  }
  const failing = async () => {
    const e: any = new Error("spawn tool ENOENT");
    e.code = "ENOENT";
    throw e;
  };
  try {
    await discContentSha1("tool", "d.rvz", failing as any);
  } catch (err) {
    sha1s.push({ out: null, error: message(err), code: (err as any).code });
  }
  const infos: unknown[] = [];
  for (const text of HEADERS.slice(0, 6)) {
    const calls: string[][] = [];
    const exec = async (file: string, args: string[], timeout: number) => {
      calls.push([file, ...args, String(timeout)]);
      return text;
    };
    try {
      infos.push({ text, info: await readDiscInfo("tool", "D:\\x y\\disc.wbfs", exec as any), calls });
    } catch (err) {
      infos.push({ text, error: message(err), calls });
    }
  }

  // Plain images hashed with progress, others through the exec.
  const progress: unknown[] = [];
  for (const name of ["wii.iso", "big.iso", "rvz.rvz", "short.iso"]) {
    const seen: [number, number][] = [];
    const calls: string[] = [];
    const exec = async (_f: string, args: string[]) => {
      calls.push(args[0]);
      return "0E95949AC585F357E79FCD34B20670B5DCA97AC2\n";
    };
    const hash = await discContentSha1WithProgress("tool", path.join(root, name), (d, t) => seen.push([d, t]), exec as any);
    progress.push({ name, hash, seen, calls });
  }

  // A build's disc part.
  const identities: unknown[] = [];
  const GD = ["0d79fc54ef81e223b65eb8d4b1854643fc677554", "e6ae2404f96cff10be1c4dda8559001c3a7dfd34", "8".repeat(40), null, ""];
  for (const gameData of GD) {
    for (const disc of ["rev1.iso", "x.WAD.iso"]) {
      const calls: string[] = [];
      const read = async (tool: string, d: string) => {
        calls.push(`read ${tool} ${d}`);
        return { gameId: "RSBE01", revision: 1, platform: "wii", dataOffset: 0, tmdSha1: null, h3Ok: true, usedBlockErrors: 0, unusedBlockErrors: 0, gameData } as any;
      };
      const contents = async (tool: string, d: string) => {
        calls.push(`contents ${tool} ${d}`);
        return "c".repeat(40);
      };
      identities.push({ gameData, disc, identity: await discIdentity("tool", disc, undefined, read, contents), calls });
    }
  }
  const readFails = async () => {
    throw new Error("DolphinTool gamedata failed");
  };
  try {
    await discIdentity("tool", "a.iso", undefined, readFails);
  } catch (err) {
    identities.push({ gameData: "throws", disc: "a.iso", error: message(err), calls: [] });
  }
  for (const name of ["missing.wad", "bad.Wad"]) {
    if (name === "bad.Wad") fs.writeFileSync(path.join(root, name), "not a wad");
    try {
      await discIdentity("tool", path.join(root, name), undefined, readFails);
    } catch (err) {
      identities.push({ gameData: "wad", disc: name, error: mask(message(err)), calls: [] });
    }
  }
  fs.rmSync(root, { recursive: true, force: true });

  const brawl = [null, undefined, "", "RSB", "RSBE01", "rsbe01", " RSBE01", "RSBJ01", "RS"].map((id) => ({ id: id ?? null, brawl: isBrawlGameId(id) }));
  emit({ headers, files, plain, sha1s, infos, progress, identities, brawl });
}

main();
