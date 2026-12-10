import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image } from "@brawl_assets/testing/fat_image";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { stexSubstages, substageFix } from "./stage_substages";

/** A STEX param as Cobalt X's: flags +0x14, operation type +0x16, range +0x17, the substages' offsets from +0x2C. */
function stex(file: string, subs: string[], opts: { flags?: number; type?: number; range?: number } = {}): Buffer {
  const strings = 0x2c + 4 * subs.length;
  const head = Buffer.alloc(strings);
  head.write("STEX", 0, "latin1");
  head.writeUInt32BE(strings, 4);
  const names = ["Tracklist", file, "st_module.rel", ...subs];
  const offsets: number[] = [];
  let at = 0;
  for (const n of names) {
    offsets.push(at);
    at += n.length + 1;
  }
  const body = Buffer.from(names.map((n) => `${n}\0`).join(""), "latin1");
  head.writeUInt32BE(strings + body.length, 8);
  head.writeUInt16BE(opts.flags ?? 0, 0x14);
  head.writeUInt8(opts.type ?? 1, 0x16);
  head.writeUInt8(opts.range ?? subs.length, 0x17);
  head.writeUInt32BE(offsets[1], 0x1c);
  head.writeUInt32BE(offsets[2], 0x20);
  subs.forEach((_, i) => head.writeUInt32BE(offsets[3 + i], 0x2c + 4 * i));
  return Buffer.concat([head, body]);
}

const SUBS = ["00_Gekko", "01_Ray", "02_Rex", "03_Mesa_Gekko", "04_Mesa_Ray", "05_Mesa_Rex"];
const MOSES_R = stex("SHADOWMOSES_R_CS", SUBS);

describe("stexSubstages", () => {
  it("reads the stage file and its random substages", () => {
    expect(stexSubstages(MOSES_R)).toEqual({ file: "SHADOWMOSES_R_CS", random: true, range: 6, substages: SUBS });
    expect(stexSubstages(stex("X", ["a"], { type: 0, range: 0 }))?.random).toBe(false);
    expect(stexSubstages(stex("X", ["a"], { type: 0xff }))?.random).toBe(false);
    expect(stexSubstages(stex("X", ["a"], { flags: 0x20 }))?.random).toBe(false);
    expect(stexSubstages(stex("X", ["a"], { flags: 0x08 }))?.random).toBe(false);
    expect(stexSubstages(Buffer.alloc(0x40))).toBeNull();
  });
});

describe("substageFix", () => {
  let root: string;
  let n = 0;

  beforeAll(async () => {
    root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "stage-subs-"));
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

  // Cobalt X 1.35: Shadow_Moses_R.param picks one of six, the card has five.
  const cobalt: Record<string, Buffer> = {
    "/Cobalt/pf/stage/stageinfo/Shadow_Moses_R.param": MOSES_R,
  };
  SUBS.slice(0, 5).forEach((s) => {
    cobalt[`/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_${s.toUpperCase()}.pac`] = Buffer.from(`stage ${s}`);
  });

  it("puts the nearest variant under a missing random variant's name", async () => {
    const logs: string[] = [];
    const fix = await substageFix(await card(cobalt), "Cobalt", (m) => logs.push(m));
    expect(fix.map((f) => f.sdPath)).toEqual(["/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_05_MESA_REX.pac"]);
    expect(fix[0].data.toString()).toBe("stage 04_Mesa_Ray");
    expect(logs.join("\n")).toContain("Shadow_Moses_R.param can pick STGSHADOWMOSES_R_CS_05_Mesa_Rex.pac");
  });

  it("takes the next one when the first is missing", async () => {
    const files = { ...cobalt };
    delete files["/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_00_GEKKO.pac"];
    const fix = await substageFix(await card(files), "Cobalt");
    expect(fix.map((f) => [f.sdPath, f.data.toString()])).toEqual([
      ["/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_00_GEKKO.pac", "stage 01_Ray"],
      ["/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_05_MESA_REX.pac", "stage 04_Mesa_Ray"],
    ]);
  });

  it("leaves complete, absent, non-random and disc stages alone", async () => {
    const whole = await card({
      ...cobalt,
      "/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_05_MESA_REX.pac": Buffer.from("stage"),
    });
    expect(await substageFix(whole, "Cobalt")).toEqual([]);
    // Raturdays: a stage taken off the card, its param kept.
    const gone = await card({
      "/rex_/pf/stage/stageinfo/Wuhu_Island.param": stex("WUHUISLAND", ["01_DAY", "02_NIGHT"]),
    });
    expect(await substageFix(gone, "rex_")).toEqual([]);
    const fixed = await card({
      "/rex_/pf/stage/stageinfo/Sub.param": stex("SUB", ["1-1", "1-2"], { type: 0, range: 0 }),
      "/rex_/pf/stage/melee/STGSUB_1-1.pac": Buffer.from("stage"),
    });
    expect(await substageFix(fixed, "rex_")).toEqual([]);
    const disc = await card({
      "/rex_/pf/stage/stageinfo/Metal.param": stex("METALGEAR", ["00", "01", "02"]),
      "/rex_/pf/stage/melee/STGMETALGEAR_00.pac": Buffer.from("stage"),
    });
    expect(await substageFix(disc, "rex_")).toEqual([]);
    expect(await substageFix(path.join(root, "missing.raw"), "Cobalt")).toEqual([]);
  });
});
