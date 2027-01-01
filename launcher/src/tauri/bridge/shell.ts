/**
 * The page API's `shell` (window.launcher.shell): opening files, folders and links with the system's
 * own programs, which the app does (src-tauri/app/src/shell.rs).
 */
import { hostCall } from "./host";

/**
 * The first argument of a shell function. Each throws at once (not through its promise) without an
 * argument or with one that is not text; null is passed on, as an empty path.
 */
function shellArgument(args: unknown[]): unknown {
  if (args.length === 0) {
    throw new Error("Insufficient number of arguments.");
  }
  const [value] = args;
  if (typeof value !== "string" && value !== null) {
    throw new Error(
      `Error processing argument at index 0, conversion failure from ${value === undefined ? "undefined" : ""}`,
    );
  }
  return value;
}

export const shell = {
  /** Opens a file or folder with its program. Resolves to "" when it opened, else the failure's text. */
  openPath: (...args: unknown[]): Promise<string> => {
    const path = shellArgument(args);
    return hostCall<string>("ppo:shell.openPath", { path });
  },
  /** Opens a link in the system's browser (or the program of its scheme). */
  openExternal: (...args: unknown[]): Promise<void> => {
    const url = shellArgument(args);
    return hostCall<void>("ppo:shell.openExternal", { url });
  },
  /** Shows a file selected in its folder. */
  showItemInFolder: (...args: unknown[]): void => {
    const path = shellArgument(args);
    void hostCall<void>("ppo:shell.showItemInFolder", { path });
  },
  /** The launcher's window in front of the others (restored when minimized). */
  showLauncher: (): void => {
    void hostCall<void>("ppo:shell.showLauncher", {});
  },
};
