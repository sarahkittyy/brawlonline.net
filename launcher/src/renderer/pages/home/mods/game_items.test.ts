import type { PublicModRoom } from "@accounts/types";
import type { GameEntry } from "@dolphin/games/types";
import { combineBuildHash } from "@dolphin/mods/build_hash_text";
import type { ModBuild } from "@dolphin/mods/types";
import { describe, expect, it } from "vitest";

import type { GameItem } from "./game_items";
import {
  buildGameItems,
  needsDownload,
  playersOf,
  roomGame,
  roomMod,
  roomToJoin,
  searchRoomSlotsToClose,
} from "./game_items";

const DISC = "d".repeat(40);
const build = (id: string, over: Partial<ModBuild> = {}): ModBuild => ({
  id,
  name: id,
  discPath: "C:/Brawl.iso",
  launcherPath: `C:/${id}/launcher.elf`,
  sdPath: `C:/${id}/sd.raw`,
  hash: `${id}`.padEnd(64, "0"),
  parts: { disc: DISC, launcher: "l".repeat(64), sd: true, sdCard: `${id}-card` },
  hashKey: "k",
  ...over,
});
const entry = (id: string, status: GameEntry["status"], root = `${id}-card`): GameEntry => ({
  game: {
    id,
    name: id.toUpperCase(),
    release: "2",
    disc: "RSBE01",
    launcher: { name: "l.elf", url: "https://s/l", bytes: 1, sha256: "a".repeat(64) },
    card: {
      bytes: 1,
      root,
      packedBytes: 5,
      index: { url: "https://s/i", bytes: 1, sha256: "b".repeat(64) },
      parts: [],
    },
  },
  status,
  ...(status === "notInstalled" ? {} : { installedRelease: status === "installed" ? "2" : "1" }),
});
const room = (code: string, of: ModBuild | null, players: number, open: number, sd?: string): PublicModRoom => ({
  code,
  build: of
    ? { hash: of.hash!, name: of.name, disc: DISC, sd: of.parts?.sdCard ?? "" }
    : { hash: "x".repeat(64), name: "other", disc: DISC, sd: sd ?? "" },
  hostName: "host",
  players,
  open,
});
const base = { starred: [], recent: {}, order: "players" as const };
const state = (games: GameEntry[]) => ({
  catalog: "ready" as const,
  coversUrl: "https://s/covers/",
  games,
  job: null,
  error: null,
});

