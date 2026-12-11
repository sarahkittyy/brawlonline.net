import type { AccountsManager } from "@accounts/accounts_manager";
import { buildCatalogRelease } from "@common/online_games";
import type { SettingsManager } from "@settings/settings_manager";
import { shell } from "electron";
import electronLog from "electron-log";

import type { DolphinManager } from "../manager";
import {
  ipc_modsAddBuild,
  ipc_modsCardCodesets,
  ipc_modsCheckFiles,
  ipc_modsCheckRoomCards,
  ipc_modsCodeLists,
  ipc_modsConfigureControllers,
  ipc_modsDatabaseCodes,
  ipc_modsDismissError,
  ipc_modsEvent,
  ipc_modsGetState,
  ipc_modsHashBuild,
  ipc_modsHasOnlineGame,
  ipc_modsHost,
  ipc_modsImportSave,
  ipc_modsInspectFolder,
  ipc_modsJoin,
  ipc_modsJoinByCode,
  ipc_modsOnlineBuildOf,
  ipc_modsOpenSaveFolder,
  ipc_modsPlayOffline,
  ipc_modsPlayOnline,
  ipc_modsPlayOnlineGame,
  ipc_modsRefreshControllers,
  ipc_modsRemoveBuild,
  ipc_modsRequest,
  ipc_modsSaveInfo,
  ipc_modsSetCodes,
  ipc_modsSetController,
  ipc_modsSetRoomGame,
  ipc_modsUpdateBuild,
} from "./ipc";
import { ModsManager } from "./mods_manager";
import { catalogGamesFirst, onNewestRelease } from "./online_release";
import { identifyPlusFamilyCard } from "./plus_family";

const log = electronLog.scope("dolphin/mods");

