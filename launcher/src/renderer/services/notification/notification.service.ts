import { withoutIpcPrefix } from "@common/disk_space";
import log from "electron-log";
import { enqueueSnackbar } from "notistack";

import type { NotificationService } from "./types";

/**
 * An error or warning the player was shown also goes to main.log, which keeps warnings and up: a Play that ended on a
 * toast ("That version of ... can't play online here yet.", "Close the other game first", a hand-off's "no response")
 * left nothing in a bug report's logs (bug report #868: a queue that "isn't working", and no line of why).
 */
const logShown = (kind: "error" | "warning", message: string) => log.warn(`Shown to the player (${kind}): ${message}`);

export default function createNotificationClient(): NotificationService {
  return {
    showError: (error: Error | string | unknown) => {
      let message: string;
      if (error instanceof Error) {
        message = error.message;
      } else if (typeof error === "string") {
        message = error;
      } else {
        message = JSON.stringify(error);
      }
      // The "Error invoking remote method '…': Error: " of a failed call to the app means nothing to a player.
      message = withoutIpcPrefix(message);
      logShown("error", message);
      // Errors stay up longer than the other toasts, but still go away on their own: most are transient
      // ("Close Dolphin to switch accounts", a chat message that didn't send) and used to stay until closed.
      enqueueSnackbar(message, { variant: "error", autoHideDuration: 10000 });
    },
    showSuccess: (message: string) => enqueueSnackbar(message, { variant: "success", autoHideDuration: 2500 }),
    showWarning: (message: string) => {
      logShown("warning", message);
      enqueueSnackbar(message, { variant: "warning" });
    },
    showInfo: (message: string) => enqueueSnackbar(message, { variant: "info" }),
  };
}