describe("the games of the page", () => {
  it("is one row for a downloaded catalog game, under the catalog name, with the players of its rooms", () => {
    // Release 1 here; the catalog's is 2.
    const rex = build("rex", {
      catalogId: "rex",
      catalogRelease: "1",
      builtIn: true,
      name: "REX 1",
      parts: { disc: DISC, launcher: "l".repeat(64), sd: true, sdCard: "rex-card-1" },
    });
    // A room of the catalog's release: its launcher on the disc, its card.
    const current: PublicModRoom = {
      code: "AAAA",
      build: {
        hash: combineBuildHash({ disc: DISC, launcher: "a".repeat(64), sd: true }),
        name: "REX 2",
        disc: DISC,
        sd: "rex-card",
      },
      hostName: "h",
      players: 1,
      open: 2,
    };
    const items = buildGameItems({
      ...base,
      builds: [rex],
      games: state([entry("rex", "update"), entry("cobalt", "notInstalled")]),
      rooms: [current, room("BBBB", rex, 3, 4), room("DDDD", rex, 1, 2), room("CCCC", null, 2, 4, "cobalt-card")],
      catalogDisc: DISC,
    });
    expect(items.map((i) => [i.key, i.name, i.inQueue, i.inGame])).toEqual([
      // The one waiting alone in AAAA is in queue, not also in game. The one alone in DDDD plays release 1: a search
      // never meets them (players are matched only on their exact build), so in game.
      ["catalog:rex", "REX", 1, 4],
      ["catalog:cobalt", "COBALT", 0, 2],
    ]);
    // Play searches the catalog's release, before the update is here.
    expect(items[0].search).toEqual({ hash: current.build.hash, sd: "rex-card" });
    expect(roomToJoin(items[0], [room("DDDD", rex, 1, 2), current], null)?.code).toBe("AAAA");
    expect(items.map(needsDownload)).toEqual(["update", "install"]);
    expect(items[0].release).toBe("1");
  });

  it("gives a game the catalog's picture: its own, or the one for a mod the player added, by its launcher", () => {
    const sha = (c: string) => c.repeat(64);
    // The catalog's Raturdays, downloaded, and the player's own REX: the same launcher file, another card.
    const withArt = (e: GameEntry, file: string, launcher: string): GameEntry => ({
      ...e,
      game: {
        ...e.game,
        art: { url: `https://s/art/${file}`, cover: false },
        launcher: { ...e.game.launcher!, sha256: launcher },
      },
    });
    const raturdays = build("raturdays", {
      catalogId: "raturdays",
      builtIn: true,
      parts: { disc: DISC, launcher: sha("5"), sd: true, sdCard: "raturdays-card" },
    });
    const rex = build("rex", { parts: { disc: DISC, launcher: sha("5"), sd: true, sdCard: "rex-card" } });
    const minus = build("minus", { parts: { disc: DISC, launcher: sha("7"), sd: true, sdCard: "my-minus-card" } });
    const other = build("other", { parts: { disc: DISC, launcher: sha("9"), sd: true, sdCard: "other-card" } });
    // The player's own Raturdays (the catalog's card, the launcher REX has a rule for, an edited launcher), and a
    // mod only its card tells.
    const ownRaturdays = build("mine", {
      parts: { disc: DISC, launcher: sha("6"), sd: true, sdCard: "raturdays-card" },
    });
    const byCard = build("bycard", { parts: { disc: DISC, launcher: sha("5"), sd: true, sdCard: sha("c") } });
    const pplus = build("pplus", { builtIn: true, parts: { disc: DISC, launcher: sha("5"), sd: true, sdCard: "p" } });
    const games = {
      ...state([
        withArt(entry("raturdays", "installed"), "vs.png", sha("5")),
        withArt(entry("minus", "notInstalled"), "minus.png", sha("7")),
      ]),
      icons: [
        { card: sha("c"), art: { url: "https://s/art/bycard.png", cover: false } },
        { launcher: sha("5"), art: { url: "https://s/art/rex.png", cover: false } },
      ],
    };
    const items = buildGameItems({
      ...base,
      builds: [pplus, raturdays, rex, minus, other, ownRaturdays, byCard],
      games,
      rooms: [],
    });
    const art = Object.fromEntries(items.map((i) => [i.key, i.art?.url]));
    expect(art).toEqual({
      // Project+ keeps its own logo.
      "game:pplus": undefined,
      "catalog:raturdays": "https://s/art/vs.png",
      // The catalog's picture for that launcher, before the catalog game that shares the launcher.
      "game:rex": "https://s/art/rex.png",
      // The player's own copy of a catalog game: that game's picture.
      "game:minus": "https://s/art/minus.png",
      "game:other": undefined,
      // The card says which mod it is, before the launcher two mods share.
      "game:mine": "https://s/art/vs.png",
      "game:bycard": "https://s/art/bycard.png",
      "catalog:minus": "https://s/art/minus.png",
    });
  });

  it("counts only Project+'s own rooms for it, not Unranked's players", () => {
    // Never queued into Unranked; only whole-machine players count.
    const pplus = build("pplus", { builtIn: true });
    const [item] = buildGameItems({
      ...base,
      builds: [pplus],
      games: null,
      rooms: [room("PPA1", pplus, 1, 2), room("PPA2", pplus, 2, 2)],
    });
    expect(item).toMatchObject({ pplus: true, inQueue: 1, inGame: 2 });
    expect(item.tagline).toBeUndefined();
    // Its Play joins the one waiting there, as any game's.
    expect(roomToJoin(item, [room("PPA1", pplus, 1, 2)], null)?.code).toBe("PPA1");
  });

  it("counts a room for the game the room list joins it with, and never a mod's room for a built-in game", () => {
    const pplus = build("pplus", { builtIn: true });
    const brawl = build("brawl", {
      builtIn: true,
      builtInGame: "brawl",
      launcherPath: null,
      sdPath: null,
      parts: { disc: DISC, launcher: null, sd: false },
    });
    const rex = build("rex");
    const kart = build("kart", {
      launcherPath: null,
      sdPath: null,
      gameId: "RMCE01",
      parts: { disc: "k".repeat(40), launcher: null, sd: false },
    });
    // REX with a card its host changed: the same launcher on the disc, so the same build hash.
    const rexRoom = room("REXR", null, 1, 4, "another-rex-card");
    rexRoom.build.hash = rex.hash!;
    // Another mod on the disc, which the room list would join with REX: not a REX room.
    const otherRoom = room("OTHR", null, 1, 4, "alternate-universe-card");
    // Mario Kart Wii from another dump of the disc: not joinable, still that game's players.
    const kartRoom: PublicModRoom = {
      code: "KART",
      build: { hash: "m".repeat(64), name: "Mario Kart Wii", disc: "o".repeat(40), discLabel: "RMCE01" },
      hostName: "h",
      players: 1,
      open: 4,
    };
    const withRex = buildGameItems({
      ...base,
      builds: [pplus, brawl, rex, kart],
      games: null,
      rooms: [rexRoom, kartRoom, otherRoom],
    });
    expect(Object.fromEntries(withRex.map((i) => [i.key, [i.inQueue, i.inGame]]))).toEqual({
      // REX's player, but on a card of their own: another version, which a search does not meet (in game).
      "game:rex": [0, 1],
      // Nobody can be met there: none in queue.
      "game:kart": [0, 1],
      "game:pplus": [0, 0],
      "game:brawl": [0, 0],
    });
    // Without REX the room would be joined with Project+, taking the host's card: it is still not a Project+ room.
    const without = buildGameItems({ ...base, builds: [pplus, brawl], games: null, rooms: [rexRoom] });
    expect(without.map((i) => i.inGame)).toEqual([0, 0]);
    expect(roomGame(rexRoom, { builds: [pplus, brawl, rex], entries: [] })).toEqual({
      key: "game:rex",
      joinable: true,
    });
    expect(roomGame(rexRoom, { builds: [pplus, brawl], entries: [] })).toBeNull();
    // Rooms of a mod the player lacks are not their REX.
    expect(roomGame(otherRoom, { builds: [pplus, brawl, rex], entries: [] })).toBeNull();
    // Unless the player picked REX for that mod's rooms.
    expect(
      roomGame(otherRoom, { builds: [pplus, brawl, rex], entries: [], roomGames: { [otherRoom.build.hash]: "rex" } }),
    ).toEqual({ key: "game:rex", joinable: true });
    // A room of the catalog's card is that game's, downloaded or not, before any game on the disc.
    expect(
      roomGame(room("COBA", null, 2, 4, "cobalt-card"), {
        builds: [pplus, rex],
        entries: [entry("cobalt", "notInstalled")],
        catalogDisc: DISC,
      }),
    ).toEqual({ key: "catalog:cobalt", joinable: true });
  });

  it("tells a room's mod by its launcher when its host changed the card", () => {
    const sha = (c: string) => c.repeat(64);
    const art = (name: string) => ({ url: `https://s/art/${name}.png`, cover: false });
    const withLauncher = (e: GameEntry, launcher: string, file: string): GameEntry => ({
      ...e,
      game: { ...e.game, launcher: { ...e.game.launcher!, sha256: launcher }, art: art(file) },
    });
    const cobalt = withLauncher(entry("cobalt", "notInstalled"), sha("c"), "cobalt");
    // REX Raturdays TE boots with REX's offline launcher.
    const raturdays = withLauncher(entry("raturdays", "notInstalled"), sha("5"), "raturdays");
    const icons = [
      { card: "raturdays-card", launcher: sha("5"), art: art("raturdays") },
      { card: "alpha-card", launcher: sha("a"), art: art("alpha") },
      { launcher: sha("5"), art: art("rex") },
      { launcher: sha("4"), art: art("rex") },
    ];
    const roomOf = (launcher: string, sd: string) => ({
      build: { hash: combineBuildHash({ disc: DISC, launcher, sd: true }), name: "x", disc: DISC, sd },
    });
    const entries = [cobalt, raturdays];
    // Cobalt's launcher, a card of a few changes: Cobalt, downloadable.
    expect(roomMod(roomOf(sha("c"), "changed-cobalt"), entries, icons, DISC)).toEqual({
      entry: cobalt,
      art: art("cobalt"),
      by: "launcher",
    });
    // REX's offline launcher with REX's card is REX (its rule without a card), not Raturdays; with Raturdays' card,
    // Raturdays.
    expect(roomMod(roomOf(sha("5"), "rex-card"), entries, icons, DISC)).toEqual({ art: art("rex"), by: "launcher" });
    expect(roomMod(roomOf(sha("5"), "raturdays-card"), entries, icons, DISC)?.art).toEqual(art("raturdays"));
    expect(roomMod(roomOf(sha("4"), "rex-card"), entries, icons, DISC)?.art).toEqual(art("rex"));
    // A mod the catalog has only a card rule for: its launcher tells it too.
    expect(roomMod(roomOf(sha("a"), "changed-alpha"), entries, icons, DISC)).toEqual({
      art: art("alpha"),
      by: "launcher",
    });
    // A launcher the catalog does not know.
    expect(roomMod(roomOf(sha("9"), "alternate-universe"), entries, icons, DISC)).toBeNull();
    // In the list: the changed Cobalt room counts for the catalog's Cobalt, not the player's REX, and the unknown
    // mod's room for nothing.
    const rex = build("rex", { parts: { disc: DISC, launcher: sha("4"), sd: true, sdCard: "rex-card" } });
    rex.hash = combineBuildHash({ disc: DISC, launcher: sha("4"), sd: true });
    const items = buildGameItems({
      ...base,
      builds: [rex],
      games: { ...state(entries), icons },
      rooms: [
        { ...roomOf(sha("c"), "changed-cobalt"), code: "COBA", hostName: "h", players: 1, open: 4 },
        { ...roomOf(sha("9"), "alternate-universe"), code: "ALTU", hostName: "h", players: 2, open: 4 },
        { ...roomOf(sha("4"), "changed-rex"), code: "REXR", hostName: "h", players: 3, open: 4 },
      ],
      catalogDisc: DISC,
    });
    expect(Object.fromEntries(items.map((i) => [i.key, playersOf(i)]))).toEqual({
      "game:rex": 3,
      "catalog:cobalt": 1,
      "catalog:raturdays": 0,
    });
  });

  it("never sends a search of a mod to a room of another mod with the same launcher file", () => {
    // REX Raturdays TE boots with REX's offline launcher: their rooms have the same build hash, not the same card.
    const sha = (c: string) => c.repeat(64);
    const raturdays = entry("raturdays", "installed", "raturdays-card");
    raturdays.game.launcher = { ...raturdays.game.launcher!, sha256: sha("5") };
    const hash = combineBuildHash({ disc: DISC, launcher: sha("5"), sd: true });
    const mine = build("raturdays", {
      catalogId: "raturdays",
      builtIn: true,
      hash,
      parts: { disc: DISC, launcher: sha("5"), sd: true, sdCard: "raturdays-card" },
    });
    const rexRoom: PublicModRoom = {
      code: "REXR",
      build: { hash, name: "REX", disc: DISC, sd: "rex-card" },
      hostName: "h",
      players: 1,
      open: 2,
    };
    const [item] = buildGameItems({
      ...base,
      builds: [mine],
      games: state([raturdays]),
      rooms: [rexRoom],
      catalogDisc: DISC,
    });
    expect(item.inQueue).toBe(0);
    expect(roomToJoin(item, [rexRoom], null)).toBeNull();
    expect(
      roomToJoin(item, [{ ...rexRoom, code: "RATS", build: { ...rexRoom.build, sd: "raturdays-card" } }], null)?.code,
    ).toBe("RATS");
  });

  it("says a catalog game whose files are gone is missing, keeps it with the player's games, and Play gets it", () => {
    const rex = build("rex", { catalogId: "rex", builtIn: true, missing: true });
    const items = buildGameItems({
      ...base,
      order: "name",
      builds: [rex, build("zed")],
      games: state([entry("rex", "notInstalled"), entry("abc", "notInstalled")]),
      rooms: [room("REXR", rex, 3, 4)],
      catalogDisc: DISC,
    });
    expect(items.map((i) => [i.key, !!i.missing])).toEqual([
      ["catalog:rex", true],
      ["game:zed", false],
      ["catalog:abc", false],
    ]);
    expect(needsDownload(items[0])).toBe("install");
    // Its folder deleted while the launcher ran: the launcher's list still has it, the games' does not.
    const gone = buildGameItems({
      ...base,
      builds: [{ ...rex, missing: undefined }],
      games: state([entry("rex", "notInstalled")]),
      rooms: [],
    });
    expect(gone[0].missing).toBe(true);
    // Not while its download runs.
    const getting = buildGameItems({
      ...base,
      builds: [{ ...rex, missing: undefined }],
      games: {
        ...state([entry("rex", "notInstalled")]),
        job: { id: "rex", phase: "download" as const, done: 1, total: 2 },
      },
      rooms: [],
    });
    expect(getting[0].missing).toBeUndefined();
  });

  it("tells a disc played alone from a mod on the same disc", () => {
    const brawl = build("brawl", {
      launcherPath: null,
      sdPath: null,
      parts: { disc: DISC, launcher: null, sd: false },
      hash: "b".repeat(64),
    });
    const rex = build("rex");
    const plain: PublicModRoom = {
      code: "PLAI",
      build: { hash: "q".repeat(64), name: "Brawl", disc: DISC, sd: "" },
      hostName: "h",
      players: 2,
      open: 4,
    };
    const items = buildGameItems({
      ...base,
      builds: [brawl, rex],
      games: null,
      rooms: [plain, room("REXR", rex, 3, 4)],
    });
    expect(items.map((i) => [i.key, i.inGame])).toEqual([
      ["game:rex", 3],
      ["game:brawl", 2],
    ]);
  });

  it("shows the player's copy of a catalog game, file for file, as that game once the catalog's is downloaded", () => {
    const sha = (c: string) => c.repeat(64);
    const raturdays = (status: GameEntry["status"]): GameEntry => {
      const e = entry("raturdays", status, "raturdays-card");
      e.game.launcher = { ...e.game.launcher!, sha256: sha("5") };
      return e;
    };
    // Added before the catalog had it: the catalog's card and launcher.
    const copy = build("copy", {
      name: "Rex Raturdays TE 1.1.1",
      parts: { disc: DISC, launcher: sha("5"), sd: true, sdCard: "raturdays-card" },
    });
    // The same card with another launcher: the player's own version, a row of its own.
    const edited = build("edited", { parts: { disc: DISC, launcher: sha("6"), sd: true, sdCard: "raturdays-card" } });
    const downloaded = build("dl", { catalogId: "raturdays", builtIn: true, catalogRelease: "2" });
    const rows = (status: GameEntry["status"], builds: ModBuild[]) =>
      buildGameItems({ ...base, builds, games: state([raturdays(status)]), rooms: [], catalogDisc: DISC });

    // Bug #648: the catalog's not downloaded (a download no longer takes the player's copy): their copy is a row of
    // its own, which plays, beside the catalog's Download.
    const before = rows("notInstalled", [copy, edited]);
    expect(before.map((i) => [i.key, i.build?.id ?? null])).toEqual([
      ["game:copy", "copy"],
      ["game:edited", "edited"],
      ["catalog:raturdays", null],
    ]);
    expect(needsDownload(before[2])).toBe("install");

    // Downloaded: one row, the catalog's.
    expect(rows("installed", [copy, edited, downloaded]).map((i) => [i.key, i.build?.id ?? null])).toEqual([
      ["game:edited", "edited"],
      ["catalog:raturdays", "dl"],
    ]);
  });

  it("puts the games to download under the ones on this computer, starred ones still first", () => {
    const here = build("here");
    const items = (starred: string[]) =>
      buildGameItems({
        ...base,
        order: "name",
        starred,
        builds: [here, build("zed", { catalogId: "zed", builtIn: true })],
        games: state([entry("abc", "notInstalled"), entry("zed", "update")]),
        rooms: [],
      }).map((i) => i.key);
    expect(items([])).toEqual(["game:here", "catalog:zed", "catalog:abc"]);
    expect(items(["catalog:abc"])).toEqual(["catalog:abc", "game:here", "catalog:zed"]);
  });

  it("keeps starred games first in every order, and orders the rest by players, name or last played", () => {
    const a = build("alpha");
    const m = build("mid");
    const z = build("zulu");
    const rooms = [room("ZZZZ", z, 3, 4)];
    const keys = (order: "players" | "name" | "recent", starred: string[] = []) =>
      buildGameItems({ builds: [m, a, z], games: null, rooms, starred, recent: { "game:mid": 5 }, order }).map(
        (i) => i.key,
      );
    expect(keys("players")).toEqual(["game:zulu", "game:mid", "game:alpha"]);
    expect(keys("name")).toEqual(["game:alpha", "game:mid", "game:zulu"]);
    expect(keys("recent")).toEqual(["game:mid", "game:alpha", "game:zulu"]);
    expect(keys("name", ["game:zulu"])).toEqual(["game:zulu", "game:alpha", "game:mid"]);
  });
});

