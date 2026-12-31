import type { ExportAbout, Profile, ProfileOn, ProfilesApi, ProfilesState, SharedProfile } from "@profiles/types";

// Profiles for tests and stories.

export const NOTHING: ProfileOn = { skins: [], textures: [], stages: [], songs: [] };

export const fixtureProfile = (id: string, name: string, on: Partial<ProfileOn> = {}): Profile => {
  const all = { ...NOTHING, ...on };
  return { id, name, on: all, pplus: all };
};

export const SHARED: SharedProfile = {
  name: "Retro set",
  skins: { count: 24, here: 6 },
  textures: { count: 1, here: 0 },
  stages: { count: 5, here: 5 },
  music: { count: 12, here: 0 },
};

export const ABOUT: ExportAbout = {
  skins: { count: 18, own: 3, bytes: 4_200_000 },
  textures: { count: 1, own: 0, bytes: 0 },
  stages: { count: 4, own: 1, bytes: 9_000_000 },
  music: { count: 9, own: 2, bytes: 31_000_000 },
};

/** The launcher's, with its profiles in memory. */
export const fixtureApi = (first: ProfilesState): ProfilesApi => {
  let state = first;
  let made = 0;
  const changed = (now: ProfilesState) => {
    state = now;
    return { state, failed: [] };
  };
  const add = (name: string, on: Partial<ProfileOn>) => {
    const profile = fixtureProfile(`new${++made}`, name, on);
    return changed({ current: profile.id, profiles: [...state.profiles, profile] });
  };
  return {
    state: async () => state,
    async create(from) {
      const like = state.profiles.find((p) => p.id === from);
      return like ? add(`${like.name} (2)`, like.on) : add(`Profile ${state.profiles.length + 1}`, {});
    },
    switchTo: async (id) => changed({ ...state, current: id }),
    rename: async (id, name) =>
      changed({ ...state, profiles: state.profiles.map((p) => (p.id === id ? { ...p, name } : p)) }),
    async remove(id) {
      const profiles = state.profiles.filter((p) => p.id !== id);
      return changed({ current: state.current === id ? profiles[0].id : state.current, profiles });
    },
    exportAbout: async () => ABOUT,
    exportTo: async () => "C:/Downloads/Profile 1.zip",
    look: async () => null,
    importFrom: async (_path, _parts, name) => ({
      state: name ? add(name, {}).state : state,
      failed: [],
      leftOff: [],
      hd: false,
    }),
    cancelImport: async () => undefined,
    onProgress: () => () => undefined,
  };
};
