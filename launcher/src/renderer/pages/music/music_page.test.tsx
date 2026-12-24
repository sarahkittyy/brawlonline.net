import type { MusicChange, MusicPlaylistChange } from "@music/types";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useSkinsView } from "../skins/skins_store";
import { fixtureApi, fixtureState, HIP_SHOP } from "./fixture";
import { MusicPage } from "./music_page";
import { oddsForOrder, playing, songsCame, useMusic } from "./music_store";
import { looped, playerPosition, usePlayer } from "./player";
import { together } from "./stage_view";
import { isStage, listsOf, placesOf } from "./stages";

let changes: MusicChange[] = [];
let listChanges: MusicPlaylistChange[] = [];
const fresh = useMusic.getState();
const freshPage = useSkinsView.getState();

beforeEach(() => {
  changes = [];
  listChanges = [];
  localStorage.clear();
  useMusic.setState(fresh, true);
  useSkinsView.setState(freshPage, true);
  (window as any).launcher = {
    music: fixtureApi(fixtureState(), changes, listChanges),
    utils: { getFilePath: (f: File) => `C:/songs/${f.name}` },
    shell: { openExternal: vi.fn() },
  };
});
afterEach(cleanup);

const rowsShown = () => screen.getAllByTestId(/^music-row-/).map((r) => r.dataset.testid!.slice(10));

const openBattlefield = async () => {
  render(<MusicPage />);
  fireEvent.click(await screen.findByTestId("music-stage-1"));
  await screen.findByTestId("music-stage");
};

describe("the stages of a build", () => {
  const names = (build: string) => placesOf({ ...fixtureState(), build }, "Menu", "Waiting room").map((p) => p.name);

  it("have that build's own names", () => {
    const at7 = [{ id: 7, layouts: [{ keys: [""], list: "Smashville" }] }];
    const name = (build: string) => placesOf({ ...fixtureState(), build, stages: at7 }, "Menu", "Waiting room")[0].name;
    expect(name("pplus")).toBe("Kongo Jungle");
    expect(name("cobalt-x")).toBe("Dive to the Heart");
    for (const build of ["vbrawl", "rex", "rex-raturdays-te", "combo-mode"]) {
      expect(names(build)).toContain("Battlefield");
    }
  });

  it("have their lists' names in a build whose stage select is not known", () => {
    expect(names("a-new-mod").slice(0, 2)).toEqual(["Battlefield", "Final Destination"]);
  });
});

it("shows the songs of an import as they come, before it is done", async () => {
  const api = window.launcher.music;
  let came: (id: string) => void = () => undefined;
  api.onAdded = (handle) => {
    came = handle;
    return () => undefined;
  };
  const state = { ...fixtureState(), songs: [] as ReturnType<typeof fixtureState>["songs"] };
  api.state = vi.fn(async () => structuredClone(state));
  useMusic.setState({ view: "songs" });
  render(<MusicPage />);
  await waitFor(() => expect(useMusic.getState().state).not.toBeNull());
  const [song] = fixtureState().songs;
  state.songs.push(song);
  came(song.id);
  expect((await screen.findAllByText(song.name)).length).toBeGreaterThan(0);
});

describe("the odds an order needs", () => {
  const rows = (...odds: number[]) => odds.map((o, i) => ({ key: `${i}`, title: "", odds: o, on: true }));
  const order = (r: ReturnType<typeof rows>, odds: Record<string, number>) =>
    [...r].sort((a, b) => (odds[b.key] ?? b.odds) - (odds[a.key] ?? a.odds)).map((x) => x.key);

  it("puts a song between its new neighbours and leaves the others", () => {
    expect(oddsForOrder(rows(80, 60, 20), ["0", "2", "1"], "2")).toEqual({ "2": 70 });
  });

  it("gives any order, from any odds, within 1 to 100", () => {
    for (const odds of [
      [40, 40, 40, 40],
      [1, 1, 1, 1],
      [100, 100, 100, 100],
      [100, 60, 2, 1],
    ]) {
      const r = rows(...odds);
      for (let from = 0; from < 4; from++) {
        for (let to = 0; to < 4; to++) {
          const keys = r.map((x) => x.key).filter((k) => k !== `${from}`);
          keys.splice(to, 0, `${from}`);
          const got = oddsForOrder(r, keys, `${from}`);
          expect(order(r, got)).toEqual(keys);
          expect(Object.values(got).every((o) => o >= 1 && o <= 100 && Number.isInteger(o))).toBe(true);
        }
      }
    }
  });
});

