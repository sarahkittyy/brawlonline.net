import type { ListingItem } from "@skins/types";
import { useEffect } from "react";
import { create } from "zustand";

import { sourceKey } from "./source_key";

/** How much of each entry is downloaded and checked (0..1), by `sourceKey`. */
const useProgress = create(() => ({} as Record<string, number | undefined>));

/** Keeps what the entries' progress is, while the page is open. */
export const useListingProgressEvents = () =>
  useEffect(
    () =>
      window.launcher.skins.onListingProgress((source, id, progress) =>
        useProgress.setState({ [sourceKey(source, id)]: progress ?? undefined }),
      ),
    [],
  );

export const useListingProgress = (item: ListingItem) => useProgress((all) => all[sourceKey(item.source, item.id)]);
