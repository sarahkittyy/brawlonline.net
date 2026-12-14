/* eslint-disable */
// DolphinTool's answers and the files read beside Dolphin (src/dolphin: game_data.ts,
// missing_dlls.ts, playkey.ts): what the TypeScript makes of them.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { describeGameData, describeGameDataProblem, discContainer, parseGameData, parseToolProgress } from "../../../../../src/dolphin/game_data";
import { readPe } from "../../../../../src/dolphin/missing_dlls";
import { deletePlayKeyFile, writePlayKeyFile } from "../../../../../src/dolphin/playkey";

const random = rng(33);
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));
const bits = (x: number) => Buffer.from(new Float64Array([x]).buffer).toString("hex");

/** missing_dlls.test.ts's minimal PE file, with what a real file may add. */
function makePe(machine: number, imports: string[], opts: { magic?: number; sections?: number; importRva?: number } = {}): Buffer {
  const peAt = 0x40;
  const optionalSize = 240;
  const sectionTable = peAt + 24 + optionalSize;
  const raw = 0x200;
  const va = 0x1000;
  const descriptors = (imports.length + 1) * 20;
  const names = imports.map((n) => Buffer.from(n + "\0", "latin1"));
  const sectionSize = descriptors + names.reduce((a, b) => a + b.length, 0);
  const buf = Buffer.alloc(raw + sectionSize);
  const magic = opts.magic ?? 0x20b;
  const dirs = magic === 0x20b ? 112 : 96;
  buf.writeUInt16LE(0x5a4d, 0);
  buf.writeUInt32LE(peAt, 0x3c);
  buf.writeUInt32LE(0x4550, peAt);
  buf.writeUInt16LE(machine, peAt + 4);
  buf.writeUInt16LE(opts.sections ?? 1, peAt + 6);
  buf.writeUInt16LE(optionalSize, peAt + 20);
  const optional = peAt + 24;
  buf.writeUInt16LE(magic, optional);
  buf.writeUInt32LE(opts.importRva ?? va, optional + dirs + 8);
  buf.writeUInt32LE(descriptors, optional + dirs + 12);
  buf.writeUInt32LE(sectionSize, sectionTable + 8);
  buf.writeUInt32LE(va, sectionTable + 12);
  buf.writeUInt32LE(sectionSize, sectionTable + 16);
  buf.writeUInt32LE(raw, sectionTable + 20);
  let nameAt = descriptors;
  names.forEach((name, i) => {
    buf.writeUInt32LE(va + nameAt, raw + i * 20 + 12);
    name.copy(buf, raw + nameAt);
    nameAt += name.length;
  });
  return buf;
}

function peCase(data: Buffer) {
  try {
    return { hex: data.toString("hex"), out: readPe(data), error: null };
  } catch (err) {
    return { hex: data.toString("hex"), out: null, error: message(err) };
  }
}

