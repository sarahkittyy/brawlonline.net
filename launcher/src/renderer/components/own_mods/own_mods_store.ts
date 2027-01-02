import type { OwnMod, OwnModEdit } from "@accounts/types";
import type { ListingItem } from "@skins/types";
import { create } from "zustand";

import { useAccount } from "@/lib/hooks/use_account";

/** The id our mod has in the Install list (ppo-skins own_mods.rs). */
export const listingId = (id: number) => `bo${id}`;

/** The number of the mod an Install entry's id is of; null for another site's. */
export const ownNumber = (id: string) => (/^bo[1-9]\d*$/.test(id) ? Number(id.slice(2)) : null);

type State = {
  /** All of them, the hidden ones too, the newest first; null until they are asked for. */
  mods: OwnMod[] | null;
  /** Counts the changes made here: the Install list asks again at each. */
  changes: number;
  /** The one changed last, as the Install list has it now; null for one that is hidden or gone. */
  edited: ListingItem | null;
  /** The form that is open: a mod's, or a new one's. */
  form: { mod: OwnMod | null } | null;
};

/** The mods on our own server, as an admin sees and changes them (docs/design/own-mods.md). */
export const useOwnMods = create<State>(() => ({ mods: null, changes: 0, edited: null, form: null }));

const uid = () => {
  const user = useAccount.getState().user;
  if (!user) {
    throw new Error("Not logged in");
  }
  return user.uid;
};

export const loadOwnMods = async () => useOwnMods.setState({ mods: await window.launcher.accounts.adminMods(uid()) });

/** What the launcher has of them is old: it asks for the list again before the Install list does. */
const changed = async (id: number, mods: (was: OwnMod[]) => OwnMod[]) => {
  // (A mod that is hidden or gone is not in the list any more, which this asks for all the same.)
  const edited = await window.launcher.skins.listingItem(listingId(id)).catch(() => null);
  useOwnMods.setState((was) => ({ mods: was.mods && mods(was.mods), changes: was.changes + 1, edited }));
};

/** Puts a mod on the server (`id` null), or changes what `edit` has of it. */
export const saveOwnMod = async (id: number | null, edit: OwnModEdit) => {
  const mod = await window.launcher.accounts.adminSaveMod(uid(), id, edit);
  await changed(mod.id, (was) => (id === null ? [mod, ...was] : was.map((m) => (m.id === id ? mod : m))));
  return mod;
};

export const deleteOwnMod = async (id: number) => {
  await window.launcher.accounts.adminDeleteMod(uid(), id);
  await changed(id, (was) => was.filter((m) => m.id !== id));
};

/** Puts a file of this machine there, for a mod to have. */
export const uploadOwnFile = (path: string) => window.launcher.accounts.adminUploadModFile(uid(), path);
