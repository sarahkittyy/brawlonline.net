import type { Profile, ProfileOn, ProfilesChanged, ProfilesState } from "@profiles/types";
import { create } from "zustand";

type Asking = { names: string[]; answer: (remove: boolean) => void };

type Store = {
  state: ProfilesState | null;
  /** Another one is being turned on. */
  switching: boolean;
  /** Something that another profile has on is about to be removed. */
  asking: Asking | null;
};

/** The profiles of the Skins page (docs/design/skin-profiles.md). The one that is on is what its tabs show. */
export const useProfiles = create<Store>(() => ({ state: null, switching: false, asking: null }));

const set = useProfiles.setState;

export const toldProfiles = (state: ProfilesState) => set({ state });

export const loadProfiles = async () => window.launcher.profiles.state().then(toldProfiles, () => undefined);

export const currentProfile = (state: ProfilesState | null): Profile | undefined =>
  state?.profiles.find((p) => p.id === state.current);

/** Runs a change of which one is on; answers what could not be turned on. */
export const switching = async (change: () => Promise<ProfilesChanged>): Promise<string[]> => {
  if (useProfiles.getState().switching) {
    return [];
  }
  set({ switching: true });
  try {
    const { state, failed } = await change();
    set({ state });
    return failed;
  } finally {
    set({ switching: false });
  }
};

/** The other profiles that have some of `ids` on. */
export const othersWith = (state: ProfilesState | null, kind: keyof ProfileOn, ids: string[]): Profile[] =>
  (state?.profiles ?? []).filter((p) => p.id !== state?.current && p.on[kind].some((id) => ids.includes(id)));

/** Whether `ids` may be removed: asks when another profile has some of them on. */
export const mayRemove = async (kind: keyof ProfileOn, ids: string[]): Promise<boolean> => {
  const names = othersWith(useProfiles.getState().state, kind, ids).map((p) => p.name);
  if (names.length === 0) {
    return true;
  }
  return new Promise((resolve) => {
    const answer = (remove: boolean) => {
      set({ asking: null });
      resolve(remove);
    };
    set({ asking: { names, answer } });
  });
};

/** `name`, or with a number after it when a profile is called that, as the launcher names it (store.rs `free`). */
export const freeName = (name: string, state: ProfilesState | null) => {
  const taken = new Set(state?.profiles.map((p) => p.name.toLowerCase()));
  if (!taken.has(name.toLowerCase())) {
    return name;
  }
  const base = name.replace(/(.) \(\d+\)$/, "$1");
  for (let n = 2; ; n++) {
    const after = ` (${n})`;
    const free = `${base.slice(0, 60 - after.length).trimEnd()}${after}`;
    if (!taken.has(free.toLowerCase())) {
      return free;
    }
  }
};
