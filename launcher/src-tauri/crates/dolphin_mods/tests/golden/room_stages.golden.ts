/* eslint-disable */
// room_stage.ts and stage_substages.ts: ASL and STEX files read, and roomStageFix / substageFix over cards.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { buildFat } from "../../../../../src/brawl_assets/testing/fat_image";
import { aslNames, roomStageFix, stexStageFile } from "../../../../../src/dolphin/mods/room_stage";
import { stexSubstages, substageFix } from "../../../../../src/dolphin/mods/stage_substages";

const random = rng(47);
const int = (n: number) => Math.floor(random() * n);
const NAMES = ["Training", "Training_L", "Training_Z", "", "Café", "ÿß", "Hammer_Express", "Online_Training", "x".repeat(40)];

function asl(entries: [number, string][], namesAt = 0x20): Buffer {
  const head = Buffer.alloc(Math.max(namesAt, 8 + 4 * entries.length));
  head.write("ASLS", 0, "latin1");
  head.writeUInt16BE(entries.length, 4);
  head.writeUInt16BE(namesAt, 6);
  const names: Buffer[] = [];
  let at = 0;
  entries.forEach(([buttons, name], i) => {
    head.writeUInt16BE(buttons, 8 + 4 * i);
    head.writeUInt16BE(at & 0xffff, 8 + 4 * i + 2);
    names.push(Buffer.from(`${name}\0`, "latin1"));
    at += name.length + 1;
  });
  return Buffer.concat([head.subarray(0, namesAt >= 8 + 4 * entries.length ? namesAt : head.length), ...names]);
}

function stex(file: string, subs: string[] = [], o: { flags?: number; type?: number; range?: number } = {}): Buffer {
  const strings = 0x2c + 4 * subs.length;
  const head = Buffer.alloc(strings);
  head.write("STEX", 0, "latin1");
  head.writeUInt32BE(strings, 4);
  const names = ["Tracklist", file, "st_module.rel", ...subs];
  const offsets: number[] = [];
  let at = 0;
  for (const n of names) {
    offsets.push(at);
    at += Buffer.byteLength(n, "latin1") + 1;
  }
  const body = Buffer.from(names.map((n) => `${n}\0`).join(""), "latin1");
  head.writeUInt32BE(strings + body.length, 8);
  head.writeUInt16BE(o.flags ?? 0, 0x14);
  head.writeUInt8(o.type ?? 1, 0x16);
  head.writeUInt8(o.range ?? subs.length, 0x17);
  head.writeUInt32BE(offsets[1], 0x1c);
  head.writeUInt32BE(offsets[2], 0x20);
  subs.forEach((_, i) => head.writeUInt32BE(offsets[3 + i], 0x2c + 4 * i));
  return Buffer.concat([head, body]);
}

function damage(b: Buffer): Buffer {
  const out = Buffer.from(b);
  const r = random();
  if (r < 0.2) return out.subarray(0, int(out.length + 1));
  if (r < 0.5) for (let k = 0; k < 1 + int(4); k++) if (out.length) out[int(out.length)] = int(256);
  if (r < 0.6 && out.length > 0x20) out.writeUInt32BE((random() * 0x100000000) >>> 0, 4 * int(8));
  return out;
}

// Files read.
const asls: unknown[] = [];
for (const b of [Buffer.alloc(0), Buffer.from("ASLS"), Buffer.from("ASLS\0\0\0\0"), Buffer.from("asls\0\x01\0\x08\0\0\0\0x\0")]) {
  asls.push({ file: b.toString("hex"), names: aslNames(b) });
}
for (let i = 0; i < 200; i++) {
  const entries = Array.from({ length: int(6) }, () => [int(0x10000), pick(random, NAMES)] as [number, string]);
  const b = damage(asl(entries, pick(random, [0x20, 0x20, 8, 0x30, 0x100])));
  asls.push({ file: b.toString("hex"), names: aslNames(b) });
}
const stexes: unknown[] = [];
const FILES = ["TRAININGROOM", "HAMMEREXPRESS", "", "café", "SHADOWMOSES_R_CS", "METALGEAR"];
const SUBS = ["00_Gekko", "01_Ray", "", "02", "ß", "05_Mesa_Rex"];
for (const b of [Buffer.alloc(0x2b), Buffer.alloc(0x40), Buffer.from("STEX" + "\0".repeat(0x28), "latin1")]) {
  stexes.push({ file: b.toString("hex"), stage: stexStageFile(b), substages: stexSubstages(b) });
}
for (let i = 0; i < 250; i++) {
  const subs = Array.from({ length: int(7) }, () => pick(random, SUBS));
  const b = damage(stex(pick(random, FILES), subs, { flags: pick(random, [0, 0, 0x20, 0x08, 0x01, 0xffff]), type: pick(random, [1, 1, 0, 0xff, 2]), range: random() < 0.7 ? subs.length : int(10) }));
  stexes.push({ file: b.toString("hex"), stage: stexStageFile(b), substages: stexSubstages(b) });
}

