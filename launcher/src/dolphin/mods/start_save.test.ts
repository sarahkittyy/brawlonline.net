import { createHash } from "crypto";
import { mkdir, mkdtemp, rm, utimes, writeFile } from "fs/promises";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { startSave, startSaveKey } from "./start_save";

let tmp: string;

beforeEach(async () => {
  tmp = await mkdtemp(path.join(os.tmpdir(), "start-save-"));
});

afterEach(async () => {
  await rm(tmp, { recursive: true, force: true });
});

describe("startSaveKey", () => {
  it("is SHA-256 of each file's name, size and bytes in name order, as Dolphin copies them", async () => {
    // Written out of order, with a folder Dolphin leaves out.
    await writeFile(path.join(tmp, "banner.bin"), "banner");
    await writeFile(path.join(tmp, "autosv0.bin"), "items off");
    await mkdir(path.join(tmp, "nested"));
    await writeFile(path.join(tmp, "nested", "x.bin"), "x");
    const expected = createHash("sha256")
      .update("autosv0.bin\u00009\u0000items off")
      .update("banner.bin\u00006\u0000banner")
      .digest("hex");
    expect(await startSaveKey(tmp)).toBe(expected);
  });

  it("is none for a folder without files, or no folder", async () => {
    expect(await startSaveKey(tmp)).toBeNull();
    expect(await startSaveKey(path.join(tmp, "missing"))).toBeNull();
    expect(await startSave(null)).toBeNull();
  });
});

describe("startSave", () => {
  it("reads the files again once they change", async () => {
    const file = path.join(tmp, "autosv0.bin");
    await writeFile(file, "items off");
    const first = await startSave(tmp);
    expect(first).toEqual({ dir: tmp, key: await startSaveKey(tmp) });
    expect(await startSave(tmp)).toEqual(first);
    await writeFile(file, "items on!");
    await utimes(file, new Date(), new Date(Date.now() + 5000));
    const second = await startSave(tmp);
    expect(second?.key).not.toBe(first?.key);
    expect(second?.key).toBe(await startSaveKey(tmp));
  });
});
