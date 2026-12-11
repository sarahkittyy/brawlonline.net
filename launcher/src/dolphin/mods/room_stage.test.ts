import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image } from "@brawl_assets/testing/fat_image";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { aslNames, roomStageFix, stexStageFile } from "./room_stage";

/** An ASL file: "ASLS", the count, the names' offset (0x20 here), then {buttons, name offset} per entry. */
function asl(entries: [number, string][]): Buffer {
  const head = Buffer.alloc(0x20);
  head.write("ASLS", 0, "latin1");
  head.writeUInt16BE(entries.length, 4);
  head.writeUInt16BE(0x20, 6);
  const names: Buffer[] = [];
  let at = 0;
  entries.forEach(([buttons, name], i) => {
    head.writeUInt16BE(buttons, 8 + 4 * i);
    head.writeUInt16BE(at, 8 + 4 * i + 2);
    names.push(Buffer.from(`${name}\0`, "latin1"));
    at += name.length + 1;
  });
  return Buffer.concat([head, ...names]);
}

/** A STEX param: its strings (tracklist, stage file, module) at 0x2C, the stage file's offset at +0x1C, the module's at +0x20. */
function stex(tracklist: string, file: string, module: string): Buffer {
  const head = Buffer.alloc(0x2c);
  head.write("STEX", 0, "latin1");
  head.writeUInt32BE(0x2c, 4);
  const strings = Buffer.from(`${tracklist}\0${file}\0${module}\0`, "latin1");
  head.writeUInt32BE(0x2c + strings.length, 8);
  head.writeUInt32BE(tracklist.length + 1, 0x1c);
  head.writeUInt32BE(tracklist.length + 1 + file.length + 1, 0x20);
  return Buffer.concat([head, strings]);
}

const ROOM_ASL = asl([
  [0, "Training"],
  [0x40, "Training_L"],
  [0x10, "Training_Z"],
]);
const TRAINING = stex("Training_Room", "TRAININGROOM", "st_mansion.rel");
const TRAINING_Z = stex("Training_Room", "TRAININGROOM_Z_BF", "st_battle_noshadowrotate.rel");
const HAMMER = stex("Hammer_Express", "HAMMEREXPRESS", "st_hammerexpress.rel");
// R+'s own Online Training (2026-12-10): Brawl's stage file name and module, its own STGONLINETRAINING.pac on the card.
const ONLINE_TRAINING = stex("Menu", "ONLINETRAINING", "st_otrain.rel");

describe("the room's stage files", () => {
  it("reads an ASL's names and a param's stage file", () => {
    expect(aslNames(ROOM_ASL)).toEqual(["Training", "Training_L", "Training_Z"]);
    expect(aslNames(Buffer.from("nope"))).toEqual([]);
    expect(stexStageFile(TRAINING)).toBe("TRAININGROOM");
    expect(stexStageFile(HAMMER)).toBe("HAMMEREXPRESS");
    expect(stexStageFile(Buffer.alloc(0x40))).toBeNull();
  });
});

describe("roomStageFix", () => {
  let root: string;
  let n = 0;

  beforeAll(async () => {
    root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "room-stage-"));
  });

  afterAll(async () => {
    await fs.promises.rm(root, { recursive: true, force: true });
  });

  async function card(files: Record<string, Buffer>): Promise<string> {
    const image = path.join(root, `card-${n++}.raw`);
    await makeEmptyFat32Image(image);
    const vol = await Fat32Volume.open(image, { writable: true });
    for (const [p, d] of Object.entries(files)) {
      await vol.writeFile(p, d);
    }
    await vol.flush();
    await vol.close();
    return image;
  }

  // Raturdays' card: the room's ASL and params, no Training Room stage file, Hammer Express's files.
  const raturdays = {
    "/rex_/pf/stage/stageslot/37.asl": ROOM_ASL,
    "/rex_/pf/stage/stageinfo/Training.param": TRAINING,
    "/rex_/pf/stage/stageinfo/Training_L.param": TRAINING,
    "/rex_/pf/stage/stageinfo/Training_Z.param": TRAINING_Z,
    "/rex_/pf/stage/stageinfo/Hammer_Express.param": HAMMER,
    "/rex_/pf/stage/melee/STGHAMMEREXPRESS.PAC": Buffer.from("stage"),
  };

  it("plays the room on Hammer Express on a card without the Training Room's files", async () => {
    const logs: string[] = [];
    const fix = await roomStageFix(await card(raturdays), "rex_", (m) => logs.push(m));
    expect(fix.map((f) => f.sdPath)).toEqual([
      "/rex_/pf/stage/stageinfo/Training.param",
      "/rex_/pf/stage/stageinfo/Training_L.param",
      "/rex_/pf/stage/stageinfo/Training_Z.param",
    ]);
    expect(fix.every((f) => f.data.equals(HAMMER))).toBe(true);
    expect(logs.join("\n")).toContain("plays the room on Hammer_Express");
  });

  it("plays the room on the card's own Online Training when it ships one", async () => {
    const logs: string[] = [];
    const rplus = await card({
      ...raturdays,
      "/rex_/pf/stage/stageinfo/Online_Training.param": ONLINE_TRAINING,
      "/rex_/pf/stage/melee/STGONLINETRAINING.pac": Buffer.from("stage"),
    });
    const fix = await roomStageFix(rplus, "rex_", (m) => logs.push(m));
    expect(fix).toHaveLength(3);
    expect(fix.every((f) => f.data.equals(ONLINE_TRAINING))).toBe(true);
    expect(logs.join("\n")).toContain("plays the room on Online_Training");
    // Its param without the stage file: Hammer Express, as before.
    const noFile = await card({ ...raturdays, "/rex_/pf/stage/stageinfo/Online_Training.param": ONLINE_TRAINING });
    expect((await roomStageFix(noFile, "rex_")).every((f) => f.data.equals(HAMMER))).toBe(true);
  });

  it("leaves a card alone whose room has its files, has no room ASL, or has no Hammer Express", async () => {
    // REX 0.5: the Training Room's file.
    const rex = await card({ ...raturdays, "/rex_/pf/stage/melee/STGTRAININGROOM.pac": Buffer.from("stage") });
    expect(await roomStageFix(rex, "rex_")).toEqual([]);
    // Cobalt: only the Training Room's substages' files.
    const cobalt = await card({ ...raturdays, "/rex_/pf/stage/melee/STGTRAININGROOM_01_P+.pac": Buffer.from("stage") });
    expect(await roomStageFix(cobalt, "rex_")).toEqual([]);
    // vBrawl: no room ASL (the disc's Online Training).
    const vbrawl = await card({ "/vBrawl/pf/stage/melee/STGHAMMEREXPRESS.PAC": Buffer.from("stage") });
    expect(await roomStageFix(vbrawl, "vBrawl")).toEqual([]);
    const noHammer = await card({
      ...raturdays,
      "/rex_/pf/stage/stageinfo/Hammer_Express.param": TRAINING,
    });
    expect(await roomStageFix(noHammer, "rex_")).toEqual([]);
    expect(await roomStageFix(path.join(root, "missing.raw"), "rex_")).toEqual([]);
  });
});
