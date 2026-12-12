import { beforeEach, describe, expect, it, vi } from "vitest";

// The Settings file: each save waits until the test lets it through (a busy disk).
const disk = vi.hoisted(() => {
  const saves: { path: string; value: unknown; finish: (err?: Error) => void }[] = [];
  return {
    saves,
    stored: {} as Record<string, unknown>,
    set: (path: string, value: unknown) =>
      new Promise<void>((resolve, reject) => {
        saves.push({ path, value, finish: (err) => (err ? reject(err) : resolve()) });
      }),
  };
});
const told = vi.hoisted(() => [] as { key: string; value: unknown }[][]);

// (default_settings.ts asks Electron for the home and Documents folders as it loads.)
vi.mock("electron", () => ({
  app: { isPackaged: false, getPath: (name: string) => `/settings-manager-test/${name}` },
}));
vi.mock("electron-settings", () => ({
  default: {
    configure: () => undefined,
    getSync: () => disk.stored,
    setSync: () => undefined,
    set: disk.set,
  },
}));
vi.mock("./ipc", () => ({
  ipc_settingChangedEvent: {
    main: {
      trigger: async ({ updates }: { updates: { key: string; value: unknown }[] }) => {
        told.push(updates);
      },
    },
  },
}));

import { SettingsManager } from "./settings_manager";

/** Lets the promise callbacks already queued run. */
const settle = async () => {
  for (let i = 0; i < 10; i++) {
    await Promise.resolve();
  }
};

describe("SettingsManager changes", () => {
  beforeEach(() => {
    disk.saves.length = 0;
    told.length = 0;
    disk.stored = { settings: { matchOfflineSplit: true } };
  });

  it("counts a change before its save: the launcher's copy, the windows and the subscribers have it at once", async () => {
    const manager = new SettingsManager();
    const seen: unknown[] = [];
    manager.onSettingChange("potatoMode", (value, previous) => {
      seen.push([value, previous, manager.getPotatoMode()]);
    });

    let done = false;
    const change = manager.updateSettings([{ key: "potatoMode", value: true }]).then(() => {
      done = true;
    });

    // Nothing has answered from the disk yet.
    expect(manager.getPotatoMode()).toBe(true);
    expect(told).toEqual([[{ key: "potatoMode", value: true }]]);
    expect(seen).toEqual([[true, false, true]]);
    await settle();
    expect(disk.saves.map((s) => [s.path, s.value])).toEqual([["settings.potatoMode", true]]);
    expect(done).toBe(false);
    expect(manager.isSaving()).toBe(true);

    disk.saves[0].finish();
    await change;
    expect(done).toBe(true);
    expect(manager.isSaving()).toBe(false);
  });

  it("saves the changes one at a time in the order they were made, each shown as it is made", async () => {
    const manager = new SettingsManager();
    const first = manager.updateSetting("potatoMode", true);
    const second = manager.updateSetting("enableMusic", false);
    const third = manager.updateSetting("potatoMode", false);
    expect(told.map((updates) => updates[0])).toEqual([
      { key: "potatoMode", value: true },
      { key: "enableMusic", value: false },
      { key: "potatoMode", value: false },
    ]);
    expect(manager.getPotatoMode()).toBe(false);
    expect(manager.getEnableMusic()).toBe(false);

    await settle();
    expect(disk.saves).toHaveLength(1);
    disk.saves[0].finish();
    await first;
    await settle();
    expect(disk.saves).toHaveLength(2);
    disk.saves[1].finish();
    await second;
    await settle();
    disk.saves[2].finish();
    await third;
    expect(disk.saves.map((s) => [s.path, s.value])).toEqual([
      ["settings.potatoMode", true],
      ["settings.enableMusic", false],
      ["settings.potatoMode", false],
    ]);
  });

  it("does nothing for a value the setting already has", async () => {
    const manager = new SettingsManager();
    await manager.updateSetting("potatoMode", false);
    expect(told).toEqual([]);
    expect(disk.saves).toEqual([]);
  });

  it("keeps saving after a save that failed", async () => {
    const manager = new SettingsManager();
    const failed = manager.updateSetting("potatoMode", true);
    const next = manager.updateSetting("enableMusic", false);
    await settle();
    disk.saves[0].finish(new Error("EPERM: operation not permitted, rename"));
    await expect(failed).rejects.toThrow("EPERM");
    await settle();
    expect(disk.saves).toHaveLength(2);
    disk.saves[1].finish();
    await next;
    expect(manager.isSaving()).toBe(false);
  });

  it("tells when every change made so far is saved", async () => {
    const manager = new SettingsManager();
    void manager.updateSetting("potatoMode", true);
    void manager.updateSetting("enableMusic", false);
    let saved = false;
    void manager.whenSaved().then(() => {
      saved = true;
    });
    await settle();
    disk.saves[0].finish();
    await settle();
    expect(saved).toBe(false);
    disk.saves[1].finish();
    await settle();
    expect(saved).toBe(true);
  });
});
