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

async function saveFolder(files: Record<string, string>, name = "save"): Promise<string> {
  const dir = path.join(tmp, name);
  await mkdir(dir, { recursive: true });
  for (const [name, text] of Object.entries(files)) {
    await writeFile(path.join(dir, name), text);
  }
  return dir;
}

describe("packRoomSave", () => {
  it("packs a Brawl save's files in name order, collect.vff left out, as a version 1 pack", async () => {
    const dir = await saveFolder({
      "banner.bin": "banner",
      "autosv0.bin": "items off",
      [COLLECT_VFF]: "stages",
    });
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

  it("packs any Wii game's whole save, upper case, sub-folders and empty folders, as a version 2 pack", async () => {
    // Bug report #485 (TAY#4: "save files in other games are being ignored"); Sarah's board, 2026-12-05: "games
    // other than brawl should also send the save to everyone. like, nsmbwii and stuff."
    const dir = await saveFolder({ "GameData.bin": "stars", "banner.bin": "banner", __3a__x: "escaped" });
    await mkdir(path.join(dir, "sub", "empty"), { recursive: true });
    await writeFile(path.join(dir, "sub", "a.dat"), "deeper");
    const packed = (await packRoomSave(dir))!;
    expect(packed.pack[4]).toBe(2);
    expect(unpackRoomSave(packed.pack, packed.key).map((f) => [f.name, f.bytes.toString(), !!f.dir])).toEqual([
      ["GameData.bin", "stars", false],
      ["__3a__x", "escaped", false],
      ["banner.bin", "banner", false],
      ["sub/a.dat", "deeper", false],
      ["sub/empty", "", true],
    ]);
  });

  it("packs a GameCube card's .gci files only", async () => {
    const dir = await saveFolder({
      "01-GALE-SuperSmashBros0110290334.gci": "melee",
      MC_SYSTEM_AREA: "the card's header",
      "notes.txt": "not on the card",
    });
    const packed = (await packRoomSave(dir, "gamecube"))!;
    expect(unpackRoomSave(packed.pack, packed.key).map((f) => f.name)).toEqual([
      "01-GALE-SuperSmashBros0110290334.gci",
    ]);
    expect(await packRoomSave(await saveFolder({ MC_SYSTEM_AREA: "header" }, "empty card"), "gamecube")).toBeNull();
  });

  it("refuses a save that cannot go whole", async () => {
    // A name that is not ASCII (a save copied in by hand), or more files than a pack holds.
    await expect(packRoomSave(await saveFolder({ "a.bin": "a", "café.bin": "b" }, "accent"))).rejects.toThrow(
      RoomSaveError,
    );
    const many: Record<string, string> = {};
    for (let i = 0; i < 129; i++) {
      many[`File${i}.bin`] = "x";
    }
    await expect(packRoomSave(await saveFolder(many, "many"))).rejects.toThrow(RoomSaveError);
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
    // A header naming collect.vff, or a path out of the folder, or one file twice on Windows.
    const header = (version: number, names: string[]) =>
      Buffer.concat([
        Buffer.from([0x42, 0x4f, 0x53, 0x56, version, names.length]),
        ...names.map((name) =>
          Buffer.concat([Buffer.from([name.length]), Buffer.from(name), Buffer.from([1, 0, 0, 0])]),
        ),
        Buffer.from([0x03, 0x00]),
      ]);
    for (const bad of [
      header(1, [COLLECT_VFF]),
      header(1, ["../a.bin"]),
      header(2, [COLLECT_VFF]),
      header(2, ["../a.bin"]),
      header(2, ["a/../../b"]),
      header(2, ["/abs"]),
      header(2, ["c:x"]),
      header(2, ["A.bin", "a.bin"]),
    ]) {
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

describe("writeStartSave without collect.vff", () => {
  it("unpacks another game's save with its folders", async () => {
    const source = await saveFolder({ "GameData.bin": "stars" });
    await mkdir(path.join(source, "sub"));
    await writeFile(path.join(source, "sub", "a.dat"), "deeper");
    const packed = (await packRoomSave(source))!;
    const dir = await writeStartSave(path.join(tmp, "User"), packed.pack, packed.key, null);
    expect((await readdir(dir)).sort()).toEqual(["GameData.bin", "sub"]);
    expect(await readFile(path.join(dir, "sub", "a.dat"), "utf8")).toBe("deeper");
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
