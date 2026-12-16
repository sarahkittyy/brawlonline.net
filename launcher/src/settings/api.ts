/* eslint-disable import/no-default-export */
import { sendSync } from "tauri/bridge/host";

import { ipc_openSettingsModalEvent, ipc_settingChangedEvent, ipc_updateSettings } from "./ipc";
import type { AppSettings, SettingUpdate } from "./types";

export default {
  /**
   * Get settings synchronously (called once on app init)
   */
  getAppSettingsSync() {
    return sendSync("getAppSettingsSync") as AppSettings;
  },

  /**
   * Subscribe to incremental setting changes from the app
   * This is the primary mechanism for keeping the page in sync
   */
  onSettingChanged(handle: (updates: SettingUpdate[]) => void) {
    const { destroy } = ipc_settingChangedEvent.renderer!.handle(async ({ updates }) => {
      handle(updates);
    });
    return destroy;
  },

  /**
   * Subscribe to requests to open settings modal
   */
  onOpenSettingsPageRequest(handle: () => void) {
    const { destroy } = ipc_openSettingsModalEvent.renderer!.handle(async () => {
      handle();
    });
    return destroy;
  },

  /**
   * Update multiple settings atomically
   * @example
   * await updateSettings([
   *   { key: "isoPath", value: "/path/to/game.iso" },
   *   { key: "autoUpdateLauncher", value: true },
   * ]);
   */
  async updateSettings(updates: SettingUpdate[]): Promise<void> {
    await ipc_updateSettings.renderer!.trigger({ updates });
  },
};
