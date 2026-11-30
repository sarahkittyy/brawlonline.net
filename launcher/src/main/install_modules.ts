import setupAccountsIpc from "@accounts/setup";
import setupEmissaryIpc from "@dolphin/emissary/setup";
import { DolphinManager } from "@dolphin/manager";
import setupModsIpc from "@dolphin/mods/setup";
import setupProjectPunchIpc from "@dolphin/project_punch/setup";
import setupDolphinIpc from "@dolphin/setup";
import setupGameAssetsIpc from "@game_assets/setup";
import setupReplaysIpc from "@replays/setup";
import { SettingsManager } from "@settings/settings_manager";
import setupSettingsIpc from "@settings/setup";
import setupDiscordIpc from "@social/discord/setup";
import setupSocialIpc from "@social/setup";
import setupSpectateIpc from "@spectate/setup";
import { app } from "electron";

import { AppUpdater } from "./app_updater";
import { BrowserWindowManager } from "./browser_window_manager";
import { checkIso, isoGameDataReader } from "./check_iso";
import type { ConfigFlags } from "./flags/flags";
import setupMainIpc from "./setup";

export function installModules(flags: ConfigFlags) {
  const settingsManager = new SettingsManager();
  const appUpdater = new AppUpdater(settingsManager);
  const dolphinManager = new DolphinManager(settingsManager);
  dolphinManager.setLaunchGate(() => appUpdater.assertUpToDate());
  appUpdater.setBusyCheck(() => dolphinManager.isBusy());
  setupDolphinIpc({ dolphinManager });
  setupProjectPunchIpc({ dolphinManager });
  const { accountsManager, serviceUrls } = setupAccountsIpc();
  // The page's start waits for the account's record and ranked profile: asked for now, not when it
  // gets there (AccountsManager.prefetchAtStart). After ready: Linux decrypts the stored session only then.
  void app.whenReady().then(() => {
    const uid = settingsManager.get().accounts.activeId;
    if (uid) {
      accountsManager.prefetchAtStart(uid);
    }
  });
  setupSocialIpc({ accountsManager, accountsApi: serviceUrls.accountsApi, dolphinManager });
  setupDiscordIpc({ dolphinManager });
  // Other Games rooms are watched in the player's own copy of the game (docs/design/machine-spectating.md).
  const mods = setupModsIpc({ settingsManager, dolphinManager, accountsManager });
  setupSpectateIpc({
    accountsManager,
    accountsApi: serviceUrls.accountsApi,
    dolphinManager,
    settingsManager,
    playMachine: (file, header) => mods.spectate(file, header),
  });
  setupReplaysIpc({ settingsManager, dolphinManager });
  setupSettingsIpc({ settingsManager, dolphinManager });
  const isoGameData = isoGameDataReader(dolphinManager);
  setupGameAssetsIpc({ settingsManager, dolphinManager, checkIso: (isoPath) => checkIso(isoPath, isoGameData) });
  const emissary = setupEmissaryIpc({
    dolphinManager,
    settingsManager,
    checkIso: (isoPath) => checkIso(isoPath, isoGameData),
  });
  dolphinManager.setEmissary(emissary);
  const browserWindowManager = new BrowserWindowManager();
  setupMainIpc({ dolphinManager, settingsManager, flags, browserWindowManager, appUpdater, accountsManager });
  return { dolphinManager, settingsManager, browserWindowManager, appUpdater };
}
