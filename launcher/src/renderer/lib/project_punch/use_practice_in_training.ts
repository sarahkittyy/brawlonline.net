// Practice in Training: a replay's button that boots the training pack (P+ Training Mode) straight into that
// replay, with takeover (dolphin/project_punch). A pack behind the build the catalog pins is updated first
// (main does that at play); its popup opens meanwhile to show how far. Nothing to play or update: the popup.
// The replay viewer's Play from here is the same with a `start` (that frame, as that player); the launcher is behind
// the viewer then, so it comes to the front with its popup or an error.
import type { PracticeStart } from "@dolphin/project_punch/types";
import { useCallback } from "react";

import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { useServices } from "@/services";

import { projectPunchActions } from "./project_punch_actions";
import { closeProjectPunchDialog, openProjectPunchDialog, useProjectPunch } from "./use_project_punch";

export function usePracticeInTraining() {
  const { dolphinService } = useServices();
  const { launchProjectPunch } = useDolphinActions(dolphinService);
  return useCallback(
    async (replayPath: string, start?: PracticeStart): Promise<boolean> => {
      const openPopup = () => {
        openProjectPunchDialog();
        if (start) {
          window.launcher.shell.showLauncher();
        }
      };
      // Asks the catalog again: a newer pin is installed before this play.
      const state = await window.launcher.projectPunch.getState(true).catch(() => useProjectPunch.getState().state);
      const { canPlay, get, job } = projectPunchActions(state);
      const updates = get === "update" && job == null;
      if (!canPlay && !updates) {
        openPopup();
        return false;
      }
      if (updates) {
        openPopup();
      }
      const started = await launchProjectPunch(replayPath, start);
      if (updates && started) {
        closeProjectPunchDialog();
      }
      if (!started && start) {
        window.launcher.shell.showLauncher();
      }
      return started;
    },
    [launchProjectPunch],
  );
}
