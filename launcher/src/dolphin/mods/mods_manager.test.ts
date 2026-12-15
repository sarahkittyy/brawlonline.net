import { createHash } from "crypto";
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "fs/promises";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { BRAWL_NTSC_U_DISC } from "../brawl_disc";

const discIdentity = vi.fn(async () => BRAWL_NTSC_U_DISC);
const readDiscInfo = vi.fn(async () => ({
  gameId: "RSBE01",
  title: "Super Smash Bros. Brawl",
  revision: 1,
  platform: "wii",
  titleId: "0001000052534245",
}));
vi.mock("./disc_info", async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  discIdentity: (...args: unknown[]) => discIdentity(...(args as [])),
  readDiscInfo: (...args: unknown[]) => readDiscInfo(...(args as [])),
}));

import type { PublicModRoom } from "@accounts/types";
import type { SettingsManager } from "@settings/settings_manager";

import type { DolphinManager } from "../manager";
import { BUILD_HASH_VERSION, buildHashKey, combineBuildHash } from "./build_hash";
import { codeKey } from "./code_keys";
import type { ModsOfflineSaves, ModsRoomArg } from "./mods_args";
import { ModsManager } from "./mods_manager";
import { matchRoom } from "./room_match";
import type { RoomSaveStore } from "./room_save";
import { COLLECT_VFF, unpackRoomSave } from "./room_save";
import { saveStoreDir, titleDataDir } from "./save_import";
import type { SdListingStore } from "./sd_listing";
import type { ModBuild } from "./types";

let tmp: string;
/** The P+ Dolphin is open (DolphinManager.isNetplayRunning). */
let netplayRunning = false;

beforeEach(async () => {
  tmp = await mkdtemp(path.join(os.tmpdir(), "mods-manager-"));
  discIdentity.mockClear();
  netplayRunning = false;
});

afterEach(async () => {
  await rm(tmp, { recursive: true, force: true });
});

const hostArg = (arg: ModsRoomArg) => arg as Extract<ModsRoomArg, { host: true }>;

const OLD_DISC = "0e95949ac585f357e79fcd34b20670b5dca97ac2";

/** A game hashed by a launcher before 82db6b5e (build hash v3, the disc's contents' SHA-1). */
async function oldBuild(id: string, over: Partial<ModBuild> = {}): Promise<ModBuild> {
  const discPath = path.join(tmp, `${id}.iso`);
  await writeFile(discPath, id);
  const key = await buildHashKey({ discPath, launcherPath: null, sdPath: null });
  return {
    id,
    name: id,
    autoName: false,
    discPath,
    launcherPath: null,
    sdPath: null,
    gameId: "RSBE01",
    revision: 1,
    platform: "wii",
    hash: `${id}-v3`.padEnd(64, "0"),
    parts: { disc: OLD_DISC, launcher: null, sd: false, sdCard: null },
    hashKey: key.replace(/^v\d+\|/, "v3|"),
    ...over,
  };
}

function manager(
  builds: ModBuild[],
  settings: Record<string, unknown> = { modBuilds: builds },
  room: PublicModRoom | null = null,
  codeDatabase: (gameId: string) => Promise<string | null> = async () => null,
  /** An SD card's root: every card the same unless a test tells them apart. */
  sdHash: (toolPath: string, sdPath: string) => Promise<string> = async () => "card",
  /** Room cards' listings on the accounts server: none unless a test has some. */
  listings?: SdListingStore,
  /** Lobbies' saves on the accounts server, and P+'s empty collect.vff (none: rooms start with no save). */
  saves?: { store: RoomSaveStore; collectVff: () => Promise<string | null> },
): {
  mods: ModsManager;
  builds: () => ModBuild[];
  settings: Record<string, unknown>;
  launches: ModsRoomArg[];
  /** The games played offline (no room), with their saves. */
  offline: { build: ModBuild; saves?: ModsOfflineSaves }[];
  /** Closes the Dolphins launched (their rooms' polls stop). */
  closeAll: () => Promise<void>;
} {
  const settingsManager = {
    get: () => settings,
    updateSetting: async (key: string, value: unknown) => {
      settings[key] = value;
    },
  } as unknown as SettingsManager;
  const launches: ModsRoomArg[] = [];
  const offline: { build: ModBuild; saves?: ModsOfflineSaves }[] = [];
  const closers: Array<() => void | Promise<void>> = [];
  const dolphin = {
    netplayUserFolder: () => path.join(tmp, "netplay", "User"),
    netplayOnlineDir: () => path.join(tmp, "netplay", "User", "Online"),
    isNetplayRunning: () => netplayRunning,
    launchModsDolphin: async (
      launched: ModBuild,
      arg: ModsRoomArg | null,
      onClose: () => void | Promise<void>,
      saves?: ModsOfflineSaves,
    ) => {
      if (arg) {
        launches.push(arg);
      } else {
        offline.push({ build: launched, saves });
      }
      closers.push(onClose);
    },
  } as unknown as DolphinManager;
  const closeAll = async () => {
    for (const close of closers.splice(0)) {
      await close();
    }
  };
  const mods = new ModsManager(
    settingsManager,
    dolphin,
    async () => "DolphinTool",
    async () => room,
    sdHash,
    listings,
    // The player's own Dolphin: never this machine's.
    () => [path.join(tmp, "own Dolphin")],
    codeDatabase,
    saves?.store,
    saves?.collectVff ?? (async () => null),
  );
  return { mods, builds: () => settings.modBuilds as ModBuild[], settings, launches, offline, closeAll };
}

describe("playOffline", () => {
  it("plays the game alone on its rooms' save: a Wii game's store as its NAND, a GameCube game's card", async () => {
    // Sarah's board, 2026-12-02: any game in Other Games has "Play Offline" on its right-click menu.
    // Never the User folder's NAND: its Brawl save is P+'s.
    const wii = await oldBuild("rex");
    wii.hashKey = await buildHashKey(wii);
    const gc = await oldBuild("melee", { platform: "gamecube", gameId: "GALE01" });
    gc.hashKey = await buildHashKey(gc);
    const m = manager([wii, gc]);
    const user = path.join(tmp, "netplay", "User");
    await m.mods.playOffline("rex");
    expect(m.launches).toEqual([]);
    expect(m.offline).toEqual([
      { build: expect.objectContaining({ id: "rex" }), saves: { wiiNand: saveStoreDir(user, wii.hash!) } },
    ]);
    expect(m.mods.getState()).toMatchObject({ running: true, offline: true, runningBuildId: "rex" });
    // One Dolphin at a time.
    await expect(m.mods.playOffline("melee")).rejects.toThrow(/already open/);
    await m.closeAll();
    expect(m.mods.getState()).toMatchObject({ running: false, offline: false });
    await m.mods.playOffline("melee");
    const card = path.join(saveStoreDir(user, gc.hash!), "GC");
    expect(m.offline[1]).toEqual({ build: expect.objectContaining({ id: "melee" }), saves: { gcCard: card } });
    expect(await readdir(card)).toEqual([]);
    await m.closeAll();
  });
});

