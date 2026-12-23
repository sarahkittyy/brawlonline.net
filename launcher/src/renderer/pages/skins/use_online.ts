import type { LibrarySkin } from "@skins/types";
import { skinOnline, skinUsable } from "@skins/types";
import { useCallback, useEffect, useState } from "react";

import { PPLUS } from "./builds";

/**
 * Whether a skin plays offline only in the build: a skin of Project+'s has that from its checks; in another build it
 * is up to the costume it replaces there, or would. (No until it is known.)
 */
export const useOfflineOnly = (skins: LibrarySkin[], build: string) => {
  const [known, setKnown] = useState<{ build: string; online: Record<string, boolean> }>({ build: "", online: {} });
  useEffect(() => {
    if (build === PPLUS.id) {
      return undefined;
    }
    let live = true;
    window.launcher.skins
      .buildOnline(build)
      .then((online) => live && setKnown({ build, online }))
      .catch(() => live && setKnown({ build, online: {} }));
    return () => {
      live = false;
    };
  }, [skins, build]);
  return useCallback(
    (skin: LibrarySkin) =>
      build === PPLUS.id
        ? skinUsable(skin) && skin.checks.verdict !== undefined && !skinOnline(skin)
        : known.build === build && known.online[skin.sha256] === false,
    [build, known],
  );
};
