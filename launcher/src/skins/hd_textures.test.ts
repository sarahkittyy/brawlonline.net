import type { RemoteZip, ZipEntry } from "@dolphin/brawlback/remote_zip";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { hdTexturesState, listingHash, packItems, setCustomTextures } from "./hd_textures";

const P = "Pack/Load/Textures/RSBE01/";
const entry = (name: string, crc32 = 1, size = 10): ZipEntry => ({
  name,
  method: 8,
  crc32,
  compressedSize: size,
  size,
  offset: 0,
});
const zip = (entries: ZipEntry[]): RemoteZip => ({ url: "x", size: 1, entries });

let tmp: string;

beforeAll(async () => {
  tmp = await fs.promises.mkdtemp(path.join(os.tmpdir(), "hd-textures-"));
});

afterAll(async () => {
  await fs.promises.rm(tmp, { recursive: true, force: true });
});

describe("HD textures", () => {
  it("takes the textures under the prefix only", () => {
    const items = packItems(
      zip([entry("Pack/Instructions.txt"), entry(`${P}notes.txt`), entry(`${P}a/tex1_1.dds`), entry(`${P}b/`)]),
      P,
      tmp,
    );
    expect(items.map((i) => path.relative(tmp, i.file))).toEqual([path.join("a", "tex1_1.dds")]);
  });

  it("refuses names that leave the folder", () => {
    expect(() => packItems(zip([entry(`${P}../evil.dds`)]), P, tmp)).toThrow();
    expect(() => packItems(zip([entry(`${P}a\\..\\..\\evil.dds`)]), P, tmp)).toThrow();
  });

  it("hashes the file list in any order, by names, CRCs and sizes", () => {
    const a = [entry(`${P}x.dds`, 5), entry(`${P}y.dds`, 6)];
    expect(listingHash(a, P)).toBe(listingHash([...a].reverse(), P));
    expect(listingHash(a, P)).not.toBe(listingHash([entry(`${P}x.dds`, 7), a[1]], P));
  });

  it("turns Dolphin's custom textures on and off, keeping the rest of GFX.ini", async () => {
    await fs.promises.mkdir(path.join(tmp, "Config"), { recursive: true });
    await fs.promises.writeFile(path.join(tmp, "Config", "GFX.ini"), "[Settings]\nInternalResolution = 2\n");
    await setCustomTextures(tmp, true);
    expect(await hdTexturesState(tmp)).toEqual({ installed: false, enabled: true });
    await setCustomTextures(tmp, false);
    expect(await hdTexturesState(tmp)).toEqual({ installed: false, enabled: false });
    expect(await fs.promises.readFile(path.join(tmp, "Config", "GFX.ini"), "utf8")).toContain("InternalResolution = 2");
  });
});