describe("lobby saves of every game", () => {
  // Bug report #485 (TAY#4, launcher 0.2.32: "save files in other games are being ignored"); since
  // 2026-12-05 every game's lobby sends the host's save, not only Brawl's.
  function saveServer(): { store: RoomSaveStore; server: Map<string, Uint8Array> } {
    const server = new Map<string, Uint8Array>();
    return {
      server,
      store: {
        upload: async (_uid, key, pack) => void server.set(key, pack),
        fetch: async (_uid, key) => server.get(key) ?? null,
      },
    };
  }

  async function lobbyOf(build: ModBuild, files: Record<string, string>, folder: (hash: string) => string) {
    build.hashKey = await buildHashKey(build);
    const { store, server } = saveServer();
    const room: PublicModRoom = {
      code: "SAVE",
      build: { hash: "", name: build.name },
      hostName: "ANGE",
      players: 1,
      open: 4,
    };
    // No P+ NetplaySave: only a Brawl game needs its empty collect.vff.
    const m = manager([build], undefined, room, undefined, undefined, undefined, {
      store,
      collectVff: async () => null,
    });
    const dir = folder(build.hash!);
    for (const [name, text] of Object.entries(files)) {
      await mkdir(path.dirname(path.join(dir, name)), { recursive: true });
      await writeFile(path.join(dir, name), text);
    }
    await m.mods.host({ buildId: build.id, public: true, uid: "host" });
    const host = hostArg(m.launches[0]);
    await m.closeAll();
    room.build = { ...host.build };
    room.started = false;
    expect(await m.mods.join({ buildId: build.id, code: "SAVE", uid: "starter" })).toEqual({ outcome: "joining" });
    const starter = m.launches[1] as Extract<ModsRoomArg, { join: string }>;
    await m.closeAll();
    return { host, starter, server, dir };
  }

  const list = async (dir: string): Promise<string[]> =>
    (await readdir(dir, { recursive: true })).map((f) => f.split(path.sep).join("/")).sort();

  it("send a Wii game's whole save, sub-folders too, and no collect.vff", async () => {
    const NSMBW = "00010000534d4e45";
    const user = path.join(tmp, "netplay", "User");
    const { host, starter, server } = await lobbyOf(
      await oldBuild("nsmbw", { gameId: "SMNE01", titleId: NSMBW }),
      { "nsmb.dat": "world 9 open", "Banner.bin": "banner", "sub/a.dat": "deeper" },
      (hash) => titleDataDir(saveStoreDir(user, hash), NSMBW),
    );
    expect(host).toMatchObject({ lobby: true, start_save: expect.any(String), start_save_is_store: true });
    expect(unpackRoomSave(server.get(host.build.save!)!, host.build.save!).map((f) => f.name)).toEqual([
      "Banner.bin",
      "nsmb.dat",
      "sub/a.dat",
    ]);
    expect(starter).toMatchObject({ starter: true, start_save: expect.any(String) });
    for (const dir of [host.start_save!, starter.start_save!]) {
      expect(await list(dir)).toEqual(["Banner.bin", "nsmb.dat", "sub", "sub/a.dat"]);
      expect(await readFile(path.join(dir, "nsmb.dat"), "utf8")).toBe("world 9 open");
    }
  });

  it("send a GameCube game's memory card saves", async () => {
    const user = path.join(tmp, "netplay", "User");
    const { host, starter } = await lobbyOf(
      await oldBuild("melee", { platform: "gamecube", gameId: "GALE01" }),
      { "01-GALE-SuperSmashBros0110290334.gci": "everything unlocked", MC_SYSTEM_AREA: "the card's header" },
      (hash) => path.join(saveStoreDir(user, hash), "GC"),
    );
    expect(host).toMatchObject({ start_save_is_store: true });
    for (const dir of [host.start_save!, starter.start_save!]) {
      expect(await list(dir)).toEqual(["01-GALE-SuperSmashBros0110290334.gci"]);
    }
  });

  it("open the room without waiting for the save's upload", async () => {
    // Create room held on the upload of the host's save to the accounts server, Dolphin not started, until the
    // upload failed (board card, 2026-12-08): the room opens now, the upload going on beside it.
    const NSMBW = "00010000534d4e45";
    const build = await oldBuild("nsmbw", { gameId: "SMNE01", titleId: NSMBW });
    build.hashKey = await buildHashKey(build);
    const server = new Map<string, Uint8Array>();
    let land: () => void = () => undefined;
    const store: RoomSaveStore = {
      upload: (_uid, key, pack) =>
        new Promise<void>((resolve) => {
          land = () => {
            server.set(key, pack);
            resolve();
          };
        }),
      fetch: async (_uid, key) => server.get(key) ?? null,
    };
    const m = manager([build], undefined, null, undefined, undefined, undefined, {
      store,
      collectVff: async () => null,
    });
    const data = titleDataDir(saveStoreDir(path.join(tmp, "netplay", "User"), build.hash!), NSMBW);
    await mkdir(data, { recursive: true });
    await writeFile(path.join(data, "nsmb.dat"), "world 9 open");
    await m.mods.host({ buildId: build.id, public: true, uid: "host" });
    const host = hostArg(m.launches[0]);
    expect(host).toMatchObject({ lobby: true, start_save: expect.any(String) });
    expect(server.size).toBe(0);
    land();
    expect(unpackRoomSave(server.get(host.build.save!)!, host.build.save!).map((f) => f.name)).toEqual(["nsmb.dat"]);
    await m.closeAll();
  });

  it("start with none when the save cannot go whole", async () => {
    const TVC = "0001000053544b45";
    const user = path.join(tmp, "netplay", "User");
    const many: Record<string, string> = {};
    for (let i = 0; i < 129; i++) {
      many[`File${i}.bin`] = "x";
    }
    const { host, starter } = await lobbyOf(await oldBuild("tvc", { gameId: "STKE08", titleId: TVC }), many, (hash) =>
      titleDataDir(saveStoreDir(user, hash), TVC),
    );
    expect(host).not.toHaveProperty("start_save");
    expect(host.build).not.toHaveProperty("save");
    // The store's save is not kept over: the game played none of it.
    expect(host).not.toHaveProperty("start_save_is_store");
    expect(starter).not.toHaveProperty("start_save");
  });

  it("keep a GameCube host's first save when its card has none yet", async () => {
    // Bug report #725 (MAGI#806, launcher 0.2.48: Kirby Air Ride hosted with 3 others kept no save): with
    // no save in the store the host started like every starter, from an empty card that was never written back, so
    // the store never got a first save. The empty store is the host's start: its game keeps what it writes.
    const user = path.join(tmp, "netplay", "User");
    const { host, starter } = await lobbyOf(
      await oldBuild("kar", { platform: "gamecube", gameId: "GKYE01" }),
      {},
      (hash) => path.join(saveStoreDir(user, hash), "GC"),
    );
    expect(host).toMatchObject({ lobby: true, start_save_is_store: true });
    expect(host).not.toHaveProperty("start_save");
    expect(host.build).not.toHaveProperty("save");
    expect(starter).not.toHaveProperty("start_save");
    expect(starter).not.toHaveProperty("start_save_is_store");
  });
});

describe("rehashChanged", () => {
  it("hashes again a game an older launcher hashed, so rooms of its disc match it", async () => {
    const { mods, builds } = manager([await oldBuild("pplus")]);
    await mods.rehashChanged();
    const [build] = builds();
    expect(build.parts?.disc).toBe(BRAWL_NTSC_U_DISC);
    expect(build.hash).toBe(combineBuildHash({ disc: BRAWL_NTSC_U_DISC, launcher: null, sd: false }));
    expect(build.hashKey).toBe(await buildHashKey(build));
    expect(discIdentity).toHaveBeenCalledTimes(1);
  });

  it("runs once: not at the next start, even for a game whose files changed or that failed", async () => {
    const pplus = await oldBuild("pplus");
    const gone = await oldBuild("gone", { discPath: path.join(tmp, "unplugged", "gone.iso") });
    const first = manager([pplus, gone]);
    await first.mods.rehashChanged();
    expect(discIdentity).toHaveBeenCalledTimes(1);
    expect(first.settings.modsHashVersion).toBe(BUILD_HASH_VERSION);
    expect(first.builds()[1]).toEqual(gone);

    // The next start: P+'s disc changed since (it is hashed at its next Host or Join, not now).
    await writeFile(pplus.discPath, "changed");
    discIdentity.mockClear();
    const next = manager(first.builds(), first.settings);
    await next.mods.rehashChanged();
    expect(discIdentity).not.toHaveBeenCalled();
  });

  it("leaves a game hashed by this launcher", async () => {
    const current = await oldBuild("current");
    current.hashKey = await buildHashKey(current);
    const { mods, builds } = manager([current]);
    await mods.rehashChanged();
    expect(discIdentity).not.toHaveBeenCalled();
    expect(builds()).toEqual([current]);
  });

  it("keeps both of two games that are now one disc (Brawl Rev 1 and Rev 2)", async () => {
    const { mods, builds } = manager([await oldBuild("rev1"), await oldBuild("rev2", { revision: 2 })]);
    await mods.rehashChanged();
    expect(builds().map((b) => b.id)).toEqual(["rev1", "rev2"]);
    expect(builds().every((b) => b.parts?.disc === BRAWL_NTSC_U_DISC)).toBe(true);
  });
});

describe("checkFiles", () => {
  it("names the files of a game that are no longer where they were picked (Play opens its edit window on them)", async () => {
    const sdPath = path.join(tmp, "sd.raw");
    await writeFile(sdPath, "card");
    const moved = await oldBuild("moved", { launcherPath: path.join(tmp, "gone", "boot.dol"), sdPath });
    const { mods } = manager([moved, await oldBuild("fine")]);
    expect((await mods.checkFiles("fine")).missing).toEqual([]);
    expect((await mods.checkFiles("moved")).missing).toEqual(["launcher"]);
    await rm(moved.discPath);
    await rm(sdPath);
    expect((await mods.checkFiles("moved")).missing).toEqual(["disc", "launcher", "sd"]);
  });
});

describe("Brawl mods on the Settings disc", () => {
  it("move to the Brawl disc set in Settings, with their hash; another game keeps its disc", async () => {
    const settingsDisc = path.join(tmp, "Brawl (Rev 2).rvz");
    await writeFile(settingsDisc, "rev 2");
    const builtIn = await oldBuild("brawl", { builtIn: true, builtInGame: "brawl", discPath: settingsDisc });
    builtIn.parts = { disc: BRAWL_NTSC_U_DISC, launcher: null, sd: false, sdCard: null };
    const mod = await oldBuild("rex", { launcherPath: path.join(tmp, "rex.elf") });
    await writeFile(mod.launcherPath!, "rex");
    mod.parts = { disc: BRAWL_NTSC_U_DISC, launcher: "rex", sd: false, sdCard: null };
    const other = await oldBuild("tvc", { gameId: "STKE08" });
    const { mods, builds } = manager([builtIn, mod, other], {
      modBuilds: [builtIn, mod, other],
      settings: { isoPath: settingsDisc },
    });
    // Its own copy of Brawl is gone: Play finds nothing missing, the game is on the Settings disc.
    await rm(mod.discPath);
    const files = await mods.checkFiles("rex");
    expect(files.missing).toEqual([]);
    expect(files.build.discPath).toBe(settingsDisc);
    expect(files.build.hash).toBe(mod.hash);
    expect(builds().find((b) => b.id === "tvc")!.discPath).toBe(other.discPath);
  });

  it("keep their disc while no game on the Settings disc was checked as Brawl", async () => {
    const settingsDisc = path.join(tmp, "unchecked.iso");
    await writeFile(settingsDisc, "?");
    const mod = await oldBuild("rex");
    mod.parts = { disc: BRAWL_NTSC_U_DISC, launcher: null, sd: false, sdCard: null };
    const { mods } = manager([mod], { modBuilds: [mod], settings: { isoPath: settingsDisc } });
    expect((await mods.checkFiles("rex")).build.discPath).toBe(mod.discPath);
  });
});