describe("a search's own room", () => {
  const slots = (...taken: number[]) =>
    [1, 2, 3, 4].map((slot) => ({
      slot,
      open: true,
      ...(taken.includes(slot) ? { player: { name: "p" } as never } : {}),
    }));

  it("is for two: its host closes every free slot but one", () => {
    expect(searchRoomSlotsToClose({ host: 1, you: 1, slots: slots(1) })).toEqual([3, 4]);
    // Someone is in already: theirs is the other seat, wherever it is.
    expect(searchRoomSlotsToClose({ host: 1, you: 1, slots: slots(1, 3) })).toEqual([2, 4]);
    // A slot that is closed already stays as it is.
    const closed = slots(1).map((s) => (s.slot === 2 ? { ...s, open: false } : s));
    expect(searchRoomSlotsToClose({ host: 1, you: 1, slots: closed })).toEqual([4]);
    // Not the host: nothing to ask.
    expect(searchRoomSlotsToClose({ host: 1, you: 2, slots: slots(1, 2) })).toEqual([]);
  });
});

describe("the room a search joins", () => {
  const rex = build("rex");
  const item: GameItem = {
    key: "game:rex",
    name: "rex",
    build: rex,
    search: { hash: rex.hash!, sd: "rex-card" },
    pplus: false,
    inQueue: 0,
    inGame: 0,
    starred: false,
    lastPlayed: 0,
  };

  it("is a room of exactly the game where one player waits, another search's first", () => {
    const rooms = [
      room("FULL", rex, 2, 2),
      room("ONE4", rex, 1, 4),
      room("ONE2", rex, 1, 2),
      room("OTHR", build("minus"), 1, 2),
    ];
    expect(roomToJoin(item, rooms, null)?.code).toBe("ONE2");
    expect(roomToJoin(item, rooms, "ONE2")?.code).toBe("ONE4");
    // Never a room of the player's own that their Dolphin left behind (still listed).
    const mine = rooms.map((r) => (r.code === "ONE2" ? { ...r, hostUid: "me" } : r));
    expect(roomToJoin(item, mine, null, "me")?.code).toBe("ONE4");
  });

  it("is none when nobody waits alone: the search opens a room", () => {
    // Play joins only rooms with one player.
    expect(roomToJoin(item, [room("TWO4", rex, 2, 4), room("THR4", rex, 3, 4)], null)).toBeNull();
    expect(roomToJoin(item, [room("FULL", rex, 2, 2), room("OTHR", build("minus"), 1, 2)], null)).toBeNull();
    // Another card (another release, or the host's own changes), or a room that does not say its parts.
    expect(
      roomToJoin(
        item,
        [room("CARD", null, 1, 2, "rex-card-2")].map((r) => ({ ...r, build: { ...r.build, hash: rex.hash! } })),
        null,
      ),
    ).toBeNull();
    expect(
      roomToJoin(item, [{ ...room("OLD1", rex, 1, 2), build: { hash: rex.hash!, name: "rex" } }], null),
    ).toBeNull();
    // A game not checked yet: nothing to match.
    expect(roomToJoin({ ...item, search: undefined }, [room("ONE2", rex, 1, 2)], null)).toBeNull();
    // A room whose game already runs (its host pressed Start alone): joining would load a stranger's game.
    expect(roomToJoin(item, [{ ...room("SOLO", rex, 1, 2), started: true }], null)).toBeNull();
    expect(roomToJoin(item, [{ ...room("LBBY", rex, 1, 2), started: false }], null)?.code).toBe("LBBY");
  });
});
