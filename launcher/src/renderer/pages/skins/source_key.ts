import type { LibrarySkin, ListingSource } from "@skins/types";

/** What tells the entries of every source apart. */
export const sourceKey = (source: string, id: string | number) => `${source}:${id}`;

/** The mod (`ListingItem`) a skin of the library was installed from; null for a file's or a link's. */
export const modOf = ({ source }: LibrarySkin): { source: ListingSource; id: string } | null => {
  if (source.kind === "gamebanana") {
    return { source: "gamebanana", id: String(source.modId) };
  }
  // (Our own server's are links, which launchers from before it can read too.)
  const own = source.kind === "url" && /^https?:\/\/[^/]+\/v1\/mods\/([1-9]\d*)\//.exec(source.url);
  return own ? { source: "brawlonline", id: `bo${own[1]}` } : null;
};

/** The entry (`sourceKey`) it was installed from, likewise. */
export const entryOf = (skin: LibrarySkin) => {
  const mod = modOf(skin);
  return mod && sourceKey(mod.source, mod.id);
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