export default function setupModsIpc({
  settingsManager,
  dolphinManager,
  accountsManager,
}: {
  settingsManager: SettingsManager;
  dolphinManager: DolphinManager;
  accountsManager: AccountsManager;
}) {
  const mods = new ModsManager(
    settingsManager,
    dolphinManager,
    async () => {
      // DolphinTool runs from the bundled Dolphin's install folder (as for the game assets).
      await dolphinManager.bundledDolphinReady();
      return dolphinManager.dolphinToolPath();
    },
    async (uid, code) => {
      const result = await accountsManager.modRoom(uid, code);
      if (result.ok) {
        return result.value;
      }
      if (result.error.code === "unknown_room") {
        return null;
      }
      throw new Error(result.error.message);
    },
    undefined,
    {
      upload: async (uid, root, listing) => {
        const result = await accountsManager.uploadSdListing(uid, root, listing);
        if (!result.ok) {
          throw new Error(result.error.message);
        }
      },
      fetch: async (uid, root) => {
        const result = await accountsManager.sdListing(uid, root);
        if (result.ok) {
          return result.value;
        }
        if (result.error.status === 404) {
          return null;
        }
        throw new Error(result.error.message);
      },
    },
    undefined,
    undefined,
    // Lobbies' saves (room_save.ts).
    {
      upload: async (uid, key, pack) => {
        const result = await accountsManager.uploadRoomSave(uid, key, pack);
        if (!result.ok) {
          throw new Error(result.error.message);
        }
      },
      fetch: async (uid, key) => {
        const result = await accountsManager.roomSave(uid, key);
        if (result.ok) {
          return result.value;
        }
        if (result.error.status === 404) {
          return null;
        }
        throw new Error(result.error.message);
      },
    },
  );
  // A search waiting alone reads the public rooms itself (mods_manager.ts findSearchToJoin).
  mods.setRoomList(async (uid) => {
    const result = await accountsManager.rooms(uid);
    if (!result.ok) {
      throw new Error(result.error.message);
    }
    return result.value.modRooms ?? [];
  });
  mods.onEvent((event) => {
    void ipc_modsEvent.main!.trigger(event).catch(log.error);
  });
  // Games hashed by an older launcher, or whose files changed: hashed again for the room list.
  void mods.rehashChanged();
  // Games added before the launcher told plugin games by their card: which one each is (Home's colour and queues).
  void mods.identifyPlusFamilies().catch((err) => log.warn(`identifying the plugin games: ${err}`));
  void mods.refreshBuiltIn();
  // Games added before room codes start with the ones on in the player's own Dolphin.
  void mods.seedCodes();

  // Brawl Online's own P+ follows the Brawl disc and P+'s install (the tab asks again when either
  // changes).
  ipc_modsGetState.main!.handle(async () => {
    await mods.refreshBuiltIn();
    return mods.getState();
  });
  ipc_modsAddBuild.main!.handle(async ({ input }) => ({ build: await mods.addBuild(input) }));
  ipc_modsUpdateBuild.main!.handle(async ({ id, input }) => ({ build: await mods.updateBuild(id, input) }));
  ipc_modsRemoveBuild.main!.handle(async ({ id }) => {
    await mods.removeBuild(id);
    return { success: true };
  });
  ipc_modsHashBuild.main!.handle(async ({ id }) => ({ build: await mods.hashBuild(id) }));
  ipc_modsInspectFolder.main!.handle(async ({ folder }) => ({ parts: await mods.inspectFolder(folder) }));
  ipc_modsHost.main!.handle(async (options) => {
    await mods.host(options);
    return { success: true };
  });
  ipc_modsPlayOffline.main!.handle(async ({ buildId }) => {
    await mods.playOffline(buildId);
    return { success: true };
  });
  ipc_modsJoin.main!.handle(async (options) => await mods.join(options));
  // Configured builds for DolphinManager when playing/rendering replays of a supported mod (the catalog's first).
  // Only the games the launcher downloaded: online play writes into their one card (install/sd_card_in_place.ts), and
  // a card the player added (their own REX, updated as its makers go) is theirs.
  const downloaded = () => catalogGamesFirst(mods.builds()).filter((b) => dolphinManager.isDownloadedCard(b.sdPath));
  dolphinManager.modBuilds = downloaded;
  // A supported mod of Project+ in the P+ online flow (plus_family.ts).
  const buildOf = (id: string) => {
    const build = mods.builds().find((b) => b.id === id);
    if (!build) {
      throw new Error("That game is no longer in the list.");
    }
    return build;
  };
  ipc_modsOnlineBuildOf.main!.handle(async ({ id }) => {
    const build = buildOf(id);
    if (build.missing || !dolphinManager.isDownloadedCard(build.sdPath)) {
      return { build: null };
    }
    const card = await identifyPlusFamilyCard(build, dolphinManager.netplayLauncherDol());
    return { build: card ? { id: card.build.id, name: card.build.name } : null };
  });
  ipc_modsPlayOnline.main!.handle(async ({ id }) => await dolphinManager.launchPlusFamilyDolphin(buildOf(id)));
  // The game the client is switched to (the logo's menu): the first of the downloaded games whose card
  // is a supported release of it (never a copy the player added: one card per game, theirs is theirs), and its
  // catalog game's newest release (online_release.ts). None: Play downloads it, or its update (use_play.ts),
  // and a switch to it does (online_game_sync.tsx).
  const onlineGameBuild = async (gameId: string) => {
    const source = buildCatalogRelease(gameId);
    // (mm's older releases are set ones, `catalogRelease`: kept for their replays, never the newest)
    const newest =
      source && source.release === null ? await mods.catalogNewest?.(source.catalogId).catch(() => null) : null;
    for (const build of downloaded()) {
      if (build.missing) {
        continue;
      }
      const card = await identifyPlusFamilyCard(build, dolphinManager.netplayLauncherDol());
      if (card?.build.id === gameId && (!source || onNewestRelease(build, source.catalogId, newest ?? null))) {
        return build;
      }
    }
    return null;
  };
  ipc_modsPlayOnlineGame.main!.handle(async ({ gameId }) => {
    const build = await onlineGameBuild(gameId);
    return build ? await dolphinManager.launchPlusFamilyDolphin(build) : { status: "notSetUp" as const };
  });
  ipc_modsHasOnlineGame.main!.handle(async ({ gameId }) => ({ has: (await onlineGameBuild(gameId)) != null }));
  ipc_modsJoinByCode.main!.handle(async (options) => await mods.joinByCode(options));
  ipc_modsSetRoomGame.main!.handle(async ({ roomHash, buildId }) => {
    await mods.setRoomGame(roomHash, buildId);
    return { success: true };
  });
  ipc_modsCheckRoomCards.main!.handle(async (options) => ({ checks: await mods.checkRoomCards(options) }));
  ipc_modsRequest.main!.handle(async ({ request }) => {
    await mods.request(request);
    return { success: true };
  });
  ipc_modsSetController.main!.handle(async ({ controller }) => {
    await mods.setController(controller);
    return { success: true };
  });
  ipc_modsRefreshControllers.main!.handle(async () => {
    await mods.refreshControllers();
    return { success: true };
  });
  ipc_modsDismissError.main!.handle(async () => {
    mods.dismissError();
    return { success: true };
  });
  ipc_modsConfigureControllers.main!.handle(async () => {
    await mods.configureControllers();
    return { success: true };
  });
  ipc_modsCheckFiles.main!.handle(async ({ id }) => await mods.checkFiles(id));
  ipc_modsSaveInfo.main!.handle(async ({ id }) => ({ save: await mods.saveInfo(id) }));
  ipc_modsCardCodesets.main!.handle(async ({ sdPath, discPath }) => ({
    sets: await mods.cardCodesets(sdPath, discPath),
  }));
  ipc_modsCodeLists.main!.handle(async ({ id }) => await mods.codeLists(id));
  ipc_modsSetCodes.main!.handle(async ({ id, codes }) => ({ codes: await mods.setCodes(id, codes) }));
  ipc_modsDatabaseCodes.main!.handle(async ({ id }) => ({ codes: await mods.databaseCodes(id) }));
  ipc_modsImportSave.main!.handle(async ({ id, source }) => await mods.importSave(id, source));
  ipc_modsOpenSaveFolder.main!.handle(async ({ id }) => {
    const error = await shell.openPath(await mods.saveFolder(id));
    if (error) {
      throw new Error(error);
    }
    return { success: true };
  });
  return mods;
}