async function main() {
  // readPe
  const dlls = ["KERNEL32.dll", "Qt6Core.dll", "MFPlat.DLL", "api-ms-win-crt-heap-l1-1-0.dll", "VCRUNTIME140_1.dll", "café.dll", "", "a"];
  const pes: Buffer[] = [
    Buffer.alloc(0),
    Buffer.from("not a program"),
    Buffer.alloc(0x40),
    Buffer.concat([Buffer.from("MZ"), Buffer.alloc(0x3e)]),
    Buffer.concat([Buffer.from("MZ"), Buffer.alloc(0x3a), Buffer.from([0xff, 0xff, 0xff, 0xff])]),
    makePe(0x8664, []),
    makePe(0x8664, ["KERNEL32.dll", "Qt6Core.dll"]),
    makePe(0x14c, ["KERNEL32.dll"], { magic: 0x10b }),
    makePe(0xaa64, ["a.dll"], { sections: 0 }),
    makePe(0x8664, ["a.dll"], { sections: 3 }),
    makePe(0x8664, ["a.dll"], { importRva: 0 }),
    makePe(0x8664, ["a.dll"], { importRva: 0x5000 }),
    makePe(0x8664, ["a.dll"], { sections: 0xffff }),
  ];
  for (let i = 0; i < 60; i++) {
    const count = Math.floor(random() * 5);
    const imports: string[] = [];
    for (let n = 0; n < count; n++) {
      imports.push(pick(random, dlls));
    }
    pes.push(makePe(pick(random, [0x8664, 0x14c, 0xaa64, 0]), imports, { magic: pick(random, [0x20b, 0x10b, 0]) }));
  }
  const readPeCases = pes.map(peCase);
  // Cut and damaged files.
  for (let i = 0; i < 400; i++) {
    const whole = makePe(0x8664, ["KERNEL32.dll", "Qt6Core.dll", "MFPlat.DLL"].slice(0, 1 + Math.floor(random() * 3)));
    let data = Buffer.from(whole);
    if (random() < 0.5) {
      data = data.subarray(0, Math.floor(random() * data.length));
    }
    const changes = Math.floor(random() * 3);
    for (let c = 0; c < changes && data.length > 0; c++) {
      // Mostly the headers and the import table.
      const at = random() < 0.7 ? Math.floor(random() * Math.min(data.length, 0x180)) : Math.floor(random() * data.length);
      data[at] = pick(random, [0, 1, 0x10, 0x40, 0x7f, 0xff, Math.floor(random() * 256)]);
    }
    readPeCases.push(peCase(data));
  }

  // DolphinTool gamedata
  const REV2 =
    '{"data_offset":260046848,"game_data":"e6ae2404f96cff10be1c4dda8559001c3a7dfd34","game_id":"RSBE01","h3_ok":true,' +
    '"platform":"wii","revision":2,"tmd_sha1":"4f952258cd18278be7f9f3fa66efed82c0342898","unused_block_errors":8088,' +
    '"used_block_errors":0}';
  const texts = [
    REV2,
    '{"game_data":null,"game_id":"GALE01","platform":"gamecube","revision":2}',
    "Error: Unable to open disc image",
    '{"game_id":""}',
    "",
    "null",
    "[]",
    "3",
    '"RSBE01"',
    "{}",
    '{"game_id":"RSB"}',
    '{"game_id":"RSBE012"}',
    '{"game_id":"rsbe01"}',
    '{"game_id":"RSBE01\\n"}',
    '{"game_id":"RSBE"}',
    '{"game_id":"R5BE0"}',
    '{"game_id":123456}',
    '{"game_id":"RSBE01","platform":"Wii"}',
    '{"game_id":"RSBE01","platform":"wii"}',
    '{"game_id":"RSBE01","platform":"wii","h3_ok":true}',
    '{"game_id":"RSBE01","platform":"wii","h3_ok":"true","used_block_errors":0}',
    '{"game_id":"RSBE01","platform":"wii","h3_ok":1}',
    '{"game_id":"RSBE01","platform":"wii","h3_ok":true,"used_block_errors":3}',
    '{"game_id":"RSBE01","platform":"wii","h3_ok":true,"used_block_errors":"3"}',
    '{"game_id":"RSBE01","platform":"wii","h3_ok":true,"used_block_errors":1.5,"unused_block_errors":0}',
    '{"game_id":"RSBE01","platform":"wii","h3_ok":true,"used_block_errors":1e21,"unused_block_errors":-2}',
    '{"game_id":"RSBE01","revision":"2"}',
    '{"game_id":"RSBE01","revision":2.5}',
    '{"game_id":"RSBE01","revision":-1}',
    '{"game_id":"RSBE01","revision":null}',
    '{"game_id":"RSBE01","data_offset":0}',
    '{"game_id":"RSBE01","data_offset":255}',
    '{"game_id":"RSBE01","data_offset":-255}',
    '{"game_id":"RSBE01","data_offset":0.5}',
    '{"game_id":"RSBE01","data_offset":255.75}',
    '{"game_id":"RSBE01","data_offset":0.1}',
    '{"game_id":"RSBE01","data_offset":4699979776}',
    '{"game_id":"RSBE01","data_offset":9007199254740993}',
    '{"game_id":"RSBE01","data_offset":1e30}',
    '{"game_id":"RSBE01","data_offset":"260046848"}',
    '{"game_id":"RSBE01","game_data":"E6AE2404F96CFF10BE1C4DDA8559001C3A7DFD34"}',
    '{"game_id":"RSBE01","game_data":"e6ae2404f96cff10be1c4dda8559001c3a7dfd3"}',
    '{"game_id":"RSBE01","game_data":"e6ae2404f96cff10be1c4dda8559001c3a7dfd34a"}',
    '{"game_id":"RSBE01","game_data":"e6ae2404f96cff10be1c4dda8559001c3a7dfd3g"}',
    '{"game_id":"RSBE01","game_data":"e6ae2404f96cff10be1c4dda8559001c3a7dfd34","platform":"gamecube"}',
    '{"game_id":"RSBE01","tmd_sha1":"4f952258cd18278be7f9f3fa66efed82c0342898\\n"}',
    '{"game_id":"RSBE01","tmd_sha1":40}',
    '{"game_id":"RSBE01","game_id":"GALE01"}',
    ' {"game_id":"RSBE01"} ',
    '{"game_id":"RSBE01"}\n{"game_id":"GALE01"}',
    '{"game_id":"RSBE01",}',
    "{'game_id':'RSBE01'}",
    '﻿{"game_id":"RSBE01"}',
    '{"game_id":"RSBE01","unused_block_errors":8088}',
    '{"game_id":"RSBE01","platform":"wii","h3_ok":false,"used_block_errors":0}',
    '{"GAME_ID":"RSBE01"}',
    '{"game_id":["RSBE01"]}',
    '[{"game_id":"RSBE01"}]',
    "true",
    '{"game_id":"RSBE01","revision":1e2,"data_offset":1.5e3}',
    '{"game_id":"0000","revision":0}',
    '{"game_id":"ZZZZZZ","platform":"wii","h3_ok":true,"used_block_errors":0,"unused_block_errors":1}',
    '{"game_id":"RSBE01","platform":"wii","h3_ok":true,"used_block_errors":0,"game_data":""}',
  ];
  const gameData = texts.map((text) => {
    try {
      const out = parseGameData(text);
      return { text, out, described: describeGameData(out), problem: describeGameDataProblem(out) };
    } catch (err) {
      return { text, error: message(err) };
    }
  });
  const lines = [
    "progress 100 8511160320", "Error: x", "progress 0 0", " progress 1 2 ", "progress 1 2\r", "progress  1 2", "progress 1  2", "progress 1", "progress 1 2 3",
    "Progress 1 2", "progress -1 2", "progress 1.5 2", "progress 1 2x", "progress 007 0010", "progress 99999999999999999999999 1", "", "progress",
    "progress ١ 2", "﻿progress 3 4", "progress 1\t2", "xprogress 1 2", "progress 1 2\nprogress 3 4", "progress 1e3 2",
    "progress " + "9".repeat(400) + " 1",
  ];
  const headers = [
    "WBFS\0\0\0\0", "RVZ\x01\0\0\0\0", "WIA\x01\0\0\0\0", "CISO\0\0\0\0", "EGGS\0\0\0\0", "RSBE01\0\x02", "", "WBF", "WBFS", "RVZ\x02", "wbfs", "\x01\xc0\x0b\xb1\0\0\0\0",
    "\xb1\x0b\xc0\x01", "\xae\x0f\x38\xa2", "\xa2\x38\x0f\xae", "\x01\xc0\x0b", "GALE01", "\0\0\0\0",
  ].map((s) => Buffer.from(s, "latin1"));

  // x.toString(16)
  const radixNumbers = [0, -0, 1, -1, 15, 16, 255, 260046848, 4699979776, 0.5, 0.1, 255.75, -255.75, 1 / 3, 1e21, 1e30, 2 ** 53, 2 ** 53 + 2, 2 ** 64, 5e-324, 1.7976931348623157e308, 0.999999999999, 123456.789, 1e-7, 2 ** 63 * 1.05, 2 ** -1074 * 3, 0.9999999999999999, 15.999999999999998, NaN, Infinity, -Infinity];
  for (let i = 0; i < 270; i++) {
    radixNumbers.push(pick(random, [Math.floor(random() * 2 ** 40), random() * 1000, random() * 2 ** Math.floor(random() * 200 - 100), -random(), Math.floor(random() * 2 ** 52) / 2 ** Math.floor(random() * 60)]));
  }
  const radix = radixNumbers.map((x) => ({ bits: bits(x), out: x.toString(16) }));

  // Dolphin's user.json, as writePlayKeyFile writes what the page sends.
  const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "tools-golden-"));
  const keyPath = path.join(dir, "user.json");
  const installation = { findPlayKey: async () => keyPath } as any;
  const playKeys: unknown[] = [];
  for (const key of [
    { uid: "abc", playKey: "secret", connectCode: "PLAY#1", displayName: "Player" },
    { uid: "abc", playKey: "secret", connectCode: "SARA#1", displayName: "José \"J\" \\ プレイヤー 😀\n\t\u0001\u007f ", latestVersion: "0.2.46" },
    { displayName: "order", connectCode: "AB#12", playKey: "k", uid: "u", extra: { nested: [1, 2.5, 1e21, -0, null, true], empty: {}, none: [] } },
    {},
  ]) {
    await writePlayKeyFile(installation, key as any);
    playKeys.push({ key: JSON.stringify(key), text: await fs.promises.readFile(keyPath, "utf8") });
  }
  await deletePlayKeyFile(installation);
  const deleted = !fs.existsSync(keyPath);
  await deletePlayKeyFile(installation);
  await fs.promises.rm(dir, { recursive: true, force: true });

  emit({
    readPe: readPeCases,
    gameData,
    toolProgress: lines.map((line) => ({ line, out: parseToolProgress(line) })),
    discContainer: headers.map((header) => ({ hex: header.toString("hex"), out: discContainer(header) })),
    radix,
    playKeys,
    deleted,
  });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
