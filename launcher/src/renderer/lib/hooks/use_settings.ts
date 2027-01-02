import { DolphinLaunchType } from "@dolphin/types";
import type { SettingKey, SettingsSchema } from "@settings/types";
import { produce } from "immer";
import { useCallback } from "react";
import { create } from "zustand";
import { combine } from "zustand/middleware";

const initialState = window.launcher.settings.getAppSettingsSync();
console.log("initial state: ", initialState);

/**
 * NEW: Settings store with Immer for structural sharing
 * This prevents unnecessary re-renders by preserving object references when values don't change
 */
export const useSettingsStore = create(
  combine(
    {
      settings: initialState.settings as SettingsSchema,
      previousVersion: initialState.previousVersion,
      // The changelog popup's (lib/changelog): read once as the page starts.
      changelogPending: initialState.changelogPending,
      changelogSeenAt: initialState.changelogSeenAt,
    },
    (set) => ({
      /**
       * Apply partial updates using Immer for structural sharing
       * Only updates references for values that actually changed
       */
      applyUpdates: (updates: Array<{ key: SettingKey; value: any }>) =>
        set((state) => {
          return produce(state, (draft) => {
            for (const { key, value } of updates) {
              // Check if this is a nested setting or root-level setting
              if (key in draft.settings) {
                (draft.settings as any)[key] = value;
              } else {
                (draft as any)[key] = value;
              }
            }
          });
        }),
    }),
  ),
);

// LEGACY: Keep old useSettings export for backward compatibility
export const useSettings = useSettingsStore;

/**
 * NEW: Generic hook for any setting with granular reactivity
 * Only re-renders when the specific setting changes
 *
 * @example
 * const [isoPath, setIsoPath] = useSetting("isoPath");
 * const [autoUpdate, setAutoUpdate] = useSetting("autoUpdateLauncher");
 */
export function useSetting<K extends keyof SettingsSchema>(
  key: K,
): [SettingsSchema[K], (value: SettingsSchema[K]) => Promise<void>] {
  // Only subscribes to this specific setting
  const value = useSettingsStore((state) => state.settings[key]);

  const setValue = useCallback(
    async (newValue: SettingsSchema[K]) => {
      // Type assertion needed due to complex conditional type in updateSetting
      await window.launcher.settings.updateSettings([{ key, value: newValue }]);
    },
    [key],
  );

  return [value, setValue];
}

export const useIsoPath = () => useSetting("isoPath");

export const useRootSlpPath = () => useSetting("rootSlpPath");

export const useEnableNetplayReplays = () => useSetting("enableNetplayReplays");

export const useEnableMonthlySubfolders = () => useSetting("useMonthlySubfolders");

export const useExtraSlpPaths = () => useSetting("extraSlpPaths");

export const useInputDelay = () => useSetting("inputDelay");
export const useOfflineInputDelay = () => useSetting("offlineInputDelay");
export const useLastOnlineInputDelay = () => useSetting("lastOnlineInputDelay");

export const useEnableMusic = () => useSetting("enableMusic");
export const useBackgroundAudio = () => useSetting("backgroundAudio");
export const useDisableChat = () => useSetting("disableChat");
export const useQuickChat = () => useSetting("quickChat");
export const useInputDisplay = () => useSetting("inputDisplay");
export const usePotatoMode = () => useSetting("potatoMode");
export const useDisableScreenShake = () => useSetting("disableScreenShake");
export const useRedFlashLCancel = () => useSetting("redFlashLCancel");
export const useHoldToPause = () => useSetting("holdToPause");
export const useResultsScreen = () => useSetting("resultsScreen");
export const useWaitingRoom = () => useSetting("waitingRoom");
export const useRankedOpponent = () => useSetting("rankedOpponent");
export const useEnableStreamGames = () => useSetting("enableStreamGames");
export const useNetplayNetwork = () => useSetting("netplayNetwork");
export const useManualPortForward = () => useSetting("manualPortForward");
export const useCloseDolphinAfterSpectating = () => useSetting("closeDolphinAfterSpectating");
export const useSaveSpectatedGames = () => useSetting("saveSpectatedGames");

export const useLaunchGameOnPlay = () => useSetting("launchGameOnPlay");
export const usePlayProjectPlusWith = () => useSetting("playProjectPlusWith");
export const useOnlineGameSetting = () => useSetting("onlineGame");
export const useEmissaryAutoUpdate = () => useSetting("emissaryAutoUpdate");
export const useBrawlbackCrossplay = () => useSetting("brawlbackCrossplay");
export const useHideBrawlbackOnHome = () => useSetting("hideBrawlbackOnHome");
export const useHowToPlayAsked = () => useSetting("howToPlayAsked");
export const useBrawlbackDelay = () => useSetting("brawlbackDelay");
export const useBrawlbackBuffer = () => useSetting("brawlbackBuffer");
export const useBrawlbackMaxPing = () => useSetting("brawlbackMaxPing");

export const useAutoUpdateLauncher = () => useSetting("autoUpdateLauncher");

export const useHardwareAcceleration = () => useSetting("hardwareAcceleration");

export const useEnableRankDisplay = () => useSetting("enableRankDisplay");

export const useNotificationSounds = () => useSetting("notificationSounds");

export const useNotificationVolume = () => useSetting("notificationVolume");

export const useInterfaceZoom = () => useSetting("interfaceZoom");

export const useThemeColor = () => useSetting("themeColor");

export const useLauncherFont = () => useSetting("launcherFont");

export const useDisableAnimations = () => useSetting("disableAnimations");

export const useDiscordActivity = () => useSetting("discordActivity");
export const useDiscordShowPlayers = () => useSetting("discordShowPlayers");
export const useDiscordButtons = () => useSetting("discordButtons");

/** Read only: DolphinManager.moveMainFolder (and moveGameFiles) set it after moving the files. */
export const useGameFilesFolder = () => useSetting("gameFilesFolder")[0];

export const useDolphinPath = (dolphinType: DolphinLaunchType) =>
  useSetting(dolphinType === DolphinLaunchType.NETPLAY ? "netplayDolphinPath" : "playbackDolphinPath");
