import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { findStaleCardCopies } from "./stale_card_copies";

let root: string;
let netplay: string;
let games: string;

beforeEach(async () => {
  root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "stale-copies-"));
  netplay = path.join(root, "netplay");
  games = path.join(netplay, "games");
  await fs.promises.mkdir(games, { recursive: true });
});

afterEach(async () => {
  await fs.promises.rm(root, { recursive: true, force: true });
});

async function card(file: string, bytes = 16): Promise<void> {
  await fs.promises.mkdir(path.dirname(file), { recursive: true });
  await fs.promises.writeFile(file, Buffer.alloc(bytes, 1));
}

/** A copy made from `source` as it is now (or as given). */
async function copy(id: string, source: string, change?: { size?: number; mtimeMs?: number }): Promise<string> {
  const dir = path.join(netplay, `pponline-sd-${id}`);
  await card(path.join(dir, "sd.raw"));
  const st = await fs.promises.stat(source).catch(() => ({ size: 16, mtimeMs: 1 }));
  const manifest = {
    version: 1,
    source: { path: path.resolve(source), size: change?.size ?? st.size, mtimeMs: change?.mtimeMs ?? st.mtimeMs },
    plugin: { sha256: "0".repeat(64), size: 1, sdPath: "/x", from: "x" },
    updatedAt: new Date().toISOString(),
  };
  await fs.promises.writeFile(path.join(dir, "manifest.json"), JSON.stringify(manifest));
  return dir;
}

describe("findStaleCardCopies", () => {
  it("keeps the copy of the card as it is, and finds the older release's whose card was written over", async () => {
    const cobalt = path.join(games, "cobalt-x", "sd.raw");
    await card(cobalt);
    const old = await copy("cobalt-1.34", cobalt, { mtimeMs: 12345 });
    await copy("cobalt-1.35", cobalt);
    const stale = await findStaleCardCopies(netplay, [games]);
    expect(stale.map((s) => s.dir)).toEqual([old]);
  });

  it("finds a deleted game's copy, and keeps one whose own card elsewhere is missing (an unplugged drive)", async () => {
    const deleted = await copy("rex-0.5", path.join(games, "rex", "sd.raw"));
    await copy("rex-raturdays-1.2.0", path.join(root, "usb", "raturdays.raw"));
    const stale = await findStaleCardCopies(netplay, [games]);
    expect(stale.map((s) => s.dir)).toEqual([deleted]);
  });

  it("finds a copy with no manifest (stopped half way), and never touches P+'s own copy", async () => {
    const half = path.join(netplay, "pponline-sd-vbrawl-v4");
    await card(path.join(half, "sd.raw.partial"));
    await card(path.join(netplay, "pponline-sd", "sd.raw"));
    const stale = await findStaleCardCopies(netplay, [games]);
    expect(stale.map((s) => s.dir)).toEqual([half]);
  });

  it("finds a copy whose card changed size", async () => {
    const rex = path.join(games, "rex", "sd.raw");
    await card(rex);
    const dir = await copy("rex-0.5", rex, { size: 8 });
    expect((await findStaleCardCopies(netplay, [games])).map((s) => s.dir)).toEqual([dir]);
  });

  it("is empty when there is no netplay folder", async () => {
    expect(await findStaleCardCopies(path.join(root, "none"), [games])).toEqual([]);
  });
});
