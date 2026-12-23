import { withoutIpcPrefix } from "@common/disk_space";
import type { ImportResult } from "@skins/types";

import { SkinsPageMessages as Messages } from "./skins_page.messages";

/** Why an import added nothing, in a line. (What exactly is wrong with a costume is for the launcher's log.) */
export const refusalText = (result: ImportResult) => {
  const r = result.refused[0];
  return !r || r.reason === "noCostume" ? Messages.noCostume() : Messages.cantUse();
};

/** A failed call's message as the page shows it. */
export const errorText = (e: Error) => withoutIpcPrefix(e.message);
