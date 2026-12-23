/** A pack's skins are named "Mod (Gold)": the mod's name, and what tells this one apart (null: it is the only one). */
export const splitName = (name: string): { mod: string; variant: string | null } => {
  const at = name.lastIndexOf(" (");
  return at > 0 && name.endsWith(")")
    ? { mod: name.slice(0, at), variant: name.slice(at + 2, -1) }
    : { mod: name, variant: null };
};
