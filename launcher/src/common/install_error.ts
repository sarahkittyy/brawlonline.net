import { isDiskSpaceError } from "./disk_space";

// Parts of the messages the app words for the player when Dolphin's install fails
// (src-tauri/crates/dolphin_install/src/bundled_dolphin.rs).
const WORDED = ["antivirus", "The launcher's copy of Dolphin", "another program still has the old Dolphin open"];

/**
 * Whether `err` (maybe from a call to the app, behind its "Error invoking remote method" prefix) says what the
 * player can do about a failed Dolphin install. The page shows it instead of its own message, which sent a player
 * whose antivirus blocked the install to the Dolphin executable in Settings (bug report #1001).
 */
export function isWordedInstallError(err: unknown): boolean {
  const message = err instanceof Error ? err.message : typeof err === "string" ? err : "";
  return isDiskSpaceError(err) || WORDED.some((part) => message.includes(part));
}
