/**
 * The delay of the player's last online game (settings `lastOnlineInputDelay`): what the offline input delay matches on
 * Automatic, whose frames change with each game's ping (common/input_delay.ts `onlineFramesToMatch`). While the game
 * runs (our Dolphin or EmissaryRecomp), its `game-status.json` says the running game's delay (`inputDelay.current`,
 * null outside an online game); each new value is kept.
 */

import type { SettingsManager } from "@settings/settings_manager";
import electronLog from "electron-log";

import type { DolphinManager } from "./manager";
import { readGameStatus } from "./room_handoff";

const log = electronLog.scope("dolphin/last_online_delay");

/** How often the status is read while the game runs. */
export const LAST_ONLINE_DELAY_POLL_MS = 5_000;

/** game-status.json's running online game delay, in frames (0-9), or null. */
export function onlineDelayOf(status: unknown): number | null {
  const delay = (status as { inputDelay?: { current?: unknown } } | null)?.inputDelay?.current;
  return typeof delay === "number" && Number.isInteger(delay) && delay >= 0 && delay <= 9 ? delay : null;
}

export function watchLastOnlineDelay(dolphinManager: DolphinManager, settingsManager: SettingsManager): () => void {
  let busy = false;
  const timer = setInterval(() => {
    if (busy || !(dolphinManager.isNetplayRunning() || dolphinManager.isEmissaryRunning())) {
      return;
    }
    busy = true;
    void (async () => {
      const read = await readGameStatus(dolphinManager.netplayOnlineDir());
      const delay = read.kind === "fresh" ? onlineDelayOf(read.status) : null;
      if (delay !== null && delay !== settingsManager.get().settings.lastOnlineInputDelay) {
        log.info(`Online game delay ${delay}: offline matches it on Automatic`);
        await settingsManager.updateSetting("lastOnlineInputDelay", delay);
      }
    })()
      .catch((err) => log.warn(`Could not read the online game's delay: ${err}`))
      .finally(() => {
        busy = false;
      });
  }, LAST_ONLINE_DELAY_POLL_MS);
  return () => clearInterval(timer);
}
