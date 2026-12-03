// default_settings.ts - src/settings/default_settings.ts for the Android app (ANDROID.md): the same defaults, with the
// phone's folders. The app keeps only what was changed (LauncherSettings.java); the shim merges it over these.
import { DEFAULT_INPUT_DISPLAY } from "@common/input_display";
import { DEFAULT_QUICK_CHAT } from "@common/quick_chat";

import type { AppSettings } from "../settings/types";

export function androidDefaultSettings(paths: { replays: string; disc?: string }): AppSettings {
  return {
    accounts: {
      activeId: null,
      list: [],
    },
    settings: {
      // The disc SetupActivity imported (its extracted files): the launcher's "has a disc".
      isoPath: paths.disc || null,
      rootSlpPath: paths.replays,
      enableNetplayReplays: true,
      useMonthlySubfolders: true,
      extraSlpPaths: [],
      launchGameOnPlay: true,
      // BrawlOnline carries Dolphin; EmissaryRecomp is the add-on it downloads (Settings > Add-ons), as on the desktop.
      playProjectPlusWith: "dolphin",
      emissaryAutoUpdate: false,
      // Brawlback's Dolphin is a desktop program: no crossplay search and no Brawlback button on a phone.
      brawlbackCrossplay: false,
      hideBrawlbackOnHome: true,
      // 3 frames, fixed: a phone's re-run frames cost more, so fewer rollbacks (EmissaryRecomp docs/android.md).
      inputDelay: 3,
      matchMobile: true,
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
      clipOnLrz: false,
      clipHotkeys: [],
      disableHighlightDetection: true,
      clipsFolder: null,
      clipResolution: 720,
      favoriteHighlights: [],
      manualClips: [],
      autoUpdateLauncher: false,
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
      discordActivity: false,
      discordShowPlayers: false,
      discordButtons: false,
    },
  } as AppSettings;
}

/** `stored` (the app's saved changes: root keys, and `settings`) over the defaults. */
export function mergeSettings(defaults: AppSettings, stored: any): AppSettings {
  if (!stored || typeof stored !== "object") return defaults;
  const merged: any = { ...defaults, ...stored };
  merged.settings = { ...defaults.settings, ...(stored.settings || {}) };
  return merged as AppSettings;
}
