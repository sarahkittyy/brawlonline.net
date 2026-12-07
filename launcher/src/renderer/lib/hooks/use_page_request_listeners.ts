import React from "react";

import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { useReplayPresenter } from "@/lib/hooks/use_replays";
import { useServices } from "@/services";

import { useReplayBrowserNavigation } from "./use_replay_browser_list";
import { useSettingsModal } from "./use_settings_modal";

export const usePageRequestListeners = () => {
  const { replayService, dolphinService } = useServices();
  const replayPresenter = useReplayPresenter();
  const { viewReplays } = useDolphinActions(dolphinService);

  const { goToReplayStatsPage } = useReplayBrowserNavigation();
  const moveToStatsPage = React.useCallback(
    (filePath: string, play?: boolean) => {
      replayPresenter.clearSelectedFile();
      goToReplayStatsPage(filePath);
      // A file opened from Explorer whose release or mod is not here: played as the Replays tab plays it.
      if (play) {
        void viewReplays({ path: filePath });
      }
    },
    [goToReplayStatsPage, replayPresenter, viewReplays],
  );
  React.useEffect(() => {
    return replayService.onStatsPageRequest(moveToStatsPage);
  }, [moveToStatsPage, replayService]);

  const { open } = useSettingsModal();
  React.useEffect(() => {
    return window.electron.settings.onOpenSettingsPageRequest(open);
  }, [open]);
};
