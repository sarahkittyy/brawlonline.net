import type { ListingSort, ListingSource } from "@skins/types";
import { create } from "zustand";
import { combine } from "zustand/middleware";

import { PPLUS } from "./builds";

export type SkinsTab = "install" | "downloaded" | "textures";

/** What the Skins page was showing, kept while the launcher runs: another page and back is the same list. */
export const useSkinsView = create(
  combine(
    {
      tab: "install" as SkinsTab,
      /** The fighter whose skins show (gmCharacterKind); null: every fighter's. */
      kind: null as number | null,
      search: "",
      source: "gamebanana" as ListingSource,
      sort: "popular" as ListingSort,
      /** Only the mods our own check passed, when there is a list of them for the source. */
      verifiedOnly: true,
      /** The game Downloaded's switches are for (`BrawlBuild.id`). */
      build: PPLUS.id,
    },
    (set) => ({ show: (next: Partial<SkinsView>) => set(next) }),
  ),
);

type SkinsView = {
  tab: SkinsTab;
  kind: number | null;
  search: string;
  source: ListingSource;
  sort: ListingSort;
  verifiedOnly: boolean;
  build: string;
};