describe("a new Wii game's save", () => {
  const BRAWL = "0001000052534245";
  const brawlData = (root: string) => path.join(root, "Wii", "title", "00010000", "52534245", "data");

  /** A Brawl mod's Dolphin folder: its launcher, maybe its SD card, and its own Brawl save. */
  async function modFolder(name: string, save: string | null): Promise<{ launcherPath: string; sdPath: string }> {
    const user = path.join(tmp, name, "User");
    const launcherPath = path.join(user, "Launcher", "Netplay Launcher.dol");
    await mkdir(path.dirname(launcherPath), { recursive: true });
    await writeFile(launcherPath, name);
    await mkdir(brawlData(user), { recursive: true });
    if (save !== null) {
      await writeFile(path.join(brawlData(user), "autosv0.bin"), save);
    }
    const sdPath = path.join(user, "Wii", "sd.raw");
    await writeFile(sdPath, "sd");
    return { launcherPath, sdPath };
  }

  async function newBuild(id: string, over: Partial<ModBuild>): Promise<ModBuild> {
    const build = await oldBuild(id, { titleId: BRAWL, ...over });
    return { ...build, hash: null, parts: null, hashKey: null };
  }

  const store = (hash: string) => titleDataDir(saveStoreDir(path.join(tmp, "netplay", "User"), hash), BRAWL);

  it("starts from the save in the mod's Dolphin folder (bug report #144)", async () => {
    const { mods, builds } = manager([await newBuild("cobalt", await modFolder("Cobalt 1.33b", "my rules"))]);
    await mods.hashBuild("cobalt");
    expect(await readFile(path.join(store(builds()[0].hash!), "autosv0.bin"), "utf8")).toBe("my rules");
  });

  it("leaves a save the store has, and a mod folder with no save", async () => {
    const { mods, builds } = manager([
      await newBuild("cobalt", await modFolder("Cobalt", "theirs")),
      await newBuild("fresh", { launcherPath: (await modFolder("Fresh", null)).launcherPath }),
    ]);
    const hash = combineBuildHash({
      disc: BRAWL_NTSC_U_DISC,
      launcher: createHash("sha256").update("Cobalt").digest("hex"),
      sd: true,
    });
    await mkdir(store(hash), { recursive: true });
    await writeFile(path.join(store(hash), "autosv0.bin"), "from rooms");
    await mods.hashBuild("cobalt");
    await mods.hashBuild("fresh");
    const [cobalt, fresh] = builds();
    expect(cobalt.hash).toBe(hash);
    expect(await readFile(path.join(store(hash), "autosv0.bin"), "utf8")).toBe("from rooms");
    expect(await readdir(store(fresh.hash!)).catch(() => [])).toEqual([]);
    // The edit window offers the mod folder's save while the store's is another one.
    const offered = (await mods.saveInfo("cobalt"))?.ownDolphin;
    expect(offered?.near).toBe(true);
    expect(offered?.folder).toBe(brawlData(path.join(tmp, "Cobalt", "User")));
    await mods.importSave("cobalt", offered!.folder);
    expect(await readFile(path.join(store(hash), "autosv0.bin"), "utf8")).toBe("theirs");
    expect((await mods.saveInfo("cobalt"))?.ownDolphin).toBeNull();
  });

  it("starts a plain disc from the save in the player's own Dolphin, not Brawl (bug report #193)", async () => {
    const TVC = "0001000053544b45";
    const own = path.join(tmp, "own Dolphin", "Wii", "title", "00010000");
    await mkdir(path.join(own, "53544b45", "data"), { recursive: true });
    await writeFile(path.join(own, "53544b45", "data", "save.dat"), "everyone unlocked");
    await mkdir(path.join(own, "52534245", "data"), { recursive: true });
    await writeFile(path.join(own, "52534245", "data", "autosv0.bin"), "NoTap");
    // (The mocked disc check gives both discs one hash: one list each.)
    const brawlList = manager([await newBuild("brawl", {})]);
    await brawlList.mods.hashBuild("brawl");
    expect(await readdir(store(brawlList.builds()[0].hash!)).catch(() => [])).toEqual([]);
    const { mods, builds } = manager([await newBuild("tvc", { gameId: "STKE08", titleId: TVC })]);
    await mods.hashBuild("tvc");
    const [tvc] = builds();
    const tvcStore = titleDataDir(saveStoreDir(path.join(tmp, "netplay", "User"), tvc.hash!), TVC);
    expect(await readFile(path.join(tvcStore, "save.dat"), "utf8")).toBe("everyone unlocked");
    // The edit window offers it only while the store's save is another one.
    expect((await mods.saveInfo("tvc"))?.ownDolphin).toBeNull();
    await writeFile(path.join(tvcStore, "save.dat"), "new save from a room");
    expect((await mods.saveInfo("tvc"))?.ownDolphin?.folder).toBe(path.join(own, "53544b45", "data"));
  });

  it("never starts from P+'s save (a card in the netplay User folder)", async () => {
    const pplus = path.join(tmp, "netplay", "User");
    await mkdir(brawlData(pplus), { recursive: true });
    await writeFile(path.join(brawlData(pplus), "autosv0.bin"), "NoTap");
    const sdPath = path.join(pplus, "Wii", "sd.raw");
    await writeFile(sdPath, "sd");
    const { mods, builds } = manager([await newBuild("brawl", { sdPath })]);
    await mods.hashBuild("brawl");
    expect(await readdir(store(builds()[0].hash!)).catch(() => [])).toEqual([]);
  });
});

describe("joinByCode", () => {
  /** A game just added: not checked yet (its check runs in the background). */
  async function unchecked(id: string, over: Partial<ModBuild> = {}): Promise<ModBuild> {
    return { ...(await oldBuild(id, over)), hash: null, parts: null, hashKey: null };
  }

  const brawlRoom = (build: Partial<PublicModRoom["build"]> = {}): PublicModRoom => ({
    code: "BKSD",
    build: {
      hash: combineBuildHash({ disc: BRAWL_NTSC_U_DISC, launcher: null, sd: false }),
      name: "Brawl",
      disc: BRAWL_NTSC_U_DISC,
      discLabel: "RSBE01",
      ...build,
    },
    hostName: "ANGE",
    players: 1,
    open: 4,
  });

  it("checks a game not checked yet and joins with it", async () => {
    const { mods } = manager([await unchecked("brawl")], undefined, brawlRoom());
    const join = vi.spyOn(mods, "join").mockResolvedValue({ outcome: "joining" });
    expect(await mods.joinByCode({ uid: "u", code: "bksd" })).toEqual({ outcome: "joining" });
    expect(join).toHaveBeenCalledWith({ buildId: "brawl", code: "BKSD", uid: "u" });
  });

  it("names the player's game when only its SD card keeps it out (bug report #158)", async () => {
    const { mods } = manager([await unchecked("rex")], undefined, brawlRoom({ name: "REX", sd: "card" }));
    const join = vi.spyOn(mods, "join");
    expect(await mods.joinByCode({ uid: "u", code: "BKSD" })).toEqual({
      outcome: "no-game",
      name: "REX",
      hash: brawlRoom().build.hash,
      discLabel: "RSBE01",
      closest: { buildId: "rex", part: "sd", roomHasCard: true },
      // For a catalog game's download (an invite's join, bug report #470).
      room: brawlRoom({ name: "REX", sd: "card" }),
    });
    expect(join).not.toHaveBeenCalled();
  });

  it("names the player's game on another disc of the room's game", async () => {
    discIdentity.mockResolvedValueOnce("ff".repeat(20));
    const { mods } = manager([await unchecked("dump")], undefined, brawlRoom());
    const result = await mods.joinByCode({ uid: "u", code: "BKSD" });
    expect(result).toMatchObject({ outcome: "no-game", closest: { buildId: "dump", part: "disc" } });
  });

  it("joins with the game the player picked for the room's mod (Joins with)", async () => {
    // Sarah's board, 2026-11-01: two mods on the room's disc, neither the room's own.
    const mod = async (id: string) => {
      const launcherPath = path.join(tmp, id, "launcher.elf");
      const sdPath = path.join(tmp, id, "sd.raw");
      await mkdir(path.join(tmp, id), { recursive: true });
      await writeFile(launcherPath, id);
      await writeFile(sdPath, id);
      return unchecked(id, { launcherPath, sdPath });
    };
    const room = brawlRoom({ name: "REX", sd: "other card" });
    const m = manager([await mod("cobalt"), await mod("rex")], undefined, room);
    const join = vi.spyOn(m.mods, "join").mockResolvedValue({ outcome: "joining" });
    await m.mods.joinByCode({ uid: "u", code: "BKSD" });
    expect(join).toHaveBeenLastCalledWith({ buildId: "cobalt", code: "BKSD", uid: "u" });

    await m.mods.setRoomGame(room.build.hash, "rex");
    expect(m.mods.getState().roomGames).toEqual({ [room.build.hash]: "rex" });
    await m.mods.joinByCode({ uid: "u", code: "BKSD" });
    expect(join).toHaveBeenLastCalledWith({ buildId: "rex", code: "BKSD", uid: "u" });

    await m.mods.setRoomGame(room.build.hash, null);
    expect(m.mods.getState().roomGames).toEqual({});
    await expect(m.mods.setRoomGame(room.build.hash, "gone")).rejects.toThrow();
  });

  it("says what each game's card would download for the Joins with menu", async () => {
    const sdPath = path.join(tmp, "card.raw");
    await writeFile(sdPath, "card");
    const withCard = await oldBuild("rex", {
      sdPath,
      parts: { disc: OLD_DISC, launcher: null, sd: true, sdCard: "card" },
    });
    const plain = await oldBuild("plain");
    const m = manager([withCard, plain]);
    // The room's card, and no card: nothing to download.
    expect(await m.mods.checkRoomCards({ uid: "u", roomRoot: "card", buildIds: ["rex", "plain", "gone"] })).toEqual({
      rex: { kind: "same" },
      plain: { kind: "same" },
    });
    // Another card whose listing the server does not have: asked without a size.
    expect(await m.mods.checkRoomCards({ uid: "u", roomRoot: "other", buildIds: ["rex"] })).toEqual({
      rex: { kind: "unknown" },
    });
  });

  it("says there is no game when the player has none of the room's, without reading other games", async () => {
    const { mods } = manager([await unchecked("mkwii", { gameId: "RMCE01" })], undefined, brawlRoom());
    const result = await mods.joinByCode({ uid: "u", code: "BKSD" });
    expect(result).toEqual({
      outcome: "no-game",
      name: "Brawl",
      hash: brawlRoom().build.hash,
      discLabel: "RSBE01",
      room: brawlRoom(),
    });
    expect(discIdentity).not.toHaveBeenCalled();
  });
});

