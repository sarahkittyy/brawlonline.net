import type { ListingItem } from "@skins/types";
import { useEffect, useRef } from "react";

import { useSkinsView } from "./skins_store";

/** Opens the page of the mod a link asked for (`openMod`), over Install. True until it is there. */
export const useOpenMod = (onOpen: (item: ListingItem) => void, onError: (e: Error) => void) => {
  const { openMod, build, show } = useSkinsView();
  const on = useRef({ onOpen, onError });
  on.current = { onOpen, onError };
  useEffect(() => {
    if (openMod === null) {
      return undefined;
    }
    let live = true;
    show({ tab: "characters", view: "install" });
    window.launcher.skins
      .listingItem(openMod)
      // (A stage's marks are its own list's.)
      .then((item) => (item.stage ? window.launcher.stages.listingItem(build, openMod) : item))
      .then((item) => live && on.current.onOpen(item))
      .catch((e: Error) => live && on.current.onError(e))
      .finally(() => live && show({ openMod: null }));
    return () => {
      live = false;
    };
  }, [openMod, build, show]);
  return openMod !== null;
};
