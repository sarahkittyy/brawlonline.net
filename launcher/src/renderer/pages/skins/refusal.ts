import type { ImportResult } from "@skins/types";

import { SkinsPageMessages as Messages } from "./skins_page.messages";

/** Why an import added nothing, in a line. */
export const refusalText = (result: ImportResult) => {
  const r = result.refused[0];
  return !r || r.reason === "noCostume" ? Messages.noCostume() : r.detail;
};
