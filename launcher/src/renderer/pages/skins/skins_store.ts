import type { ListingSort, ListingSource } from "@skins/types";
import { create } from "zustand";
import { combine } from "zustand/middleware";

import { PPLUS } from "./builds";

/** How long ago Install's mods were added at most. */
export type ListingAge = "any" | "month" | "quarter" | "year";

/** The filters behind Install's Filters button that Clear turns off, none of them on. */
export const NO_FILTERS = { age: "any" as ListingAge, featured: false, hideInstalled: false };
/** Install's filters at first. Mature mods are hidden until the player turns that off; Clear leaves it as it is. */
export const FIRST_FILTERS = { ...NO_FILTERS, hideMature: true };
export type ListingFilters = typeof FIRST_FILTERS;

export type SkinsTab = "characters" | "textures" | "music" | "stages";
/** The Characters tab's: the player's skins, or the ones to install. */
export type CharactersView = "downloaded" | "install";

/** What the Skins page was showing, kept while the launcher runs: another page and back is the same list. */
export const useSkinsView = create(
  combine(
    {
      tab: "characters" as SkinsTab,
      view: "install" as CharactersView,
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
      /** The only site whose mods Install lists; null: every one's. */
      source: null as ListingSource | null,
      ...FIRST_FILTERS,
      /** The game Downloaded's switches and the music are for, and textures are brought in for (`BrawlBuild.id`). */
      build: PPLUS.id,
      /** Downloaded's packs that are open (packs.ts `SkinPack.key`). */
      openPacks: [] as string[],
      /** The mod whose page a link asked for (`ListingItem.id`), until it is open. */
      openMod: null as string | null,
    },
    (set) => ({ show: (next: Partial<SkinsView>) => set(next) }),
  ),
);

type SkinsView = ListingFilters & {
  tab: SkinsTab;
  view: CharactersView;
  kind: number | null;
  search: string;
  ownKind: number | null;
  ownSearch: string;
  reveal: string | null;
  sort: ListingSort;
  verifiedOnly: boolean;
  source: ListingSource | null;
  build: string;
  openPacks: string[];
  openMod: string | null;
};
