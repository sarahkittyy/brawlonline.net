import { currentClipButtons } from "@common/clip_hotkey";
import { inputDelayForGame, normalizeInputDelay, offlineDelayFrames, splitMatchOffline } from "@common/input_delay";
import type { InputDisplaySettings } from "@common/input_display";
import { normalizeInputDisplay } from "@common/input_display";
import { normalizeQuickChat } from "@common/quick_chat";
import { DolphinLaunchType } from "@dolphin/types";
import { Mutex } from "async-mutex";
import electronSettings from "electron-settings";
import { EventEmitter } from "events";
import fs from "fs";
import merge from "lodash/merge";
import set from "lodash/set";
import path from "path";

import { defaultAppSettings } from "./default_settings";
import { ipc_settingChangedEvent } from "./ipc";
import type { AppSettings, RootSettingsSchema, SettingKey, SettingsSchema, SettingUpdate } from "./types";

electronSettings.configure({
  fileName: "Settings",
  prettify: true,
});

/**
 * Event emitted when a setting changes
 */
export interface SettingChangeEvent<K extends SettingKey = SettingKey> {
  key: K;
  value: K extends keyof SettingsSchema
    ? SettingsSchema[K]
    : K extends keyof RootSettingsSchema
    ? RootSettingsSchema[K]
    : any;
  previousValue: any;
}

/**
 * Type-safe event map for SettingsManager
 * This allows TypeScript to know what events exist and their payload types
 */
export interface SettingsManagerEvents {
  settingChange: (event: SettingChangeEvent) => void;
}

/**
 * Type-safe SettingsManager that emits properly typed events
 * Uses declaration merging to add type-safe event methods
 */
// eslint-disable-next-line @typescript-eslint/no-unsafe-declaration-merging
export interface SettingsManager {
  on<E extends keyof SettingsManagerEvents>(event: E, listener: SettingsManagerEvents[E]): this;
  off<E extends keyof SettingsManagerEvents>(event: E, listener: SettingsManagerEvents[E]): this;
  emit<E extends keyof SettingsManagerEvents>(event: E, ...args: Parameters<SettingsManagerEvents[E]>): boolean;
}

// eslint-disable-next-line @typescript-eslint/no-unsafe-declaration-merging
export class SettingsManager extends EventEmitter {
  // This only stores the actually modified settings
  private appSettings: Partial<AppSettings>;
  /** The Settings file's saves run one at a time, in the order of the changes (`change`). */
  private setMutex: Mutex;
  private lastSave: Promise<void> = Promise.resolve();
  /** No settings were stored when the launcher started: a new install (or a reset one). */
  readonly freshInstall: boolean;

  constructor() {
    super();
    // One listener per subscribing module (onSettingChange), more than Node's warning limit of 10.
    this.setMaxListeners(50);
    this.setMutex = new Mutex();
    const restoredSettings = (electronSettings.getSync() ?? {}) as Partial<AppSettings>;
    this.freshInstall = Object.keys(restoredSettings).length === 0;

    // If the ISO file no longer exists, don't restore it
    if (restoredSettings.settings?.isoPath) {
      if (!fs.existsSync(restoredSettings.settings.isoPath)) {
        restoredSettings.settings.isoPath = null;
      }
    }
    this.appSettings = restoredSettings;
    this.splitMatchOffline();
  }

  /**
   * Match Offline is its own setting since 2026-12-10 (common/input_delay.ts `INPUT_DELAY_MATCH_OFFLINE`); before,
   * its button and "How do you want to play?" stored 2 frames, which Settings showed as Match Offline. A stored 2
   * becomes Match Offline once (`matchOfflineSplit`), so it keeps showing as that and plays a frame less where
   * EmissaryRecomp interpolates; a 2 picked on the slider after that stays 2.
   */
  private splitMatchOffline() {
    const settings = this.appSettings.settings;
    if (settings?.matchOfflineSplit) {
      return;
    }
    const updates: Partial<SettingsSchema> = { matchOfflineSplit: true };
    const inputDelay = splitMatchOffline(settings?.inputDelay);
    if (inputDelay !== settings?.inputDelay) {
      updates.inputDelay = inputDelay as number;
    }
    this.appSettings = { ...this.appSettings, settings: { ...(settings ?? {}), ...updates } as SettingsSchema };
    for (const [key, value] of Object.entries(updates)) {
      electronSettings.setSync(`settings.${key}`, value as any);
    }
  }

