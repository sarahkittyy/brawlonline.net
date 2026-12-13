import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image, pattern } from "@brawl_assets/testing/fat_image";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { writeCardOverlay } from "./card_overlay";

let tmp: string;

beforeAll(async () => {
  tmp = await fs.promises.mkdtemp(path.join(os.tmpdir(), "card-overlay-"));
});

afterAll(async () => {
  await fs.promises.rm(tmp, { recursive: true, force: true });
});

/** The card as Dolphin's SDCardOverlayStorage reads it: the overlay's ranges over the card's bytes. */
function applyOverlay(card: Buffer, overlay: Buffer): Buffer {
  expect(overlay.toString("latin1", 0, 8)).toBe("BOSDOVL1");
  const out = Buffer.from(card);
  const count = overlay.readUInt32LE(8);
  let at = 16;
  let end = 0;
  for (let i = 0; i < count; i++) {
    const offset = Number(overlay.readBigUInt64LE(at));
    const length = overlay.readUInt32LE(at + 8);
    expect(offset).toBeGreaterThanOrEqual(end);
    expect(offset + length).toBeLessThanOrEqual(card.length);
    overlay.copy(out, offset, at + 16, at + 16 + length);
    end = offset + length;
    at += 16 + length;
  }
  expect(at).toBe(overlay.length);
  return out;
}

describe("card overlay", () => {
  it("replaces a costume file without writing the card", async () => {
    const card = path.join(tmp, "sd.raw");
    await makeEmptyFat32Image(card, { partitioned: false, sectorsPerCluster: 1 });
    const stock = pattern(70_000, 1);
    const vol = await Fat32Volume.open(card, { writable: true });
    await vol.writeFile("/Project+/pf/fighter/mario/FitMario00.pac", stock);
    await vol.writeFile("/Project+/pf/fighter/mario/FitMario03.pac", pattern(5000, 2));
    await vol.close();
    const before = await fs.promises.readFile(card);

    const skin = pattern(123_457, 9);
    const out = path.join(tmp, "skin.overlay");
    await writeCardOverlay(card, [{ path: "/Project+/pf/fighter/mario/FitMario00.pac", data: skin }], out);

    expect((await fs.promises.readFile(card)).equals(before)).toBe(true);
    const patched = path.join(tmp, "patched.raw");
    await fs.promises.writeFile(patched, applyOverlay(before, await fs.promises.readFile(out)));
    const seen = await Fat32Volume.open(patched);
    try {
      expect((await seen.readFile("/Project+/pf/fighter/mario/FitMario00.pac")).equals(skin)).toBe(true);
      expect((await seen.readFile("/Project+/pf/fighter/mario/FitMario03.pac")).equals(pattern(5000, 2))).toBe(true);
      expect(await seen.check()).toEqual([]);
    } finally {
      await seen.close();
    }
  });
});
