import accountsApi from "@accounts/api";
import dolphinApi from "@dolphin/api";
import brawlbackApi from "@dolphin/brawlback/api";
import emissaryApi from "@dolphin/emissary/api";
import gamesApi from "@dolphin/games/api";
import modsApi from "@dolphin/mods/api";
import projectPunchApi from "@dolphin/project_punch/api";
import gameAssetsApi from "@game_assets/api";
import replaysApi from "@replays/api";
import settingsApi from "@settings/api";
import socialApi from "@social/api";
import discordApi from "@social/discord/api";
import spectateApi from "@spectate/api";
import { contextBridge, ipcRenderer, shell, webUtils } from "electron";
import { pathExists } from "fs-extra";
import path from "path";
import { isSubdirectory } from "utils/is_subdirectory";

import commonApi from "./api";
import type { AppBootstrap } from "./bootstrap";

const bootstrap = ipcRenderer.sendSync("getAppBootstrapSync") as AppBootstrap;

// Once, at the first start served from app://launcher (app_scheme.ts): the localStorage the file://
// page kept, written before any page script reads it. Asked for only in the app:// page: the main
// window's preload also runs once before it, outside app://launcher, and entries taken there were
// written where the page never sees them.
const legacyStorage =
  location.protocol === "app:" ? (ipcRenderer.sendSync("takeLegacyLocalStorage") as [string, string][] | null) : null;
if (legacyStorage && localStorage.length === 0) {
  for (const [key, value] of legacyStorage) {
    localStorage.setItem(key, value);
  }
}

const api = {
  bootstrap,
  common: commonApi,
  settings: settingsApi,
  accounts: accountsApi,
  gameAssets: gameAssetsApi,
  dolphin: dolphinApi,
  mods: modsApi,
  projectPunch: projectPunchApi,
  games: gamesApi,
  emissary: emissaryApi,
  brawlback: brawlbackApi,
  replays: replaysApi,
  social: socialApi,
  discord: discordApi,
  spectate: spectateApi,
  utils: {
    isSubdirectory,
    pathExists: (folder: string) => pathExists(folder),
    // This is needed since Electron won't return the full file path anymore
    getFilePath: (file: File): string => {
      // This returns the absolute path on disk
      return webUtils.getPathForFile(file);
    },
  },
  path: {
    join: path.join,
  },
  shell: {
    openPath: shell.openPath,
    openExternal: shell.openExternal,
    showItemInFolder: shell.showItemInFolder,
  },
};

contextBridge.exposeInMainWorld("electron", api);

export type API = typeof api;
