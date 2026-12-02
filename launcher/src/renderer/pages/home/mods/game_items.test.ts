import type { PublicModRoom } from "@accounts/types";
import type { GameEntry } from "@dolphin/games/types";
import type { ModBuild } from "@dolphin/mods/types";
import { describe, expect, it } from "vitest";

import type { GameItem } from "./game_items";
import { buildGameItems, needsDownload, roomGame, roomToJoin, searchRoomSlotsToClose } from "./game_items";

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
    const rex = build("rex", { catalogId: "rex", catalogRelease: "1", builtIn: true, name: "REX 1" });
    const items = buildGameItems({
      ...base,
      builds: [rex],
      games: state([entry("rex", "update"), entry("cobalt", "notInstalled")]),
      rooms: [room("AAAA", rex, 1, 2), room("BBBB", rex, 3, 4), room("CCCC", null, 2, 4, "cobalt-card")],
      catalogDisc: DISC,
    });
    expect(items.map((i) => [i.key, i.name, i.inQueue, i.inGame])).toEqual([
      // The one waiting alone in AAAA is in queue, not also in game.
      ["catalog:rex", "REX", 1, 3],
      ["catalog:cobalt", "COBALT", 0, 2],
    ]);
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
        launcher: { ...e.game.launcher, sha256: launcher },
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
    // The player's own Raturdays (the catalog's card, the launcher REX has a rule for), and a mod only its card tells.
    const ownRaturdays = build("mine", {
      parts: { disc: DISC, launcher: sha("5"), sd: true, sdCard: "raturdays-card" },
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

  it("gives Project+ the players of Unranked", () => {
    const pplus = build("pplus", { builtIn: true });
    const [item] = buildGameItems({
      ...base,
      builds: [pplus],
      games: null,
      rooms: [],
      unranked: { inQueue: 2, inGame: 40 },
    });
    expect(item).toMatchObject({ pplus: true, inQueue: 2, inGame: 40 });
    expect(item.tagline).toBeUndefined();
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
    // Another release of REX: its card differs, and the list says "Joins with rex".
    const rexRoom = room("REXR", null, 1, 4, "another-rex-card");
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
      rooms: [rexRoom, kartRoom],
    });
    expect(Object.fromEntries(withRex.map((i) => [i.key, [i.inQueue, i.inGame]]))).toEqual({
      // The host waiting alone: in queue only (Sarah's board, 2026-12-02: "1 in queue · 1 in game").
      "game:rex": [1, 0],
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
    // A room of the catalog's card is that game's, downloaded or not, before any game on the disc.
    expect(
      roomGame(room("COBA", null, 2, 4, "cobalt-card"), {
        builds: [pplus, rex],
        entries: [entry("cobalt", "notInstalled")],
        catalogDisc: DISC,
      }),
    ).toEqual({ key: "catalog:cobalt", joinable: true });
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
    pplus: false,
    inQueue: 0,
    inGame: 0,
    starred: false,
    lastPlayed: 0,
  };

  it("is a room of the game with a player in it and a slot open, the fullest first", () => {
    const rooms = [
      room("FULL", rex, 2, 2),
      room("ONE4", rex, 1, 4),
      room("ONE2", rex, 1, 2),
      room("OTHR", build("minus"), 1, 2),
    ];
    expect(roomToJoin(item, rooms, null)?.code).toBe("ONE2");
    expect(roomToJoin(item, rooms, "ONE2")?.code).toBe("ONE4");
  });

  it("is none when nobody waits: the search opens a room", () => {
    expect(roomToJoin(item, [room("FULL", rex, 2, 2), room("OTHR", build("minus"), 1, 2)], null)).toBeNull();
    expect(roomToJoin({ ...item, build: undefined }, [room("ONE2", rex, 1, 2)], null)).toBeNull();
  });
});
