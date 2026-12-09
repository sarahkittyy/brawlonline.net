import setupAccountsIpc from "@accounts/setup";
import setupBrawlbackIpc from "@dolphin/brawlback/setup";
import setupEmissaryIpc from "@dolphin/emissary/setup";
import setupGamesIpc from "@dolphin/games/setup";
import { DolphinManager } from "@dolphin/manager";
import { identifyPlusFamilyCard } from "@dolphin/mods/plus_family";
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
  const socialClient = setupSocialIpc({ accountsManager, accountsApi: serviceUrls.accountsApi, dolphinManager });
  setupDiscordIpc({ dolphinManager });
  setupSpectateIpc({ accountsManager, accountsApi: serviceUrls.accountsApi, dolphinManager, settingsManager });
  setupReplaysIpc({ settingsManager, dolphinManager });
  setupSettingsIpc({ settingsManager, dolphinManager });
  const mods = setupModsIpc({ settingsManager, dolphinManager, accountsManager });
  setupGamesIpc({ dolphinManager, mods, site: serviceUrls.accountsApi });
  // Game switch snapshots made ahead in the background (dolphin/snapshot_makers.ts), a minute after the start.
  void app.whenReady().then(() => setTimeout(() => dolphinManager.startSnapshotMakers(), 60_000));
  const isoGameData = isoGameDataReader(dolphinManager);
  setupGameAssetsIpc({
    settingsManager,
    dolphinManager,
    checkIso: (isoPath) => checkIso(isoPath, isoGameData),
    // The first of the player's games whose card is a supported release of the plugin game.
    findGameCard: async (game) => {
      for (const build of mods.builds()) {
        if (build.missing || !build.sdPath) {
          continue;
        }
        const card = await identifyPlusFamilyCard(build, dolphinManager.netplayLauncherDol());
        if (card?.build.id === game) {
          return { sdPath: build.sdPath, folder: card.build.folder };
        }
      }
      return null;
    },
  });
  const emissary = setupEmissaryIpc({
    dolphinManager,
    settingsManager,
    checkIso: (isoPath) => checkIso(isoPath, isoGameData),
  });
  dolphinManager.setEmissary(emissary);
  setupBrawlbackIpc({ dolphinManager, settingsManager, socialClient });
  const browserWindowManager = new BrowserWindowManager();
  setupMainIpc({ dolphinManager, settingsManager, flags, browserWindowManager, appUpdater, accountsManager });
  return { dolphinManager, settingsManager, browserWindowManager, appUpdater };
}
