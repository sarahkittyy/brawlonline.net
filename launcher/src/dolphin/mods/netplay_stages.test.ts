import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image } from "@brawl_assets/testing/fat_image";
import { gameCasualStages, gameStagePages } from "@common/game_stages";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { netplayStageSwitchFix, randomSwitch, switchFilePages } from "./netplay_stages";

// P+'s SwitchFF.rss's switch: page 1 positions 1, 7..20 (its 15 legal stages), its hazard switch after it.
const PPLUS_SWITCH = "0000001fff82000000000000000000000000000000000000000000000000000000019200";

/** A P+ v3.2 design switch file (0x320 bytes) with P+'s bits and these pages in its own tables. */
function v32File(pages: number[][]): Buffer {
  const rss = Buffer.alloc(0x320);
  Buffer.from(PPLUS_SWITCH, "hex").copy(rss);
  let slot = 0;
  pages.forEach((page, p) => {
    rss[0x3c + 0x28 * p] = page.length;
    page.forEach((id, k) => {
      rss[0x3c + 0x28 * p + 1 + k] = slot;
      rss[0x104 + 2 * slot] = id;
      rss[0x104 + 2 * slot + 1] = slot;
      slot++;
    });
  });
  return rss;
}

/** The stage ids a switch has on. */
function onStages(rss: Buffer, pages: number[][]): number[] {
  const out: number[] = [];
  pages.forEach((page, p) => {
    const ext = rss[6 * p + 1];
    const main = rss.readUInt32BE(6 * p + 2);
    page.forEach((id, pos) => {
      if (pos < 31 ? main & (1 << pos) : ext & (1 << (pos - 31))) {
        out.push(id);
      }
    });
  });
  return out.sort((a, b) => a - b);
}

const sorted = (list: number[]) => [...list].sort((a, b) => a - b);

describe("randomSwitch", () => {
  it("turns on exactly the listed stages at their places, past position 30 too", () => {
    const pages = [Array.from({ length: 37 }, (_, i) => i + 1), [100, 101]];
    const rss = Buffer.alloc(0x40);
    rss[0] = 3; // the page's toggle byte stays
    rss[0x1e + 5] = 0x55; // and the hazard switch
    rss.writeUInt32BE(0xffffffff, 8); // page 2's old bits go
    const out = randomSwitch(rss, pages, [1, 31, 32, 37, 101, 200])!;
    expect(out[0]).toBe(3);
    expect(out[0x1e + 5]).toBe(0x55);
    expect(out.subarray(0, 12).toString("hex")).toBe("0321" + "40000001" + "0000" + "00000002");
    expect(onStages(out, pages)).toEqual([1, 31, 32, 37, 101]);
  });

  it("is null when the switch already has the list", () => {
    const pages = [[1, 2, 3]];
    const once = randomSwitch(Buffer.alloc(0x40), pages, [2])!;
    expect(randomSwitch(once, pages, [2])).toBeNull();
  });
});

describe("switchFilePages", () => {
  it("reads a P+ v3.2 design file's own pages", () => {
    const pages = gameStagePages("cobalt-1.35")!;
    expect(switchFilePages(v32File(pages))).toEqual(pages);
  });

  it("has none in the older design's 0x40-byte file", () => {
    expect(switchFilePages(Buffer.alloc(0x40))).toBeNull();
  });
});

describe("gameStagePages", () => {
  it("knows every listed mod's pages and lists", () => {
    for (const game of ["cobalt-1.34", "cobalt-1.35", "rex-0.5", "rex-raturdays-1.2.0", "vbrawl-v4"]) {
      const pages = gameStagePages(game)!;
      const ids = pages.flat();
      expect(new Set(ids).size).toBe(ids.length);
      const list = gameCasualStages(game)!;
      expect(list.length).toBeGreaterThan(5);
      expect(list.filter((id) => !ids.includes(id))).toEqual([]);
    }
    expect(gameStagePages("pplus")).toBeNull();
    expect(gameCasualStages("pplus")).toBeNull();
  });
});

describe("netplayStageSwitchFix", () => {
  let root: string;
  let n = 0;

  beforeAll(async () => {
    root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "netplay-stages-"));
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

  const SWITCH = "/Cobalt/pf/stage/switch/SwitchFF.rss";

  it("turns Cobalt's switch (P+'s file) into Cobalt's casual list", async () => {
    const pages = gameStagePages("cobalt-1.35")!;
    const own = v32File(pages);
    const logs: string[] = [];
    const fix = await netplayStageSwitchFix(await card({ [SWITCH]: own }), "Cobalt", "cobalt-1.35", (m) =>
      logs.push(m),
    );
    expect(fix.map((f) => f.sdPath)).toEqual([SWITCH]);
    expect(onStages(fix[0].data, pages)).toEqual(sorted(gameCasualStages("cobalt-1.35")!));
    // Only the switch's bytes change: the hazard switch and the tables stay the card's.
    expect(fix[0].data.subarray(0x1e).equals(own.subarray(0x1e))).toBe(true);
    expect(logs.join("\n")).toContain("casual list");
  });

  it("writes REX's older 0x40-byte file by the launcher's pages", async () => {
    const rss = Buffer.from("00ff7ff7feff" + "00".repeat(0x3a), "hex");
    const fix = await netplayStageSwitchFix(
      await card({ "/rex_/pf/stage/switch/SwitchFF.rss": rss }),
      "rex_",
      "rex-0.5",
    );
    expect(fix).toHaveLength(1);
    expect(fix[0].data).toHaveLength(0x40);
    expect(onStages(fix[0].data, gameStagePages("rex-0.5")!)).toEqual(sorted(gameCasualStages("rex-0.5")!));
  });

  it("keeps the switch of a card whose stage select is not the launcher's", async () => {
    const pages = gameStagePages("cobalt-1.35")!;
    const moved = [pages[0].slice().reverse(), pages[1], pages[2]];
    const logs: string[] = [];
    const fix = await netplayStageSwitchFix(await card({ [SWITCH]: v32File(moved) }), "Cobalt", "cobalt-1.35", (m) =>
      logs.push(m),
    );
    expect(fix).toEqual([]);
    expect(logs.join("\n")).toContain("is kept");
  });

  it("leaves Project+, an unknown game and a card without the file alone", async () => {
    const image = await card({ [SWITCH]: v32File(gameStagePages("cobalt-1.35")!) });
    expect(await netplayStageSwitchFix(image, "Cobalt", "pplus")).toEqual([]);
    expect(await netplayStageSwitchFix(image, "Cobalt", "pex-1.8")).toEqual([]);
    expect(await netplayStageSwitchFix(await card({}), "Cobalt", "cobalt-1.35")).toEqual([]);
  });
});
