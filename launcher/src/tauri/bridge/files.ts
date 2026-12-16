/**
 * The page API's file helpers (window.launcher.utils and window.launcher.path): paths worked out in
 * the page with Node's own path code (node_path.js), so they read as the app's do, and the few
 * questions only the app can answer (whether a path exists, where a dropped File is on the disk).
 */
import { hostCall, sendSync, sendWithObjects, start } from "./host";
// eslint-disable-next-line @typescript-eslint/no-var-requires
const nodePath = require("./node_path.js");

nodePath.setProcess(start.platform, start.cwd, start.driveCwds);

/** Node's `path` for the launcher's platform: `path.win32` on Windows, else `path.posix`. */
export const path: {
  join: (...parts: string[]) => string;
  relative: (from: string, to: string) => string;
  isAbsolute: (path: string) => boolean;
} = start.platform === "win32" ? nodePath.win32 : nodePath.posix;

/** Whether a file or folder is at `target`. */
export function pathExists(target: string): Promise<boolean> {
  return hostCall<boolean>("ppo:fs.pathExists", { path: target });
}

/** Whether `dir` is inside `parent` (and not `parent` itself). */
export function isSubdirectory(parent: string, dir: string): boolean {
  const relative = path.relative(parent, dir);
  return Boolean(relative) && !relative.startsWith("..") && !path.isAbsolute(relative);
}

/** The disk paths already asked for. */
const filePaths = new WeakMap<File, string>();
let filesAsked = 0;

/**
 * The disk path of a File the player dropped or picked, or "" for a File that is not one from the
 * disk. Throws for a value that is not a Blob at all.
 */
export function getPathForFile(file: File): string {
  if (!(file instanceof Blob)) {
    throw new Error("getPathForFile expected to receive a File object but one was not provided");
  }
  if (!(file instanceof File)) {
    return "";
  }
  const known = filePaths.get(file);
  if (known !== undefined) {
    return known;
  }
  // The page cannot read where a File came from; the web view can. The File goes to the app under
  // an id (src-tauri/app/src/dropped_files.rs), which is then asked what path came with it. Windows
  // only so far.
  let found = "";
  const id = `${Date.now()}-${++filesAsked}`;
  try {
    if (sendWithObjects("ppo:filePathPosted", [id], [file])) {
      found = sendSync("ppo:filePath", id) as string;
    }
  } catch (err) {
    console.error(err);
  }
  filePaths.set(file, found);
  return found;
}
