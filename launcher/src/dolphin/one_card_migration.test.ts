// The start's move to one SD card per game (DolphinManager.startCardMigration, mods/one_card.ts) on real folders and
// real FAT cards: the copies an older launcher made (installPluginOnSdCard) take their game's card's place, or go.

import { FatImage } from "@brawl_assets/fat32";
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image, pattern } from "@brawl_assets/testing/fat_image";
import type { EmissaryRecomp } from "@dolphin/emissary/emissary";
import { defaultAppSettings } from "@settings/default_settings";
import type { SettingsManager } from "@settings/settings_manager";
import type { SettingsSchema } from "@settings/types";
import fs from "fs";
import type os from "os";
import path from "path";
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest";

import { installPluginOnSdCard, sha256 } from "./install/sd_card";
import { prepareCardInPlace, readInPlaceState } from "./install/sd_card_in_place";
import { DolphinManager } from "./manager";

const scratch = vi.hoisted(() => {
  /* eslint-disable @typescript-eslint/no-var-requires */
  const { mkdtempSync } = require("fs") as typeof fs;
  const { tmpdir } = require("os") as typeof os;
  const { join } = require("path") as typeof path;
  /* eslint-enable @typescript-eslint/no-var-requires */
  const root = mkdtempSync(join(tmpdir(), "one-card-"));
  return { root, dir: root, join };
});

vi.mock("electron", () => ({
  app: { isPackaged: false, getVersion: () => "0.0.0", getPath: (name: string) => scratch.join(scratch.dir, name) },
  BrowserWindow: { getFocusedWindow: () => null, getAllWindows: () => [] },
  dialog: { showMessageBox: async () => ({ response: 0 }) },
}));

class FakeSettings {
  settings: SettingsSchema = structuredClone(defaultAppSettings.settings);
  get() {
    return { ...defaultAppSettings, settings: this.settings };
  }
  getDolphinPath() {
    return null;
  }
}

const PLUGIN = "/Cobalt/pf/plugins/PPOnline.rel";
const MENU = "/Cobalt/pf/menu3/data.cmnu";
const plugin = { data: pattern(5000, 2), sha256: sha256(pattern(5000, 2)), source: "PPOnline.rel" };
const menu = pattern(3000, 1);
const fixedMenu = pattern(2900, 3);

async function readOnCard(image: string, sdPath: string): Promise<Buffer | null> {
  const fat = await FatImage.open(image);
  try {
    return (await fat.exists(sdPath)) ? await fat.readFile(sdPath) : null;
  } finally {
    await fat.close();
  }
}

async function makeCard(file: string, files: { sdPath: string; data: Buffer }[]): Promise<void> {
  await fs.promises.mkdir(path.dirname(file), { recursive: true });
  await makeEmptyFat32Image(file, { clusters: 70000 });
  const vol = await Fat32Volume.open(file, { writable: true });
  for (const f of files) {
    await vol.writeFile(f.sdPath, f.data);
  }
  await vol.close();
}

/** An older launcher's copy of `card` (`<netplay>/pponline-sd-<id>`), as it made them. */
async function oldCopy(netplay: string, id: string, card: string, files: { sdPath: string; data: Buffer }[]) {
  const outputDir = path.join(netplay, `pponline-sd-${id}`);
  await installPluginOnSdCard({ sourceImage: card, outputDir, plugin, sdPath: PLUGIN, files });
  return path.join(outputDir, "sd.raw");
}

let n = 0;
let netplay: string;
let manager: DolphinManager;

beforeEach(async () => {
  n += 1;
  scratch.dir = path.join(scratch.root, `case-${n}`);
  netplay = path.join(scratch.dir, "userData", "netplay");
  manager = new DolphinManager(new FakeSettings() as unknown as SettingsManager);
});

afterAll(async () => {
  await fs.promises.rm(scratch.root, { recursive: true, force: true });
});

