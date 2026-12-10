import { keepSdFiles } from "@brawl_assets/extract";
import { IsoValidity } from "@common/types";
import type { DolphinManager } from "@dolphin/manager";
import { DolphinEventType, DolphinLaunchType } from "@dolphin/types";
import type { SettingsManager } from "@settings/settings_manager";
import { app } from "electron";
import electronLog from "electron-log";
import { existsSync } from "fs";
import path from "path";

import { extractGameAssets, fillMissingGameAssets, gameAssetsNeedFill } from "./extractor";
import type { DiscSource } from "./game_assets_manager";
import { GameAssetsManager } from "./game_assets_manager";
import { GameCharacterIcons } from "./game_character_icons";
import type { GameCard } from "./game_stage_icons";
import { GameStageIcons } from "./game_stage_icons";
import {
  ipc_extractGameAssets,
  ipc_gameAssetsStateChangedEvent,
  ipc_getGameAssetsState,
  ipc_getGameCharacterIcons,
  ipc_getGameStageIcons,
} from "./ipc";
import { handleGameAssetProtocol } from "./protocol";

const log = electronLog.scope("game_assets");

/** Runtime lookup (not `process.env.X`) so webpack does not inline the value at build time. */
const readEnv = (name: string): string | undefined => {
  const value = (process.env as Record<string, string | undefined>)[name];
  return value && value.trim() !== "" ? value.trim() : undefined;
};

/**
 * Cache location: `PPO_ASSET_CACHE`, else `<launcher repo>/.asset-cache` in development
 * (gitignored), else `<userData>/game-assets`. The extracted files live in a `theme`
 * subfolder that is replaced on every extraction. A test instance with its own
 * `PPO_USER_DATA_DIR` keeps its cache there too, so side-by-side launchers never extract
 * into the same folder.
 */
function cacheRoot(): string {
  const fromEnv = readEnv("PPO_ASSET_CACHE");
  if (fromEnv) {
    return fromEnv;
  }
  if (!app.isPackaged && !readEnv("PPO_USER_DATA_DIR")) {
    return path.join(process.cwd(), ".asset-cache");
  }
  return path.join(app.getPath("userData"), "game-assets");
}

/**
 * Development shortcut: read the disc files from an already extracted copy instead
 * of extracting them from the ISO with DolphinTool. `PPO_DISC_FOLDER`, or in
 * development `<repo>/../game/rev1-extract/DATA/files` if it exists. The ISO must
 * still be chosen first: until then the launcher shows the plain fallback look.
 */
function devDiscFolder(): string | null {
  const fromEnv = readEnv("PPO_DISC_FOLDER");
  if (fromEnv) {
    return fromEnv;
  }
  if (!app.isPackaged) {
    const folder = path.resolve(process.cwd(), "..", "game", "rev1-extract", "DATA", "files");
    return existsSync(folder) ? folder : null;
  }
  return null;
}