describe("Brawl Online's own Project+", () => {
  const user = () => path.join(tmp, "netplay", "User");
  const dol = () => path.join(user(), "Launcher", "Project+ Netplay Launcher.dol");
  const card = () => path.join(user(), "Wii", "sd.raw");

  async function installPPlus(): Promise<string> {
    await mkdir(path.dirname(dol()), { recursive: true });
    await writeFile(dol(), "launcher");
    await mkdir(path.dirname(card()), { recursive: true });
    await writeFile(card(), "card");
    const iso = path.join(tmp, "brawl.iso");
    await writeFile(iso, "brawl");
    return iso;
  }

  /** The list once refreshed, with the checks it started done. */
  async function refreshed(m: ReturnType<typeof manager>): Promise<ModBuild[]> {
    await m.mods.refreshBuiltIn();
    for (const builtIn of m.builds().filter((b) => b.builtIn)) {
      await m.mods.hashBuild(builtIn.id);
    }
    return m.builds();
  }

  it("is in the list once P+ is installed and the Brawl disc set, first, and checked", async () => {
    const other = await oldBuild("nsmb", { gameId: "SMNE01" });
    other.hashKey = await buildHashKey(other);
    const m = manager([other], { modBuilds: [other], settings: { isoPath: null } });
    expect(await refreshed(m)).toEqual([other]);

    const iso = await installPPlus();
    expect(await refreshed(m)).toEqual([other]);
    (m.settings.settings as Record<string, unknown>).isoPath = iso;
    const [pplus, brawl, ...rest] = await refreshed(m);
    expect(rest).toEqual([other]);
    expect(pplus).toMatchObject({
      name: "Project+ v3.2.1",
      builtIn: true,
      autoName: false,
      discPath: iso,
      launcherPath: dol(),
      sdPath: card(),
      gameId: "RSBE01",
      titleId: "0001000052534245",
    });
    expect(pplus.parts).toMatchObject({ disc: BRAWL_NTSC_U_DISC, sd: true, sdCard: "card" });
    expect(pplus.builtInGame).toBeUndefined();
    // Brawl itself after it: the disc alone, its part P+'s (the disc read once).
    expect(brawl).toMatchObject({
      name: "Super Smash Bros. Brawl (USA)",
      builtIn: true,
      builtInGame: "brawl",
      discPath: iso,
      launcherPath: null,
      sdPath: null,
      gameId: "RSBE01",
      hash: combineBuildHash({ disc: BRAWL_NTSC_U_DISC, launcher: null, sd: false }),
    });
    expect(discIdentity).toHaveBeenCalledTimes(1);

    // Nothing changed: left as it is.
    readDiscInfo.mockClear();
    expect(await refreshed(m)).toEqual([pplus, brawl, other]);
    expect(readDiscInfo).not.toHaveBeenCalled();
  });

  it("follows the Brawl disc, and goes while there is none (back with the same save store)", async () => {
    const iso = await installPPlus();
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    const [first] = await refreshed(m);
    const rev2 = path.join(tmp, "brawl-rev2.rvz");
    await writeFile(rev2, "rev2");
    (m.settings.settings as Record<string, unknown>).isoPath = rev2;
    const [moved] = await refreshed(m);
    expect(moved).toMatchObject({ id: first.id, discPath: rev2, builtIn: true });
    expect(moved.hashKey).not.toBe(first.hashKey);
    // The same disc's game data: the same hash, so the same save.
    expect(moved.hash).toBe(first.hash);

    (m.settings.settings as Record<string, unknown>).isoPath = null;
    expect(await refreshed(m)).toEqual([]);
    (m.settings.settings as Record<string, unknown>).isoPath = rev2;
    const [back] = await refreshed(m);
    expect(back.hash).toBe(first.hash);
  });

  it("added while Dolphin is open, is checked once it closes, so rooms list it in Joins with", async () => {
    const iso = await installPPlus();
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    netplayRunning = true;
    await m.mods.refreshBuiltIn();
    await m.mods.refreshBuiltIn();
    const [unchecked] = m.builds();
    expect(unchecked).toMatchObject({ builtIn: true, hash: null, parts: null });
    expect(discIdentity).not.toHaveBeenCalled();
    const room = { hash: "r".repeat(64), name: "REX", disc: BRAWL_NTSC_U_DISC, discLabel: "RSBE01", sd: "rex" };
    expect(matchRoom(room, m.builds()).choices).toEqual([]);

    // Closed: the tab asks for the state again, which checks it.
    netplayRunning = false;
    await m.mods.refreshBuiltIn();
    await vi.waitFor(() => expect(m.builds()[0].parts).toBeTruthy());
    const [checked] = m.builds();
    expect(checked.parts).toMatchObject({ disc: BRAWL_NTSC_U_DISC, sdCard: "card" });
    expect(matchRoom(room, m.builds()).choices.map((b) => b.id)).toEqual([checked.id]);
  });

  it("is the game the player added from the game files folder (Add mod folder)", async () => {
    const iso = await installPPlus();
    const added: ModBuild = {
      id: "added",
      name: "netplay",
      discPath: iso,
      launcherPath: dol(),
      sdPath: card(),
      hash: null,
      hashKey: null,
    };
    const m = manager([added], { modBuilds: [added], settings: { isoPath: iso } });
    const builds = await refreshed(m);
    expect(builds).toHaveLength(2);
    expect(builds[0]).toMatchObject({ id: "added", name: "Project+ v3.2.1", builtIn: true });
  });

  it("stays beside a copy of P+ the player added from elsewhere (the same hash)", async () => {
    const iso = await installPPlus();
    const elsewhere = path.join(tmp, "P+ Dolphin", "User");
    await mkdir(path.join(elsewhere, "Launcher"), { recursive: true });
    await mkdir(path.join(elsewhere, "Wii"), { recursive: true });
    await writeFile(path.join(elsewhere, "Launcher", "Project+ Netplay Launcher.dol"), "launcher");
    await writeFile(path.join(elsewhere, "Wii", "sd.raw"), "card");
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    const [pplus, brawl] = await refreshed(m);
    const copy = await m.mods.addBuild({
      name: "",
      discPath: iso,
      launcherPath: path.join(elsewhere, "Launcher", "Project+ Netplay Launcher.dol"),
      sdPath: path.join(elsewhere, "Wii", "sd.raw"),
    });
    // The player's copy is the duplicate: it goes, P+ stays.
    await expect(m.mods.hashBuild(copy.id)).rejects.toThrow(/already have this game: Project\+ v3.2.1/);
    expect(m.builds().map((b) => b.id)).toEqual([pplus.id, brawl.id]);
  });

  it("keeps a copy of P+ the player added from elsewhere with another SD card", async () => {
    // Sarah's board, 2026-11-01: a game she had not added took over her new folder's
    // configs. The build hash leaves the card out; rooms tell games by it.
    const iso = await installPPlus();
    const elsewhere = path.join(tmp, "P+ Dolphin", "User");
    await mkdir(path.join(elsewhere, "Launcher"), { recursive: true });
    await mkdir(path.join(elsewhere, "Wii"), { recursive: true });
    await writeFile(path.join(elsewhere, "Launcher", "Project+ Netplay Launcher.dol"), "launcher");
    await writeFile(path.join(elsewhere, "Wii", "sd.raw"), "my music");
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } }, null, undefined, (_tool, sd) =>
      readFile(sd, "utf8"),
    );
    const [pplus] = await refreshed(m);
    const copy = await m.mods.addBuild({
      name: "My P+",
      discPath: iso,
      launcherPath: path.join(elsewhere, "Launcher", "Project+ Netplay Launcher.dol"),
      sdPath: path.join(elsewhere, "Wii", "sd.raw"),
    });
    const hashed = await m.mods.hashBuild(copy.id);
    expect(hashed.hash).toBe(pplus.hash);
    expect(hashed.parts?.sdCard).toBe("my music");
    expect(m.builds().map((b) => b.name)).toEqual(["Project+ v3.2.1", "Super Smash Bros. Brawl (USA)", "My P+"]);
  });

  it("cannot be removed or have its files changed", async () => {
    const iso = await installPPlus();
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    const [pplus, brawl] = await refreshed(m);
    await expect(m.mods.removeBuild(pplus.id)).rejects.toThrow(/Project\+ v3.2.1 is built into Brawl Online/);
    await expect(m.mods.updateBuild(pplus.id, { sdPath: null })).rejects.toThrow(/Brawl Online's own/);
    await expect(m.mods.removeBuild(brawl.id)).rejects.toThrow(/Brawl \(USA\) is built into Brawl Online/);
    await expect(m.mods.updateBuild(brawl.id, { name: "Mine" })).rejects.toThrow(/Brawl Online's own/);
    expect(m.builds()).toEqual([pplus, brawl]);
  });

  it("never has its SD card overwritten by a room's", async () => {
    const iso = await installPPlus();
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    const [pplus] = await refreshed(m);
    expect(await m.mods.join({ buildId: pplus.id, code: "BKSD", uid: "u", sdSync: "overwrite" })).toEqual({
      outcome: "joining",
    });
    expect(m.launches).toEqual([expect.objectContaining({ join: "BKSD", sd_sync: "yes" })]);
    // Dolphin's own question too.
    await mkdir(path.join(user(), "Online"), { recursive: true });
    await m.mods.request({ op: "sd-sync", choice: "overwrite" });
    const request = JSON.parse(await readFile(path.join(user(), "Online", "mods-request.json"), "utf8"));
    expect(request).toMatchObject({ op: "sd-sync", choice: "yes" });
    await m.closeAll();
  });

  it("plays a room of the plain Brawl disc with the built-in Brawl", async () => {
    // Sarah's board, 2026-10-30: a plain Brawl room showed "SD card: - x" to a player whose only
    // game on the disc was P+ (with no SD card it could simply be off). Since
    // 2026-11-24 Brawl itself is built in, so no game is added for it.
    const iso = await installPPlus();
    const hash = combineBuildHash({ disc: BRAWL_NTSC_U_DISC, launcher: null, sd: false });
    const room: PublicModRoom = {
      code: "BKSD",
      build: { hash, name: "Super Smash Bros. Brawl", disc: BRAWL_NTSC_U_DISC, discLabel: "RSBE01", sd: "" },
      hostName: "ANGE",
      players: 1,
      open: 4,
      started: false,
    };
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } }, room);
    const [, brawl] = await refreshed(m);
    expect(brawl).toMatchObject({ builtInGame: "brawl", hash });
    discIdentity.mockClear();
    expect(await m.mods.joinByCode({ uid: "u", code: "BKSD" })).toEqual({ outcome: "joining" });
    expect(m.builds()).toHaveLength(2);
    expect(m.launches).toEqual([
      expect.objectContaining({ join: "BKSD", build: expect.objectContaining({ hash }), starter: true }),
    ]);
    expect(discIdentity).not.toHaveBeenCalled();
    await m.closeAll();
  });

  it("is the disc-only Brawl the player added, with its codes", async () => {
    const iso = await installPPlus();
    const codes = {
      on: [{ name: "Mine", kind: "gecko" as const, lines: ["04001234 00000001"], source: "yours" as const }],
      yours: [],
      changed: true,
    };
    // Another file of the disc, checked: it becomes the built-in Brawl, on the Settings disc.
    const mine = await oldBuild("mine", {
      name: "My Brawl",
      parts: { disc: BRAWL_NTSC_U_DISC, launcher: null, sd: false, sdCard: null },
      codes,
    });
    const nsmb = await oldBuild("nsmb", { gameId: "SMNE01" });
    const m = manager([nsmb, mine], { modBuilds: [nsmb, mine], settings: { isoPath: iso } });
    const builds = await refreshed(m);
    expect(builds.map((b) => b.id)).toEqual([expect.any(String), "mine", "nsmb"]);
    expect(builds[1]).toMatchObject({
      name: "Super Smash Bros. Brawl (USA)",
      builtInGame: "brawl",
      discPath: iso,
      codes,
    });
  });

  it("runs the recommended codes in its rooms", async () => {
    const iso = await installPPlus();
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    const [pplus, brawl] = await refreshed(m);
    await m.mods.host({ buildId: brawl.id, public: true });
    const names = (hostArg(m.launches[0]).codes ?? []).map((c) => c.name);
    expect(names).toContain("Global Brawl Netplay Settings V1");
    expect(names).toContain("Global Brawl Netplay Settings V2");
    expect(m.builds()[1].codes).toMatchObject({ changed: false });
    await m.closeAll();
    // P+ runs its own (its launcher's code handler).
    await m.mods.host({ buildId: pplus.id, public: true });
    expect(m.launches[1]).not.toHaveProperty("codes");
    await m.closeAll();
  });

  it("hosts a lobby, with each code's key for its members (docs/design/room-lobby.md)", async () => {
    const iso = await installPPlus();
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    const [, brawl] = await refreshed(m);
    await m.mods.host({ buildId: brawl.id, public: true });
    const arg = hostArg(m.launches[0]);
    expect(arg.lobby).toBe(true);
    expect(arg.codes!.length).toBeGreaterThan(0);
    expect(arg.codeKeys).toEqual(arg.codes!.map(codeKey));
    await m.closeAll();
  });

  it("starts a lobby's game with the others on codes from its own lists, else asks first", async () => {
    // Sarah's board, 2026-12-04: joining a room that has not started is safe (nothing of the host's comes to the
    // player's machine); joining one that has, or that this player cannot boot as the room does, loads the host's
    // game, and the player is asked first.
    const iso = await installPPlus();
    const hash = combineBuildHash({ disc: BRAWL_NTSC_U_DISC, launcher: null, sd: false });
    const room: PublicModRoom = {
      code: "LBBY",
      build: { hash, name: "Super Smash Bros. Brawl", disc: BRAWL_NTSC_U_DISC, discLabel: "RSBE01", sd: "" },
      hostName: "ANGE",
      players: 1,
      open: 4,
      started: false,
    };
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } }, room);
    const [, brawl] = await refreshed(m);
    const recommended = (await m.mods.codeLists(brawl.id)).lists.recommended.slice(0, 2);
    room.build.codes = ["Host's first", "Host's second"];
    room.build.codeKeys = recommended.map(codeKey);
    expect(await m.mods.join({ buildId: brawl.id, code: "LBBY", uid: "u" })).toEqual({ outcome: "joining" });
    expect(m.launches[0]).toMatchObject({
      join: "LBBY",
      starter: true,
      // The room's names, this player's own lines.
      codes: recommended.map((c, i) => ({ name: room.build.codes![i], kind: c.kind, lines: c.lines })),
    });
    await m.closeAll();

    // A code this player does not have: asked, then joins after the start (no codes of its own).
    room.build.codeKeys = [codeKey(recommended[0]), codeKey({ kind: "gecko", lines: ["04000000 DEADBEEF"] })];
    expect(await m.mods.join({ buildId: brawl.id, code: "LBBY", uid: "u" })).toEqual({
      outcome: "warning",
      buildId: brawl.id,
      code: "LBBY",
      hostName: "ANGE",
      codes: room.build.codes,
      roomName: "Super Smash Bros. Brawl",
      gameName: brawl.name,
    });
    expect(m.launches).toHaveLength(1);
    expect(await m.mods.join({ buildId: brawl.id, code: "LBBY", uid: "u", trustHost: true })).toEqual({
      outcome: "joining",
    });
    expect(m.launches[1]).toMatchObject({ join: "LBBY" });
    expect(m.launches[1]).not.toHaveProperty("starter");
    expect(m.launches[1]).not.toHaveProperty("codes");
    await m.closeAll();

    // Play's join (a stranger's room) never asks: it fails, and Play opens the player's own search room.
    await expect(m.mods.join({ buildId: brawl.id, code: "LBBY", uid: "u", search: true })).rejects.toThrow(
      "Room not found.",
    );
    expect(m.launches).toHaveLength(2);

    // A room whose game runs (or a server too old to say): asked; Play's join fails.
    room.build.codeKeys = recommended.map(codeKey);
    for (const started of [true, undefined]) {
      room.started = started;
      expect(await m.mods.join({ buildId: brawl.id, code: "LBBY", uid: "u" })).toMatchObject({ outcome: "warning" });
      await expect(m.mods.join({ buildId: brawl.id, code: "LBBY", uid: "u", search: true })).rejects.toThrow(
        "Room not found.",
      );
    }
    expect(m.launches).toHaveLength(2);
  });

  it("leaves another game's overwrite as the player chose", async () => {
    const iso = await installPPlus();
    const rex: ModBuild = {
      id: "rex",
      name: "REX",
      discPath: iso,
      launcherPath: null,
      sdPath: card(),
      hash: null,
      hashKey: null,
    };
    const m = manager([rex], { modBuilds: [rex], settings: { isoPath: null } });
    await m.mods.join({ buildId: "rex", code: "BKSD", uid: "u", sdSync: "overwrite" });
    expect(m.launches).toEqual([expect.objectContaining({ sd_sync: "overwrite" })]);
    await m.closeAll();
  });

  it("hands Dolphin the room card's listing the SD card question fetched", async () => {
    // Sarah's board, 2026-11-14: a joiner of a REX room waited 70 s for the players to send the
    // 2.3 MB list of the room's card, right after the launcher had fetched it for the question.
    const iso = await installPPlus();
    const rex: ModBuild = {
      id: "rex",
      name: "REX",
      discPath: iso,
      launcherPath: null,
      sdPath: card(),
      hash: null,
      hashKey: null,
    };
    const root = "e7".repeat(32);
    const room: PublicModRoom = {
      code: "BKSD",
      build: { hash: "r".repeat(64), name: "REX", disc: BRAWL_NTSC_U_DISC, discLabel: "RSBE01", sd: root },
      hostName: "NEST",
      players: 2,
      open: 2,
    };
    const listing = new Uint8Array([4, 0, 0, 0, 1, 2, 3, 4]);
    const fetched: string[] = [];
    const listings: SdListingStore = {
      upload: async () => undefined,
      fetch: async (_uid, r) => {
        fetched.push(r);
        return listing;
      },
    };
    const m = manager([rex], { modBuilds: [rex], settings: { isoPath: null } }, room, undefined, undefined, listings);
    // The question first (DolphinTool is not there: a card that differs by an unknown size).
    expect(await m.mods.join({ buildId: "rex", code: "BKSD", uid: "u" })).toMatchObject({ outcome: "sd-card" });
    expect(m.launches).toEqual([]);
    // Yes: Dolphin gets the same listing, not fetched again.
    await m.mods.join({ buildId: "rex", code: "BKSD", uid: "u", sdSync: "yes" });
    expect(fetched).toEqual([root]);
    const arg = m.launches[0] as Extract<ModsRoomArg, { join: string }>;
    expect(arg).toMatchObject({ join: "BKSD", sd_sync: "yes" });
    expect(arg.sd_listing).toBe(path.join(user(), "Online", "room-sd-listing.bin"));
    expect(new Uint8Array(await readFile(arg.sd_listing!))).toEqual(listing);
    await m.closeAll();
  });

  it("leaves the listing out when the room plays the game's own card", async () => {
    const iso = await installPPlus();
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    const [pplus] = await refreshed(m);
    await m.mods.join({ buildId: pplus.id, code: "BKSD", uid: "u", sdSync: "yes" });
    expect(m.launches).toEqual([expect.not.objectContaining({ sd_listing: expect.anything() })]);
    await m.closeAll();
  });

  it("boots a game of the list that is only an SD card with its codes, in its hash", async () => {
    const iso = await installPPlus();
    const sdPath = path.join(tmp, "netplay", "games", "universe", "sd.raw");
    await mkdir(path.dirname(sdPath), { recursive: true });
    await writeFile(sdPath, "card");
    const cardCodes = { gct: "/codes/RSBE01.gct", config: "/gameconfig.txt" };
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    await m.mods.setCatalogGames([
      { id: "universe", name: "Universe", release: "3.0", launcherPath: null, sdPath, cardCodes },
    ]);
    const universe = () => m.builds().find((b) => b.catalogId === "universe")!;
    expect(universe()).toMatchObject({ launcherPath: null, sdPath, cardCodes });
    await vi.waitFor(() => expect(universe().parts).toBeTruthy());
    expect(universe().parts!.codes).toBe("/codes/RSBE01.gct|/gameconfig.txt");
    expect(universe().hash).toBe(combineBuildHash(universe().parts!));
    expect(universe().hash).not.toBe(combineBuildHash({ ...universe().parts!, codes: null }));
    await m.closeAll();
  });

  it("are games of the list on the Settings disc, follow a new release, and leave when deleted", async () => {
    const iso = await installPPlus();
    const folder = path.join(tmp, "netplay", "games", "rex");
    await mkdir(path.join(folder, "launcher"), { recursive: true });
    const launcherPath = path.join(folder, "launcher", "REX Launcher.elf");
    const sdPath = path.join(folder, "sd.raw");
    await writeFile(launcherPath, "elf");
    await writeFile(sdPath, "card of release 1");
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    await m.mods.setCatalogGames([{ id: "rex", name: "REX", release: "1", launcherPath, sdPath }]);
    const rex = () => m.builds().find((b) => b.catalogId === "rex")!;
    expect(rex()).toMatchObject({
      name: "REX 1",
      builtIn: true,
      catalogRelease: "1",
      discPath: iso,
      launcherPath,
      sdPath,
    });
    // Brawl Online's own Project+ and Brawl are still themselves, before it.
    expect(m.builds().map((b) => b.catalogId ?? (b.builtInGame || "pplus"))).toEqual(["pplus", "brawl", "rex"]);
    // Its files are the launcher's: it is not taken off the list by hand.
    await expect(m.mods.removeBuild(rex().id)).rejects.toThrow(/built into/);
    const id = rex().id;
    await vi.waitFor(() => expect(rex().parts).toBeTruthy());

    // A new release: the same game of the list, checked again.
    await writeFile(sdPath, "card of release 2, longer");
    await m.mods.setCatalogGames([{ id: "rex", name: "REX", release: "2", launcherPath, sdPath }]);
    expect(rex()).toMatchObject({ id, name: "REX 2", catalogRelease: "2" });
    await vi.waitFor(() => expect(rex().parts).toBeTruthy());

    // No Brawl disc: the catalog's games leave with the two built-in ones, and come back with it.
    (m.settings.settings as Record<string, unknown>).isoPath = null;
    await m.mods.refreshBuiltIn();
    expect(m.builds()).toEqual([]);
    (m.settings.settings as Record<string, unknown>).isoPath = iso;
    await refreshed(m);
    expect(rex()).toMatchObject({ name: "REX 2" });

    // Its folder deleted outside the launcher: still on the list, missing, until it is downloaded again.
    const back = rex().id;
    await m.mods.setCatalogGames([]);
    expect(rex()).toMatchObject({ id: back, missing: true });
    await m.mods.setCatalogGames([{ id: "rex", name: "REX", release: "2", launcherPath, sdPath, missing: true }]);
    expect(rex()).toMatchObject({ id: back, missing: true });
    await m.mods.setCatalogGames([{ id: "rex", name: "REX", release: "2", launcherPath, sdPath }]);
    expect(rex().missing).toBeUndefined();
    await vi.waitFor(() => expect(rex().parts).toBeTruthy());
    // A download that did not finish: no game to play.
    await m.mods.setCatalogGames([{ id: "rex", name: "REX", release: "3", launcherPath, sdPath, partial: true }]);
    expect(m.builds().some((b) => b.catalogId)).toBe(false);
    await m.mods.setCatalogGames([{ id: "rex", name: "REX", release: "2", launcherPath, sdPath }]);

    // Delete locally: off the list.
    await m.mods.setCatalogGames([], "rex");
    expect((await refreshed(m)).some((b) => b.catalogId)).toBe(false);
    expect(m.builds().length).toBe(2);
  });

  it("start their save from the catalog's, once, over a save their rooms made before it (items on)", async () => {
    // Sarah's board, 2026-12-03: the built-in Brawl mods did not start from their default save on first boot, so
    // items were on.
    const iso = await installPPlus();
    const folder = path.join(tmp, "netplay", "games", "rex");
    const launcherPath = path.join(folder, "launcher", "REX Launcher.elf");
    const sdPath = path.join(folder, "sd.raw");
    const saveDir = path.join(folder, "save", "data");
    await mkdir(path.dirname(launcherPath), { recursive: true });
    await mkdir(saveDir, { recursive: true });
    await writeFile(launcherPath, "elf");
    await writeFile(sdPath, "card");
    await writeFile(path.join(saveDir, "autosv0.bin"), "items off");
    await writeFile(path.join(saveDir, "banner.bin"), "banner");
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    await m.mods.setCatalogGames([{ id: "rex", name: "REX", release: "1", launcherPath, sdPath, saveDir }]);
    const rex = () => m.builds().find((b) => b.catalogId === "rex")!;
    await vi.waitFor(() => expect(rex().hash).toBeTruthy());
    const user = path.join(tmp, "netplay", "User");
    const data = titleDataDir(saveStoreDir(user, rex().hash!), "0001000052534245");
    // A launcher from before saves: its rooms made the game's own save.
    await mkdir(data, { recursive: true });
    await writeFile(path.join(data, "autosv0.bin"), "items on");
    await m.mods.playOffline(rex().id);
    await m.closeAll();
    expect(await readFile(path.join(data, "autosv0.bin"), "utf8")).toBe("items off");
    expect(await readFile(path.join(data, "banner.bin"), "utf8")).toBe("banner");
    const [backup] = await readdir(path.join(user, "SaveBackups", rex().hash!.slice(0, 16)));
    expect(
      await readFile(path.join(user, "SaveBackups", rex().hash!.slice(0, 16), backup, "data", "autosv0.bin"), "utf8"),
    ).toBe("items on");
    // What the game writes from then on is the player's: never replaced again.
    await writeFile(path.join(data, "autosv0.bin"), "the player's rules");
    await m.mods.playOffline(rex().id);
    await m.closeAll();
    expect(await readFile(path.join(data, "autosv0.bin"), "utf8")).toBe("the player's rules");
  });

  it("keep the save of the player's own copy of a catalog game, and give one only when it has none", async () => {
    const iso = await installPPlus();
    const folder = path.join(tmp, "my REX");
    const saveDir = path.join(tmp, "netplay", "games", "rex", "save", "data");
    await mkdir(folder, { recursive: true });
    await mkdir(saveDir, { recursive: true });
    const launcherPath = path.join(folder, "REX Launcher.elf");
    const sdPath = path.join(folder, "sd.raw");
    await writeFile(launcherPath, "elf");
    await writeFile(sdPath, "card");
    await writeFile(path.join(saveDir, "autosv0.bin"), "items off");
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } });
    const own = { id: "rex", name: "REX", release: "1", launcherPath, sdPath, saveDir, own: true };
    await m.mods.setCatalogGames([own]);
    const rex = () => m.builds().find((b) => b.catalogId === "rex")!;
    await vi.waitFor(() => expect(rex().hash).toBeTruthy());
    const data = titleDataDir(saveStoreDir(path.join(tmp, "netplay", "User"), rex().hash!), "0001000052534245");
    await mkdir(data, { recursive: true });
    await writeFile(path.join(data, "autosv0.bin"), "from their own Dolphin");
    await m.mods.playOffline(rex().id);
    await m.closeAll();
    expect(await readFile(path.join(data, "autosv0.bin"), "utf8")).toBe("from their own Dolphin");
  });

  it("start their lobbies from the host's save, sent to the starters without collect.vff", async () => {
    // Bug report #461 (TREV#867): "Still forced to toggle items off every time I boot up a room". A lobby's game
    // started with no save, so with Brawl's own rules (items on). Since 2026-12-04 the host's save
    // goes out on room start, with no warning, without collect.vff (Stage Builder stages).
    const iso = await installPPlus();
    const folder = path.join(tmp, "netplay", "games", "rex");
    const launcherPath = path.join(folder, "launcher", "REX Launcher.elf");
    const sdPath = path.join(folder, "sd.raw");
    const saveDir = path.join(folder, "save", "data");
    await mkdir(path.dirname(launcherPath), { recursive: true });
    await mkdir(saveDir, { recursive: true });
    await writeFile(launcherPath, "elf");
    await writeFile(sdPath, "card");
    await writeFile(path.join(saveDir, "autosv0.bin"), "items off");
    await writeFile(path.join(saveDir, COLLECT_VFF), "the makers' stages");
    const vff = path.join(tmp, "empty.vff");
    await writeFile(vff, "empty collect.vff");
    const server = new Map<string, Uint8Array>();
    const store: RoomSaveStore = {
      upload: async (_uid, key, pack) => void server.set(key, pack),
      fetch: async (_uid, key) => server.get(key) ?? null,
    };
    const room: PublicModRoom = {
      code: "LBBY",
      build: { hash: "", name: "REX" },
      hostName: "ANGE",
      players: 1,
      open: 4,
    };
    const m = manager([], { modBuilds: [], settings: { isoPath: iso } }, room, undefined, undefined, undefined, {
      store,
      collectVff: async () => vff,
    });
    await m.mods.setCatalogGames([{ id: "rex", name: "REX", release: "1", launcherPath, sdPath, saveDir }]);
    const rex = () => m.builds().find((b) => b.catalogId === "rex")!;
    await vi.waitFor(() => expect(rex().parts).toBeTruthy());
    const read = (dir: string, name: string) => readFile(path.join(dir, name), "utf8");

    // The first room: the host's store starts from the makers' save.
    await m.mods.host({ buildId: rex().id, public: true, uid: "host" });
    const arg = hostArg(m.launches[0]);
    const key = arg.build.save!;
    expect(arg).toMatchObject({ lobby: true, start_save: expect.any(String) });
    expect(unpackRoomSave(server.get(key)!, key).map((f) => f.name)).toEqual(["autosv0.bin"]);
    expect(await read(arg.start_save!, "autosv0.bin")).toBe("items off");
    expect(await read(arg.start_save!, COLLECT_VFF)).toBe("empty collect.vff");
    await m.closeAll();

    // What the host's game wrote since (name tags, rules) goes with its next room; its stages stay home.
    const data = titleDataDir(saveStoreDir(path.join(tmp, "netplay", "User"), rex().hash!), "0001000052534245");
    await writeFile(path.join(data, "autosv0.bin"), "the host's tags and rules");
    await writeFile(path.join(data, COLLECT_VFF), "the host's own stages");
    await m.mods.host({ buildId: rex().id, public: true, uid: "host" });
    const next = hostArg(m.launches[1]);
    expect(next.build.save).not.toBe(key);
    expect(await read(next.start_save!, "autosv0.bin")).toBe("the host's tags and rules");
    expect(await read(next.start_save!, COLLECT_VFF)).toBe("empty collect.vff");
    await m.closeAll();

    // A starter boots from the host's save, from the server, with the same empty collect.vff.
    room.build = { ...next.build };
    room.started = false;
    expect(await m.mods.join({ buildId: rex().id, code: "LBBY", uid: "starter" })).toEqual({ outcome: "joining" });
    const joined = m.launches[2] as Extract<ModsRoomArg, { join: string }>;
    expect(joined).toMatchObject({ join: "LBBY", starter: true, start_save: expect.any(String) });
    expect(await read(joined.start_save!, "autosv0.bin")).toBe("the host's tags and rules");
    expect(await read(joined.start_save!, COLLECT_VFF)).toBe("empty collect.vff");
    await m.closeAll();

    // A save the server does not have: asked, then the host's game after the start.
    room.build.save = "0".repeat(64);
    expect(await m.mods.join({ buildId: rex().id, code: "LBBY", uid: "starter" })).toMatchObject({
      outcome: "warning",
    });
    expect(m.launches).toHaveLength(3);

    // A room without one (an older host): the game starts with no save, as the host's.
    delete room.build.save;
    expect(await m.mods.join({ buildId: rex().id, code: "LBBY", uid: "starter" })).toEqual({ outcome: "joining" });
    expect(m.launches[3]).toMatchObject({ starter: true });
    expect(m.launches[3]).not.toHaveProperty("start_save");
    await m.closeAll();
  });

  it("makes a game the player added that is a catalog game file for file that game, its codes kept", async () => {
    const iso = await installPPlus();
    const folder = path.join(tmp, "my REX");
    await mkdir(folder, { recursive: true });
    const launcherPath = path.join(folder, "REX Launcher.elf");
    const sdPath = path.join(folder, "sd.raw");
    await writeFile(launcherPath, "elf");
    await writeFile(sdPath, "card of release 1");
    const on = [{ name: "Mine", kind: "gecko" as const, lines: ["04000000 00000001"], source: "yours" as const }];
    const mine = await oldBuild("mine", {
      name: "My REX",
      discPath: iso,
      launcherPath,
      sdPath,
      codes: { on, yours: [] },
    });
    const m = manager([mine], { modBuilds: [mine], settings: { isoPath: iso } });
    await refreshed(m);
    await m.mods.hashBuild("mine");
    const parts = m.builds().find((b) => b.id === "mine")!.parts!;
    // What the games manager asks: its card and launcher the catalog's, its files as they were checked.
    expect(await m.mods.ownCopyOf({ cardRoot: parts.sdCard!, launcherSha256: parts.launcher! })).toEqual({
      launcherPath,
      sdPath,
    });
    expect(await m.mods.ownCopyOf({ cardRoot: "0".repeat(64), launcherSha256: parts.launcher! })).toBeNull();

    // The games manager took it: one game, the catalog's, with the player's id, codes and files.
    await m.mods.setCatalogGames([{ id: "rex", name: "REX", release: "1", launcherPath, sdPath, own: true }]);
    const rex = m.builds().filter((b) => b.catalogId === "rex");
    expect(rex).toHaveLength(1);
    expect(rex[0]).toMatchObject({ id: "mine", name: "REX 1", builtIn: true, launcherPath, sdPath, codes: { on } });
    expect(m.builds().some((b) => b.id === "mine" && !b.catalogId)).toBe(false);

    // Written to since (played offline): not the catalog's card any more.
    await writeFile(sdPath, "card of release 1, with the player's settings");
    expect(await m.mods.ownCopyOf({ cardRoot: parts.sdCard!, launcherSha256: parts.launcher! })).toBeNull();
  });
});

