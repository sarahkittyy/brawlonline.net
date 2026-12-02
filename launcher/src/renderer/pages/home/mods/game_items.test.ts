import type { PublicModRoom } from "@accounts/types";
import type { GameEntry } from "@dolphin/games/types";
import type { ModBuild } from "@dolphin/mods/types";
import { describe, expect, it } from "vitest";

import type { GameItem } from "./game_items";
import { buildGameItems, needsDownload, roomToJoin } from "./game_items";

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
      ["catalog:rex", "REX", 1, 4],
      ["catalog:cobalt", "COBALT", 0, 2],
    ]);
    expect(items.map(needsDownload)).toEqual(["update", "install"]);
    expect(items[0].release).toBe("1");
  });

  it("gives Project+ the players of Unranked and its words", () => {
    const pplus = build("pplus", { builtIn: true });
    const [item] = buildGameItems({
      ...base,
      builds: [pplus],
      games: null,
      rooms: [],
      unranked: { inQueue: 2, inGame: 40 },
      pplusTagline: "Great for Emissary",
    });
    expect(item).toMatchObject({ pplus: true, inQueue: 2, inGame: 40, tagline: "Great for Emissary" });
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
