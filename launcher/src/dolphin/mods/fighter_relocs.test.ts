import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image } from "@brawl_assets/testing/fat_image";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { fighterRelocFix, isMovesetHead, strayCollisionRelocs, withoutRelocs } from "./fighter_relocs";

/**
 * A fighter file: an ARC whose first file (at 0x60) is a moveset. Its data (offsets from 0x20):
 * 0x00 a hitbox event (06000300) with its arguments at 0x10: bone/id, SDI (scalar 0), flags (0x39033A00);
 * 0x28 a goto (00090100) whose offset argument at 0x38 is typed 0; 0x40 a collision event with a pointer argument at
 * 0x48. The relocation table at 0x50 lists the events' argument offsets, the goto's and pointer argument's values, and
 * (`stray`) the SDI's and flags' values. One section ("data" at 0), then its name.
 */
function fighter(stray: boolean): Buffer {
  const data = Buffer.alloc(0x50);
  const pair = (at: number, a: number, b: number) => {
    data.writeUInt32BE(a >>> 0, at);
    data.writeUInt32BE(b >>> 0, at + 4);
  };
  pair(0x00, 0x06000300, 0x10);
  pair(0x10, 0, 0x450000);
  pair(0x18, 1, 0);
  pair(0x20, 0, 0x39033a00);
  pair(0x28, 0x00090100, 0x38);
  pair(0x38, 0, 0x10);
  pair(0x40, 0x06010100, 0x48);
  pair(0x48, 2, 0x00);
  const relocs = stray ? [0x04, 0x1c, 0x24, 0x2c, 0x3c, 0x44, 0x4c] : [0x04, 0x2c, 0x3c, 0x44, 0x4c];
  const table = Buffer.alloc(relocs.length * 4);
  relocs.forEach((r, i) => table.writeUInt32BE(r, 4 * i));
  const sections = Buffer.alloc(8); // "data" at 0, its name at 0
  const names = Buffer.from("data\0", "latin1");
  const body = Buffer.concat([data, table, sections, names]);
  const head = Buffer.alloc(0x20);
  const size = 0x20 + body.length;
  head.writeUInt32BE(size, 0);
  head.writeUInt32BE(data.length, 4);
  head.writeUInt32BE(relocs.length, 8);
  head.writeUInt32BE(1, 12);
  head.writeUInt32BE(0, 16);
  const arc = Buffer.alloc(0x60);
  arc.write("ARC\0", 0, "latin1");
  arc.writeUInt16BE(1, 0x40); // type 1 (moveset), index 0
  arc.writeUInt16BE(0, 0x42);
  arc.writeUInt32BE(size, 0x44);
  return Buffer.concat([arc, head, body, Buffer.alloc(0x20)]);
}

describe("a moveset's relocation entries on collision values", () => {
  it("finds the entries on a hitbox's numbers, not on pointers or on a goto's offset", () => {
    expect(strayCollisionRelocs(fighter(true))).toEqual([1, 2]);
    expect(strayCollisionRelocs(fighter(false))).toEqual([]);
    expect(strayCollisionRelocs(Buffer.from("not an ARC"))).toEqual([]);
    const costume = Buffer.from(fighter(true));
    costume.writeUInt16BE(2, 0x40);
    expect(isMovesetHead(costume)).toBe(false);
    expect(strayCollisionRelocs(costume)).toEqual([]);
    expect(isMovesetHead(fighter(true))).toBe(true);
  });

  it("takes them off the table and keeps the rest of the file and its size", () => {
    const before = fighter(true);
    const after = withoutRelocs(before, strayCollisionRelocs(before));
    expect(after.length).toBe(before.length);
    expect(strayCollisionRelocs(after)).toEqual([]);
    const clean = fighter(false);
    // The same moveset as one made without them, but for the moveset's size and the zero bytes freed at its end.
    expect(after.readUInt32BE(0x68)).toBe(5);
    expect(after.subarray(0x80, 0x80 + 0x50 + 5 * 4 + 8 + 5)).toEqual(
      clean.subarray(0x80, 0x80 + 0x50 + 5 * 4 + 8 + 5),
    );
    expect(after.subarray(0x80 + 0x50 + 5 * 4 + 8 + 5, 0x60 + before.readUInt32BE(0x60)).every((b) => b === 0)).toBe(
      true,
    );
    expect(after.subarray(0, 0x60)).toEqual(before.subarray(0, 0x60));
    expect(withoutRelocs(clean, [])).toBe(clean);
  });
});

describe("fighterRelocFix", () => {
  let root: string;
  let n = 0;

  beforeAll(async () => {
    root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "fighter-relocs-"));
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

  it("writes each moveset with such entries without them, and nothing else", async () => {
    const logs: string[] = [];
    const image = await card({
      "/rex_/pf/Fighter/chief/FitChief.pac": fighter(true),
      "/rex_/pf/Fighter/chief/FitChief00.pac": fighter(true),
      "/rex_/pf/Fighter/chief/FitChiefMotionEtc.pac": fighter(true),
      "/rex_/pf/Fighter/mario/FitMario.pac": fighter(false),
      "/rex_/pf/Fighter/mario/readme.txt": Buffer.from("hi"),
    });
    const fix = await fighterRelocFix(image, "rex_", (m) => logs.push(m));
    expect(fix.map((f) => f.sdPath)).toEqual(["/rex_/pf/Fighter/chief/FitChief.pac"]);
    expect(fix[0].data).toEqual(withoutRelocs(fighter(true), [1, 2]));
    expect(logs.join("\n")).toContain("chief/FitChief.pac relocated 2 collision value(s) (0x1c, 0x24): taken off");
  });

  it("gives nothing for a card without fighter files", async () => {
    expect(await fighterRelocFix(await card({ "/rex_/info.txt": Buffer.from("x") }), "rex_")).toEqual([]);
  });
});
