import type { ListingSort, ListingSource } from "@skins/types";
import { create } from "zustand";
import { combine } from "zustand/middleware";

import { PPLUS } from "./builds";
import { SOURCES } from "./source_picker";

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

const SOURCES_KEY = "SKINS_SITES";

/** The sites Install's list was narrowed to, also before the launcher was last closed. */
const savedSources = (): ListingSource[] => {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(SOURCES_KEY) ?? "[]");
    return Array.isArray(saved) ? SOURCES.map((s) => s.id).filter((id) => saved.includes(id)) : [];
  } catch {
    return [];
  }
};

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
      /** The sites whose mods Install lists; none: every one's. Kept on this computer. */
      sources: savedSources(),
      ...FIRST_FILTERS,
      /** The game Downloaded's switches and the music are for, and textures are brought in for (`BrawlBuild.id`). */
      build: PPLUS.id,
      /** Downloaded's packs that are open (packs.ts `SkinPack.key`). */
      openPacks: [] as string[],
      /** The mod whose page a link asked for (`ListingItem.id`), until it is open. */
      openMod: null as string | null,
    },
    (set) => ({
      show: (next: Partial<SkinsView>) => {
        if (next.sources) {
          try {
            localStorage.setItem(SOURCES_KEY, JSON.stringify(next.sources));
          } catch {
            // Ignore storage errors: every site's next launch.
          }
        }
        set(next);
      },
    }),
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
  sources: ListingSource[];
  build: string;
  openPacks: string[];
  openMod: string | null;
};
