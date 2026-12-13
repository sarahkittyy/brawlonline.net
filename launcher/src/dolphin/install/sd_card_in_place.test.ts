import { FatImage } from "@brawl_assets/fat32";
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image, pattern } from "@brawl_assets/testing/fat_image";
import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { SdCardInUseError, sha256 } from "./sd_card";
import {
  cardOnlineFiles,
  forgetCardInPlace,
  inPlaceStateDir,
  prepareCardInPlace,
  readInPlaceState,
  recordCardInPlace,
  waitForCard,
} from "./sd_card_in_place";

const PLUGIN = "/Cobalt/pf/plugins/PPOnline.rel";
const MENU = "/Cobalt/pf/menu3/data.cmnu";
const STAND_IN = "/Cobalt/pf/stage/melee/STGX_05.pac";

let dir: string;
let card: string;

async function writeOnCard(image: string, sdPath: string, data: Buffer) {
  const vol = await Fat32Volume.open(image, { writable: true });
  await vol.writeFile(sdPath, data);
  await vol.close();
}

async function readOnCard(image: string, sdPath: string): Promise<Buffer | null> {
  const fat = await FatImage.open(image);
  try {
    return (await fat.exists(sdPath)) ? await fat.readFile(sdPath) : null;
  } finally {
    await fat.close();
  }
}

const menu = pattern(3000, 1);
const plugin = pattern(5000, 2);

beforeEach(async () => {
  dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "card-in-place-"));
  card = path.join(dir, "games", "cobalt-x", "sd.raw");
  await fs.promises.mkdir(path.dirname(card), { recursive: true });
  await makeEmptyFat32Image(card, { clusters: 70000 });
  await writeOnCard(card, MENU, menu);
});

afterEach(async () => {
  await fs.promises.rm(dir, { recursive: true, force: true });
});

describe("prepareCardInPlace", () => {
  it("writes ours into the one card, keeps the card's own beside it, and puts it back as it came", async () => {
    const fixedMenu = pattern(2900, 3);
    const standIn = pattern(4000, 4);
    const files = [
      { sdPath: PLUGIN, data: plugin },
      { sdPath: MENU, data: fixedMenu },
      { sdPath: STAND_IN, data: standIn },
    ];
    const size = (await fs.promises.stat(card)).size;
    expect((await prepareCardInPlace({ image: card, files })).action).toBe("written");
    expect(await readOnCard(card, PLUGIN)).toEqual(plugin);
    expect(await readOnCard(card, MENU)).toEqual(fixedMenu);
    expect(await readOnCard(card, STAND_IN)).toEqual(standIn);
    // No copy of the card: the folder has the card and what is kept beside it.
    expect((await fs.promises.readdir(path.dirname(card))).sort()).toEqual(["sd.raw", "sd.raw.online"]);
    expect((await fs.promises.stat(card)).size).toBe(size);

    // Again: nothing to write.
    expect((await prepareCardInPlace({ image: card, files })).action).toBe("unchanged");

    // Play offline: the card as it came.
    expect((await prepareCardInPlace({ image: card, files: [] })).action).toBe("restored");
    expect(await readOnCard(card, PLUGIN)).toBeNull();
    expect(await readOnCard(card, MENU)).toEqual(menu);
    expect(await readOnCard(card, STAND_IN)).toBeNull();
    expect((await readInPlaceState(card))?.originals).toEqual([]);

    // And online again.
    expect((await prepareCardInPlace({ image: card, files })).action).toBe("written");
    expect(await readOnCard(card, MENU)).toEqual(fixedMenu);
  });

  it("a new plugin replaces ours, and a file no longer listed gets the card's own back", async () => {
    const fixedMenu = pattern(2900, 3);
    await prepareCardInPlace({
      image: card,
      files: [
        { sdPath: PLUGIN, data: plugin },
        { sdPath: MENU, data: fixedMenu },
      ],
    });
    const plugin2 = pattern(6000, 9);
    await prepareCardInPlace({ image: card, files: [{ sdPath: PLUGIN, data: plugin2 }] });
    expect(await readOnCard(card, PLUGIN)).toEqual(plugin2);
    expect(await readOnCard(card, MENU)).toEqual(menu);
    // The card's own file of the plugin's path (none) is still the one kept: off, the card has no plugin.
    await prepareCardInPlace({ image: card, files: [] });
    expect(await readOnCard(card, PLUGIN)).toBeNull();
  });

  it("writes the plugin back when the card lost it, and refuses a change while another game has the card open", async () => {
    await prepareCardInPlace({ image: card, files: [{ sdPath: PLUGIN, data: plugin }] });
    const vol = await Fat32Volume.open(card, { writable: true });
    await vol.delete(PLUGIN);
    await vol.close();
    await expect(
      prepareCardInPlace({ image: card, files: [{ sdPath: PLUGIN, data: plugin }], inUse: true }),
    ).rejects.toBeInstanceOf(SdCardInUseError);
    expect((await prepareCardInPlace({ image: card, files: [{ sdPath: PLUGIN, data: plugin }] })).action).toBe(
      "written",
    );
    expect(await readOnCard(card, PLUGIN)).toEqual(plugin);
    // In use and already right: used as it is.
    expect(
      (await prepareCardInPlace({ image: card, files: [{ sdPath: PLUGIN, data: plugin }], inUse: true })).action,
    ).toBe("unchanged");
  });

  it("never puts back a file the card no longer has as we wrote it (a new release in its place)", async () => {
    const fixedMenu = pattern(2900, 3);
    await prepareCardInPlace({ image: card, files: [{ sdPath: MENU, data: fixedMenu }] });
    // The next release's card, without forgetCardInPlace: its own menu.
    const nextMenu = pattern(3100, 7);
    await writeOnCard(card, MENU, nextMenu);
    await prepareCardInPlace({ image: card, files: [] });
    expect(await readOnCard(card, MENU)).toEqual(nextMenu);
  });

  it("starts over after forgetCardInPlace", async () => {
    await prepareCardInPlace({ image: card, files: [{ sdPath: PLUGIN, data: plugin }] });
    await forgetCardInPlace(card);
    expect(fs.existsSync(inPlaceStateDir(card))).toBe(false);
    expect(await readInPlaceState(card)).toBeNull();
  });
});

