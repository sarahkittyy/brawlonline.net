import type { Progress, ReplayService } from "@replays/types";
import log from "electron-log";
import throttle from "lodash/throttle";

import { getReplayPresenter } from "@/lib/hooks/use_replays";
import { installLauncherQuiet } from "@/lib/launcher_quiet";
import { watchSlowFrames } from "@/lib/slow_frames";
import { holdOnlineList } from "@/lib/social/use_social";
import type { AuthService } from "@/services/auth/types";

import { clearUserData, refreshUserData, retryUserData, useAccount } from "../lib/hooks/use_account";
import { useAppStore } from "../lib/hooks/use_app_store";
import type { Services } from "../services/types";
import { installDolphinListeners } from "./install_dolphin_listeners";
import { installSettingsChangeListeners } from "./install_settings_change_listeners";
import { installSocialListeners } from "./install_social_listeners";

export function installAppListeners(services: Services) {
  const { authService, notificationService, backendService, dolphinService, replayService } = services;

  authService.onUserChange((user) => {
    useAccount.getState().setUser(user);

    // Refresh the play key
    if (user) {
      void refreshUserData(backendService);
    } else {
      // We've logged out so clear any pending requests for user data.
      clearUserData();
    }
  });

  // Subscribe to multi-account changes
  const multiAccountService = authService.getMultiAccountService();
  multiAccountService.onAccountsChange(({ accounts, activeId }) => {
    useAccount.getState().setAccounts(accounts);
    useAccount.getState().setActiveAccountId(activeId);
  });

  window.launcher.common.onAppUpdateReady(() => {
    useAppStore.getState().setUpdateReady(true);
  });

  window.launcher.common.onAppUpdateDownloadProgress((progress) => {
    useAppStore.getState().setUpdateDownloadProgress(progress);
    useAppStore.getState().setUpdateDownloadFailed(false);
  });

  window.launcher.common.onAppUpdateFailed(() => {
    useAppStore.getState().setUpdateDownloadFailed(true);
  });

  window.launcher.common.onAppUpdateFound((version) => {
    useAppStore.getState().setUpdateVersion(version);
  });

  // Track online/offline status
  window.addEventListener("online", () => {
    useAppStore.getState().setIsOnline(true);
    // The internet is back: no waiting for the next retry.
    void retryUserData(backendService);
  });
  window.addEventListener("offline", () => {
    useAppStore.getState().setIsOnline(false);
  });

  installDolphinListeners({ dolphinService, notificationService });
  installReplayListeners({ replayService, authService });
  installSettingsChangeListeners({ replayService, authService });
  installSocialListeners();
  // Beside a game nobody looks at the launcher: its lists stop drawing again (bug report #632).
  installLauncherQuiet(holdOnlineList);
  // A window that keeps answering but draws slowly is logged (bug report #626).
  watchSlowFrames((message) => log.warn(message));

  // The server changed this account: an admin rename (the header, the account list and the
  // user.json the game reads all take the new name) or a ban (its session is gone, so reading the
  // account logs it out and the login page shows why).
  window.launcher.social.onEvent((event) => {
    if ((event.type === "account" || event.type === "banned") && authService.getCurrentUser()) {
      authService.refreshUser().catch((err) => log.warn("Could not read the account again:", err));
    }
  });
}

export function installReplayListeners({
  replayService,
  authService,
}: {
  replayService: ReplayService;
  authService: AuthService;
}) {
  const replayPresenter = getReplayPresenter(replayService, authService);

  const updateProgress = (progress: Progress | undefined) => replayPresenter.updateProgress(progress);
  const throttledUpdateProgress = throttle(updateProgress, 50);
  replayService.onReplayLoadProgressUpdate(throttledUpdateProgress);
}