// Cards.
type T = { name: string; children?: T[]; data?: Buffer };
function tree(files: [string, Buffer][]): T[] {
  const top: T[] = [];
  for (const [p, data] of files) {
    const parts = p.split("/").filter(Boolean);
    let level = top;
    parts.forEach((name, i) => {
      if (i === parts.length - 1) {
        level.push({ name, data });
      } else {
        let d = level.find((t) => t.name === name && t.children);
        if (!d) {
          d = { name, children: [] };
          level.push(d);
        }
        level = d.children!;
      }
    });
  }
  return top;
}
const toJson = (t: T): any => (t.children ? { name: t.name, children: t.children.map(toJson) } : { name: t.name, data: t.data!.toString("hex") });

const ROOM = asl([[0, "Training"], [0x40, "Training_L"], [0x10, "Training_Z"], [0x20, "Training"], [0x8, "Absent"]]);
const TRAINING = stex("TRAININGROOM");
const HAMMER = stex("HAMMEREXPRESS");
const OT = stex("ONLINETRAINING");
const S = "/rex_/pf/stage";
const raturdays: [string, Buffer][] = [
  [`${S}/stageslot/37.asl`, ROOM],
  [`${S}/stageinfo/Training.param`, TRAINING],
  [`${S}/stageinfo/Training_L.param`, TRAINING],
  [`${S}/stageinfo/Training_Z.param`, stex("TRAININGROOM_Z_BF")],
  [`${S}/stageinfo/Hammer_Express.param`, HAMMER],
  [`${S}/melee/STGHAMMEREXPRESS.PAC`, Buffer.from("stage")],
];
const plus = (extra: [string, Buffer][], drop: string[] = []): [string, Buffer][] => [...raturdays.filter(([p]) => !drop.includes(p) && !extra.some(([q]) => q === p)), ...extra];
const roomCards: [string, Buffer][][] = [
  raturdays,
  plus([[`${S}/stageinfo/Online_Training.param`, OT], [`${S}/melee/STGONLINETRAINING.pac`, Buffer.from("ot")]]),
  plus([[`${S}/stageinfo/Online_Training.param`, OT]]),
  plus([[`${S}/melee/STGTRAININGROOM.pac`, Buffer.from("s")]]),
  plus([[`${S}/melee/STGTRAININGROOM_01_P+.pac`, Buffer.from("s")]]),
  plus([[`${S}/melee/stgtrainingroom.PAC`, Buffer.from("s")]]),
  plus([[`${S}/melee/STGTRAININGROOMX.pac`, Buffer.from("s")]]),
  plus([[`${S}/melee/STGTRAININGROOM`, Buffer.from("s")]]),
  plus([[`${S}/melee/STGTRAININGROOM.pac`, Buffer.from("s")]]).map(([p, d]) => [p.replace("STGTRAININGROOM.pac", "STGTRAININGROOM.pac_dir/x"), d] as [string, Buffer]),
  plus([[`${S}/stageinfo/Hammer_Express.param`, TRAINING]]),
  plus([], [`${S}/stageinfo/Hammer_Express.param`]),
  plus([], [`${S}/stageslot/37.asl`]),
  plus([], [`${S}/stageinfo/Training.param`]),
  plus([[`${S}/stageinfo/Training.param`, OT]]),
  plus([[`${S}/stageinfo/Training.param`, stex("onlinetraining")]]),
  plus([[`${S}/stageinfo/Training.param`, Buffer.alloc(0x40)]]),
  plus([[`${S}/stageslot/37.asl`, Buffer.from("nope")]]),
  plus([[`${S}/stageslot/37.asl`, asl([[0, "Training_Z"], [1, "Gone"]])]]),
  raturdays.filter(([p]) => !p.includes("/melee/")).concat([[`${S}/other/x`, Buffer.from("x")]]),
  plus([[`${S}/stageinfo/Training.param`, stex("ÿß")], [`${S}/melee/STGŸSS.pac`, Buffer.from("s")]]),
  plus([[`${S}/stageinfo/Training.param`, stex("ÿß")], [`${S}/melee/STGŸß.pac`, Buffer.from("s")]]),
  plus([[`${S}/stageinfo/Hammer_Express.param`, stex("hammerexpress")]]),
];

const M = "/Cobalt/pf/stage";
const MOSES = ["00_Gekko", "01_Ray", "02_Rex", "03_Mesa_Gekko", "04_Mesa_Ray", "05_Mesa_Rex"];
const mosesFiles = (keep: number[], upper = true): [string, Buffer][] =>
  keep.map((k) => [`${M}/melee/STGSHADOWMOSES_R_CS_${upper ? MOSES[k].toUpperCase() : MOSES[k]}.pac`, Buffer.from(`stage ${MOSES[k]}`)]);
