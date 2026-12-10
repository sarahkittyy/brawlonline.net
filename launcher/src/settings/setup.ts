import { getLauncherUpdateMode } from "@common/launcher_update";
import { watchLastOnlineDelay } from "@dolphin/last_online_delay";
import type { DolphinManager } from "@dolphin/manager";
import { DolphinEventType, DolphinLaunchType } from "@dolphin/types";
import { withOwnReplayFolder } from "@replays/own_replay_folder";
import { ipcMain } from "electron";
import log from "electron-log";
import { autoUpdater } from "electron-updater";
import path from "path";

import { ipc_updateSettings } from "./ipc";
import type { SettingsManager } from "./settings_manager";

export default function setupSettingsIpc({
  settingsManager,
  dolphinManager,
}: {
  settingsManager: SettingsManager;
  dolphinManager: DolphinManager;
}) {
  // NEW: Subscribe to setting changes for side effects
  // This inverts the dependency - SettingsManager doesn't need to know about DolphinManager
  setupSettingsSubscriptions(settingsManager, dolphinManager);
  // The last online game's delay, for the offline input delay on Automatic.
  watchLastOnlineDelay(dolphinManager, settingsManager);
  // "Play Button Action" (Launch Project+ / Launch Dolphin) is gone: Play always boots the game
  // (Settings > Game > "Play Project+ with" picks the engine), and Configure Dolphin opens Dolphin
  // without one. Whoever had Launch Dolphin gets Play's game again.
  if (!settingsManager.get().settings.launchGameOnPlay) {
    void settingsManager.updateSetting("launchGameOnPlay", true);
  }
  listOwnReplayFolder(settingsManager, dolphinManager);

  // Synchronous getter
  ipcMain.on("getAppSettingsSync", (event) => {
    const settings = settingsManager.get();
    event.returnValue = settings;
  });

  // Generic batch update
  ipc_updateSettings.main!.handle(async ({ updates }) => {
    await settingsManager.updateSettings(updates);
    return { success: true };
  });
}

/**
 * Setup subscriptions to setting changes
 * Each module handles its own side effects by subscribing to relevant settings
 */