export default function setupGameAssetsIpc({
  settingsManager,
  dolphinManager,
  checkIso,
  findGameCard,
}: {
  settingsManager: SettingsManager;
  dolphinManager: DolphinManager;
  /** The launcher's ISO verification, shared with the Settings page. */
  checkIso: (isoPath: string) => Promise<IsoValidity>;
  /** The player's card of a plugin game other than Project+ (mods/setup.ts), for its stage icons. */
  findGameCard: (game: string) => Promise<GameCard | null>;
}) {
  const cacheDir = path.join(cacheRoot(), "theme");
  const netplaySdCard = () => dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).sdCardImage;
  /**
   * What of P+'s card the look is made from, kept when the player removed Project+ (Settings > Mod Versions): a card
   * folder SdSource reads as it reads the card (`<cache root>/pplus-card/Project+/pf/...`, about 15 MB).
   */
  const keptCardFolder = path.join(cacheRoot(), "pplus-card");
  /** Whether the last look at the sources (with a disc set) found the P+ SD card. */
  let sdCardSeen = false;

  /** The disc the look comes from; null when none is set or it is not an accepted Brawl image. */
  const discSource = async (): Promise<DiscSource | null> => {
    const isoPath = settingsManager.get().settings.isoPath;
    if (!isoPath || !existsSync(isoPath)) {
      return null;
    }
    // Only an accepted Brawl image gets its look on the launcher, and only once it is verified.
    if ((await checkIso(isoPath)) !== IsoValidity.VALID) {
      return null;
    }
    const folder = devDiscFolder();
    if (!folder) {
      // DolphinTool runs from the bundled Dolphin's install folder; after a launcher update the
      // install replaces it, which fails on Windows while DolphinTool runs (2026-10-12).
      await dolphinManager.bundledDolphinReady();
    }
    return folder
      ? { kind: "folder", path: folder }
      : {
          kind: "iso",
          path: isoPath,
          dolphinToolPath: dolphinManager.dolphinToolPath(),
        };
  };

  const manager = new GameAssetsManager(
    cacheDir,
    async () => {
      const disc = await discSource();
      if (!disc) {
        return null;
      }
      const sdRawPath = netplaySdCard();
      sdCardSeen = existsSync(sdRawPath);
      const sd = sdCardSeen ? sdRawPath : existsSync(keptCardFolder) ? keptCardFolder : undefined;
      return { disc, sdRawPath: sd };
    },
    extractGameAssets,
    fillMissingGameAssets,
    gameAssetsNeedFill,
  );

  manager.onStateChange((state) => {
    void ipc_gameAssetsStateChangedEvent.main!.trigger({ state }).catch(() => undefined);
  });

  ipc_getGameAssetsState.main!.handle(async () => ({ state: manager.getState() }));
  const stageIcons = new GameStageIcons(cacheDir, findGameCard, () => manager.idle());
  ipc_getGameStageIcons.main!.handle(async ({ game }) => {
    try {
      return { stages: await stageIcons.get(game) };
    } catch (err) {
      log.warn(`Could not read ${game}'s stage icons: ${err instanceof Error ? err.message : err}`);
      return { stages: null };
    }
  });
  const characterIcons = new GameCharacterIcons(cacheDir, findGameCard, () => manager.idle());
  ipc_getGameCharacterIcons.main!.handle(async ({ game }) => {
    try {
      return { characters: await characterIcons.get(game) };
    } catch (err) {
      log.warn(`Could not read ${game}'s character icons: ${err instanceof Error ? err.message : err}`);
      return { characters: null };
    }
  });
  ipc_extractGameAssets.main!.handle(async () => ({ state: await manager.refresh({ force: true }) }));

  // Project+ removed (Settings > Mod Versions): its card's part of the look is kept first, then the look is made again
  // from the disc and what was kept, the same as before.
  dolphinManager.projectPlusLook = {
    keep: async (card) => {
      await manager.idle();
      const disc = await discSource();
      const started = Date.now();
      const { files, bytes } = await keepSdFiles({
        ...(disc ? { disc } : {}),
        sdRawPath: card,
        destDir: keptCardFolder,
      });
      log.info(
        `Kept ${files} files (${bytes} bytes) of ${card} for the launcher's look in ${keptCardFolder} ` +
          `(${disc ? "with" : "without"} the disc, ${((Date.now() - started) / 1000).toFixed(1)} s)`,
      );
    },
    refresh: () => manager.refresh(),
  };

  // A new disc (or none) changes the look; so does the first run with a disc.
  settingsManager.onSettingChange("isoPath", async () => {
    // The User folder may need seeding first so the SD card is there.
    await dolphinManager
      .getInstallation(DolphinLaunchType.NETPLAY)
      .ensureUserFolder()
      .catch(() => undefined);
    await manager.refresh();
  });

  // First run: the disc is often chosen while P+'s files (the SD card, with the background
  // gradient) are still downloading, so the first extraction is disc-only. Extract again once the
  // Dolphin set-up has put the SD card in place, instead of on the next start.
  dolphinManager.events.subscribe((event) => {
    if (
      event.type === DolphinEventType.DOWNLOAD_COMPLETE &&
      event.dolphinType === DolphinLaunchType.NETPLAY &&
      !sdCardSeen &&
      settingsManager.get().settings.isoPath &&
      existsSync(netplaySdCard())
    ) {
      void manager.refresh().catch(log.error);
    }
  });

  const onReady = async () => {
    await app.whenReady();
    handleGameAssetProtocol(() => cacheDir);
    log.info(`Game asset cache: ${cacheDir}`);
    try {
      await dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).ensureUserFolder();
    } catch (err) {
      log.warn(`Could not prepare the Dolphin User folder: ${err}`);
    }
    await manager.refresh();
  };
  void onReady().catch(log.error);

  return { gameAssetsManager: manager };
}
