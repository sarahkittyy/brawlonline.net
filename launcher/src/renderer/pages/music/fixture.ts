import type {
  MusicApi,
  MusicChange,
  MusicPlaylist,
  MusicPlaylistChange,
  MusicRow,
  MusicSong,
  MusicState,
} from "@music/types";

import { builtInSongs, keyInPlaylist } from "./music_store";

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
    { id: "cobalt-x", name: "Cobalt" },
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
      playlists: [],
    },
    Battlefield_L: {
      rows: [row("f:Battlefield_Melee", "Battlefield (Melee)")],
      one: null,
      changed: false,
      playlists: [],
    },
    Battlefield_R: { rows: [row("d:26fa", "Battlefield (Brawl)")], one: null, changed: false, playlists: [] },
    Final_Destination: {
      rows: [row("d:2700", "Final Destination (Brawl)"), row("d:2701", "Final Destination (Melee)")],
      one: "d:2701",
      changed: true,
      playlists: [],
    },
    Smashville: {
      rows: [row("d:2744", "K.K. Cruisin'"), row("d:2745", "Smashville")],
      one: null,
      changed: false,
      playlists: [],
    },
    Menu: {
      rows: [row("d:26f9", "Menu 1"), row("f:Menu", "Menu (Project+)")],
      one: null,
      changed: false,
      playlists: [],
    },
    Waiting_Room: {
      rows: [row("d:26ff", "Online Training Room"), row("d:270d", "Coin Launcher", 40, false)],
      one: null,
      changed: false,
      playlists: [],
    },
  },
  everywhere: {},
  songs: [HIP_SHOP, song("b2", "Molgera", { author: "Theophany", loop: null, on: false, seconds: 228 })],
  playlists: [{ id: "p1", name: "Calm", songs: ["a1"] }],
  undos: 1,
});

/** Another game's music: a song on its card that Project+ has as well, and two that it has not. */
const otherGame = (): MusicState => ({
  ...fixtureState(),
  build: "cobalt-x",
  stages: [],
  lists: {
    Menu: {
      rows: [
        row("d:26f9", "Menu 1"),
        row("f:Menu", "Menu (Project+)"),
        row("f:Rooftop", "Rooftop Run"),
        row("f:Sky", "Sky Sanctuary"),
      ],
      one: null,
      changed: false,
      playlists: [],
    },
  },
});

/** The api over `state`; `changes` and `playlistChanges` get what the page asks for. */
export const fixtureApi = (
  state: MusicState,
  changes: MusicChange[] = [],
  playlistChanges: MusicPlaylistChange[] = [],
): MusicApi => {
  const rowsOf = (lists: string[]) => lists.flatMap((l) => state.lists[l].rows);
  const titleOf = (key: string) =>
    state.songs.find((s) => `c:${s.id}` === key)?.name ??
    rowsOf(Object.keys(state.lists)).find((r) => r.key === key)!.title;
  // The rows that lists have for their playlists, which play instead of the others.
  const without = new Map<string, boolean>();
  const follow = () => {
    for (const [name, l] of Object.entries(state.lists)) {
      l.rows = l.rows.filter((r) => !r.playlist);
      const songs = state.playlists.filter((p) => l.playlists.includes(p.id)).flatMap((p) => p.songs);
      for (const r of l.rows) {
        const id = `${name} ${r.key}`;
        const was = without.get(id) ?? r.on;
        without.set(id, was);
        r.on = songs.length > 0 ? songs.some((s) => r.key === keyInPlaylist(s)) : was;
      }
      for (const p of state.playlists.filter((x) => l.playlists.includes(x.id))) {
        for (const key of p.songs.map(keyInPlaylist).filter((k) => !l.rows.some((r) => r.key === k))) {
          const song = key.startsWith("c:") ? { song: key.slice(2) } : {};
          l.rows.push({ ...row(key, titleOf(key)), ...song, added: true, playlist: p.id });
        }
      }
    }
  };
  const changePlaylist = (c: MusicPlaylistChange): MusicPlaylist => {
    playlistChanges.push(c);
    if (c.op === "create") {
      state.playlists.push({ id: `p${state.playlists.length + 1}`, name: c.name, songs: [...c.songs] });
      return structuredClone(state.playlists[state.playlists.length - 1]);
    }
    const list = state.playlists.find((p) => p.id === c.id)!;
    if (c.op === "rename") {
      list.name = c.name;
    } else if (c.op === "add") {
      list.songs = [...new Set([...list.songs, ...c.songs])];
    } else if (c.op === "take") {
      list.songs = list.songs.filter((s) => !c.songs.includes(s));
    } else {
      state.playlists = state.playlists.filter((p) => p !== list);
    }
    follow();
    return structuredClone(list);
  };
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
    } else if (c.op === "playlist") {
      for (const l of c.lists.map((name) => state.lists[name])) {
        l.playlists = [...l.playlists.filter((id) => id !== c.id), ...(c.on ? [c.id] : [])];
      }
      follow();
    }
    return structuredClone(state);
  };
  return {
    state: async (build) => (build === "cobalt-x" ? otherGame() : structuredClone(state)),
    change: async (_, c) => change(c),
    undo: async () => structuredClone(state),
    art: async () => ({ folder: "music/stages/pplus", names: [] }),
    importSongs: async () => ({ added: [], refused: [] }),
    takeSong: async (build, key) => {
      const title = [...builtInSongs(otherGame().lists)].find(([k]) => k === key)![1];
      const taken = song(`${build}-${title}`, title, { author: "" });
      state.songs.push(taken);
      return taken;
    },
    onAdded: () => () => undefined,
    editSong: async () => undefined,
    setLastStock: async () => undefined,
    removeSong: async () => undefined,
    changePlaylist: async (c) => changePlaylist(c),
    play: async (what) => ({
      file: "music/play/a.wav",
      seconds: 124,
      loop: "whole" in what ? null : [11.5, 121.8],
      gain: 1,
    }),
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
