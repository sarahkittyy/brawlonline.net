import type { LibrarySkin } from "@skins/types";
import { skinOnline, skinUsable } from "@skins/types";
import { useCallback, useEffect, useState } from "react";

import { PPLUS } from "./builds";

type InBuild = { build: string; online: Record<string, boolean>; places: Record<string, number> };

const NONE: Record<string, number> = {};

/**
 * `isOffline`: whether a skin plays offline only in the build: a skin of Project+'s has that from its checks; in another build it
 * is up to the costume it replaces there, or would. (No until it is known.) `places`: how many costumes of that build
 * each skin may replace.
 */
export const useInBuild = (skins: LibrarySkin[], build: string) => {
  const [known, setKnown] = useState<InBuild>({ build: "", online: {}, places: {} });
  useEffect(() => {
    if (build === PPLUS.id) {
      return undefined;
    }
    let live = true;
    window.launcher.skins
      .buildOnline(build)
      .then((of) => live && setKnown({ build, ...of }))
      .catch(() => live && setKnown({ build, online: {}, places: {} }));
    return () => {
      live = false;
    };
  }, [skins, build]);
  const isOffline = useCallback(
    (skin: LibrarySkin) =>
      build === PPLUS.id
        ? skinUsable(skin) && skin.checks.verdict !== undefined && !skinOnline(skin)
        : known.build === build && known.online[skin.sha256] === false,
    [build, known],
  );
  return { isOffline, places: known.build === build ? known.places : NONE };
};
