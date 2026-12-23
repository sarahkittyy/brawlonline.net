import type { MusicApi, MusicChange, MusicRow, MusicSong, MusicState } from "@music/types";

/** A small state for the stories and tests, and an api that changes it as ppo-music does. */

const row = (key: string, title: string, odds = 40, on = true): MusicRow => ({ key, title, odds, on });

export const song = (id: string, name: string, over: Partial<MusicSong> = {}): MusicSong => ({
  id,
  name,
  author: "Gooseworx",
  page: `https://gamebanana.com/sounds/${id}`,
  on: true,
  seconds: 124,
  loop: [11.5, 121.8],
  volume: 80,
  size: 4_400_000,
  lastStock: null,
  outline: Array.from({ length: 400 }, (_, i) => 90 + Math.round(120 * Math.abs(Math.sin(i / 23) * Math.cos(i / 7)))),
  addedAt: 1,
  ...over,
});

export const HIP_SHOP = song("a1", "Hip Shop");

export const fixtureState = (): MusicState => ({
  builds: [
    { id: "pplus", name: "Project+" },
    { id: "vbrawl", name: "vBrawl" },
  ],
  build: "pplus",
  custom: true,
  customOff: false,
  stages: [
    {
      id: 1,
      layouts: [
        { keys: [""], list: "Battlefield" },
        { keys: ["L"], list: "Battlefield_L" },
        { keys: ["R"], list: "Battlefield_R" },
      ],
    },
    { id: 2, layouts: [{ keys: [""], list: "Final_Destination" }] },
    { id: 0x21, layouts: [{ keys: [""], list: "Smashville" }] },
  ],
  lists: {
    Battlefield: {
      rows: [
        row("d:26fa", "Battlefield (Brawl)", 20),
        row("f:Battlefield_Melee", "Battlefield (Melee)", 80),
        { ...row("d:26fc", "Hip Shop", 60), song: "a1", was: "Multi-Man Melee 1" },
        row("f:Shin", "Shin Onigashima", 40, false),
      ],
      one: null,
      changed: true,
    },
    Battlefield_L: { rows: [row("f:Battlefield_Melee", "Battlefield (Melee)")], one: null, changed: false },
    Battlefield_R: { rows: [row("d:26fa", "Battlefield (Brawl)")], one: null, changed: false },
    Final_Destination: {
      rows: [row("d:2700", "Final Destination (Brawl)"), row("d:2701", "Final Destination (Melee)")],
      one: "d:2701",
      changed: true,
    },
    Smashville: { rows: [row("d:2744", "K.K. Cruisin'"), row("d:2745", "Smashville")], one: null, changed: false },
    Menu: { rows: [row("d:26f9", "Menu 1"), row("f:Menu", "Menu (Project+)")], one: null, changed: false },
  },
  everywhere: {},
  songs: [HIP_SHOP, song("b2", "Molgera", { author: "Theophany", loop: null, on: false, seconds: 228 })],
  undos: 1,
});

/** The api over `state`; `changes` gets what the page asks for. */
export const fixtureApi = (state: MusicState, changes: MusicChange[] = []): MusicApi => {
  const rowsOf = (lists: string[]) => lists.flatMap((l) => state.lists[l].rows);
  const titleOf = (key: string) =>
    state.songs.find((s) => `c:${s.id}` === key)?.name ??
    rowsOf(Object.keys(state.lists)).find((r) => r.key === key)!.title;
  const change = (c: MusicChange) => {
    changes.push(c);
    if (c.op === "odds") {
      rowsOf(c.lists).forEach((r) => (r.odds = c.odds[r.key] ?? r.odds));
    } else if (c.op === "on") {
      rowsOf(c.lists).forEach((r) => (r.on = r.key === c.key ? c.on : r.on));
    } else if (c.op === "one" || c.op === "add") {
      for (const l of c.lists.map((name) => state.lists[name])) {
        // (A song that one of the lists has not joins it.)
        if (c.key !== null && !l.rows.some((r) => r.key === c.key)) {
          l.rows.push({ ...row(c.key, titleOf(c.key)), added: true });
        }
        l.one = c.op === "one" ? c.key : l.one;
        l.changed = true;
      }
    } else if (c.op === "balance") {
      rowsOf(c.lists).forEach((r) => (r.odds = 40));
      c.lists.forEach((l) => (state.lists[l].one = null));
    } else if (c.op === "customOff") {
      state.customOff = c.off;
    }
    return structuredClone(state);
  };
  return {
    state: async () => structuredClone(state),
    change: async (_, c) => change(c),
    undo: async () => structuredClone(state),
    art: async () => ({ folder: "music/stages/pplus", names: [] }),
    importSongs: async () => ({ added: [], refused: [] }),
    editSong: async () => undefined,
    setLastStock: async () => undefined,
    removeSong: async () => undefined,
    play: async () => ({ file: "music/play/a.wav", seconds: 124, loop: [11.5, 121.8], gain: 1 }),
    listing: async () =>
      Array.from({ length: 12 }, (_, i) => ({
        id: 500 + i,
        name: ["Custom Sonic Victory theme", "Shadow Generations Pack", "Masked Dedede"][i % 3],
        author: "GaMetal",
        page: `https://gamebanana.com/sounds/${500 + i}`,
        preview: i % 3 === 1 ? null : `https://files.gamebanana.com/${i}.mp3`,
        likes: (i * 7) % 11,
        added: 1000 - i,
      })),
    install: async () => ({ added: [], refused: [] }),
    start: async () => true,
    setVolume: async () => undefined,
    stop: async () => undefined,
  };
};
