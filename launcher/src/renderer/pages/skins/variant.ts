/** A pack's skins are named "Mod (Gold)": the mod's name, and what tells this one apart (null: it is the only one). */
export const splitName = (name: string): { mod: string; variant: string | null } => {
  const at = name.lastIndexOf(" (");
  return at > 0 && name.endsWith(")")
    ? { mod: name.slice(0, at), variant: name.slice(at + 2, -1) }
    : { mod: name, variant: null };
};

/** What finds all of `skins` in the list by fighter: the mod's name, when they are one mod's of several fighters. */
export const packSearch = (skins: { name: string; kind: number }[]): string => {
  const mods = new Set(skins.map((s) => splitName(s.name).mod));
  return mods.size === 1 && new Set(skins.map((s) => s.kind)).size > 1 ? [...mods][0] : "";
};
