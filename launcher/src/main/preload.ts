/**
 * The page's API, `window.launcher`: each module's calls (its api.ts) and a few helpers, put on the
 * page's window by the bridge (src/tauri/bridge) before the page's own scripts run.
 */
import accountsApi from "@accounts/api";
import dolphinApi from "@dolphin/api";
import brawlbackApi from "@dolphin/brawlback/api";
import emissaryApi from "@dolphin/emissary/api";
import gamesApi from "@dolphin/games/api";
import modsApi from "@dolphin/mods/api";
import projectPunchApi from "@dolphin/project_punch/api";
import gameAssetsApi from "@game_assets/api";
import musicApi from "@music/api";
import profilesApi from "@profiles/api";
import replaysApi from "@replays/api";
import settingsApi from "@settings/api";
import skinsApi from "@skins/api";
import socialApi from "@social/api";
import discordApi from "@social/discord/api";
import spectateApi from "@spectate/api";
import stagesApi from "@stages/api";
import wiiCardApi from "@wii_card/api";
import { exposeOnWindow } from "tauri/bridge/expose";
import { getPathForFile, isSubdirectory, path, pathExists } from "tauri/bridge/files";
import { sendSync } from "tauri/bridge/host";
import { shell } from "tauri/bridge/shell";

import commonApi from "./api";
import type { AppBootstrap } from "./types";

const bootstrap = sendSync("getAppBootstrapSync") as AppBootstrap;

// Once, at the first start of a profile that earlier launcher versions kept: the page's
// localStorage as they left it (src-tauri/app/src/legacy_storage.rs), written before any page
// script reads it. Asked for only in the app://launcher page, whose storage it is.
const legacyStorage =
  location.protocol === "app:" ? (sendSync("takeLegacyLocalStorage") as [string, string][] | null) : null;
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
  skins: skinsApi,
  stages: stagesApi,
  music: musicApi,
  profiles: profilesApi,
  wiiCard: wiiCardApi,
  utils: {
    isSubdirectory,
    pathExists: (folder: string) => pathExists(folder),
    /** The absolute disk path of a File the player dropped or picked ("" for one not from the disk). */
    getFilePath: (file: File): string => getPathForFile(file),
  },
  path: {
    join: path.join,
  },
  shell: {
    openPath: shell.openPath,
    openExternal: shell.openExternal,
    showItemInFolder: shell.showItemInFolder,
    showLauncher: shell.showLauncher,
  },
};

exposeOnWindow("launcher", api);

export type API = typeof api;
