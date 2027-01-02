import type { LibrarySkin } from "@skins/types";

import { entryOf } from "./source_key";
import { splitName } from "./variant";

/** The skins a fighter got from one download: one entry of the Downloaded list, which opens to show them. */
export type SkinPack = { key: string; name: string; skins: LibrarySkin[] };

/** A line of the list: a pack, or a skin (`of`: the open pack it is in). */
export type PackLine = { pack: SkinPack; open: boolean } | { skin: LibrarySkin; of?: SkinPack };

/** What the skins of one download share; null: the skin came by itself. */
const downloadOf = (skin: LibrarySkin) => {
  const { source, name } = skin;
  const entry = entryOf(skin);
  if (entry) {
    return entry;
  }
  if (source.kind === "url") {
    return `url:${source.url}`;
  }
  // (Of a file only the name is known: a pack's skins are "Mod (Gold)", "Mod (Red)".)
  const { mod, variant } = splitName(name);
  return variant === null ? null : `file:${mod}`;
};

/** The mod's name in its skins' ("Mod (Gold)"). One of them may be called just that, brackets of its own and all. */
const packName = (skins: LibrarySkin[]) =>
  skins.map((s) => splitName(s.name).mod).reduce((a, b) => (b.length > a.length ? b : a));

/** What tells a skin apart in its pack: "Gold"; its whole name when that is all there is. */
export const nameInPack = ({ name }: LibrarySkin, pack: SkinPack) =>
  name.startsWith(`${pack.name} (`) && name.endsWith(")") ? name.slice(pack.name.length + 2, -1) : name;

/** The skins in their order, those of one download and fighter as a pack where the first of them is. */
export const packLines = (skins: LibrarySkin[], open: ReadonlySet<string>): PackLine[] => {
  const packs = new Map<string, LibrarySkin[]>();
  for (const skin of skins) {
    const download = downloadOf(skin);
    const key = download === null ? skin.sha256 : `${skin.kind}:${download}`;
    packs.set(key, [...(packs.get(key) ?? []), skin]);
  }
  return [...packs].flatMap(([key, of]): PackLine[] => {
    if (of.length === 1) {
      return [{ skin: of[0] }];
    }
    const pack = { key, name: packName(of), skins: of };
    return open.has(key) ? [{ pack, open: true }, ...of.map((skin) => ({ skin, of: pack }))] : [{ pack, open: false }];
  });
};