  /**
   * Subscribe to changes for a specific setting
   * Returns an unsubscribe function
   *
   * @example
   * const unsubscribe = settingsManager.onSettingChange("isoPath", (event) => {
   *   console.log("ISO path changed from", event.previousValue, "to", event.value);
   *   // event.value is automatically typed as string | null ✓
   * });
   */
  onSettingChange<K extends SettingKey>(
    key: K,
    callback: (
      value: K extends keyof SettingsSchema
        ? SettingsSchema[K]
        : K extends keyof RootSettingsSchema
        ? RootSettingsSchema[K]
        : never,
      previousValue: K extends keyof SettingsSchema
        ? SettingsSchema[K]
        : K extends keyof RootSettingsSchema
        ? RootSettingsSchema[K]
        : never,
    ) => void | Promise<void>,
  ): () => void {
    const listener = (event: SettingChangeEvent) => {
      if (event.key === key) {
        void Promise.resolve(callback(event.value as any, event.previousValue as any));
      }
    };

    this.on("settingChange", listener);

    return () => {
      this.off("settingChange", listener);
    };
  }

  get(): AppSettings {
    // Join the settings with our default settings.
    // This allows us to change the defaults without persisting them
    // into the storage.
    return merge({}, defaultAppSettings, this.appSettings);
  }

  getRootSlpPath(): string {
    return this.get().settings.rootSlpPath;
  }

  getEnableNetplayReplays(): boolean {
    return this.get().settings.enableNetplayReplays;
  }

  getEnableMonthlySubfolders(): boolean {
    return this.get().settings.useMonthlySubfolders;
  }

  /** The setting as stored: a profile, frames, or Match Offline (common/input_delay.ts). */
  getInputDelay(): number {
    return normalizeInputDelay(this.get().settings.inputDelay);
  }

  /**
   * The setting as a game takes it (Dolphin.ini `[Online] InputDelay`, input-delay.json): Match Offline as its frames,
   * a frame less when the game is EmissaryRecomp interpolating (`interpolates`).
   */
  getGameInputDelay(interpolates = false): number {
    return inputDelayForGame(this.getInputDelay(), interpolates);
  }

  /** The frames offline play adds (common/input_delay.ts `offlineDelayFrames`): Dolphin.ini `[Online] OfflineInputDelay`. */
  getOfflineDelayFrames(interpolates = false): number {
    const s = this.get().settings;
    return offlineDelayFrames(
      this.getInputDelay(),
      s.offlineInputDelay ?? true,
      s.lastOnlineInputDelay ?? null,
      interpolates,
    );
  }

  getEnableMusic(): boolean {
    return this.get().settings.enableMusic;
  }

  getQuickChat(): string[] {
    return normalizeQuickChat(this.get().settings.quickChat);
  }

  getDisableChat(): boolean {
    return this.get().settings.disableChat;
  }

  getInputDisplay(): InputDisplaySettings {
    return normalizeInputDisplay(this.get().settings.inputDisplay);
  }

  /** Manual Clip Hotkey's buttons now (@common/clip_hotkey), 0 when it is off. */
  getClipHotkeyButtons(): number {
    const { clipOnLrz, clipHotkeys } = this.get().settings;
    return clipOnLrz ? currentClipButtons(clipHotkeys) : 0;
  }

  getPotatoMode(): boolean {
    return this.get().settings.potatoMode;
  }

  getDisableScreenShake(): boolean {
    return this.get().settings.disableScreenShake;
  }

  getRedFlashLCancel(): boolean {
    return this.get().settings.redFlashLCancel;
  }

  getEnableStreamGames(): boolean {
    return this.get().settings.enableStreamGames;
  }

