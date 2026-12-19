// Practice in Training: a replay's button that boots the training pack (P+ Training Mode) straight into that
// replay, with takeover (dolphin/project_punch). Without the pack ready to play, its popup opens instead.
import { useCallback } from "react";

import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { useServices } from "@/services";

import { projectPunchActions } from "./project_punch_actions";
import { openProjectPunchDialog, useProjectPunch } from "./use_project_punch";

export function usePracticeInTraining() {
  const { dolphinService } = useServices();
  const { launchProjectPunch } = useDolphinActions(dolphinService);
  return useCallback(
    async (replayPath: string): Promise<boolean> => {
      const state = useProjectPunch.getState().state ?? (await window.launcher.projectPunch.getState(false));
      if (!projectPunchActions(state).canPlay) {
        openProjectPunchDialog();
        return false;
      }
      return launchProjectPunch(replayPath);
    },
    [launchProjectPunch],
  );
}
