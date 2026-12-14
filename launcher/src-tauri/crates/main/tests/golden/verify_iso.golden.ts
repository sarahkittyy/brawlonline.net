/**
 * Reference answers of main/verify_iso.ts for tests/verify_iso.rs.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/main/tests/golden/verify_iso.golden.ts > src-tauri/crates/main/tests/golden/verify_iso.json
 */
import type { GameData, GameDataFn } from "@dolphin/game_data";
import fs from "fs";
import os from "os";
import path from "path";

import {
  describeHeader,
  judgeGameData,
  md5ToValidity,
  verifyIsoCached,
  verifyIsoDetailed,
} from "../../../../../src/main/verify_iso";

// A fixed sequence of numbers (mulberry32).
function random(seed: number) {
  let a = seed;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const next = random(20261213);
const hex = (b: Buffer) => b.toString("hex");

const headers: Buffer[] = [
  Buffer.alloc(0),
  Buffer.from("RSBE01\x00\x01", "latin1"),
  Buffer.from("RSBE01\x00\x02", "latin1"),
  Buffer.from("RSBE01\x00\x00", "latin1"),
  Buffer.from("RSBE01\x00", "latin1"),
  Buffer.from("GALE01\x00\x02", "latin1"),
  Buffer.from("WBFS\x00\x00\x00\x00", "latin1"),
  Buffer.from([0x1f, 0x20, 0x7e, 0x7f, 0x80, 0xff, 0x22, 0x5c]),
];
for (let i = 0; i < 60; i++) {
  const length = Math.floor(next() * 9);
  headers.push(Buffer.from(Array.from({ length }, () => Math.floor(next() * 256))));
}

const md5s = [
  "d18726e6dfdc8bdbdad540b561051087",
  "D18726E6DFDC8BDBDAD540B561051087",
  "52ce7160ced2505ad5e397477d0ea4fe",
  "52CE7160CED2505AD5E397477D0EA4FE",
  "52ce7160ced2505ad5e397477d0ea4fe ",
  "00000000000000000000000000000000",
  "",
];

const baseData: GameData = {
  gameId: "RSBE01",
  revision: 2,
  platform: "wii",
  dataOffset: 0xf800000,
  tmdSha1: "4f952258cd18278be7f9f3fa66efed82c0342898",
  h3Ok: true,
  usedBlockErrors: 0,
  unusedBlockErrors: 8088,
  gameData: "e6ae2404f96cff10be1c4dda8559001c3a7dfd34",
};
const dataVariants: Partial<GameData>[] = [
  {},
  { revision: 1, gameData: "0d79fc54ef81e223b65eb8d4b1854643fc677554", unusedBlockErrors: 0 },
  { usedBlockErrors: 64, gameData: null },
  { gameId: "RSBP01", gameData: "a".repeat(40) },
  { h3Ok: false, gameData: null },
  { usedBlockErrors: null, gameData: null },
  { platform: "gamecube", gameId: "GALE01", dataOffset: null, tmdSha1: null, gameData: null, unusedBlockErrors: null },
  { dataOffset: 0x50000, gameData: "0d79fc54ef81e223b65eb8d4b1854643fc677554" },
  { gameData: "" },
  { unusedBlockErrors: null },
];

function fileHeader(first: Buffer): Buffer {
  return Buffer.concat([first, Buffer.alloc(Math.max(0, 64 - first.length))]);
}

/** The files a check is run on: name and bytes. */
const files: { name: string; bytes: Buffer }[] = [
  { name: "rev1.iso", bytes: fileHeader(Buffer.from("RSBE01\x00\x01", "latin1")) },
  { name: "rev2.iso", bytes: fileHeader(Buffer.from("RSBE01\x00\x02", "latin1")) },
  { name: "rev0.iso", bytes: fileHeader(Buffer.from("RSBE01\x00\x00", "latin1")) },
  { name: "melee.iso", bytes: fileHeader(Buffer.from("GALE01\x00\x02", "latin1")) },
  { name: "empty.iso", bytes: Buffer.alloc(0) },
  { name: "short.iso", bytes: Buffer.from("RSBE0", "latin1") },
  { name: "seven.iso", bytes: Buffer.from("RSBE01\x00", "latin1") },
  { name: "eight.iso", bytes: Buffer.from("RSBE01\x00\x01", "latin1") },
  { name: "RSBE01.wbfs", bytes: fileHeader(Buffer.from("WBFS", "latin1")) },
  { name: "brawl.rvz", bytes: fileHeader(Buffer.from("RVZ\x01", "latin1")) },
  { name: "brawl.wia", bytes: fileHeader(Buffer.from("WIA\x01", "latin1")) },
  { name: "brawl.ciso", bytes: fileHeader(Buffer.from("CISO", "latin1")) },
  { name: "brawl.nfs", bytes: fileHeader(Buffer.from("EGGS", "latin1")) },
  { name: "brawl.gcz", bytes: fileHeader(Buffer.from([0x01, 0xc0, 0x0b, 0xb1])) },
  { name: "brawl.tgc", bytes: fileHeader(Buffer.from([0xae, 0x0f, 0x38, 0xa2])) },
  { name: "wbf.bin", bytes: Buffer.from("WBF", "latin1") },
  { name: "caf\u00e9 \u30d6\u30ed\u30a6\u30eb.iso", bytes: fileHeader(Buffer.from("RSBE01\x00\x01", "latin1")) },
  { name: "it's.iso", bytes: fileHeader(Buffer.from("RSBP01\x00\x01", "latin1")) },
];

type Mode =
  | { kind: "none" }
  | { kind: "data"; over: Partial<GameData> }
  | { kind: "fail"; message: string; code?: string };
const modes: Mode[] = [
  { kind: "none" },
  { kind: "data", over: {} },
  { kind: "data", over: dataVariants[1] },
  { kind: "data", over: dataVariants[2] },
  { kind: "data", over: dataVariants[3] },
  { kind: "fail", message: "DolphinTool.exe: spawn EPERM", code: "EPERM" },
  { kind: "fail", message: "This file is not a GameCube or Wii disc image Dolphin can read." },
];

function gameDataOf(mode: Mode, seen: number[][]): GameDataFn | undefined {
  if (mode.kind === "none") {
    return undefined;
  }
  return async (_discPath, onProgress) => {
    if (mode.kind === "fail") {
      throw Object.assign(new Error(mode.message), mode.code ? { code: mode.code } : {});
    }
    onProgress?.(0, 8511160320);
    onProgress?.(8511160320, 8511160320);
    seen.push([0, 8511160320], [8511160320, 8511160320]);
    return { ...baseData, ...mode.over };
  };
}

/** Cache files as the launcher (or anything else) could have left them. %PATH% is the image's path
 * as JSON writes it, %SIZE% and %MTIME% its size and modification time. */
const cacheTemplates: (string | null)[] = [
  null,
  "",
  "not json",
  "{",
  "null",
  "5",
  '"abc"',
  "true",
  "[]",
  '[1, {"a": 2}]',
  "{}",
  "\ufeff{}",
  ' {"other": {"v": 3, "size": 1, "mtimeMs": 1765612345678.1235, "valid": "VALID"}} ',
  '{%PATH%: {"v": 3, "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "VALID", "detail": "kept", "checkedAt": "2026-12-01T10:00:00.000Z"}}',
  '{%PATH%: {"v": 3, "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "INVALID", "detail": "kept", "checkedAt": "2026-12-01T10:00:00.000Z"}}',
  '{%PATH%: {"v": 2, "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "VALID", "detail": "v2"}}',
  '{%PATH%: {"v": 2, "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "INVALID", "detail": "v2"}}',
  '{%PATH%: {"size": %SIZE%, "mtimeMs": %MTIME%, "valid": "VALID", "detail": "old"}}',
  '{%PATH%: {"v": "3", "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "VALID"}}',
  '{%PATH%: {"v": 3.0, "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "VALID"}}',
  '{%PATH%: {"v": 3, "size": 1%SIZE%, "mtimeMs": %MTIME%, "valid": "VALID"}}',
  '{%PATH%: {"v": 3, "size": %SIZE%, "mtimeMs": 1765612345678.5, "valid": "VALID"}}',
  '{%PATH%: {"v": 3, "size": "%SIZE%", "mtimeMs": %MTIME%, "valid": "VALID"}}',
  '{%PATH%: {"v": 3, "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "UNKNOWN", "detail": null, "checkedAt": null}}',
  '{%PATH%: {"v": 3, "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "UNVALIDATED", "detail": 12.5, "checkedAt": 7}}',
  '{%PATH%: {"v": 3, "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "VALID", "detail": ["a", null, 2, [3, 4]], "checkedAt": {"a": 1}}}',
  '{%PATH%: {"v": 3, "size": %SIZE%, "mtimeMs": %MTIME%, "valid": "VALID", "detail": "", "checkedAt": false}}',
  '{%PATH%: "VALID"}',
  "{%PATH%: 3}",
  "{%PATH%: null}",
  "{%PATH%: [3]}",
  '{"zz": {"v": 1, "x": [1.5, 1e21, 1e-7, -0, 123456789012345680000, true, null, "t\\u00e9\\n"], "n": {"b": 1, "10": 2, "2": 3, "01": 4}}, %PATH%: {"v": 1, "extra": 1}, "10": 1, "2": 2, "aa": 0.1}',
  '{"a": 1, "a": 2, "b": {"c": 1, "c": 2}}',
];

async function main() {
  const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "ppo-iso-golden-"));
  const noDir = (text: string) => text.split(dir + path.sep).join("%DIR%");
  try {
    const detailed = [];
    for (const file of files) {
      const p = path.join(dir, file.name);
      await fs.promises.writeFile(p, file.bytes);
      for (const mode of modes) {
        const seen: number[][] = [];
        const progress: number[][] = [];
        let answer;
        try {
          answer = await verifyIsoDetailed(p, (done, total) => progress.push([done, total]), gameDataOf(mode, seen));
        } catch (err) {
          const e = err as NodeJS.ErrnoException;
          answer = { error: noDir(e.message), code: e.code ?? null };
        }
        detailed.push({ file: file.name, mode, answer, progress });
      }
    }
    const missing = [];
    for (const mode of modes.slice(0, 2)) {
      try {
        await verifyIsoDetailed(path.join(dir, "gone.iso"), undefined, gameDataOf(mode, []));
      } catch (err) {
        const e = err as NodeJS.ErrnoException;
        missing.push({ mode, error: noDir(e.message), code: e.code ?? null });
      }
    }

    const cached = [];
    for (const file of [files[0], files[8]]) {
      const p = path.join(dir, file.name);
      const stat = await fs.promises.stat(p);
      const cacheFile = path.join(dir, "cache.json");
      for (const template of cacheTemplates) {
        for (const mode of [modes[0], modes[1]]) {
          await fs.promises.rm(cacheFile, { force: true });
          if (template !== null) {
            await fs.promises.writeFile(
              cacheFile,
              template
                .split("%PATH%")
                .join(JSON.stringify(p))
                .split("%SIZE%")
                .join(String(stat.size))
                .split("%MTIME%")
                .join(String(stat.mtimeMs)),
            );
          }
          let answer;
          try {
            answer = await verifyIsoCached(p, cacheFile, undefined, gameDataOf(mode, []));
          } catch (err) {
            answer = { error: (err as Error).message.split(p).join("%PATH%") };
          }
          const after = await fs.promises.readFile(cacheFile, "utf8").catch(() => null);
          cached.push({
            file: file.name,
            template,
            mode,
            answer,
            after:
              after === null
                ? null
                : after
                    .split(JSON.stringify(p))
                    .join("%PATH%")
                    .split(String(stat.mtimeMs))
                    .join("%MTIME%")
                    .replace(/"checkedAt": "\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z"/g, '"checkedAt": "%NOW%"'),
          });
        }
      }
    }
    // eslint-disable-next-line no-console
    console.log(
      JSON.stringify(
        {
          headers: headers.map((h) => ({ header: hex(h), text: describeHeader(h) })),
          md5s: md5s.map((md5) => ({ md5, valid: md5ToValidity(md5) })),
          judged: dataVariants.map((over) => ({
            data: { ...baseData, ...over },
            judged: judgeGameData({ ...baseData, ...over }),
          })),
          files: files.map((f) => ({ name: f.name, bytes: hex(f.bytes) })),
          detailed,
          missing,
          cached,
        },
        null,
        1,
      ),
    );
  } finally {
    await fs.promises.rm(dir, { recursive: true, force: true });
  }
}

void main();
