// DolphinManager.removeProjectPlus on real folders (Electron and the settings file are stand-ins): Settings > Mod
// Versions' Remove on Project+'s own release.

import type { EmissaryRecomp } from "@dolphin/emissary/emissary";
import { defaultAppSettings } from "@settings/default_settings";
import type { SettingsManager } from "@settings/settings_manager";
import type { SettingsSchema } from "@settings/types";
import fs from "fs";
import type os from "os";
import path from "path";
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest";

import { DolphinManager } from "./manager";

// Electron's folders are in the case's folder. (Hoisted above the imports: default_settings.ts reads Documents as it
// loads.)
const scratch = vi.hoisted(() => {
  /* eslint-disable @typescript-eslint/no-var-requires */
  const { mkdtempSync } = require("fs") as typeof fs;
  const { tmpdir } = require("os") as typeof os;
  const { join } = require("path") as typeof path;
  /* eslint-enable @typescript-eslint/no-var-requires */
  const root = mkdtempSync(join(tmpdir(), "remove-project-plus-"));
  return { root, dir: root, join };
});

vi.mock("electron", () => ({
  app: { isPackaged: false, getPath: (name: string) => scratch.join(scratch.dir, name) },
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

async function write(p: string, content = "x") {
  await fs.promises.mkdir(path.dirname(p), { recursive: true });
  await fs.promises.writeFile(p, content);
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

describe("removeProjectPlus", () => {
  it("deletes the card and the copy Play boots, keeps what the other games need, and keeps the look first", async () => {
    const card = path.join(netplay, "User", "Wii", "sd.raw");
    const copy = path.join(netplay, "pponline-sd", "sd.raw");
    const netplayLauncher = path.join(netplay, "User", "Launcher", "Project+ Netplay Launcher.dol");
    const save = path.join(netplay, "pplus", "NetplaySave", "title", "data.bin");
    const modCard = path.join(netplay, "games", "cobalt-x", "sd.raw");
    await write(card, "the player's card");
    await write(copy, "the card with the plugin");
    await write(path.join(netplay, "pponline-sd", "manifest.json"), "{}");
    await write(netplayLauncher, "dol");
    await write(save, "save");
    await write(modCard, "a mod's card");
    // EmissaryRecomp's links: its play one to P+'s copy, its playback one to a mod's card (that one stays).
    const recomp = path.join(netplay, "emissary-recomp");
    await fs.promises.mkdir(path.join(recomp, "UserData"), { recursive: true });
    await fs.promises.mkdir(path.join(recomp, "playback", "UserData"), { recursive: true });
    await fs.promises.link(copy, path.join(recomp, "UserData", "sd.raw"));
    await fs.promises.link(modCard, path.join(recomp, "playback", "UserData", "sd.raw"));
    manager.setEmissary(
      () =>
        ({
          userData: path.join(recomp, "UserData"),
          playbackUserData: path.join(recomp, "playback", "UserData"),
        } as unknown as EmissaryRecomp),
    );
    const steps: string[] = [];
    manager.projectPlusLook = {
      keep: async (c) => void steps.push(`keep ${fs.existsSync(c) ? "card here" : "card gone"}`),
      refresh: async () => void steps.push(`refresh ${fs.existsSync(card) ? "card here" : "card gone"}`),
    };

    expect(await manager.projectPlusRemoved()).toBe(false);
    const before = await manager.pplusVersionStates();
    expect(before.currentCardBytes).toBe("the player's card".length + "the card with the plugin".length);

    await manager.removeProjectPlus();

    expect(steps).toEqual(["keep card here", "refresh card gone"]);
    expect(fs.existsSync(card)).toBe(false);
    expect(fs.existsSync(path.join(netplay, "pponline-sd"))).toBe(false);
    expect(fs.existsSync(path.join(recomp, "UserData", "sd.raw"))).toBe(false);
    expect(fs.existsSync(path.join(recomp, "playback", "UserData", "sd.raw"))).toBe(true);
    // What a mod needs of Project+'s release, and the mods themselves, stay.
    expect(fs.existsSync(netplayLauncher)).toBe(true);
    expect(fs.existsSync(save)).toBe(true);
    expect(fs.existsSync(modCard)).toBe(true);
    // Start-up no longer gets it; Mod Versions shows it as not here.
    expect(await manager.projectPlusRemoved()).toBe(true);
    expect((await manager.pplusVersionStates()).currentCardBytes).toBe(0);
  });

  it("removes the card when keeping the look fails", async () => {
    const card = path.join(netplay, "User", "Wii", "sd.raw");
    await write(card, "the player's card");
    manager.projectPlusLook = {
      keep: async () => {
        throw new Error("no disc");
      },
      refresh: async () => undefined,
    };
    await manager.removeProjectPlus();
    expect(fs.existsSync(card)).toBe(false);
    expect(await manager.projectPlusRemoved()).toBe(true);
  });
});