describe("room codes", () => {
  /** A game ini in a Dolphin User folder's GameSettings. */
  async function gameIni(user: string, name: string, lines: string[]): Promise<void> {
    await mkdir(path.join(user, "GameSettings"), { recursive: true });
    await writeFile(path.join(user, "GameSettings", `${name}.ini`), lines.join("\r\n"));
  }
  const own = () => path.join(tmp, "own Dolphin");
  const netplay = () => path.join(tmp, "netplay", "User");
  async function marioParty(over: Partial<ModBuild> = {}): Promise<ModBuild> {
    return oldBuild("mp6", { gameId: "GP6E01", revision: 0, platform: "gamecube", ...over });
  }

  it("starts with the codes on in the player's Dolphins, and its room runs them", async () => {
    await gameIni(own(), "GP6E01", [
      "[Gecko]",
      "$Faster Boot Time [gamemasterplc]",
      "204cdc74 386003e8",
      "*Skips the intro",
      "$Off",
      "04001238 00000002",
      "[Gecko_Enabled]",
      "$Faster Boot Time",
    ]);
    // Brawl Online's own Dolphin, by the 3-letter name; and a code of Dolphin's list turned on there.
    await gameIni(netplay(), "GP6", [
      "[ActionReplay]",
      "$Marker",
      "04002F04 CAFEBABE",
      "[ActionReplay_Enabled]",
      "$Marker",
      "[Gecko_Enabled]",
      "$QOL - Instant Text Display",
    ]);
    const m = manager([await marioParty()]);
    await m.mods.host({ buildId: "mp6", public: true });
    expect(hostArg(m.launches[0]).codes).toEqual([
      { name: "Marker", kind: "ar", lines: ["04002F04 CAFEBABE"] },
      { name: "Faster Boot Time", kind: "gecko", lines: ["204CDC74 386003E8"] },
      {
        name: "QOL - Instant Text Display",
        kind: "gecko",
        lines: [expect.stringMatching(/^[0-9A-F]{8} [0-9A-F]{8}$/)],
      },
    ]);
    // Kept with the game: the player's Dolphin changing later changes nothing.
    expect(m.builds()[0].codes?.on.map((c) => c.source)).toEqual(["own", "own", "dolphin"]);
    await m.closeAll();
  });

  it("starts a Brawl game with the recommended ones only (its inis are an old P+ netplay setup's)", async () => {
    await gameIni(own(), "RSBE01", ["[Gecko]", "+$Netplay Code", "04001234 00000001"]);
    const m = manager([await oldBuild("rex")]);
    await m.mods.host({ buildId: "rex", public: true });
    const codes = m.builds()[0].codes!;
    expect(codes.on.length).toBeGreaterThan(0);
    expect(codes.on.every((c) => c.source === "recommended")).toBe(true);
    expect(hostArg(m.launches[0]).codes?.map((c) => c.name)).toEqual(codes.on.map((c) => c.name));
    await m.closeAll();
  });

  it("runs none for a mod booted by its launcher (its own Gecko code handler is where Dolphin's goes)", async () => {
    const launcherPath = path.join(tmp, "minus.dol");
    await writeFile(launcherPath, "launcher");
    const on = [{ name: "Old", kind: "gecko" as const, lines: ["04000000 00000001"], source: "yours" as const }];
    const m = manager([await oldBuild("minus", { launcherPath, codes: { on, yours: [] } })]);
    await m.mods.host({ buildId: "minus", public: true });
    expect(m.launches[0]).not.toHaveProperty("codes");
    await m.closeAll();
    await expect(m.mods.setCodes("minus", { on, yours: [] })).rejects.toThrow(/its own codes/);
  });

  it("lists the player's Dolphin's, Dolphin's own and the database's", async () => {
    await gameIni(own(), "GP6E01", ["[Gecko]", "$Mine", "04000004 00000001"]);
    const database = [
      "GP6E01",
      "Mario Party 6",
      "",
      "Moon Jump [someone]",
      "28000000 00000000",
      "Hold A",
      "",
      "Bad [x]",
      "2834XXXX YYYYZZZZ",
      "",
    ].join("\r\n");
    const m = manager([await marioParty()], undefined, null, async (id) => (id === "GP6E01" ? database : null));
    const { codes, lists } = await m.mods.codeLists("mp6");
    expect(codes).toEqual({ on: [], yours: [], changed: false });
    expect(lists.own.map((c) => c.name)).toEqual(["Mine"]);
    expect(lists.ownFiles).toEqual([path.join(own(), "GameSettings", "GP6E01.ini")]);
    // Dolphin's list for Mario Party 6 (dolphin_codes.json).
    expect(lists.dolphin.length).toBeGreaterThan(50);
    expect(lists.dolphin.find((c) => c.name === "QOL - Auto Advance Text Boxes")?.notes).toContain("without pushing A");
    expect(await m.mods.databaseCodes("mp6")).toEqual([
      { name: "Moon Jump", kind: "gecko", lines: ["28000000 00000000"], author: "someone", notes: "Hold A" },
      { name: "Bad", kind: "gecko", lines: ["2834XXXX YYYYZZZZ"], author: "x" },
    ]);
  });

  it("starts Tatsunoko vs. Capcom with the recommended codes, until the player changes them", async () => {
    const tvc = await oldBuild("tvc", { gameId: "STKE08", revision: 0, platform: "wii" });
    const m = manager([tvc, { ...tvc, id: "older", codes: { on: [], yours: [] } }]);
    await m.mods.seedCodes();
    for (const build of m.builds()) {
      expect(build.codes?.on.map((c) => c.source)).toEqual(["recommended", "recommended"]);
      expect(build.codes).toMatchObject({ changed: false, recommended: expect.any(String) });
    }
    const { codes, lists } = await m.mods.codeLists("tvc");
    expect(lists.recommended.map((c) => c.name)).toEqual(codes.on.map((c) => c.name));
    // Kept as it was: not a change.
    expect((await m.mods.setCodes("tvc", codes)).changed).toBe(false);
    const kept = await m.mods.setCodes("tvc", { ...codes, on: codes.on.slice(1) });
    expect(kept).toMatchObject({ changed: true, recommended: codes.recommended });
    await m.mods.host({ buildId: "tvc", public: true });
    expect(hostArg(m.launches[0]).codes).toEqual([{ name: codes.on[1].name, kind: "gecko", lines: codes.on[1].lines }]);
    await m.closeAll();
  });

  it("keeps the codes checked, and not while the game's room is open", async () => {
    const m = manager([await marioParty({ codes: { on: [], yours: [] } })]);
    const mine = { name: "Turn count 30 \u0007", kind: "gecko" as const, lines: ["0426b6a0  0000001e"] };
    const kept = await m.mods.setCodes("mp6", {
      yours: [mine],
      on: [
        { ...mine, source: "yours" },
        // Lines to fill in: not run.
        { name: "Bad", kind: "gecko", lines: ["2834XXXX YYYYZZZZ"], source: "database" },
      ],
    });
    const clean = { name: "Turn count 30", kind: "gecko", lines: ["0426B6A0 0000001E"] };
    expect(kept).toEqual({ yours: [clean], on: [{ ...clean, source: "yours" }], changed: true });
    expect(m.builds()[0].codes).toEqual(kept);
    await m.mods.host({ buildId: "mp6", public: true });
    expect(hostArg(m.launches[0]).codes).toEqual([clean]);
    await expect(m.mods.setCodes("mp6", { on: [], yours: [] })).rejects.toThrow(/Leave the room/);
    await m.closeAll();
    await m.mods.setCodes("mp6", { on: [], yours: [] });
  });
});

