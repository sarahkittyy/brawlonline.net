// game_settings.ts - the launcher's settings the game reads, in its Dolphin.ini's [Online] section (ANDROID.md), as
// the desktop's settings subscriptions write them to the netplay Dolphin's (dolphin/config/config.ts's
// setOnlineSettings): written once as the launcher starts (its settings are the ones that count) and again on each
// change.
import { setOnlineSettings } from "../dolphin/config/config";
import { IniFile } from "../dolphin/config/ini_file";
import { ipcRenderer } from "./electron_shim";
import { appPaths } from "./game";

const KEYS: Record<string, string> = {
  rootSlpPath: "replayPath",
  enableNetplayReplays: "enableNetplayReplays",
  useMonthlySubfolders: "enableMonthlySubfolders",
  inputDelay: "inputDelay",
  matchMobile: "matchMobile",
  enableMusic: "enableMusic",
  disableChat: "disableChat",
  potatoMode: "potatoMode",
  enableStreamGames: "enableStreamGames",
  inputDisplay: "inputDisplay",
};

function iniPath(): string {
  return `${appPaths().data}/User/Config/Dolphin.ini`;
}

async function write(options: Record<string, unknown>): Promise<void> {
  if (Object.keys(options).length === 0) return;
  await IniFile.modify(iniPath(), (ini) => setOnlineSettings(ini, options as any)).catch((err) =>
    console.warn("[android] could not write the game's Dolphin.ini", err),
  );
}

export function setupGameSettings(): void {
  const settings = ipcRenderer.sendSync("getAppSettingsSync")?.settings ?? {};
  const all: Record<string, unknown> = {};
  for (const [key, option] of Object.entries(KEYS)) if (settings[key] !== undefined) all[option] = settings[key];
  void write(all);
  ipcRenderer.on("settings_settingChanged", (_e: unknown, payload: { updates?: { key: string; value: unknown }[] }) => {
    const changed: Record<string, unknown> = {};
    for (const u of payload?.updates ?? []) if (KEYS[u.key]) changed[KEYS[u.key]] = u.value;
    void write(changed);
  });
}
