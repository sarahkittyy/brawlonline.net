import { createHash } from "crypto";
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "fs/promises";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  clearStartSaves,
  COLLECT_VFF,
  emptyCollectVff,
  isBrawlTitle,
  packRoomSave,
  RoomSaveError,
  unpackRoomSave,
  writeStartSave,
} from "./room_save";

let tmp: string;

beforeEach(async () => {
  tmp = await mkdtemp(path.join(os.tmpdir(), "room-save-"));
});

afterEach(async () => {
  await rm(tmp, { recursive: true, force: true });
});

async function saveFolder(files: Record<string, string>): Promise<string> {
  const dir = path.join(tmp, "save");
  await mkdir(dir, { recursive: true });
  for (const [name, text] of Object.entries(files)) {
    await writeFile(path.join(dir, name), text);
  }
  return dir;
}

describe("packRoomSave", () => {
  it("packs the save's files in name order, collect.vff and other names left out", async () => {
    const dir = await saveFolder({
      "banner.bin": "banner",
      "autosv0.bin": "items off",
      [COLLECT_VFF]: "stages",
      "Upper.BIN": "not a name the game writes",
    });
    await mkdir(path.join(dir, "folder"));
    const packed = (await packRoomSave(dir))!;
    expect(packed.key).toBe(createHash("sha256").update(packed.pack).digest("hex"));
    expect(packed.pack.subarray(0, 6)).toEqual(Buffer.from([0x42, 0x4f, 0x53, 0x56, 1, 2]));
    const files = unpackRoomSave(packed.pack, packed.key);
    expect(files.map((f) => [f.name, f.bytes.toString()])).toEqual([
      ["autosv0.bin", "items off"],
      ["banner.bin", "banner"],
    ]);
    // The same files: the same pack and key.
    expect((await packRoomSave(dir))!.key).toBe(packed.key);
  });

  it("is none without save files", async () => {
    expect(await packRoomSave(path.join(tmp, "missing"))).toBeNull();
    expect(await packRoomSave(await saveFolder({ [COLLECT_VFF]: "stages" }))).toBeNull();
  });
});

describe("unpackRoomSave", () => {
  it("refuses a pack that is not the key's, or not a pack", async () => {
    const packed = (await packRoomSave(await saveFolder({ "autosv0.bin": "items off" })))!;
    expect(() => unpackRoomSave(packed.pack, "0".repeat(64))).toThrow(RoomSaveError);
    const tampered = Buffer.from(packed.pack);
    tampered[7] = "x".charCodeAt(0);
    const key = createHash("sha256").update(tampered).digest("hex");
    expect(() => unpackRoomSave(tampered, key)).not.toThrow();
    // A header naming collect.vff, or a path.
    for (const name of [COLLECT_VFF, "../a.bin"]) {
      const bad = Buffer.concat([
        Buffer.from("BOSV\x01\x01", "latin1"),
        Buffer.from([name.length]),
        Buffer.from(name),
        Buffer.from([1, 0, 0, 0, 0x03, 0x00]),
      ]);
      expect(() => unpackRoomSave(bad, createHash("sha256").update(bad).digest("hex"))).toThrow(RoomSaveError);
    }
  });
});

describe("emptyCollectVff", () => {
  it("is P+'s own empty collect.vff, when it is the one every player has", async () => {
    const dir = path.join(tmp, "NetplaySave", "title", "00010000", "52534245", "data");
    await mkdir(dir, { recursive: true });
    await writeFile(path.join(dir, COLLECT_VFF), "empty");
    const hash = createHash("sha256").update("empty").digest("hex");
    expect(await emptyCollectVff(tmp, hash)).toBe(path.join(dir, COLLECT_VFF));
    expect(await emptyCollectVff(tmp)).toBeNull();
    expect(await emptyCollectVff(path.join(tmp, "nothing"), hash)).toBeNull();
  });
});

describe("writeStartSave", () => {
  it("unpacks the room's save with the empty collect.vff, and the next one clears the others", async () => {
    const packed = (await packRoomSave(await saveFolder({ "autosv0.bin": "items off", [COLLECT_VFF]: "stages" })))!;
    const vff = path.join(tmp, "empty.vff");
    await writeFile(vff, "empty");
    const user = path.join(tmp, "User");
    const dir = await writeStartSave(user, packed.pack, packed.key, vff);
    expect((await readdir(dir)).sort()).toEqual(["autosv0.bin", COLLECT_VFF]);
    expect(await readFile(path.join(dir, COLLECT_VFF), "utf8")).toBe("empty");
    const old = path.join(path.dirname(dir), "0123456789abcdef");
    await mkdir(old);
    await clearStartSaves(user, dir);
    expect(await readdir(path.dirname(dir))).toEqual([path.basename(dir)]);
  });
});

describe("isBrawlTitle", () => {
  it("is Brawl in any region", () => {
    expect(isBrawlTitle("0001000052534245")).toBe(true);
    expect(isBrawlTitle("0001000052534250")).toBe(true);
    expect(isBrawlTitle("0001000053544b45")).toBe(false);
    expect(isBrawlTitle(null)).toBe(false);
  });
});