function setupSettingsSubscriptions(settingsManager: SettingsManager, dolphinManager: DolphinManager) {
  // Subscribe to ISO path changes
  // The callback receives properly typed values - no casting needed! ✓
  settingsManager.onSettingChange("isoPath", async (isoPath) => {
    if (isoPath) {
      // A disc to boot: Play launches P+ again.
      await settingsManager.updateSetting("launchGameOnPlay", true);

      // TypeScript knows isoPath is string | null here
      const gameDir = path.dirname(isoPath);
      const netplayInstall = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
      const playbackInstall = dolphinManager.getInstallation(DolphinLaunchType.PLAYBACK);
      // Both netplay writes read, change and save the same Dolphin.ini: run them one after the
      // other, or the later save puts back the value the earlier one replaced.
      await Promise.all([
        netplayInstall.addGamePath(gameDir).then(() => netplayInstall.setDefaultIso(isoPath)),
        playbackInstall.addGamePath(gameDir),
      ]);
    }
  });

  settingsManager.onSettingChange("rootSlpPath", async (replayPath) => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    await installation.updateSettings({ replayPath });
  });

  settingsManager.onSettingChange("enableNetplayReplays", async (enableNetplayReplays) => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    await installation.updateSettings({ enableNetplayReplays });
  });

  settingsManager.onSettingChange("useMonthlySubfolders", async (enableMonthlySubfolders) => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    await installation.updateSettings({ enableMonthlySubfolders });
  });

  // As the game open takes it: Match Offline as its frames, a frame less in an EmissaryRecomp that interpolates.
  settingsManager.onSettingChange("inputDelay", async () => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    const { inputDelay, offlineInputDelay } = await dolphinManager.inputDelayForRunningGame();
    await installation.updateSettings({ inputDelay, offlineInputDelay });
    // A running game changes it at once, mid-game too.
    await dolphinManager.sendInputDelayToGame({ inputDelay, offlineDelay: offlineInputDelay });
  });

  // The offline input delay follows the switch, and on Automatic the delay of the last online game
  // (common/input_delay.ts): only the offline frames change, never the online delay of a game running.
  const sendOfflineDelay = async () => {
    const { offlineInputDelay } = await dolphinManager.inputDelayForRunningGame();
    await dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).updateSettings({ offlineInputDelay });
    await dolphinManager.sendInputDelayToGame({ offlineDelay: offlineInputDelay });
  };
  settingsManager.onSettingChange("offlineInputDelay", sendOfflineDelay);
  settingsManager.onSettingChange("lastOnlineInputDelay", sendOfflineDelay);

  // Replays and spectated games play with the same music setting as the game.
  settingsManager.onSettingChange("enableMusic", async (enableMusic) => {
    await Promise.all(
      [DolphinLaunchType.NETPLAY, DolphinLaunchType.PLAYBACK].map((launchType) =>
        dolphinManager.getInstallation(launchType).updateSettings({ enableMusic }),
      ),
    );
  });

  // Only the games this PC plays: replays, spectated games and clips always draw the whole stage
  // (the playback Dolphin never gets the key, and GameBridge ignores it in a playback).
  settingsManager.onSettingChange("potatoMode", async (potatoMode) => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    await installation.updateSettings({ potatoMode });
  });

  // Both Dolphins: replays and spectated games are watched the same way (clip renders: netplay_args.ts).
  settingsManager.onSettingChange("disableScreenShake", async (disableScreenShake) => {
    await Promise.all(
      [DolphinLaunchType.NETPLAY, DolphinLaunchType.PLAYBACK].map((launchType) =>
        dolphinManager.getInstallation(launchType).updateSettings({ disableScreenShake }),
      ),
    );
  });

  // Only the games this PC plays (GameBridge leaves it off in a playback).
  settingsManager.onSettingChange("redFlashLCancel", async (redFlashLCancel) => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    await installation.updateSettings({ redFlashLCancel });
  });

  // The input display: the game and the playback Dolphin draw it (replays and spectated games:
  // every player's), and a running one moves it at once.
  settingsManager.onSettingChange("inputDisplay", async () => {
    const inputDisplay = settingsManager.getInputDisplay();
    await Promise.all(
      [DolphinLaunchType.NETPLAY, DolphinLaunchType.PLAYBACK].map((launchType) =>
        dolphinManager.getInstallation(launchType).updateSettings({ inputDisplay }),
      ),
    );
    await dolphinManager.sendInputDisplayToGame(inputDisplay);
  });

  // Manual Clip Hotkey: the game's "Clip Saved" (a running one takes it within a second, from its next game).
  const syncClipHotkey = async () => {
    const clipHotkey = settingsManager.getClipHotkeyButtons();
    await dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).updateSettings({ clipHotkey });
    await dolphinManager.sendClipHotkeyToGame(clipHotkey);
  };
  settingsManager.onSettingChange("clipOnLrz", syncClipHotkey);
  settingsManager.onSettingChange("clipHotkeys", syncClipHotkey);

  // Quick chat: a running game re-reads the file within a second.
  settingsManager.onSettingChange("quickChat", async () => {
    await dolphinManager.writeQuickChat();
  });

  // Disable Chat: a running game takes it within a second (spectator chat: spectate/setup.ts).
  settingsManager.onSettingChange("disableChat", async (disableChat) => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    await installation.updateSettings({ disableChat });
    await dolphinManager.sendChatSettingsToGame(disableChat);
  });

  // Show Ranking: the Ranked CSS's rating too; a running game takes it within a second.
  settingsManager.onSettingChange("enableRankDisplay", async (showRank) => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    await installation.updateSettings({ showRank });
    await dolphinManager.sendRankDisplayToGame(showRank);
  });

  settingsManager.onSettingChange("enableStreamGames", async (enableStreamGames) => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    await installation.updateSettings({ enableStreamGames });
  });

  settingsManager.onSettingChange("netplayNetwork", async (netplayNetwork) => {
    const installation = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY);
    await installation.updateSettings({ netplayNetwork });
  });

  // A different Dolphin build: re-check it like Slippi re-checks after an install
  settingsManager.onSettingChange("netplayDolphinPath", async () => {
    await dolphinManager.installDolphin(DolphinLaunchType.NETPLAY);
  });

  settingsManager.onSettingChange("playbackDolphinPath", async () => {
    await dolphinManager.installDolphin(DolphinLaunchType.PLAYBACK);
  });

  settingsManager.onSettingChange("autoUpdateLauncher", (autoUpdateLauncher) => {
    // Nothing is downloaded in "download" mode (macOS, see main/app_updater.ts), so nothing to install on quit.
    autoUpdater.autoInstallOnAppQuit = autoUpdateLauncher && getLauncherUpdateMode(process.platform) === "install";
  });
}

// Games Dolphin saved in its own folder because the replay folder refused them are listed with the
// rest: checked at start and whenever the netplay Dolphin closes.
function listOwnReplayFolder(settingsManager: SettingsManager, dolphinManager: DolphinManager) {
  const check = async () => {
    const { rootSlpPath, extraSlpPaths } = settingsManager.get().settings;
    const userFolder = dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).userFolder;
    const extra = await withOwnReplayFolder(userFolder, rootSlpPath, extraSlpPaths);
    if (extra) {
      log.warn(`Replays were saved in Dolphin's own folder (the replay folder refused them): listing ${extra.at(-1)}`);
      await settingsManager.updateSetting("extraSlpPaths", extra);
    }
  };
  void check().catch(log.error);
  dolphinManager.events.subscribe((event) => {
    if (event.type === DolphinEventType.CLOSED && event.dolphinType === DolphinLaunchType.NETPLAY) {
      void check().catch(log.error);
    }
  });
}
