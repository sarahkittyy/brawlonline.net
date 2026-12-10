import { INPUT_DELAY_NORMAL } from "@common/input_delay";
import { DEFAULT_INPUT_DISPLAY } from "@common/input_display";
import { LEGACY_PRODUCT_NAMES, PRODUCT_NAME } from "@common/product";
import { DEFAULT_QUICK_CHAT } from "@common/quick_chat";
import { app } from "electron";
import log from "electron-log";
import fs from "fs";
import path from "path";

import type { AppSettings } from "./types";

function getDefaultRootSlpPath(): string {
  let root = app.getPath("home");
  if (process.platform === "win32") {
    try {
      root = app.getPath("documents");
    } catch {
      // there are rare cases where documents isn't defined so just use home instead
      log.error("Couldn't get the documents path");
    }
  }
  const current = path.join(root, PRODUCT_NAME);
  // Defaults are not persisted (SettingsManager merges them at read time), so a renamed product
  // would point existing profiles at a new, empty folder. Keep a folder from an earlier name.
  if (!fs.existsSync(current)) {
    const legacy = LEGACY_PRODUCT_NAMES.map((name) => path.join(root, name)).find((p) => fs.existsSync(p));
    if (legacy) {
      return legacy;
    }
  }
  return current;
}

export const defaultAppSettings: AppSettings = {
  accounts: {
    activeId: null,
    list: [],
  },
  settings: {
    isoPath: null,
    rootSlpPath: getDefaultRootSlpPath(),
    enableNetplayReplays: true,
    useMonthlySubfolders: true,
    extraSlpPaths: [],
    launchGameOnPlay: true,
    playProjectPlusWith: "dolphin",
    onlineGame: "pplus",
    emissaryAutoUpdate: true,
    brawlbackCrossplay: true,
    hideBrawlbackOnHome: false,
    howToPlayAsked: false,
    brawlbackDelay: null,
    brawlbackBuffer: null,
    brawlbackMaxPing: 150,
    inputDelay: INPUT_DELAY_NORMAL,
    offlineInputDelay: true,
    lastOnlineInputDelay: null,
    matchOfflineSplit: false,
    enableMusic: true,
    disableChat: false,
    quickChat: [...DEFAULT_QUICK_CHAT],
    potatoMode: false,
    disableScreenShake: false,
    redFlashLCancel: false,
    enableStreamGames: true,
    netplayNetwork: "",
    closeDolphinAfterSpectating: true,
    inputDisplay: DEFAULT_INPUT_DISPLAY,
    clipOnLrz: true,
    clipHotkeys: [],
    disableHighlightDetection: false,
    clipsFolder: null,
    clipResolution: 720,
    favoriteHighlights: [],
    manualClips: [],
    autoUpdateLauncher: true,
    hardwareAcceleration: true,
    netplayDolphinPath: null,
    playbackDolphinPath: null,
    gameFilesFolder: null,
    mainFolder: null,
    enableRankDisplay: true,
    notificationSounds: true,
    notificationVolume: 15,
    interfaceZoom: 100,
    themeColor: null,
    discordActivity: true,
    discordShowPlayers: true,
    discordButtons: false,
  },
};