const moses = (o = {}) => [`${M}/stageinfo/Shadow_Moses_R.param`, stex("SHADOWMOSES_R_CS", MOSES, o)] as [string, Buffer];
const subCards: [string, Buffer][][] = [
  [moses(), ...mosesFiles([0, 1, 2, 3, 4])],
  [moses(), ...mosesFiles([1, 2, 3, 4])],
  [moses(), ...mosesFiles([0, 5])],
  [moses(), ...mosesFiles([3])],
  [moses(), ...mosesFiles([0, 1, 2, 3, 4, 5])],
  [moses()],
  [moses(), ...mosesFiles([0, 2, 4], false)],
  [moses({ range: 3 }), ...mosesFiles([0])],
  [moses({ range: 7 }), ...mosesFiles([0])],
  [moses({ flags: 0x20 }), ...mosesFiles([0])],
  [moses({ type: 0xff }), ...mosesFiles([0])],
  [moses(), [`${M}/stageinfo/Second.PARAM`, stex("SHADOWMOSES_R_CS", ["05_Mesa_Rex", "00_Gekko", "05_Mesa_Rex"])], [`${M}/stageinfo/a.param`, stex("SHADOWMOSES_R_CS", ["04_Mesa_Ray", "05_Mesa_Rex"])], ...mosesFiles([0, 4])],
  [[`${M}/stageinfo/Metal.param`, stex("METALGEAR", ["00", "01", "02"])], [`${M}/melee/STGMETALGEAR_00.pac`, Buffer.from("m")]],
  [[`${M}/stageinfo/Metal.param`, stex("metalgear", ["00", "01"])], [`${M}/melee/STGMETALGEAR_00.pac`, Buffer.from("m")]],
  [[`${M}/stageinfo/X.param`, stex("X", ["a", "b"])], [`${M}/melee/STGX_A.PAC`, Buffer.from("a")], [`${M}/melee/stgx_a.pac`, Buffer.from("a2")]],
  [[`${M}/stageinfo/X.param`, stex("ß", ["a", "b"])], [`${M}/melee/STGSS_A.PAC`, Buffer.from("a")]],
  [[`${M}/stageinfo/X.param`, Buffer.from("junk")], [`${M}/stageinfo/Y.txt`, stex("X", ["a", "b"])], [`${M}/melee/STGX_A.PAC`, Buffer.from("a")]],
  [[`${M}/stageinfo/Z.param`, stex("Z", ["", "b"])], [`${M}/melee/STGZ_.pac`, Buffer.from("z")]],
  [moses(), ...mosesFiles([0])].filter(([p]) => !p.includes("stageinfo")),
];
for (let i = 0; i < 15; i++) {
  const n = 2 + int(6);
  const subs = Array.from({ length: n }, (_, k) => `${k}_${pick(random, ["A", "b", "Cé"])}`);
  const files: [string, Buffer][] = [[`${M}/stageinfo/R${i}.param`, stex(`R${i}`, subs)]];
  subs.forEach((s, k) => {
    if (random() < 0.5) files.push([`${M}/melee/STGR${i}_${random() < 0.5 ? s : s.toUpperCase()}.pac`, Buffer.from(`r${i} ${k}`)]);
  });
  subCards.push(files);
}

const root = fs.mkdtempSync(path.join(os.tmpdir(), "golden-room-stages-"));
const mask = (t: string) => t.split(root).join("<root>");

async function run(cards: [string, Buffer][][], folders: string[], f: typeof roomStageFix) {
  const out: unknown[] = [];
  for (const [i, c] of cards.entries()) {
    const image = path.join(root, `card${i}.raw`);
    const t = tree(c);
    fs.writeFileSync(image, buildFat({ fat: 32, partitioned: true, tree: t } as any));
    const runs: unknown[] = [];
    for (const folder of folders) {
      const logs: string[] = [];
      const fix = await f(image, folder, (m) => logs.push(mask(m)));
      runs.push({ folder, files: fix.map((x) => ({ sdPath: x.sdPath, data: x.data.toString("hex") })), logs });
    }
    fs.unlinkSync(image);
    out.push({ tree: t.map(toJson), runs });
  }
  return out;
}

async function main() {
  const rooms = await run(roomCards, ["rex_", "REX_", "other"], roomStageFix);
  const subs = await run(subCards, ["Cobalt", "cobalt", "other"], substageFix);
  const errors: unknown[] = [];
  const junk = path.join(root, "junk.raw");
  fs.writeFileSync(junk, Buffer.alloc(4096, 7));
  for (const image of [path.join(root, "missing.raw"), junk]) {
    for (const [name, f] of [["room", roomStageFix], ["substages", substageFix]] as const) {
      const logs: string[] = [];
      const fix = await f(image, "rex_", (m) => logs.push(mask(m)));
      errors.push({ image: mask(image), name, files: fix.length, logs });
    }
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ asls, stexes, rooms, subs, errors });
}

main();