describe("recordCardInPlace", () => {
  it("takes a card that already has ours on it, with the card's own files from the card as it came", async () => {
    // The old launcher's copy: the card with the plugin and a fixed menu.
    const copy = path.join(dir, "pponline-sd-cobalt-1.35", "sd.raw");
    await fs.promises.mkdir(path.dirname(copy), { recursive: true });
    await fs.promises.copyFile(card, copy);
    const fixedMenu = pattern(2900, 3);
    await writeOnCard(copy, PLUGIN, plugin);
    await writeOnCard(copy, MENU, fixedMenu);
    await recordCardInPlace(card, card, [
      { sdPath: PLUGIN, sha256: sha256(plugin) },
      { sdPath: MENU, sha256: sha256(fixedMenu) },
    ]);
    await fs.promises.rename(copy, card);
    expect(
      (
        await prepareCardInPlace({
          image: card,
          files: [
            { sdPath: PLUGIN, data: plugin },
            { sdPath: MENU, data: fixedMenu },
          ],
        })
      ).action,
    ).toBe("unchanged");
    await prepareCardInPlace({ image: card, files: [] });
    expect(await readOnCard(card, PLUGIN)).toBeNull();
    expect(await readOnCard(card, MENU)).toEqual(menu);
  });
});

describe("cardOnlineFiles", () => {
  it("makes the files from the card as it came, once per key", async () => {
    let made = 0;
    const make = async () => {
      made++;
      // What a fix reads: the card's own menu, never ours.
      const own = (await readOnCard(card, MENU))!;
      return [{ sdPath: MENU, data: Buffer.concat([own, Buffer.from("fixed")]) }];
    };
    const files = await cardOnlineFiles(card, "a", make);
    await prepareCardInPlace({ image: card, files: [{ sdPath: PLUGIN, data: plugin }, ...files] });
    expect(await cardOnlineFiles(card, "a", make)).toEqual(files);
    expect(made).toBe(1);
    // Another launcher: made again, from the card's own menu (ours came off first).
    const again = await cardOnlineFiles(card, "b", make);
    expect(made).toBe(2);
    expect(again).toEqual(files);
  });
});

describe("a card another program holds without sharing it (bug report #670)", () => {
  let tmp: string;
  beforeEach(async () => {
    tmp = await fs.promises.mkdtemp(path.join(os.tmpdir(), "card-busy-"));
  });
  afterEach(async () => {
    vi.restoreAllMocks();
    await fs.promises.rm(tmp, { recursive: true, force: true });
  });

  const busy = () => Object.assign(new Error("EBUSY: resource busy or locked"), { code: "EBUSY" });

  it("is waited for until it can be opened", async () => {
    const image = path.join(tmp, "sd.raw");
    await fs.promises.writeFile(image, "card");
    const realOpen = fs.promises.open.bind(fs.promises);
    let refused = 0;
    vi.spyOn(fs.promises, "open").mockImplementation(async (...args: Parameters<typeof fs.promises.open>) => {
      if (refused < 3) {
        refused++;
        throw busy();
      }
      return realOpen(...args);
    });
    const said: string[] = [];
    await waitForCard(image, { retryMs: 1, log: (m) => said.push(m) });
    expect(refused).toBe(3);
    expect(said).toHaveLength(2);
  });

  it("throws the error once the wait is over, and at once for another error", async () => {
    const image = path.join(tmp, "sd.raw");
    await fs.promises.writeFile(image, "card");
    const spy = vi.spyOn(fs.promises, "open").mockRejectedValue(busy());
    await expect(waitForCard(image, { waitMs: 20, retryMs: 5 })).rejects.toMatchObject({ code: "EBUSY" });
    expect(spy.mock.calls.length).toBeGreaterThan(1);
    spy.mockRestore();
    await expect(waitForCard(path.join(tmp, "none.raw"), { waitMs: 10_000 })).rejects.toMatchObject({
      code: "ENOENT",
    });
  });
});
