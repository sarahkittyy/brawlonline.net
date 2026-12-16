import { DEFAULT_CHAT_KEY } from "@common/chat_key";
import { inputDelayForGame, normalizeInputDelay } from "@common/input_delay";
import type { InputDisplaySettings } from "@common/input_display";
import { DOLPHIN_INI_SECTION } from "@common/product";

import type { IniFile } from "./ini_file";

/** Settings the launcher and Dolphin keep in sync (Slippi's replay settings, and the input delay). */
export type SyncedDolphinSettings = {
  replayPath: string;
  enableNetplayReplays: boolean;
  enableMonthlySubfolders: boolean;
  /** `[Online] InputDelay` as the game takes it (common/input_delay.ts): a profile or frames, never Match Offline. */
  inputDelay: number;
  /** The game's music (`[Online] Music`; off applies P+'s Music Off code). */
  enableMusic: boolean;
  /** No chat window in the game (`[Online] DisableChat`). */
  disableChat: boolean;
  /** Potato mode: matches draw less (`[Online] PotatoMode`, docs/game-code.md). */
  potatoMode: boolean;
  /** No screen shake in the picture (`[Online] DisableScreenShake`, docs/game-code.md). */
  disableScreenShake: boolean;
  /** Red flash on a missed L-cancel (`[Online] RedFlashLCancel`, docs/game-code.md). */
  redFlashLCancel: boolean;
  /** "Show my games on the Spectate tab" (`[Online] StreamGames`, docs/design/spectating.md). */
  enableStreamGames: boolean;
  /**
   * "Network for online games" (`[Online] ForceLanIP` and `LanIP`): "" = automatic, else
   * "a.b.c.d/prefix". Written only.
   */
  netplayNetwork?: string;
  /** The Project+ release on the card (`[Online] PPlusRelease`): replays record it. Written only. */
  pplusRelease?: string;
  /** The input display (`[Online] InputDisplay`, `InputDisplayX/Y/Width`; common/input_display.ts). Written only. */
  inputDisplay?: InputDisplaySettings;
  /** "Show Ranking": off, the Ranked CSS shows no rating at the top (`[Online] ShowRank`). Written only. */
  showRank?: boolean;
  /**
   * Manual Clip Hotkey (Settings > Clips): its GameCube buttons, 0 when off (`[Online] ClipHotkey`;
   * a saved game says "Clip Saved" on a press). Written only.
   */
  clipHotkey?: number;
  /**
   * The offline input delay's frames (`[Online] OfflineInputDelay`, 0-9; common/input_delay.ts
   * `offlineDelayFrames`): what offline play adds to this PC's controllers. Written only.
   */
  offlineInputDelay?: number;
};

export async function addGamePath(iniFile: IniFile, gameDir: string): Promise<void> {
  const generalSection = iniFile.getOrCreateSection("General");
  const numPaths = generalSection.get("ISOPaths", "0");
  generalSection.set("ISOPaths", numPaths !== "0" ? numPaths : "1");
  generalSection.set("ISOPath0", gameDir);
  await iniFile.save();
}

/** P+'s launcher DOL boots Dolphin's default ISO after applying its Gecko codes. */
export async function setDefaultIso(iniFile: IniFile, isoPath: string): Promise<void> {
  const coreSection = iniFile.getOrCreateSection("Core");
  if (coreSection.get("DefaultISO", "") !== isoPath) {
    coreSection.set("DefaultISO", isoPath);
    await iniFile.save();
  }
}

/**
 * Writes the synced settings with Slippi mainline's key names (`ReplayDir`,
 * `SaveReplays`, `ReplayMonthlyFolders`) into our own section of Dolphin.ini.
 */
