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
      /** The fighter whose mods Install lists (gmCharacterKind); null: every fighter's. */
      kind: null as number | null,
      search: "",
      /** Downloaded's own of both. */
      ownKind: null as number | null,
      ownSearch: "",
      /** A skin just brought in (sha256), which Downloaded has yet to scroll to. */
      reveal: null as string | null,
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
  ownKind: number | null;
  ownSearch: string;
  reveal: string | null;
  sort: ListingSort;
  verifiedOnly: boolean;
  build: string;
  openPacks: string[];
};
