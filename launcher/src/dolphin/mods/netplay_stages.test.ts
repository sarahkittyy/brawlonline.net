import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image } from "@brawl_assets/testing/fat_image";
import { gameCasualStages, gameStagePages } from "@common/game_stages";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { netplayStageSwitchFix, randomSwitch, switchFilePages, withoutStages } from "./netplay_stages";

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

describe("withoutStages", () => {
  it("takes a stage off its page, the stages after it one place on with their switch bits", () => {
    const pages = [
      [1, 2, 3, 4],
      [5, 6],
    ];
    const rss = randomSwitch(v32File(pages), pages, [2, 4, 6])!;
    const out = withoutStages(rss, [3])!;
    const left = [
      [1, 2, 4],
      [5, 6],
    ];
    expect(switchFilePages(out)).toEqual(left);
    expect(onStages(out, left)).toEqual([2, 4, 6]);
    // The page's other slot bytes are cleared; the slot table and the hazard switch stay.
    expect(out[0x3c + 4]).toBe(0);
    expect(out.subarray(0x104).equals(rss.subarray(0x104))).toBe(true);
    expect(out.subarray(0x1e, 0x3c).equals(rss.subarray(0x1e, 0x3c))).toBe(true);
  });

  it("is null for a file without the stage or without pages", () => {
    expect(withoutStages(v32File([[1, 2]]), [3])).toBeNull();
    expect(withoutStages(Buffer.alloc(0x40), [3])).toBeNull();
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

  const PRESET = "/Cobalt/pf/stage/switch/Switch00.rss";
  // Cobalt 1.34's (and P+'s) netplay stage select: three pages of 21, 21 and 19.
  const PPLUS_PAGES = gameStagePages("cobalt-1.34")!;

  it("gives Cobalt 1.35's netplay boot its own stage select (Switch00.rss) with its casual list on", async () => {
    const pages = gameStagePages("cobalt-1.35")!;
    const preset = v32File(pages);
    preset[0x1e + 3] = 0x40; // the preset's own hazard switch comes along
    const logs: string[] = [];
    const fix = await netplayStageSwitchFix(
      await card({ [SWITCH]: v32File(PPLUS_PAGES), [PRESET]: preset }),
      "Cobalt",
      "cobalt-1.35",
      (m) => logs.push(m),
    );
    expect(fix.map((f) => f.sdPath)).toEqual([SWITCH]);
    expect(switchFilePages(fix[0].data)).toEqual(pages);
    expect(onStages(fix[0].data, pages)).toEqual(sorted(gameCasualStages("cobalt-1.35")!));
    // Past the switch, the preset's bytes: hazard switch, page and slot tables.
    expect(fix[0].data.subarray(0x1e).equals(preset.subarray(0x1e))).toBe(true);
    expect(logs.join("\n")).toContain("Switch00.rss's stage select");
    // Done: a card that has it already needs nothing.
    expect(
      await netplayStageSwitchFix(await card({ [SWITCH]: fix[0].data, [PRESET]: preset }), "Cobalt", "cobalt-1.35"),
    ).toEqual([]);
  });

  it("places the casual list by the preset's own pages when a release orders them otherwise", async () => {
    // Cobalt 1.35's Switch00 has Training Room (0x37) on page 1 where 1.35.1's has 0x40, and 0x40 last on page 2.
    const pages = gameStagePages("cobalt-1.35")!.map((page) => [...page]);
    const [a, b] = [pages[0].indexOf(0x40), pages[1].indexOf(0x37)];
    [pages[0][a], pages[1][b]] = [0x37, 0x40];
    const preset = v32File(pages);
    const fix = await netplayStageSwitchFix(
      await card({ [SWITCH]: v32File(PPLUS_PAGES), [PRESET]: preset }),
      "Cobalt",
      "cobalt-1.35",
    );
    expect(switchFilePages(fix[0].data)).toEqual(pages);
    expect(onStages(fix[0].data, pages)).toEqual(sorted(gameCasualStages("cobalt-1.35")!));
  });

  it("keeps Cobalt 1.35's switch when its card has no Switch00.rss, or another one", async () => {
    const logs: string[] = [];
    const log = (m: string) => logs.push(m);
    const ff = v32File(PPLUS_PAGES);
    expect(await netplayStageSwitchFix(await card({ [SWITCH]: ff }), "Cobalt", "cobalt-1.35", log)).toEqual([]);
    expect(
      await netplayStageSwitchFix(
        await card({ [SWITCH]: ff, [PRESET]: v32File(PPLUS_PAGES) }),
        "Cobalt",
        "cobalt-1.35",
        log,
      ),
    ).toEqual([]);
    expect(logs.join("\n")).toContain("has no");
    expect(logs.join("\n")).toContain("is kept");
  });

  it("turns Cobalt 1.34's switch (P+'s file) into its casual list", async () => {
    const pages = gameStagePages("cobalt-1.34")!;
    const own = v32File(pages);
    const logs: string[] = [];
    const fix = await netplayStageSwitchFix(await card({ [SWITCH]: own }), "Cobalt", "cobalt-1.34", (m) =>
      logs.push(m),
    );
    expect(fix.map((f) => f.sdPath)).toEqual([SWITCH]);
    expect(onStages(fix[0].data, pages)).toEqual(sorted(gameCasualStages("cobalt-1.34")!));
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
    const pages = gameStagePages("cobalt-1.34")!;
    const moved = [pages[0].slice().reverse(), pages[1], pages[2]];
    const logs: string[] = [];
    const fix = await netplayStageSwitchFix(await card({ [SWITCH]: v32File(moved) }), "Cobalt", "cobalt-1.34", (m) =>
      logs.push(m),
    );
    expect(fix).toEqual([]);
    expect(logs.join("\n")).toContain("is kept");
  });

  it("takes Combo Mode's The Pit off the stage select of its netplay switch and of its other presets", async () => {
    const pages = gameStagePages("combo-1.2.1")!;
    // The card's pages: The Pit (0x45) after Metal Cavern (0x44) on page 1.
    const at = pages[0].indexOf(0x44) + 1;
    const cardPages = [[...pages[0].slice(0, at), 0x45, ...pages[0].slice(at)], pages[1], pages[2]];
    expect(cardPages[0]).toHaveLength(14);
    const dir = "/ComboMode+/rsbe/pf/stage/switch";
    const all = randomSwitch(v32File(cardPages), cardPages, cardPages.flat())!;
    const logs: string[] = [];
    const fix = await netplayStageSwitchFix(
      await card({ [`${dir}/SwitchFF.rss`]: v32File(cardPages), [`${dir}/Switch02.rss`]: all }),
      "ComboMode+/rsbe",
      "combo-1.2.1",
      (m) => logs.push(m),
    );
    expect(fix.map((f) => f.sdPath)).toEqual([`${dir}/SwitchFF.rss`, `${dir}/Switch02.rss`]);
    expect(switchFilePages(fix[0].data)).toEqual(pages);
    expect(onStages(fix[0].data, pages)).toEqual(sorted(gameCasualStages("combo-1.2.1")!));
    // A preset keeps its own switch: every stage but The Pit.
    expect(switchFilePages(fix[1].data)).toEqual(pages);
    expect(onStages(fix[1].data, pages)).toEqual(sorted(pages.flat()));
    expect(logs.join("\n")).toContain("without 69");
    // A card of another release (its first page in another order) keeps its switch.
    const moved = [cardPages[0].slice().reverse(), pages[1], pages[2]];
    const other = await netplayStageSwitchFix(
      await card({ [`${dir}/SwitchFF.rss`]: v32File(moved) }),
      "ComboMode+/rsbe",
      "combo-1.2.1",
    );
    expect(other).toEqual([]);
  });

  it("leaves Project+, an unknown game and a card without the file alone", async () => {
    const image = await card({ [SWITCH]: v32File(gameStagePages("cobalt-1.35")!) });
    expect(await netplayStageSwitchFix(image, "Cobalt", "pplus")).toEqual([]);
    expect(await netplayStageSwitchFix(image, "Cobalt", "pex-1.8")).toEqual([]);
    expect(await netplayStageSwitchFix(await card({}), "Cobalt", "cobalt-1.35")).toEqual([]);
  });
});