describe("one SD card per game", () => {
  it("puts the copy of a downloaded game's card in its place, and deletes an older release's copy", async () => {
    const card = path.join(netplay, "games", "cobalt-x", "sd.raw");
    await makeCard(card, [{ sdPath: MENU, data: menu }]);
    // Cobalt 1.34's copy, made from the card before 1.35 was written over it.
    const old = await oldCopy(netplay, "cobalt-1.34", card, []);
    await fs.promises.utimes(card, new Date(), new Date(Date.now() + 5000));
    const copy = await oldCopy(netplay, "cobalt-1.35", card, [{ sdPath: MENU, data: fixedMenu }]);
    // The game's card written while online, on the copy (a save): kept, since the copy becomes the card.
    const vol = await Fat32Volume.open(copy, { writable: true });
    await vol.writeFile("/Cobalt/save.bin", Buffer.from("written online"));
    await vol.close();
    // EmissaryRecomp's link to the copy it last played on, and to the old one.
    const recomp = path.join(netplay, "emissary-recomp");
    for (const d of ["UserData", path.join("playback", "UserData"), path.join("snapshot-maker", "UserData")]) {
      await fs.promises.mkdir(path.join(recomp, d), { recursive: true });
    }
    await fs.promises.link(copy, path.join(recomp, "UserData", "sd.raw"));
    await fs.promises.link(old, path.join(recomp, "playback", "UserData", "sd.raw"));
    manager.setEmissary(
      () =>
        ({
          userData: path.join(recomp, "UserData"),
          playbackUserData: path.join(recomp, "playback", "UserData"),
          makerUserData: path.join(recomp, "snapshot-maker", "UserData"),
        } as unknown as EmissaryRecomp),
    );

    await manager.startCardMigration();

    expect((await fs.promises.readdir(netplay)).filter((d) => d.startsWith("pponline-sd"))).toEqual([]);
    expect(await readOnCard(card, PLUGIN)).toEqual(plugin.data);
    expect(await readOnCard(card, MENU)).toEqual(fixedMenu);
    expect((await readOnCard(card, "/Cobalt/save.bin"))?.toString()).toBe("written online");
    // The recomp's link is the card now; its link to the old copy is gone with it.
    expect((await fs.promises.stat(path.join(recomp, "UserData", "sd.raw"))).ino).toBe(
      (await fs.promises.stat(card)).ino,
    );
    expect(fs.existsSync(path.join(recomp, "playback", "UserData", "sd.raw"))).toBe(false);
    // The card's own files are kept: Play offline gets the card as it came.
    expect((await readInPlaceState(card))?.written.map((w) => w.sdPath)).toEqual([PLUGIN, MENU]);
    await prepareCardInPlace({ image: card, files: [] });
    expect(await readOnCard(card, PLUGIN)).toBeNull();
    expect(await readOnCard(card, MENU)).toEqual(menu);
  });

  it("a game that was the player's own copy gets the copy as the launcher's card; their files stay", async () => {
    const theirs = path.join(scratch.dir, "REX Dolphin", "sd.raw");
    const theirLauncher = path.join(scratch.dir, "REX Dolphin", "REX Launcher.elf");
    await makeCard(theirs, [{ sdPath: MENU, data: menu }]);
    await fs.promises.writeFile(theirLauncher, "launcher");
    const gameDir = path.join(netplay, "games", "rex");
    await fs.promises.mkdir(gameDir, { recursive: true });
    const record = {
      id: "rex",
      name: "REX",
      release: "0.5",
      launcherName: "REX Launcher.elf",
      complete: true,
      own: { launcherPath: theirLauncher, sdPath: theirs },
    };
    await fs.promises.writeFile(path.join(gameDir, "installed.json"), JSON.stringify(record));
    const theirBytes = await fs.promises.readFile(theirs);
    await oldCopy(netplay, "rex-0.5", theirs, []);

    await manager.startCardMigration();

    const card = path.join(gameDir, "sd.raw");
    expect(await readOnCard(card, PLUGIN)).toEqual(plugin.data);
    expect(await fs.promises.readFile(path.join(gameDir, "launcher", "REX Launcher.elf"), "utf8")).toBe("launcher");
    const after = JSON.parse(await fs.promises.readFile(path.join(gameDir, "installed.json"), "utf8"));
    expect(after.own).toBeUndefined();
    expect(after.complete).toBe(true);
    expect((await fs.promises.readFile(theirs)).equals(theirBytes)).toBe(true);
    expect(fs.existsSync(path.join(netplay, "pponline-sd-rex-0.5"))).toBe(false);
  });

  it("deletes the copy of a card the player added, and a game that was their own copy with none is not whole", async () => {
    const theirs = path.join(scratch.dir, "Their Cobalt", "sd.raw");
    await makeCard(theirs, [{ sdPath: MENU, data: menu }]);
    await oldCopy(netplay, "cobalt-1.35", theirs, []);
    const gameDir = path.join(netplay, "games", "rex");
    await fs.promises.mkdir(gameDir, { recursive: true });
    const theirRex = path.join(scratch.dir, "REX Dolphin", "sd.raw");
    await fs.promises.writeFile(
      path.join(gameDir, "installed.json"),
      JSON.stringify({ id: "rex", release: "0.5", launcherName: null, complete: true, own: { sdPath: theirRex } }),
    );

    await manager.startCardMigration();

    expect(fs.existsSync(path.join(netplay, "pponline-sd-cobalt-1.35"))).toBe(false);
    expect(fs.existsSync(theirs)).toBe(true);
    const after = JSON.parse(await fs.promises.readFile(path.join(gameDir, "installed.json"), "utf8"));
    expect(after.complete).toBe(false);
  });

  it("a games folder every profile shares (staging) keeps its cards as they are, and each profile its copy", async () => {
    const shared = path.join(scratch.dir, "staging-shared", "games");
    const sharedCard = path.join(shared, "cobalt-x", "sd.raw");
    await makeCard(sharedCard, [{ sdPath: MENU, data: menu }]);
    await fs.promises.mkdir(netplay, { recursive: true });
    await fs.promises.symlink(shared, path.join(netplay, "games"), "junction");
    const card = path.join(netplay, "games", "cobalt-x", "sd.raw");
    const before = await fs.promises.readFile(sharedCard);
    await oldCopy(netplay, "cobalt-1.35", card, [{ sdPath: MENU, data: fixedMenu }]);

    await manager.startCardMigration();

    expect((await fs.promises.readFile(sharedCard)).equals(before)).toBe(true);
    expect(await readOnCard(path.join(netplay, "pponline-sd-cobalt-1.35", "sd.raw"), PLUGIN)).toEqual(plugin.data);
  });

  it("P+'s copy takes the place of P+'s card", async () => {
    const card = path.join(netplay, "User", "Wii", "sd.raw");
    await makeCard(card, [{ sdPath: "/Project+/a.txt", data: menu }]);
    await installPluginOnSdCard({ sourceImage: card, outputDir: path.join(netplay, "pponline-sd"), plugin });

    await manager.startCardMigration();

    expect(fs.existsSync(path.join(netplay, "pponline-sd"))).toBe(false);
    expect(await readOnCard(card, "/Project+/pf/plugins/PPOnline.rel")).toEqual(plugin.data);
    expect((await readInPlaceState(card))?.written).toEqual([
      { sdPath: "/Project+/pf/plugins/PPOnline.rel", sha256: plugin.sha256 },
    ]);
  });
});