  getNetplayNetwork(): string {
    return this.get().settings.netplayNetwork;
  }

  getCloseDolphinAfterSpectating(): boolean {
    return this.get().settings.closeDolphinAfterSpectating;
  }

  /** Where rendered highlight and clip videos go (Settings > Clips): `<Root Replay Folder>/Highlights` by default. */
  getClipsFolder(): string {
    const { clipsFolder, rootSlpPath } = this.get().settings;
    return clipsFolder ?? path.join(rootSlpPath, "Highlights");
  }

  getDolphinPath(type: DolphinLaunchType): string | null {
    const settings = this.get().settings;
    switch (type) {
      case DolphinLaunchType.NETPLAY:
        return settings.netplayDolphinPath;
      case DolphinLaunchType.PLAYBACK:
        return settings.playbackDolphinPath ?? settings.netplayDolphinPath;
    }
  }

  /**
   * Updates a single setting (nothing happens when it already has the value). See `change` for what happens when.
   */
  async updateSetting<K extends SettingKey>(
    key: K,
    value: K extends keyof SettingsSchema
      ? SettingsSchema[K]
      : K extends keyof RootSettingsSchema
      ? RootSettingsSchema[K]
      : never,
  ): Promise<void> {
    if (this.valueOf(this.get(), key) === value) {
      // No change, so do nothing
      return;
    }
    await this.change([{ key, value } as SettingUpdate]);
  }

  /**
   * Updates several settings at once: one message to the windows for all of them.
   */
  async updateSettings(updates: SettingUpdate[]): Promise<void> {
    await this.change(updates);
  }

  /**
   * A change counts at once: the launcher's own copy has it, the windows are told and the subscribers run (their
   * side effects) before this returns. The Settings file is saved behind that, one change after the other in the
   * order they were made, and the returned promise waits for its save.
   *
   * The file used to be saved first. A save is a whole-file write that waits for the disk, which takes seconds on a
   * busy one (5 to 9 s measured on a hard disk the launcher itself was installing games to), and a window's control
   * shows the value the launcher tells it: a clicked switch stayed where it was until the disk answered, and each
   * further click waited for the ones before it.
   */
  private change(updates: SettingUpdate[]): Promise<void> {
    const before = this.get();
    for (const update of updates) {
      set(this.appSettings, this.objectPath(update.key), update.value);
    }

    // (runExclusive: a save that fails must not keep the later ones waiting.)
    const saved = this.setMutex.runExclusive(async () => {
      for (const update of updates) {
        await electronSettings.set(this.objectPath(update.key), update.value as any);
      }
    });
    // (Whoever does not wait for the save still gets no unhandled rejection from it.)
    this.lastSave = saved.catch(() => undefined);

    // Single incremental broadcast for all changes
    const told = ipc_settingChangedEvent.main!.trigger({ updates });
    told.catch(() => undefined);

    // Emit change events for all updates (side effects handled by subscribers)
    for (const update of updates) {
      this.emit("settingChange", {
        key: update.key,
        value: update.value,
        previousValue: this.valueOf(before, update.key),
      });
    }

    return Promise.all([told, saved]).then(() => undefined);
  }

  /** A change's save is still on its way to the Settings file. */
  isSaving(): boolean {
    return this.setMutex.isLocked();
  }

  /** Settles once every change made so far is in the Settings file (or its save failed). */
  whenSaved(): Promise<void> {
    return this.lastSave;
  }

  /** Where a setting is in the stored object: the settings are nested under "settings", the rest is at its root. */
  private objectPath(key: SettingKey): string {
    return this.isNestedSetting(key) ? `settings.${key}` : key;
  }

  private valueOf(settings: AppSettings, key: SettingKey): any {
    return this.isNestedSetting(key) ? settings.settings[key] : (settings as any)[key];
  }

  /**
   * Check if a setting is nested under "settings" or at root level
   * Automatically stays in sync with SettingsSchema by checking against defaultAppSettings
   */
  private isNestedSetting(key: SettingKey): key is keyof SettingsSchema {
    return key in defaultAppSettings.settings;
  }
}
