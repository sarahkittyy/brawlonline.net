// DolphinManager's copies of a mod's SD card (`pponline-sd-<id>`): one at a time per copy, and the game switch
// snapshots' own (made ahead, `shown` false) not on the Play button unless a Play waits for it.

import type * as SdCard from "@dolphin/install/sd_card";
import type { PlusFamilyCard } from "@dolphin/mods/plus_family";
import { defaultAppSettings } from "@settings/default_settings";
import type { SettingsManager } from "@settings/settings_manager";
import type { SettingsSchema } from "@settings/types";
import type fs from "fs";
import type os from "os";
import type path from "path";
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest";

import { DolphinManager } from "./manager";
import { DolphinEventType, DolphinLaunchType } from "./types";

const scratch = vi.hoisted(() => {
  /* eslint-disable @typescript-eslint/no-var-requires */
  const { mkdtempSync } = require("fs") as typeof fs;
  const { tmpdir } = require("os") as typeof os;
  const { join } = require("path") as typeof path;
  /* eslint-enable @typescript-eslint/no-var-requires */
  return { root: mkdtempSync(join(tmpdir(), "plus-family-sd-")), join };
});

/** Each installPluginOnSdCard call: its progress callback and how to end it. */
const sd = vi.hoisted(() => ({
  calls: [] as { onProgress: (current: number, total: number) => void; finish: () => void }[],
}));

vi.mock("electron", () => ({
  app: { isPackaged: false, getPath: (name: string) => scratch.join(scratch.root, name) },
  BrowserWindow: { getFocusedWindow: () => null, getAllWindows: () => [] },
  dialog: { showMessageBox: async () => ({ response: 0 }) },
}));

vi.mock("./install/sd_card", async (importOriginal) => ({
  ...(await importOriginal<typeof SdCard>()),
  loadPlugin: async () => ({ data: Buffer.alloc(0), sha256: "0".repeat(64) }),
  installPluginOnSdCard: (opts: { outputDir: string; onProgress: (current: number, total: number) => void }) =>
    new Promise((resolve) => {
      sd.calls.push({
        onProgress: opts.onProgress,
        finish: () => resolve({ image: scratch.join(opts.outputDir, "sd.raw"), action: "copied" }),
      });
    }),
}));

// Nothing to fix on the card, without reading it: opening the missing card.raw took longer than one tick() on the
// CI runners, so the copy had not started when the tests looked for it. Every fix the copy gets is mocked.
vi.mock("./mods/netplay_menu", async (importOriginal) => ({
  ...(await importOriginal<object>()),
  netplayMenuFix: async () => [],
}));
vi.mock("./mods/room_stage", async (importOriginal) => ({
  ...(await importOriginal<object>()),
  roomStageFix: async () => [],
}));
vi.mock("./mods/netplay_stages", async (importOriginal) => ({
  ...(await importOriginal<object>()),
  netplayStageSwitchFix: async () => [],
}));
vi.mock("./mods/stage_substages", async (importOriginal) => ({
  ...(await importOriginal<object>()),
  substageFix: async () => [],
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

const card = { build: { id: "cobalt-1.35", folder: "Cobalt", name: "Cobalt 1.35" } } as unknown as PlusFamilyCard;
type Prepare = (
  source: string,
  card: PlusFamilyCard,
  type: DolphinLaunchType,
  inUse: boolean,
  shown?: boolean,
) => Promise<string>;

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

let manager: DolphinManager;
let prepare: Prepare;
let shownEvents: DolphinEventType[];

beforeEach(() => {
  sd.calls = [];
  manager = new DolphinManager(new FakeSettings() as unknown as SettingsManager);
  prepare = (manager as unknown as { _preparePlusFamilySdCard: Prepare })._preparePlusFamilySdCard.bind(manager);
  shownEvents = [];
  manager.events.subscribe((e) => {
    if (e.type === DolphinEventType.DOWNLOAD_START || e.type === DolphinEventType.DOWNLOAD_PROGRESS) {
      shownEvents.push(e.type);
    }
  });
});

afterAll(() => {
  // eslint-disable-next-line @typescript-eslint/no-var-requires
  (require("fs") as typeof fs).rmSync(scratch.root, { recursive: true, force: true });
});

describe("a mod's SD card copy", () => {
  it("made for a snapshot ahead is not on the Play button", async () => {
    const done = prepare("card.raw", card, DolphinLaunchType.NETPLAY, false, false);
    await tick();
    sd.calls[0].onProgress(1, 10);
    sd.calls[0].finish();
    await done;
    expect(shownEvents).toEqual([]);
  });

  it("is made once at a time: a Play waits for the snapshot's copy with its progress shown, then checks it", async () => {
    const ahead = prepare("card.raw", card, DolphinLaunchType.NETPLAY, false, false);
    await tick();
    const play = prepare("card.raw", card, DolphinLaunchType.NETPLAY, false);
    await tick();
    expect(sd.calls).toHaveLength(1);
    sd.calls[0].onProgress(5, 10);
    expect(shownEvents).toContain(DolphinEventType.DOWNLOAD_START);
    sd.calls[0].finish();
    await ahead;
    await tick();
    expect(sd.calls).toHaveLength(2);
    sd.calls[1].finish();
    await play;
  });
});
