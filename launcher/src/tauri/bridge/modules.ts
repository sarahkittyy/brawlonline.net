/**
 * The Node modules the launcher's preload script uses besides "electron", for the Tauri launcher's
 * page: `path` (Node's own code, node_path.js) and fs-extra's `pathExists`.
 */
import { hostCall, start } from "./host";
// eslint-disable-next-line @typescript-eslint/no-var-requires
const nodePath = require("./node_path.js");

nodePath.setProcess(start.platform, start.cwd, start.driveCwds);

export const path = start.platform === "win32" ? nodePath.win32 : nodePath.posix;

export function pathExists(target: string): Promise<boolean> {
  return hostCall<boolean>("ppo:fs.pathExists", { path: target });
}