export async function setOnlineSettings(iniFile: IniFile, options: Partial<SyncedDolphinSettings>): Promise<void> {
  const section = iniFile.getOrCreateSection(DOLPHIN_INI_SECTION);

  if (options.replayPath !== undefined) {
    section.set("ReplayDir", options.replayPath);
  }
  if (options.enableNetplayReplays !== undefined) {
    section.set("SaveReplays", convertBooleanToIniVal(options.enableNetplayReplays));
  }
  if (options.enableMonthlySubfolders !== undefined) {
    section.set("ReplayMonthlyFolders", convertBooleanToIniVal(options.enableMonthlySubfolders));
  }
  if (options.inputDelay !== undefined) {
    // Match Offline (only the launcher knows it) as Dolphin's frames, should it ever get here unresolved.
    section.set("InputDelay", String(inputDelayForGame(options.inputDelay, false)));
  }
  if (options.offlineInputDelay !== undefined) {
    section.set("OfflineInputDelay", String(Math.min(9, Math.max(0, Math.trunc(options.offlineInputDelay) || 0))));
  }
  if (options.enableMusic !== undefined) {
    section.set("Music", convertBooleanToIniVal(options.enableMusic));
  }
  if (options.disableChat !== undefined) {
    section.set("DisableChat", convertBooleanToIniVal(options.disableChat));
  }
  if (options.potatoMode !== undefined) {
    section.set("PotatoMode", convertBooleanToIniVal(options.potatoMode));
  }
  if (options.disableScreenShake !== undefined) {
    section.set("DisableScreenShake", convertBooleanToIniVal(options.disableScreenShake));
  }
  if (options.redFlashLCancel !== undefined) {
    section.set("RedFlashLCancel", convertBooleanToIniVal(options.redFlashLCancel));
  }
  if (options.enableStreamGames !== undefined) {
    section.set("StreamGames", convertBooleanToIniVal(options.enableStreamGames));
  }
  if (options.pplusRelease !== undefined) {
    section.set("PPlusRelease", options.pplusRelease);
  }
  if (options.inputDisplay !== undefined) {
    section.set("InputDisplay", convertBooleanToIniVal(options.inputDisplay.enabled));
    section.set("InputDisplayX", String(options.inputDisplay.x));
    section.set("InputDisplayY", String(options.inputDisplay.y));
    section.set("InputDisplayWidth", String(options.inputDisplay.width));
  }
  if (options.showRank !== undefined) {
    section.set("ShowRank", convertBooleanToIniVal(options.showRank));
  }
  if (options.clipHotkey !== undefined) {
    section.set("ClipHotkey", String(options.clipHotkey));
  }
  if (options.netplayNetwork) {
    section.set("ForceLanIP", "True");
    section.set("LanIP", options.netplayNetwork);
  } else if (options.netplayNetwork !== undefined && section.get("LanIP", "").includes("/")) {
    // Automatic: undo the launcher's own choice, not a Force LAN IP set by hand (no prefix).
    section.set("ForceLanIP", "False");
    section.set("LanIP", "");
  }

  await iniFile.save();
}

/**
 * The synced settings in Dolphin.ini. `replayPath` is `defaultReplayPath` (the launcher's default
 * replay folder) when the file has none.
 */
export async function getOnlineSettings(iniFile: IniFile, defaultReplayPath = ""): Promise<SyncedDolphinSettings> {
  const section = iniFile.getOrCreateSection(DOLPHIN_INI_SECTION);

  const replayPath = section.get("ReplayDir", defaultReplayPath);
  const enableNetplayReplays = section.get("SaveReplays", "True") === "True";
  const enableMonthlySubfolders = section.get("ReplayMonthlyFolders", "True") === "True";
  const inputDelay = normalizeInputDelay(section.get("InputDelay", "0"));
  const enableMusic = section.get("Music", "True") === "True";
  const disableChat = section.get("DisableChat", "False") === "True";
  const potatoMode = section.get("PotatoMode", "False") === "True";
  const disableScreenShake = section.get("DisableScreenShake", "False") === "True";
  const redFlashLCancel = section.get("RedFlashLCancel", "False") === "True";
  const enableStreamGames = section.get("StreamGames", "True") === "True";

  return {
    replayPath,
    enableNetplayReplays,
    enableMonthlySubfolders,
    inputDelay,
    enableMusic,
    disableChat,
    potatoMode,
    disableScreenShake,
    redFlashLCancel,
    enableStreamGames,
  };
}

/** Hotkeys.ini's key for the chat hotkey (Dolphin's HotkeyManager: group "General"). */
const CHAT_HOTKEY = "General/Activate NetPlay Chat";

/**
 * The key that opens the chat box (common/chat_key.ts): `[Online] ChatKey` when the launcher set
 * it, else Hotkeys.ini's binding (set in Dolphin's Hotkey Settings), else Dolphin's default.
 */
export function getChatKey(dolphinIni: IniFile, hotkeysIni: IniFile): string {
  const chatKey = dolphinIni.getSection(DOLPHIN_INI_SECTION)?.get("ChatKey", "") ?? "";
  if (chatKey !== "") {
    return chatKey;
  }
  const hotkeys = hotkeysIni.getSection("Hotkeys");
  return hotkeys?.exists(CHAT_HOTKEY) ? hotkeys.get(CHAT_HOTKEY, "") : DEFAULT_CHAT_KEY;
}

export async function setChatKey(dolphinIni: IniFile, expression: string): Promise<void> {
  dolphinIni.getOrCreateSection(DOLPHIN_INI_SECTION).set("ChatKey", expression);
  await dolphinIni.save();
}

function convertBooleanToIniVal(value?: boolean): string {
  return value ? "True" : "False";
}