describe("Play's search room", () => {
  const online = () => path.join(tmp, "netplay", "User", "Online");
  /** Dolphin's room file: this player hosts `code`, with players in `taken` and the slots in `closed` closed. */
  async function roomFile(code: string, taken: number[], closed: number[] = [], error = "", hash = "h"): Promise<void> {
    await mkdir(online(), { recursive: true });
    const status = {
      version: 1,
      kind: "host",
      state: "in",
      error,
      room: {
        code,
        public: true,
        build: { hash, name: "x" },
        host: 1,
        you: 1,
        slots: [1, 2, 3, 4].map((slot) => ({
          slot,
          open: !closed.includes(slot),
          ...(taken.includes(slot) ? { player: { name: `p${slot}` } } : {}),
        })),
      },
      session: { phase: "idle" },
      lastRequest: null,
      pid: 1,
      updatedAt: new Date().toISOString(),
    };
    await writeFile(path.join(online(), "mods-room.json"), JSON.stringify(status));
  }
  const request = async () =>
    JSON.parse(await readFile(path.join(online(), "mods-request.json"), "utf8").catch(() => "{}")) as {
      op?: string;
      slot?: number;
    };

  it("starts its lobby once a second player is in it (docs/design/room-lobby.md)", async () => {
    const m = manager([await oldBuild("mp6")]);
    await m.mods.host({ buildId: "mp6", public: true, uid: "u", search: true });
    const lobby = async (players: number[], started: boolean) => {
      await roomFile("BBBB", players, [3, 4]);
      const file = path.join(online(), "mods-room.json");
      const status = JSON.parse(await readFile(file, "utf8"));
      status.room = { ...status.room, lobby: true, started };
      await writeFile(file, JSON.stringify(status));
    };
    await lobby([1], false);
    await vi.waitFor(() => expect(m.mods.getState().status?.room?.code).toBe("BBBB"), { timeout: 3000 });
    await new Promise((resolve) => setTimeout(resolve, 1000));
    expect((await request()).op).not.toBe("start");
    await lobby([1, 2], false);
    await vi.waitFor(() => expect(request()).resolves.toMatchObject({ op: "start" }), { timeout: 3000 });
    await m.closeAll();
  });

  it("closes its slots one at a time once it is open, then lets the host open them again", async () => {
    const m = manager([await oldBuild("mp6")]);
    await m.mods.host({ buildId: "mp6", public: true, search: true });
    expect(m.mods.getState().search).toBe(true);
    await roomFile("AAAA", [1]);
    await vi.waitFor(() => expect(request()).resolves.toMatchObject({ op: "slot", slot: 3 }), { timeout: 3000 });
    await roomFile("AAAA", [1], [3]);
    await vi.waitFor(() => expect(request()).resolves.toMatchObject({ op: "slot", slot: 4 }), { timeout: 3000 });
    await roomFile("AAAA", [1], [3, 4]);
    await vi.waitFor(
      () =>
        expect(
          m.mods
            .getState()
            .status?.room?.slots.filter((x) => !x.open)
            .map((x) => x.slot),
        ).toEqual([3, 4]),
      { timeout: 3000 },
    );
    await rm(path.join(online(), "mods-request.json"));
    // Done: a slot the host opens again stays open.
    await roomFile("AAAA", [1], [4]);
    await new Promise((resolve) => setTimeout(resolve, 1200));
    expect(await request()).toEqual({});
    await m.closeAll();
    expect(m.mods.getState().search).toBe(false);
  });

  it("is not a search room when the room was created, or joined", async () => {
    const m = manager([await oldBuild("mp6")]);
    await m.mods.host({ buildId: "mp6", public: true });
    expect(m.mods.getState().search).toBe(false);
    await m.closeAll();
  });

  it("finds another search's room of its game in the public rooms by itself, and the later code moves", async () => {
    const other: PublicModRoom = {
      code: "AAAA",
      build: { hash: "", name: "x" },
      hostName: "h",
      players: 1,
      open: 2,
      started: false,
    };
    const m = manager([await oldBuild("mp6")], undefined, other);
    const listed: PublicModRoom[] = [];
    let reads = 0;
    m.mods.setRoomList(async () => {
      reads += 1;
      return listed;
    });
    await m.mods.host({ buildId: "mp6", public: true, uid: "u", search: true });
    const built = m.builds()[0];
    other.build = { hash: built.hash!, name: "x", disc: built.parts!.disc, sd: "" };
    const mine: PublicModRoom = { ...other, code: "BBBB", hostUid: "u" };
    // A room of the player's own left behind (an earlier code), another search's of another game, and the other
    // search's room of this game.
    listed.push(
      { ...mine, code: "AAAA" },
      { ...other, code: "AAAB", build: { ...other.build, sd: "c".repeat(64) } },
      mine,
    );
    await roomFile("BBBB", [1], [3, 4], "", built.hash!);
    await vi.waitFor(() => expect(reads).toBeGreaterThanOrEqual(2), { timeout: 12_000, interval: 200 });
    expect(m.launches).toHaveLength(1);
    listed.splice(0, listed.length, other, mine);
    await vi.waitFor(() => expect(request()).resolves.toMatchObject({ op: "leave" }), {
      timeout: 15_000,
      interval: 200,
    });
    await m.closeAll();
    await vi.waitFor(() => expect(m.launches[1]).toMatchObject({ join: "AAAA" }));
    await m.closeAll();
  }, 40_000);

  it("moves to another search's room of the same game, and opens its own again when that join fails", async () => {
    const other: PublicModRoom = {
      code: "AAAA",
      build: { hash: "", name: "x" },
      hostName: "h",
      players: 1,
      open: 2,
      started: false,
    };
    const m = manager([await oldBuild("mp6")], undefined, other);
    await m.mods.host({ buildId: "mp6", public: true, uid: "u", search: true });
    const built = m.builds()[0];
    other.build = { hash: built.hash!, name: "x", disc: built.parts!.disc, sd: "" };
    // Still closing its own slots: it stays.
    await m.mods.moveSearch({ buildId: "mp6", code: "AAAA", uid: "u" });
    expect(m.launches).toHaveLength(1);
    await roomFile("BBBB", [1], [3, 4]);
    await vi.waitFor(() => expect(m.mods.getState().status?.room?.code).toBe("BBBB"), { timeout: 3000 });
    // Not the same card: it stays.
    other.build = { ...other.build, sd: "c".repeat(64) };
    await m.mods.moveSearch({ buildId: "mp6", code: "AAAA", uid: "u" });
    expect(m.launches).toHaveLength(1);
    other.build = { ...other.build, sd: "" };

    const moving = m.mods.moveSearch({ buildId: "mp6", code: "AAAA", uid: "u" });
    await vi.waitFor(() => expect(request()).resolves.toMatchObject({ op: "leave" }), { timeout: 3000 });
    await m.closeAll();
    await moving;
    expect(m.launches[1]).toMatchObject({ join: "AAAA" });
    // The room was gone by then: Dolphin closes with why, and the search's own room opens again.
    await roomFile("", [], [], "Room not found.");
    await m.closeAll();
    await vi.waitFor(() => expect(m.launches).toHaveLength(3));
    expect(m.launches[2]).toMatchObject({ host: true, public: true });
    expect(m.mods.getState().search).toBe(true);
    await m.closeAll();
  });
});
