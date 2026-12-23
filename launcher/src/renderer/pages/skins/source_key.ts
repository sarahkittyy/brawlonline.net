import type { LibrarySkin } from "@skins/types";

/** What tells the entries of every source apart. */
export const sourceKey = (source: string, id: string | number) => `${source}:${id}`;

/** The entry a skin of the library was installed from; null for a file's or a link's. */
export const entryOf = ({ source }: LibrarySkin) => {
  switch (source.kind) {
    case "gamebanana":
      return sourceKey("gamebanana", source.modId);
    case "brawlMart":
      return sourceKey("brawlMart", `${source.id}/${source.share}`);
    default:
      return null;
  }
};

/** The page a skin of the library is from. */
export const pageOf = ({ source }: LibrarySkin) => ("page" in source ? source.page : null);

/** The library's skins by the entry they were installed from. */
export const byEntry = (skins: LibrarySkin[]) => {
  const out = new Map<string, LibrarySkin[]>();
  for (const skin of skins) {
    const key = entryOf(skin);
    if (key) {
      out.set(key, [...(out.get(key) ?? []), skin]);
    }
  }
  return out;
};
