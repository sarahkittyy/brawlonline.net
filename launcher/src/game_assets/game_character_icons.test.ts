import { buildBrres, buildTex0 } from "@brawl_assets/formats/brres";
import { GxFormat } from "@brawl_assets/formats/gx";
import { decodePng } from "@brawl_assets/png";
import { mkdir, mkdtemp, readFile, rm, utimes, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { GameCharacterIcons } from "./game_character_icons";

let tmpDir: string;

beforeEach(async () => {
  tmpDir = await mkdtemp(path.join(os.tmpdir(), "game-char-icons-"));
});

afterEach(async () => {
  await rm(tmpDir, { recursive: true, force: true });
});

async function makeFakeCard(rootDir: string, folder: string, fill: number) {
  const pf = path.join(rootDir, folder, "pf");
  await mkdir(path.join(pf, "BrawlEx", "CosmeticConfig"), { recursive: true });
  await mkdir(path.join(pf, "info", "portrite"), { recursive: true });
  const cos = Buffer.alloc(0x40);
  cos.write("COSC", 0, "latin1");
  cos.writeUInt32BE(0x40, 4);
  cos.writeUInt32BE(2, 8);
  cos[0x10] = 121;
  cos.write("Cloud", 0x20, "latin1");
  await writeFile(path.join(pf, "BrawlEx", "CosmeticConfig", "Cosmetic4F.dat"), cos);

  const tex0 = buildTex0(GxFormat.I8, 24, 24, new Uint8Array(24 * 24).fill(fill));
  await writeFile(path.join(pf, "info", "portrite", "InfFace6051.brres"), buildBrres([{ name: "InfFace.6051", tex0 }]));
}

describe("GameCharacterIcons", () => {
  it("extracts character icons, caches them in characters.json, and re-extracts when the card changes", async () => {
    const cacheDir = path.join(tmpDir, "cache");
    const cardDir = path.join(tmpDir, "rex-card");
    await makeFakeCard(cardDir, "rex_", 0x42);

    const findCard = vi.fn(async (game: string) => (game === "rex-0.5" ? { sdPath: cardDir, folder: "rex_" } : null));
    const store = new GameCharacterIcons(cacheDir, findCard);

    const first = await store.get("rex-0.5");
    expect(first).toEqual({ "79": { file: "games/rex-0.5/characters/79.png", name: "Cloud" } });
    const png1 = decodePng(await readFile(path.join(cacheDir, first!["79"].file)));
    expect(png1.rgba[0]).toBe(0x42);

    // Second call serves from characters.json cache without re-reading the card.
    const second = await store.get("rex-0.5");
    expect(second).toEqual(first);

    // Updating the card (and its mtime) invalidates the cache and re-extracts.
    await makeFakeCard(cardDir, "rex_", 0x99);
    const future = new Date(Date.now() + 10_000);
    await utimes(cardDir, future, future);
    const third = await store.get("rex-0.5");
    expect(third).toEqual(first);
    const png2 = decodePng(await readFile(path.join(cacheDir, third!["79"].file)));
    expect(png2.rgba[0]).toBe(0x99);
  });

  it("returns null for Project+, vBrawl, unknown games, and missing cards", async () => {
    const cacheDir = path.join(tmpDir, "cache");
    const findCard = vi.fn(async () => null);
    const store = new GameCharacterIcons(cacheDir, findCard);

    expect(await store.get("pplus")).toBeNull();
    expect(await store.get("vbrawl-v4")).toBeNull();
    expect(await store.get("../escape")).toBeNull();
    expect(findCard).not.toHaveBeenCalled();

    expect(await store.get("cobalt-1.35")).toBeNull();
    expect(await store.get("rex-raturdays-1.2.0")).toBeNull();
    expect(findCard).toHaveBeenCalledTimes(2);
  });

  it("deduplicates concurrent lookups for the same game", async () => {
    const cacheDir = path.join(tmpDir, "cache");
    const cardDir = path.join(tmpDir, "raturdays-card");
    await makeFakeCard(cardDir, "rex_", 0x55);

    const findCard = vi.fn(async () => ({ sdPath: cardDir, folder: "rex_" }));
    const store = new GameCharacterIcons(cacheDir, findCard);

    const [a, b] = await Promise.all([store.get("rex-raturdays-1.2.0"), store.get("rex-raturdays-1.2.0")]);
    expect(a).toEqual({ "79": { file: "games/rex-raturdays-1.2.0/characters/79.png", name: "Cloud" } });
    expect(b).toEqual(a);
    expect(findCard).toHaveBeenCalledTimes(1);
  });
});