it("a loop goes on at its start", () => {
  expect(looped(5, [10, 30], 40)).toBe(5);
  expect(looped(35, [10, 30], 40)).toBe(15);
  expect(looped(50, null, 40)).toBe(40);
});

it("the chances of several layouts are their mean", () => {
  const state = fixtureState();
  expect(playing(state.lists.Battlefield.rows, null)[0].chance).toBeCloseTo(0.5);
  const { rows, one } = together(state, ["Battlefield", "Battlefield_L", "Battlefield_R"]);
  expect(one).toBeNull();
  expect(rows.map((r) => [r.row.key, Math.round(r.chance * 1000)])).toEqual([
    ["f:Battlefield_Melee", 500],
    ["d:26fa", 375],
    ["d:26fc", 125],
    ["f:Shin", 0],
  ]);
});

describe("the Music tab", () => {
  it("lists the stages, and a song's name finds its own", async () => {
    render(<MusicPage />);
    expect(await screen.findByTestId("music-stage-1")).toBeTruthy();
    // One track is named on its card.
    expect(within(screen.getByTestId("music-stage-2")).getByText("Final Destination (Melee)")).toBeTruthy();
    fireEvent.change(screen.getByPlaceholderText("Search"), { target: { value: "cruisin" } });
    expect(screen.queryByTestId("music-stage-1")).toBeNull();
    expect(screen.getByTestId("music-stage-33")).toBeTruthy();
  });

  // (Every layout of every stage, not the menus or the waiting room.)
  const everyList = () => listsOf(placesOf(fixtureState(), "Menu", "Waiting room").filter(isStage));
  const bulk = (name: string) => within(screen.getByTestId("music-bulk")).getByRole("button", { name });
  const pickSong = async (name: string) => {
    fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  };

  it("adds a song to every stage at once", async () => {
    render(<MusicPage />);
    await screen.findByTestId("music-stage-1");
    expect(within(screen.getByTestId("music-bulk")).queryByRole("button")).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "All" }));
    expect(screen.getByTestId("music-ticked").textContent).toBe("3");
    fireEvent.click(bulk("Add"));
    await pickSong("Smashville");
    const lists = everyList();
    expect([...lists].sort()).toEqual([
      "Battlefield",
      "Battlefield_L",
      "Battlefield_R",
      "Final_Destination",
      "Smashville",
    ]);
    expect(changes).toEqual([{ op: "add", lists, key: "d:2745" }]);
  });

  it("ticks stages by their cards, several with Shift, and adds a song to those", async () => {
    render(<MusicPage />);
    const card = (id: number) => screen.getByTestId(`music-stage-${id}`);
    await screen.findByTestId("music-stage-1");
    fireEvent.click(within(card(1)).getByRole("checkbox"));
    // With one ticked, a click on a card ticks it and opens nothing; its name does the same, once.
    fireEvent.click(within(card(2)).getByRole("button", { name: /Final Destination/ }));
    expect(screen.queryByTestId("music-stage")).toBeNull();
    expect(screen.getByTestId("music-ticked").textContent).toBe("2");
    fireEvent.click(card(2));
    fireEvent.click(card(1));
    expect(screen.queryByTestId("music-ticked")).toBeNull();
    const cards = screen.getAllByTestId(/^music-stage-\d+$/);
    fireEvent.click(within(cards[0]).getByRole("checkbox"));
    fireEvent.click(cards[2], { shiftKey: true });
    expect(screen.getByTestId("music-ticked").textContent).toBe("3");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("music-ticked")).toBeNull();
    // Those a search leaves.
    fireEvent.change(screen.getByPlaceholderText("Search"), {
      target: { value: "cruisin" },
    });
    fireEvent.click(screen.getByRole("checkbox", { name: "All" }));
    fireEvent.click(bulk("Add"));
    await pickSong("Molgera");
    expect(changes).toEqual([{ op: "add", lists: ["Smashville"], key: "c:b2" }]);
  });

  it("the waiting room has a card, with songs of its own", async () => {
    render(<MusicPage />);
    fireEvent.click(await screen.findByTestId("music-stage-Waiting_Room"));
    await screen.findByTestId("music-stage");
    expect(screen.getByRole("heading", { name: "Waiting room" })).toBeTruthy();
    fireEvent.click(screen.getByRole("checkbox", { name: "Coin Launcher" }));
    await waitFor(() => expect(changes).toEqual([{ op: "on", lists: ["Waiting_Room"], key: "d:270d", on: true }]));
  });

  it("hovering a stage lists what plays with its chance", async () => {
    render(<MusicPage />);
    const card = await screen.findByTestId("music-stage-1");
    fireEvent.mouseEnter(card);
    expect(within(card).getByText("50%")).toBeTruthy();
    expect(within(card).queryByText("Shin Onigashima")).toBeNull();
  });

  it("sorts a stage's songs by their odds; moving one changes them", async () => {
    await openBattlefield();
    expect(rowsShown()).toEqual(["f:Battlefield_Melee", "d:26fc", "d:26fa", "f:Shin"]);
    const row = screen.getByTestId("music-row-d:26fa");
    fireEvent.keyDown(within(row).getByRole("button", { name: "Battlefield (Brawl)" }), { key: "ArrowUp" });
    await waitFor(() => expect(rowsShown()).toEqual(["f:Battlefield_Melee", "d:26fa", "d:26fc", "f:Shin"]));
    expect(changes).toEqual([{ op: "odds", lists: ["Battlefield"], odds: { "d:26fa": 70 } }]);
    expect(screen.getByText("Changes play from the next game start.")).toBeTruthy();
  });

  it("One track picks one song, for every layout at once under All", async () => {
    await openBattlefield();
    fireEvent.click(screen.getByRole("tab", { name: "All" }));
    fireEvent.click(screen.getByRole("button", { name: "One track" }));
    const lists = ["Battlefield", "Battlefield_L", "Battlefield_R"];
    await waitFor(() => expect(changes).toEqual([{ op: "one", lists, key: "f:Battlefield_Melee" }]));
    fireEvent.click(await screen.findByRole("radio", { name: "Hip Shop" }));
    await waitFor(() => expect(changes[1]).toEqual({ op: "one", lists, key: "d:26fc" }));
  });

  it("replaces a song just here or everywhere", async () => {
    await openBattlefield();
    for (const everywhere of [false, true]) {
      fireEvent.click(screen.getByRole("button", { name: "More: Battlefield (Melee)" }));
      fireEvent.click(await screen.findByRole("menuitem", { name: "Replace" }));
      const dialog = await screen.findByRole("dialog");
      if (everywhere) {
        fireEvent.click(within(dialog).getByRole("button", { name: "Everywhere" }));
      }
      // (Only the player's own songs can replace one.)
      expect(within(dialog).queryByText("Smashville")).toBeNull();
      fireEvent.click(within(dialog).getByRole("button", { name: "Molgera" }));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    }
    expect(changes).toEqual([
      { op: "replace", lists: ["Battlefield"], key: "f:Battlefield_Melee", song: "b2" },
      { op: "replaceEverywhere", key: "f:Battlefield_Melee", song: "b2" },
    ]);
  });

  it("an own song's page puts it on a stage with all its layouts", async () => {
    render(<MusicPage />);
    await screen.findByTestId("music-stage-1");
    fireEvent.click(screen.getByRole("button", { name: "Songs" }));
    fireEvent.click(within(screen.getByTestId("music-song-b2")).getByText("Molgera"));
    fireEvent.click(within(await screen.findByTestId("music-song-page")).getByRole("button", { name: "Battlefield" }));
    await waitFor(() =>
      expect(changes).toEqual([{ op: "add", lists: ["Battlefield", "Battlefield_L", "Battlefield_R"], key: "c:b2" }]),
    );
  });

  it("an own song's page puts it on every stage", async () => {
    render(<MusicPage />);
    await screen.findByTestId("music-stage-1");
    useMusic.setState({ view: "songs", song: "b2" });
    fireEvent.click(within(await screen.findByTestId("music-song-page")).getByRole("checkbox", { name: "All" }));
    await waitFor(() => expect(changes).toEqual([{ op: "add", lists: everyList(), key: "c:b2" }]));
  });

  const menu = () => screen.findByTestId("music-playlist-menu");
  const view = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

  it("puts a song in several playlists from its row, and in a new one", async () => {
    render(<MusicPage />);
    await screen.findByTestId("music-stage-1");
    view("Songs");
    fireEvent.click(screen.getByRole("button", { name: "Playlists: Molgera" }));
    const calm = () => screen.getByRole<HTMLInputElement>("checkbox", { name: "Calm" });
    await menu();
    expect(calm().checked).toBe(false);
    fireEvent.click(calm());
    await waitFor(() => expect(calm().checked).toBe(true));
    // It stays open for the next one, which has a name to begin with.
    fireEvent.click(screen.getByRole("button", { name: "New playlist" }));
    const name = screen.getByRole<HTMLInputElement>("textbox", { name: "New playlist" });
    expect(name.value).toBe("Playlist 2");
    fireEvent.change(name, { target: { value: "Fast" } });
    fireEvent.keyDown(name, { key: "Enter" });
    await waitFor(() => expect(screen.getByRole<HTMLInputElement>("checkbox", { name: "Fast" }).checked).toBe(true));
    fireEvent.click(calm());
    await waitFor(() => expect(calm().checked).toBe(false));
    expect(listChanges).toEqual([
      { op: "add", id: "p1", songs: ["b2"] },
      { op: "create", name: "Fast", songs: ["b2"] },
      { op: "take", id: "p1", songs: ["b2"] },
    ]);
    // No stage plays any of them, so nothing changed in the game.
    expect(useMusic.getState().pending).toBe(false);
  });

  it("puts a playlist on the ticked stages, and takes it off them", async () => {
    render(<MusicPage />);
    await screen.findByTestId("music-stage-1");
    fireEvent.click(screen.getByRole("checkbox", { name: "All" }));
    fireEvent.click(bulk("Playlists"));
    await menu();
    const calm = () => screen.getByRole<HTMLInputElement>("checkbox", { name: "Calm" });
    fireEvent.click(calm());
    await waitFor(() => expect(calm().checked).toBe(true));
    // Escape closes the menu and leaves the stages ticked.
    fireEvent.keyDown(await menu(), { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("music-playlist-menu")).toBeNull());
    expect(screen.getByTestId("music-ticked").textContent).toBe("3");
    fireEvent.click(bulk("Playlists"));
    await menu();
    fireEvent.click(calm());
    const lists = everyList();
    await waitFor(() =>
      expect(changes).toEqual([
        { op: "playlist", lists, id: "p1", on: true },
        { op: "playlist", lists, id: "p1", on: false },
      ]),
    );
  });

  it("a stage names the playlist its songs are there for, and one made there opens", async () => {
    render(<MusicPage />);
    fireEvent.click(await screen.findByTestId("music-stage-33"));
    fireEvent.click(await screen.findByTestId("music-stage-playlists"));
    await menu();
    fireEvent.click(screen.getByRole("checkbox", { name: "Calm" }));
    const row = await screen.findByTestId("music-row-c:a1");
    expect(within(row).getByText("Calm")).toBeTruthy();
    // (Instead of the stage's own.)
    expect(screen.getByRole<HTMLInputElement>("checkbox", { name: "Smashville", hidden: true }).checked).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "New playlist" }));
    fireEvent.keyDown(screen.getByRole("textbox", { name: "New playlist" }), { key: "Enter" });
    expect(await screen.findByTestId("music-playlist-page")).toBeTruthy();
    expect(changes[1]).toEqual({ op: "playlist", lists: ["Smashville"], id: "p2", on: true });
  });

  it("a playlist's page has its name, songs and stages", async () => {
    render(<MusicPage />);
    await screen.findByTestId("music-stage-1");
    view("Playlists");
    fireEvent.click(screen.getByRole("button", { name: "Edit: Calm" }));
    const page = within(await screen.findByTestId("music-playlist-page"));
    const name = page.getByRole("textbox", { name: "Name" });
    fireEvent.change(name, { target: { value: "Calmer" } });
    fireEvent.blur(name);
    await waitFor(() => expect(page.getByRole("button", { name: "Remove: Calmer" })).toBeTruthy());
    // The picker stays open, for several songs.
    fireEvent.click(page.getByRole("button", { name: "Add" }));
    const picker = within(await screen.findByRole("dialog"));
    fireEvent.click(picker.getByRole("button", { name: "Molgera" }));
    await waitFor(() =>
      expect(picker.getByRole("button", { name: "Molgera" }).getAttribute("aria-pressed")).toBe("true"),
    );
    // The game's own songs are below the player's, under its name.
    const rows = Array.from(picker.getByTestId("music-game-pplus").parentElement!.children, (r) => r.textContent);
    expect(rows.slice(0, 4)).toEqual(["Hip Shop", "Molgera", "Project+", "Battlefield (Brawl)"]);
    fireEvent.click(picker.getByRole("button", { name: "Smashville" }));
    await waitFor(() =>
      expect(picker.getByRole("button", { name: "Smashville" }).getAttribute("aria-pressed")).toBe("true"),
    );
    fireEvent.change(picker.getByPlaceholderText("Search"), { target: { value: "molg" } });
    expect(picker.queryByRole("separator")).toBeNull();
    fireEvent.click(picker.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    fireEvent.click(page.getByRole("button", { name: "Remove: Hip Shop" }));
    await waitFor(() => expect(page.queryByTestId("music-listed-song-c:a1")).toBeNull());
    expect(within(page.getByTestId("music-listed-song-d:2745")).getByText("Smashville")).toBeTruthy();
    fireEvent.click(page.getByRole("button", { name: "Battlefield" }));
    await waitFor(() =>
      expect(page.getByRole("button", { name: "Battlefield" }).getAttribute("aria-pressed")).toBe("true"),
    );
    expect(changes).toEqual([
      { op: "playlist", lists: ["Battlefield", "Battlefield_L", "Battlefield_R"], id: "p1", on: true },
    ]);
    expect(listChanges.slice(1)).toEqual([
      { op: "add", id: "p1", songs: ["b2"] },
      { op: "add", id: "p1", songs: ["d:2745"] },
      { op: "take", id: "p1", songs: ["a1"] },
    ]);
    // Songs brought in join the playlist that is open.
    await songsCame([HIP_SHOP], true);
    expect(listChanges[4]).toEqual({ op: "add", id: "p1", songs: ["a1"] });
    // One with songs is asked about.
    fireEvent.click(page.getByRole("button", { name: "Remove: Calmer" }));
    fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(screen.queryByTestId("music-playlist-page")).toBeNull());
    expect(screen.queryByTestId("music-playlist-p1")).toBeNull();
  });

  it("a song's page tells the stages it is on for a playlist from its own", async () => {
    render(<MusicPage />);
    await screen.findByTestId("music-stage-1");
    await (window as any).launcher.music.change("pplus", { op: "playlist", lists: ["Smashville"], id: "p1", on: true });
    useMusic.setState({ view: "songs", song: "a1" });
    await songsCame([], false);
    useMusic.setState({ view: "songs", song: "a1" });
    const tile = within(await screen.findByTestId("music-song-page")).getByRole("button", { name: "Smashville" });
    expect(tile.getAttribute("aria-pressed")).toBe("false");
    expect(tile.querySelector("u")).toBeTruthy();
  });

  it("offers the songs of the other games, copied among the player's own", async () => {
    await openBattlefield();
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    const game = await screen.findByTestId("music-game-cobalt-x");
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByRole("button", { name: "Play: Menu 1" })).toBeTruthy();
    expect(dialog.queryByText("Rooftop Run")).toBeNull();
    fireEvent.click(game);
    // Only what this game has not itself.
    expect(dialog.getAllByRole("button", { name: /^Play:/ }).map((b) => b.getAttribute("aria-label"))).toEqual([
      "Play: Hip Shop",
      "Play: Molgera",
      "Play: Rooftop Run",
      "Play: Sky Sanctuary",
    ]);
    fireEvent.click(dialog.getByRole("button", { name: "Rooftop Run" }));
    await waitFor(() =>
      expect(changes).toEqual([{ op: "add", lists: ["Battlefield"], key: "c:cobalt-x-Rooftop Run" }]),
    );
  });

  it("a build that can't play added songs has only its stages", async () => {
    (window as any).launcher.music = fixtureApi({ ...fixtureState(), custom: false }, changes);
    render(<MusicPage />);
    await screen.findByTestId("music-stage-1");
    expect(screen.queryByRole("button", { name: "Install" })).toBeNull();
    expect(screen.queryByText("Songs")).toBeNull();
  });

  it("has the switch for all of the player's songs over them, and Undo by the line about changes", async () => {
    render(<MusicPage />);
    await screen.findByTestId("music-stage-1");
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    fireEvent.click(screen.getByRole("button", { name: "Songs" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "All" }));
    await waitFor(() => expect(changes).toContainEqual({ op: "customOff", off: true }));
    await waitFor(() =>
      expect(within(screen.getByTestId("music-song-b2")).getByRole<HTMLInputElement>("checkbox").disabled).toBe(true),
    );
  });

  it("puts songs that were brought in on the open stage, else among the player's", async () => {
    await openBattlefield();
    await songsCame([HIP_SHOP], true);
    expect(changes).toEqual([
      { op: "add", lists: ["Battlefield", "Battlefield_L", "Battlefield_R"], key: `c:${HIP_SHOP.id}` },
    ]);
    // From another tab the stage left open doesn't count.
    await songsCame([HIP_SHOP], false);
    expect(await screen.findByTestId("music-song-page")).toBeTruthy();
    expect(changes).toHaveLength(1);
    // A game that can't play them: Project+'s.
    useSkinsView.getState().show({ build: "vbrawl" });
    (window as any).launcher.music.state = async (build: string) => ({
      ...fixtureState(),
      build,
      custom: build !== "vbrawl",
    });
    await songsCame([HIP_SHOP], true);
    expect(useSkinsView.getState().build).toBe("pplus");
  });

  it("plays in the launcher's process, the last place asked for", async () => {
    const start = vi.fn(async () => true);
    const stop = vi.fn(async () => undefined);
    Object.assign((window as any).launcher.music, { start, stop });
    await openBattlefield();
    fireEvent.click(screen.getByRole("button", { name: "Play: Hip Shop" }));
    await waitFor(() => expect(usePlayer.getState().state).toBe("playing"));
    expect(start).toHaveBeenLastCalledWith(expect.objectContaining({ at: 0, loop: [11.5, 121.8], volume: 0.5 }));
    const bar = screen.getByRole("slider", { name: "Hip Shop" });
    for (let i = 0; i < 4; i++) {
      fireEvent.keyDown(bar, { key: "ArrowRight" });
    }
    await waitFor(() => expect(Math.floor((start.mock.lastCall as any)[0].at)).toBeGreaterThanOrEqual(5));
    fireEvent.click(within(screen.getByTestId("music-player")).getByRole("button", { name: "Pause: Hip Shop" }));
    expect(stop).toHaveBeenCalled();
    const at = playerPosition();
    expect(usePlayer.getState().state).toBe("paused");
    expect(at).toBeGreaterThanOrEqual(5);
    // Numbered, so that a call that comes late does nothing.
    const numbers = [...start.mock.calls.map((c: any) => c[0].no), (stop.mock.lastCall as any)[0]];
    expect([...numbers].sort((a, b) => a - b)).toEqual(numbers);
  });

  it("says so when neither the launcher nor the page can play a song", async () => {
    // (No AudioContext here, as in a web view without sound.)
    Object.assign((window as any).launcher.music, { start: async () => false, stop: vi.fn(async () => undefined) });
    await openBattlefield();
    fireEvent.click(screen.getByRole("button", { name: "Play: Hip Shop" }));
    expect((await screen.findByText("This song can't be played.")).getAttribute("role")).toBe("alert");
    expect(usePlayer.getState()).toMatchObject({ id: null, state: "stopped" });
  });

  it("plays a song on its own page with the loop shown there", async () => {
    const start = vi.fn(async () => true);
    Object.assign((window as any).launcher.music, { start, stop: vi.fn(async () => undefined) });
    usePlayer.setState({ id: null, state: "stopped" });
    render(<MusicPage />);
    await songsCame([HIP_SHOP], false);
    const page = within(await screen.findByTestId("music-song-page"));
    fireEvent.click(page.getByRole("button", { name: "Play: Hip Shop" }));
    await waitFor(() => expect(start).toHaveBeenCalled());
    expect(start).toHaveBeenLastCalledWith(expect.objectContaining({ loop: HIP_SHOP.loop }));
    // Turned off there, it plays once.
    fireEvent.click(page.getByRole("checkbox", { name: "Loop" }));
    await waitFor(() => expect(start).toHaveBeenLastCalledWith(expect.objectContaining({ loop: null })));
  });

  it("says why a change was refused", async () => {
    (window as any).launcher.music.change = async () => {
      throw new Error("At least one song has to play.");
    };
    await openBattlefield();
    fireEvent.click(within(screen.getByTestId("music-row-d:26fa")).getByRole("checkbox"));
    expect(await screen.findByText("At least one song has to play.")).toBeTruthy();
  });
});
