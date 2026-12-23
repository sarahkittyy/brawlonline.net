import type { ListingSort } from "@skins/types";
import { create } from "zustand";
import { combine } from "zustand/middleware";

import { PPLUS } from "./builds";

export type SkinsTab = "install" | "downloaded" | "textures" | "music";

/** What the Skins page was showing, kept while the launcher runs: another page and back is the same list. */
export const useSkinsView = create(
  combine(
    {
      tab: "install" as SkinsTab,
      /** The fighter whose skins show (gmCharacterKind); null: every fighter's. */
      kind: null as number | null,
      search: "",
      sort: "popular" as ListingSort,
      /** Only the mods our own check passed, when there is a list of them. */
      verifiedOnly: true,
      /** The game Downloaded's switches and the music are for, and textures are brought in for (`BrawlBuild.id`). */
      build: PPLUS.id,
      /** Downloaded's packs that are open (packs.ts `SkinPack.key`). */
      openPacks: [] as string[],
    },
    (set) => ({ show: (next: Partial<SkinsView>) => set(next) }),
  ),
);

type SkinsView = {
  tab: SkinsTab;
  kind: number | null;
  search: string;
  sort: ListingSort;
  verifiedOnly: boolean;
  build: string;
  openPacks: string[];
};
