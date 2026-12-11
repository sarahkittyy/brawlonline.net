// DolphinManager's one card of a downloaded mod (install/sd_card_in_place.ts): made ready one job at a time per card,
// and the game switch snapshots' own (made ahead, `shown` false) not on the Play button.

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

/** Each prepareCardInPlace call: how to end it. */
const sd = vi.hoisted(() => ({
  calls: [] as { image: string; finish: () => void }[],
}));

vi.mock("electron", () => ({
  app: { isPackaged: false, getVersion: () => "0.0.0", getPath: (name: string) => scratch.join(scratch.root, name) },
  BrowserWindow: { getFocusedWindow: () => null, getAllWindows: () => [] },
  dialog: { showMessageBox: async () => ({ response: 0 }) },
}));

vi.mock("./install/sd_card", async (importOriginal) => ({
  ...(await importOriginal<typeof SdCard>()),
  loadPlugin: async () => ({ data: Buffer.alloc(0), sha256: "0".repeat(64) }),
}));

vi.mock("./install/sd_card_in_place", async (importOriginal) => ({
  ...(await importOriginal<object>()),
  cardOnlineFiles: async () => [],
  prepareCardInPlace: (opts: { image: string }) =>
    new Promise((resolve) => {
      sd.calls.push({ image: opts.image, finish: () => resolve({ image: opts.image, action: "written" }) });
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

/** Until the card job has called prepareCardInPlace `n` times (the start reads the disk first). */
const calls = async (n: number) => {
  for (let i = 0; i < 200 && sd.calls.length < n; i++) {
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
};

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

describe("a downloaded mod's card", () => {
  const image = () => scratch.join(manager.netplayFolder(), "games", "cobalt-x", "sd.raw");

  it("made ready for a snapshot ahead is not on the Play button", async () => {
    const done = prepare(image(), card, DolphinLaunchType.NETPLAY, false, false);
    await calls(1);
    sd.calls[0].finish();
    expect(await done).toBe(image());
    expect(shownEvents).toEqual([]);
  });

  it("is made ready once at a time: a Play waits for the snapshot's job, then checks the card itself", async () => {
    const ahead = prepare(image(), card, DolphinLaunchType.NETPLAY, false, false);
    await calls(1);
    const play = prepare(image(), card, DolphinLaunchType.NETPLAY, false);
    await calls(2);
    expect(sd.calls).toHaveLength(1);
    sd.calls[0].finish();
    await ahead;
    await calls(2);
    expect(sd.calls).toHaveLength(2);
    sd.calls[1].finish();
    expect(await play).toBe(image());
  });

  it("is never a card the player added", async () => {
    const theirs = scratch.join(scratch.root, "their REX", "sd.raw");
    await expect(prepare(theirs, card, DolphinLaunchType.NETPLAY, false)).rejects.toThrow(/not a game the launcher/);
    expect(sd.calls).toHaveLength(0);
  });
});
