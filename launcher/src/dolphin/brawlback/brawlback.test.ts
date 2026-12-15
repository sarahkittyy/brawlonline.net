import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";
import { pathToFileURL } from "url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import type { BrawlbackOptions, OurSearch } from "./brawlback";
import { Brawlback } from "./brawlback";
import { readIniValue } from "./ini_text";
import type { CardImage } from "./install";
import { ensureGameCard } from "./install";
import { withLocalFiles } from "./local_fetch";
import type { MatchEnd, MatchGame, MatchRun } from "./match";
import type { PeerPingRequest, PeerPingResult } from "./peer_ping";
import { runPeerPing } from "./peer_ping";
import type { DolphinStatus, MatchFound } from "./protocol";
import { BRAWLBACK_PPLUS_LAUNCHER, gameHashes } from "./protocol";
import type { BrawlbackSession } from "./server_api";
import { BrawlbackServerApi } from "./server_api";
import type { FakeBrawlback } from "./testing";
import { makeZip, saveWithTags, startFakeBrawlback, until } from "./testing";
import type { BrawlbackState } from "./types";
import type { WsConnection } from "./ws_client";
import { openWebSocket } from "./ws_client";

const LISTED_DISC = "52ce7160ced2505ad5e397477d0ea4fe";
const OTHER_LISTED_DISC = "d18726e6dfdc8bdbdad540b561051087";
const GAME_CONFIG = JSON.stringify({
  schema_version: 2,
  type: "brawl_mod",
  name: "Project+",
  key: "project-plus",
  game_id: "ID-Project+ Netplay Launcher",
  revision: 0,
  launcher: { bundled: "Project+ Netplay Launcher.dol" },
  base_disc: ["RSBE01"],
  frame_boundary: "vi_begin_field",
  sd_card: { user_file: "project_plus_sd" },
  gecko_codes: "codes.ini",
  known_good_hashes: [OTHER_LISTED_DISC, LISTED_DISC],
  replay_folder: "Project+",
  controller_tags: true,
});
const CODES = "[Gecko]\r\n$Example\r\n04000000 60000000\r\n";
// Vanilla Brawl, as Brawlback's release ships it: a launcher of its own, its own SD card and NAND.
const VBRAWL_CONFIG = JSON.stringify({
  schema_version: 2,
  type: "brawl_mod",
  name: "Super Smash Bros. Brawl",
  key: "brawl",
  game_id: "ID-vBrawl Netplay Launcher",
  revision: 0,
  launcher: { bundled: "vBrawl Netplay Launcher.dol" },
  base_disc: ["RSBE01", "RSBP01"],
  frame_boundary: "vi_begin_field",
  sd_card: "vBrawl_V4.raw",
  gecko_codes: "codes.ini",
  save: { type: "wii_nand", path: "nand" },
  known_good_hashes: [LISTED_DISC],
  replay_folder: "Brawl",
});
const VBRAWL_CARD = Buffer.from("vanilla Brawl's card, much smaller here");
const LAUNCHER = Buffer.from("launcher dol");
const CARD_DATA = Buffer.from("a small stand-in for the card");
const CARD: CardImage = { bytes: CARD_DATA.length, sha256: createHash("sha256").update(CARD_DATA).digest("hex") };
const EXECUTABLE = "Dolphin.exe";

/** A Brawlback release zip as the real one is laid out, small. */
const releaseZip = () =>
  makeZip([
    { name: "Brawlback Client/Brawlback Client.exe", data: Buffer.from("their client") },
    { name: `Brawlback Client/Dolphin/${EXECUTABLE}`, data: Buffer.from("their dolphin") },
    { name: "Brawlback Client/Dolphin/Dolphin.pdb", data: Buffer.alloc(5000, 1), store: true },
    { name: "Brawlback Client/Dolphin/Updater.exe", data: Buffer.from("updater") },
    { name: "Brawlback Client/Dolphin/Sys/GameSettings/RSBE01.ini", data: Buffer.from("[Core]\n") },
    { name: `Brawlback Client/Dolphin/User/Launcher/${BRAWLBACK_PPLUS_LAUNCHER}`, data: LAUNCHER, store: true },
    { name: "Brawlback Client/Dolphin/User/GameSettings/ID-Project+ Netplay Launcher.ini", data: Buffer.from("x") },
    { name: "Brawlback Client/GameConfigs/project-plus/game.json", data: Buffer.from(GAME_CONFIG) },
    { name: "Brawlback Client/GameConfigs/project-plus/codes.ini", data: Buffer.from(CODES) },
    { name: "Brawlback Client/GameConfigs/vbrawl/game.json", data: Buffer.from(VBRAWL_CONFIG) },
    { name: "Brawlback Client/GameConfigs/vbrawl/codes.ini", data: Buffer.from(CODES) },
    { name: "Brawlback Client/GameConfigs/vbrawl/nand/fst.bin", data: Buffer.from("fst") },
    { name: "Brawlback Client/GameConfigs/vbrawl/vBrawl_V4.raw", data: VBRAWL_CARD },
    { name: "Brawlback Client/GameConfigs/example/game.example.json", data: Buffer.from("{}") },
  ]);

type Player = {
  brawlback: Brawlback;
  states: BrawlbackState[];
  logs: string[];
  closed: number;
  started: MatchFound[];
  /** The game each started match was given. */
  games: (MatchGame | undefined)[];
  /** The input delay each started match was given (Settings `brawlbackDelay`). */
  delays: (number | null | undefined)[];
  /** What the stubbed Dolphin of the running match is told to do. */
  dolphin: { status: (state: DolphinStatus["state"], reason?: string) => void; exit: (end: MatchEnd) => void } | null;
  stopped: number;
  enabled: boolean;
  saved: (BrawlbackSession | null)[];
  session: BrawlbackSession | null;
  root: string;
  iso: string;
};

describe("Brawlback crossplay", () => {
  let fake: FakeBrawlback;
  let dir: string;
  let players: Player[];
  let others: WsConnection[];

  beforeEach(async () => {
    fake = await startFakeBrawlback();
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "brawlback-"));
    players = [];
    others = [];
  });

  afterEach(async () => {
    players.forEach((player) => player.brawlback.dispose());
    others.forEach((socket) => socket.close());
    // A set-up in the background (the look for a newer release) has let go of its files by then.
    await Promise.all(players.map((player) => player.brawlback.settled()));
    await fake.close();
    await fs.promises.rm(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  });

  /**
   * A player with everything in place (unless `fresh`): Dolphin, the card, a disc whose MD5 was
   * read before, and a session of the stand-in's test player `number`.
   */
  async function player(
    number: number,
    opts: {
      fresh?: boolean;
      signedIn?: boolean;
      discMd5?: string;
      options?: Partial<BrawlbackOptions>;
    } = {},
  ): Promise<Player> {
    const root = path.join(dir, `p${number}`, "brawlback");
    const iso = path.join(dir, `p${number}`, "brawl.iso");
    await fs.promises.mkdir(path.dirname(iso), { recursive: true });
    await fs.promises.writeFile(iso, "RSBE01");
    const netplayUser = path.join(dir, `p${number}`, "User");
    await fs.promises.mkdir(path.join(netplayUser, "Config"), { recursive: true });
    const api = new BrawlbackServerApi(fake.serverUrl);
    const self: Player = {
      brawlback: null as unknown as Brawlback,
      states: [],
      logs: [],
      closed: 0,
      started: [],
      games: [],
      delays: [],
      dolphin: null,
      stopped: 0,
      enabled: true,
      saved: [],
      session: opts.signedIn === false ? null : await api.createTestSession(number),
      root,
      iso,
    };
    if (!opts.fresh) {
      const client = path.join(root, "client");
      const write = async (relative: string, data: Buffer | string) => {
        await fs.promises.mkdir(path.dirname(path.join(client, relative)), { recursive: true });
        await fs.promises.writeFile(path.join(client, relative), data);
      };
      await write(`Dolphin/${EXECUTABLE}`, "their dolphin");
      await write(`Dolphin/User/Launcher/${BRAWLBACK_PPLUS_LAUNCHER}`, LAUNCHER);
      await write("GameConfigs/project-plus/game.json", GAME_CONFIG);
      await write("GameConfigs/project-plus/codes.ini", CODES);
      await write("GameConfigs/vbrawl/game.json", VBRAWL_CONFIG);
      await write("GameConfigs/vbrawl/codes.ini", CODES);
      await write("GameConfigs/vbrawl/nand/fst.bin", "fst");
      // The release the install came from: a game's SD card is fetched from it later.
      const zipFile = path.join(dir, `p${number}`, "Brawlback-Windows.zip");
      await fs.promises.writeFile(zipFile, releaseZip());
      await fs.promises.writeFile(path.join(root, "sd.raw"), CARD_DATA);
      const card = await fs.promises.stat(path.join(root, "sd.raw"));
      const disc = await fs.promises.stat(iso);
      await fs.promises.writeFile(
        path.join(root, "state.json"),
        JSON.stringify({
          dolphin: { version: "v1.0.0", bytes: 13, url: pathToFileURL(zipFile).toString() },
          card: { size: card.size, mtimeMs: card.mtimeMs },
          discs: { [iso]: { size: disc.size, mtimeMs: disc.mtimeMs, md5: opts.discMd5 ?? LISTED_DISC } },
        }),
      );
    }
    self.brawlback = new Brawlback({
      root,
      platform: "win32",
      arch: "x64",
      serverUrl: fake.serverUrl,
      fetch: withLocalFiles(fetch),
      openUrl: () => undefined,
      loadSession: async () => self.session,
      saveSession: async (session) => {
        self.session = session;
        self.saved.push(session);
      },
      isoPath: () => iso,
      netplayUserFolder: () => netplayUser,
      localCard: () => null,
      enabled: () => self.enabled,
      saveReplays: () => true,
      closeOurGame: async () => {
        self.closed++;
      },
      card: CARD,
      // Brawlback's queue at once (the head start has its own test).
      headStartMs: 0,
      // The latest release is the installed one, from a file: nothing here asks GitHub.
      release: {
        version: "v1.0.0",
        url: pathToFileURL(path.join(dir, `p${number}`, "Brawlback-Windows.zip")).toString(),
        size: 0,
      },
      // The stand-in Dolphin of these tests is a text file: it is not asked about tickets.
      validateTicket: async () => ({ ok: true, reason: "" }),
      log: (message) => {
        self.logs.push(message);
        if (process.env.BB_DBG) {
          fs.appendFileSync(
            process.env.BB_DBG,
            `${number}: ${message}
`,
          );
        }
      },
      onChange: (state) => self.states.push(state),
      startMatch: async (run) => {
        self.started.push(run.match);
        self.games.push(run.game);
        self.delays.push(run.delay);
        let sequence = 0;
        let exit!: (end: MatchEnd) => void;
        const done = new Promise<MatchEnd>((resolve) => (exit = resolve));
        self.dolphin = {
          status: (state, reason = "") =>
            run.onStatus?.({ schemaVersion: 1, matchId: run.match.match_id, sequence: ++sequence, state, reason }),
          exit,
        };
        const result: MatchRun = {
          ticket: null as unknown as MatchRun["ticket"],
          stop: () => {
            self.stopped++;
            exit({ result: "stopped", started: false, reason: "", exitCode: null });
          },
          done,
        };
        return result;
      },
      ...opts.options,
    });
    players.push(self);
    await self.brawlback.load();
    return self;
  }

  const searching = (who: Player, search: OurSearch = "searching") => who.brawlback.setOurSearch(search);
  const seen = (who: Player) => fake.players().find((p) => p.id === who.session?.account.id);

  it("is ready once signed in with Dolphin, the card and a listed disc in place", async () => {
    const a = await player(1);
    expect(a.brawlback.state()).toMatchObject({
      status: "ready",
      account: { id: "test-player-1", username: "player1", displayName: "Player 1" },
      dolphin: { installed: { version: "v1.0.0" } },
      cardReady: true,
      cardBytes: 0,
      disc: { status: "listed", md5: LISTED_DISC },
      connection: "off",
      queue: "idle",
      match: null,
    });
  });

  it("says what is missing, first thing first", async () => {
    expect((await player(1, { signedIn: false })).brawlback.state().status).toBe("signedOut");
    expect((await player(2, { fresh: true })).brawlback.state()).toMatchObject({
      status: "needsDolphin",
      cardReady: false,
      cardBytes: CARD.bytes,
    });
    const noCard = await player(3);
    await fs.promises.writeFile(path.join(noCard.root, "sd.raw"), "changed since it was checked!!");
    noCard.brawlback.dispose();
    expect((await player(4, { discMd5: "0".repeat(32) })).brawlback.state()).toMatchObject({
      status: "discUnlisted",
      disc: { status: "unlisted", md5: "0".repeat(32) },
    });
    const off = await player(5);
    off.enabled = false;
    expect(off.brawlback.state().status).toBe("off");
    expect((await player(6, { options: { platform: "darwin", arch: "arm64" } })).brawlback.state().status).toBe(
      "unsupported",
    );
  });

  it("does not trust a card that changed since its check", async () => {
    const a = await player(1);
    await new Promise((resolve) => setTimeout(resolve, 20));
    await fs.promises.writeFile(path.join(a.root, "sd.raw"), CARD_DATA);
    const again = new Brawlback({ ...optionsOf(a) });
    await again.load();
    expect(again.state().status).toBe("needsCard");
    again.dispose();
  });

  /** A second instance on a player's folder. */
  function optionsOf(who: Player): BrawlbackOptions {
    return {
      root: who.root,
      platform: "win32",
      arch: "x64",
      serverUrl: fake.serverUrl,
      // As in player(): the latest release is the installed one, from a file, so nothing asks GitHub.
      fetch: withLocalFiles(fetch),
      release: {
        version: "v1.0.0",
        url: pathToFileURL(path.join(path.dirname(who.iso), "Brawlback-Windows.zip")).toString(),
        size: 0,
      },
      // As in player(): the stand-in Dolphin is a text file. Asked for real, Windows can't start it
      // (not known, nothing turned off) but Linux answers "no" (EACCES): crossplay off, no search.
      validateTicket: async () => ({ ok: true, reason: "" }),
      openUrl: () => undefined,
      loadSession: async () => who.session,
      saveSession: async () => undefined,
      isoPath: () => who.iso,
      netplayUserFolder: () => dir,
      localCard: () => null,
      enabled: () => true,
      saveReplays: () => true,
      closeOurGame: async () => undefined,
      card: CARD,
      headStartMs: 0,
      log: () => undefined,
      onChange: () => undefined,
    };
  }

  it("searches Brawlback's queue while ours searches, and leaves when ours stops", async () => {
    const a = await player(1);
    searching(a);
    await until(() => seen(a)?.queue === "searching", "the queue join");
    expect(a.brawlback.state()).toMatchObject({ connection: "online", queue: "searching", online: 1 });
    // Not to be challenged by Brawlback's players: the launcher shows none of that.
    expect(seen(a)?.availability).toBe("away");
    const join = fake.events.find((event) => event.event === "queue_join")!;
    const hashes = gameHashes({
      launcher: LAUNCHER,
      cardSha256: CARD.sha256,
      discMd5: LISTED_DISC,
      knownGoodDiscs: [OTHER_LISTED_DISC, LISTED_DISC],
    });
    expect(join).toMatchObject({ game: "project-plus", game_hash: hashes.gameHash, accepted: 2 });

    searching(a, "idle");
    await until(() => seen(a) === undefined, "the link to close");
    expect(a.brawlback.state()).toMatchObject({ connection: "off", queue: "idle", online: null });
    expect(fake.events.some((event) => event.event === "queue_leave")).toBe(true);
    expect(a.closed).toBe(0);
  });

  it("gives our own search a head start before Brawlback's queue is joined", async () => {
    const a = await player(1, { options: { headStartMs: 400 } });
    searching(a);
    await new Promise((resolve) => setTimeout(resolve, 200));
    // Still ours alone: not even connected to Brawlback's server.
    expect(seen(a)).toBeUndefined();
    expect(a.brawlback.state()).toMatchObject({ connection: "off", queue: "idle" });
    await until(() => seen(a)?.queue === "searching", "the queue join");

    // Ours matched: Brawlback's queue is left.
    searching(a, "playing");
    await until(() => seen(a) === undefined, "the link to close");
    const joins = () => fake.events.filter((event) => event.event === "queue_join").length;
    expect(joins()).toBe(1);
    // The next search has a head start of its own, and one that ends within it never joins.
    searching(a);
    await new Promise((resolve) => setTimeout(resolve, 200));
    searching(a, "idle");
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(joins()).toBe(1);
    expect(seen(a)).toBeUndefined();
  });

  it("leaves Brawlback's queue when our own matchmaking finds the match", async () => {
    const a = await player(1);
    searching(a);
    await until(() => seen(a)?.queue === "searching", "the queue join");
    searching(a, "playing");
    await until(() => seen(a) === undefined, "the link to close");
    expect(a.started).toHaveLength(0);
    expect(a.closed).toBe(0);
  });

  it("does not search for a player who is not ready or turned it off", async () => {
    const unlisted = await player(1, { discMd5: "0".repeat(32) });
    const off = await player(2);
    off.enabled = false;
    searching(unlisted);
    searching(off);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(fake.players()).toEqual([]);
    // Turned on while our search runs: it joins.
    off.enabled = true;
    off.brawlback.enabledChanged();
    await until(() => seen(off)?.queue === "searching", "the queue join");
    off.enabled = false;
    off.brawlback.enabledChanged();
    await until(() => seen(off) === undefined, "the link to close");
  });

  it("plays a match Brawlback finds first: our game closes, its Dolphin starts", async () => {
    // Different listed discs pair: each accepts the other's hash.
    const a = await player(1);
    const b = await player(2, { discMd5: OTHER_LISTED_DISC });
    searching(a);
    searching(b);
    await until(() => a.started.length === 1 && b.started.length === 1, "both Dolphins to start", 15_000);
    // The connection check ran for real, over this computer's own network.
    const results = fake.events.filter((event) => event.event === "match_probe_result");
    expect(results).toHaveLength(2);
    expect(results.every((event) => event.accepted === true && typeof event.ping_ms === "number")).toBe(true);

    expect(a.closed).toBe(1);
    expect(b.closed).toBe(1);
    expect(a.started[0]).toMatchObject({ game: "project-plus", frame_boundary: 1, input_delay_mode: "safe" });
    expect(new Set([a.started[0].seat, b.started[0].seat])).toEqual(new Set([1, 2]));
    expect(a.started[0].match_id).toBe(b.started[0].match_id);
    expect(a.brawlback.state()).toMatchObject({
      queue: "idle",
      match: { id: a.started[0].match_id, opponents: ["Player 2"], phase: "starting" },
    });
    expect(a.brawlback.inMatch()).toBe(true);
    // Our game is gone, so our search is: the link stays for the match all the same.
    searching(a, "idle");
    a.dolphin!.status("connecting");
    expect(a.brawlback.state().match?.phase).toBe("connecting");
    a.dolphin!.status("synchronizing");
    expect(a.brawlback.state().match?.phase).toBe("synchronizing");
    a.dolphin!.status("started");
    expect(a.brawlback.state().match?.phase).toBe("playing");
    expect(seen(a)).toBeDefined();

    a.dolphin!.exit({ result: "closed", started: true, reason: "", exitCode: 0 });
    await until(() => a.brawlback.state().match === null, "the match to end");
    await until(() => seen(a) === undefined, "the link to close");
    expect(a.brawlback.state()).toMatchObject({ connection: "off", queue: "idle", error: null });
    expect(a.brawlback.inMatch()).toBe(false);
    expect(fake.events).toContainEqual({ event: "match_ended", player: "test-player-1", match: a.started[0].match_id });
  });

  it("starts Brawlback's Dolphin while our game still closes, unless the controller is one our game holds", async () => {
    // Our game takes a while to close, as the real one does.
    const slowClose = () => {
      const state = { asked: 0, finish: () => undefined as void };
      const close = () =>
        new Promise<void>((resolve) => {
          state.asked++;
          state.finish = resolve;
        });
      return { state, close };
    };
    const ours = slowClose();
    const a = await player(1, { options: { closeOurGame: ours.close } });
    const b = await player(2, { discMd5: OTHER_LISTED_DISC });
    // Player 1 plays on a standard controller (shared between programs).
    await fs.promises.writeFile(path.join(dir, "p1", "User", "Config", "Dolphin.ini"), "[Core]\nSIDevice0 = 6\n");
    await fs.promises.writeFile(
      path.join(dir, "p1", "User", "Config", "GCPadNew.ini"),
      "[GCPad1]\nDevice = XInput/0/Gamepad\n",
    );
    searching(a);
    searching(b);
    // Player 1's Dolphin starts though our game has not finished closing.
    await until(() => a.started.length === 1, "player 1's Dolphin to start", 15_000);
    expect(ours.state.asked).toBe(1);
    expect(a.logs).toContain("Starting Brawlback's Dolphin while our game closes: the controller is shared");
    expect(a.brawlback.state().match?.phase).toBe("starting");
    ours.state.finish();

    // Our default, the adapter: Brawlback's Dolphin waits until our game is gone.
    const theirs = slowClose();
    const c = await player(3, { discMd5: OTHER_LISTED_DISC, options: { closeOurGame: theirs.close } });
    const d = await player(4);
    searching(c);
    searching(d);
    await until(
      () => theirs.state.asked === 1 && d.started.length === 1,
      "player 3's game to be asked to close",
      15_000,
    );
    await new Promise((resolve) => setTimeout(resolve, 200));
    expect(c.started).toHaveLength(0);
    expect(c.brawlback.state().match?.phase).toBe("closing");
    theirs.state.finish();
    await until(() => c.started.length === 1, "player 3's Dolphin to start");
  }, 40_000);

  it("says why when Brawlback's Dolphin fails before the game", async () => {
    const a = await player(1);
    const b = await player(2);
    searching(a);
    searching(b);
    await until(() => a.started.length === 1, "Dolphin to start", 15_000);
    a.dolphin!.status("connecting");
    a.dolphin!.exit({
      result: "failed",
      started: false,
      reason: "Brawlback rendezvous failed: Timed out waiting for every matched player to open Dolphin",
      exitCode: 1,
    });
    await until(() => a.brawlback.state().match === null, "the match to end");
    expect(a.brawlback.state().error).toMatch(/Timed out waiting/);
  });

  it("gives up a Brawlback match that arrives after ours", async () => {
    const b = await player(2);
    // A's connection check passes; the moment its answer is out, our own matchmaking has matched.
    const a = await player(1, {
      options: {
        peerPing: async (request: PeerPingRequest, signal?: AbortSignal) => {
          const result = await runPeerPing(request, signal);
          setImmediate(() => {
            // As setOurSearch would record it, without its reconcile: the link is still open
            // when the match arrives.
            (a.brawlback as unknown as { ourSearch: OurSearch }).ourSearch = "playing";
          });
          return result;
        },
      },
    });
    searching(a);
    searching(b);
    await until(() => b.started.length === 1, "the other player's Dolphin", 15_000);
    await until(() => seen(a) === undefined, "the link to close");
    expect(a.started).toHaveLength(0);
    expect(a.closed).toBe(0);
    expect(a.brawlback.state().match).toBeNull();
    expect(a.logs.some((line) => /came too late/.test(line))).toBe(true);
    expect(fake.events.some((event) => event.event === "match_ended" && event.player === "test-player-1")).toBe(true);
  });

  it("declines a candidate when our own search is over by the time the check is done", async () => {
    const b = await player(2);
    const a = await player(1, {
      options: {
        peerPing: async (request: PeerPingRequest, signal?: AbortSignal) => {
          const result = await runPeerPing(request, signal);
          (a.brawlback as unknown as { ourSearch: OurSearch }).ourSearch = "playing";
          return result;
        },
      },
    });
    searching(a);
    searching(b);
    await until(() => fake.events.some((event) => event.event === "match_declined"), "the decline", 15_000);
    expect(a.started).toHaveLength(0);
    expect(b.started).toHaveLength(0);
    await until(() => seen(b)?.queue === "searching", "the other player to search on");
  });

  it("plays with the player's Delay and Buffer frames, as Brawlback's client does", async () => {
    // Player 1 picked both; player 2 left them to Brawlback's Dolphin.
    const a = await player(1, { options: { latency: () => ({ delay: 3, buffer: 7, maxPing: 150 }) } });
    const b = await player(2, { discMd5: OTHER_LISTED_DISC });
    searching(a);
    searching(b);
    await until(() => a.started.length === 1 && b.started.length === 1, "both Dolphins to start", 15_000);
    const joins = fake.events.filter((event) => event.event === "queue_join");
    expect(joins.find((event) => event.player === "test-player-1")?.rollback_window_override).toBe(7);
    expect(joins.find((event) => event.player === "test-player-2")?.rollback_window_override).toBeNull();
    // The buffer is the match's (the server settles one for everyone: it is fingerprinted); the delay each player's.
    expect(a.started[0].rollback_window_override).toBe(7);
    expect(b.started[0].rollback_window_override).toBe(7);
    expect(a.delays).toEqual([3]);
    expect(b.delays).toEqual([null]);
  });

  it("declines a candidate whose ping is above the player's Max ping", async () => {
    const pingOf =
      (pingMs: number) =>
      async (request: PeerPingRequest, signal?: AbortSignal): Promise<PeerPingResult> => {
        const result = await runPeerPing(request, signal);
        return result.state === "complete" ? { ...result, pingMs } : result;
      };
    const strict = await player(1, { options: { peerPing: pingOf(160) } });
    const other = await player(2, { options: { peerPing: pingOf(160) } });
    searching(strict);
    searching(other);
    // Brawlback's default limit (150 ms) for both: 160 ms is too far.
    await until(() => fake.events.some((event) => event.event === "match_declined"), "the decline", 15_000);
    expect(strict.started).toHaveLength(0);
    expect(strict.logs.some((line) => /160 ms \(limit 150 ms\), declined/.test(line))).toBe(true);
    searching(strict, "idle");
    searching(other, "idle");
    await until(() => seen(strict) === undefined && seen(other) === undefined, "both links to close");

    // Both allow 200 ms: the same connection plays.
    const a = await player(3, {
      options: { peerPing: pingOf(160), latency: () => ({ delay: null, buffer: null, maxPing: 200 }) },
    });
    const b = await player(4, {
      options: { peerPing: pingOf(160), latency: () => ({ delay: null, buffer: null, maxPing: 200 }) },
    });
    searching(a);
    searching(b);
    await until(() => a.started.length === 1 && b.started.length === 1, "both Dolphins to start", 15_000);
    expect(a.started[0].rollback_window_override).toBeUndefined();
    // Two real connection checks of ~2.2 s each.
  }, 40_000);

  it("ends a match the server cancels before the game started", async () => {
    const a = await player(1);
    const b = await player(2);
    searching(a);
    searching(b);
    await until(() => a.started.length === 1, "Dolphin to start", 15_000);
    fake.cancelMatch(a.started[0].match_id, "The other player left");
    await until(() => a.stopped === 1, "Dolphin to be ended");
    await until(() => a.brawlback.state().match === null, "the match to end");
    // A game that already runs is not ended by the server's word.
    await until(() => b.brawlback.state().match === null || b.started.length === 1, "b");
  });

  it("signs out when the server no longer knows the session", async () => {
    const a = await player(1);
    a.session = { token: "not a session", account: a.session!.account };
    const again = new Brawlback({
      ...optionsOf(a),
      saveSession: async (session) => {
        a.session = session;
      },
    });
    await again.load();
    again.setOurSearch("searching");
    await until(() => again.state().status === "signedOut", "the sign-out");
    expect(a.session).toBeNull();
    expect(again.state().connection).toBe("off");
    again.dispose();
  });

  it("connects an account, then gets Dolphin, the card and the disc by itself", async () => {
    const zipFile = path.join(dir, "Brawlback-Windows.zip");
    await fs.promises.writeFile(zipFile, releaseZip());
    const pplusZip = path.join(dir, "pplus.zip");
    await fs.promises.writeFile(pplusZip, makeZip([{ name: "user/Wii/sd.raw", data: CARD_DATA }]));
    const a = await player(1, {
      fresh: true,
      signedIn: false,
      options: {
        testPlayer: 7,
        release: { version: "v1.0.0", url: pathToFileURL(zipFile).toString(), size: 0 },
        pplusZipUrl: pathToFileURL(pplusZip).toString(),
      },
    });
    expect(a.brawlback.state().status).toBe("signedOut");
    const state = await a.brawlback.connect();
    expect(state.account).toMatchObject({ id: "test-player-7", displayName: "Player 7" });
    expect(a.saved[a.saved.length - 1]?.account.id).toBe("test-player-7");

    // v1.0.0 pairs by the disc's MD5, read by Brawlback's Dolphin, which this test has none of:
    // the set-up gets that far.
    await a.brawlback.setUp();
    const client = path.join(a.root, "client");
    expect(await fs.promises.readFile(path.join(client, "Dolphin", EXECUTABLE), "utf8")).toBe("their dolphin");
    expect(fs.existsSync(path.join(client, "Dolphin", "Dolphin.pdb"))).toBe(false);
    expect(fs.existsSync(path.join(client, "Dolphin", "Updater.exe"))).toBe(false);
    expect(fs.existsSync(path.join(client, "Brawlback Client.exe"))).toBe(false);
    // The other games' configs come along, without their SD cards.
    expect(fs.existsSync(path.join(client, "GameConfigs", "vbrawl", "game.json"))).toBe(true);
    expect(fs.existsSync(path.join(client, "GameConfigs", "vbrawl", "vBrawl_V4.raw"))).toBe(false);
    expect(await fs.promises.readFile(path.join(client, "GameConfigs", "project-plus", "codes.ini"), "utf8")).toBe(
      CODES,
    );
    expect((await fs.promises.readFile(path.join(a.root, "sd.raw"))).equals(CARD_DATA)).toBe(true);
    expect(a.brawlback.state()).toMatchObject({
      status: "needsDisc",
      dolphin: { installed: { version: "v1.0.0" }, latest: { version: "v1.0.0" } },
      cardReady: true,
      job: null,
    });
    expect(a.brawlback.state().error).toBeTruthy();
    // Every step showed as a job on the way.
    const kinds = new Set(a.states.map((s) => s.job?.kind).filter(Boolean));
    expect(kinds).toEqual(new Set(["dolphin", "card", "disc"]));

    await a.brawlback.disconnect();
    expect(a.brawlback.state()).toMatchObject({ status: "signedOut", account: null });
    expect(a.session).toBeNull();
    // What was downloaded stays until Remove.
    expect(fs.existsSync(path.join(client, "Dolphin", EXECUTABLE))).toBe(true);
    await a.brawlback.remove();
    expect(fs.existsSync(a.root)).toBe(false);
  });

  it("takes the card from the one on this PC when that is the release's", async () => {
    const zipFile = path.join(dir, "Brawlback-Windows.zip");
    await fs.promises.writeFile(zipFile, releaseZip());
    const local = path.join(dir, "installed-sd.raw");
    await fs.promises.writeFile(local, CARD_DATA);
    const a = await player(1, {
      fresh: true,
      options: {
        release: { version: "v9.9.9", url: pathToFileURL(zipFile).toString(), size: 0 },
        localCard: () => local,
        // No Project+ download may be needed.
        pplusZipUrl: pathToFileURL(path.join(dir, "missing.zip")).toString(),
      },
    });
    await a.brawlback.setUp();
    expect((await fs.promises.readFile(path.join(a.root, "sd.raw"))).equals(CARD_DATA)).toBe(true);
    expect(a.brawlback.state().cardReady).toBe(true);
    const phases = a.states.filter((s) => s.job?.kind === "card").map((s) => s.job!.phase);
    expect(new Set(phases)).toEqual(new Set(["verify", "copy"]));
  });

  it("cancels the sign-in page's wait", async () => {
    const a = await player(1, {
      signedIn: false,
      options: {
        signIn: ({ signal }) =>
          new Promise((_resolve, reject) => {
            signal?.addEventListener("abort", () => reject(new (class extends Error {})("Cancelled")));
          }),
      },
    });
    const connecting = a.brawlback.connect();
    await until(() => a.brawlback.state().status === "signingIn", "the sign-in to start");
    a.brawlback.cancelConnect();
    await expect(connecting).rejects.toThrow();
    expect(a.brawlback.state().status).toBe("signedOut");
  });

  it("signs in on the latest release's server when no release is installed yet", async () => {
    // Brawlback v1.0.3 moved its server; a launcher with nothing installed signed in on the old one.
    const zipFile = path.join(dir, "Brawlback-Windows.zip");
    await fs.promises.writeFile(zipFile, releaseZip());
    const pplusZip = path.join(dir, "pplus.zip");
    await fs.promises.writeFile(pplusZip, makeZip([{ name: "user/Wii/sd.raw", data: CARD_DATA }]));
    const asked: string[] = [];
    const a = await player(1, {
      fresh: true,
      signedIn: false,
      options: {
        // No fixed server: only the release's own settings lead to the stand-in.
        serverUrl: undefined,
        testPlayer: 7,
        release: { version: "v1.0.3", url: pathToFileURL(zipFile).toString(), size: 0 },
        releaseSettings: async (version) => {
          asked.push(version);
          return { serverUrl: fake.serverUrl, workosClientId: null, card: null };
        },
        pplusZipUrl: pathToFileURL(pplusZip).toString(),
      },
    });
    expect((await a.brawlback.connect()).account).toMatchObject({ id: "test-player-7" });
    expect(asked).toEqual(["v1.0.3"]);
    expect(a.logs.some((line) => line.includes("the latest release v1.0.3 has server"))).toBe(true);
    // The install that follows reads the same release's settings for itself.
    await a.brawlback.setUp();
    expect(asked).toEqual(["v1.0.3", "v1.0.3"]);
    expect(a.brawlback.state().account).toMatchObject({ id: "test-player-7" });
  });

  it("names a test player after staging's account, again after a disconnect", async () => {
    const a = await player(1, { fresh: true, signedIn: false, options: { testPlayer: 3, testName: "Red" } });
    expect((await a.brawlback.connect()).account).toMatchObject({ id: "test-player-3", displayName: "Red" });
    await a.brawlback.disconnect();
    expect(a.brawlback.state().status).toBe("signedOut");
    expect((await a.brawlback.connect()).account).toMatchObject({ id: "test-player-3", displayName: "Red" });
  });
  // ---- rooms ----

  /** A player on Brawlback's own client: hosts rooms on the stand-in. */
  async function otherPlayer(number: number) {
    const api = new BrawlbackServerApi(fake.serverUrl);
    const session = await api.createTestSession(number);
    const events: Record<string, unknown>[] = [];
    const socket = await openWebSocket(await api.socketUrl(session.token), {
      onMessage: (text) => events.push(JSON.parse(text) as Record<string, unknown>),
      onClose: () => undefined,
    });
    others.push(socket);
    const send = (message: object) => socket.send(JSON.stringify(message));
    return {
      events,
      send,
      host: async (game: string, extra: Record<string, unknown> = {}) => {
        const before = fake.lobbies().length;
        send({
          action: "game_lobby_create",
          name: `Room ${number}`,
          game,
          game_name: game,
          max_players: 2,
          password: "",
          input_delay_mode: "safe",
          frame_boundary: 1,
          controller_type: "gamecube",
          ...extra,
        });
        await until(() => fake.lobbies().length === before + 1, "the room to open");
        return fake.lobbies()[before].id;
      },
      start: () => send({ action: "game_lobby_start" }),
      leave: () => send({ action: "game_lobby_leave" }),
      close: () => socket.close(),
    };
  }

  it("lists Brawlback's rooms while a page shows them, and says which it can play", async () => {
    const a = await player(1);
    const host = await otherPlayer(2);
    const other = await otherPlayer(3);
    const third = await otherPlayer(4);
    await host.host("project-plus", { name: "P+ friendlies" });
    await other.host("brawl", { name: "vanilla", password: "secret", max_players: 4 });
    await third.host("dolphin:GALE01:2:0:0:1:1", { game_name: "Super Smash Bros. Melee" });
    expect(a.brawlback.state().rooms).toBeNull();
    expect(seen(a)).toBeUndefined();

    a.brawlback.watchRooms(true);
    await until(() => a.brawlback.state().rooms?.length === 3, "the list");
    expect(a.brawlback.state().rooms).toEqual([
      expect.objectContaining({
        name: "P+ friendlies",
        game: "project-plus",
        gameName: "Project+",
        players: 1,
        maxPlayers: 2,
        locked: false,
        playable: "yes",
      }),
      // Vanilla Brawl's SD card comes with the join.
      expect.objectContaining({
        name: "vanilla",
        gameName: "Super Smash Bros. Brawl",
        maxPlayers: 4,
        locked: true,
        playable: "download",
      }),
      // A disc the launcher has no way to start: named as its host's client named it.
      expect.objectContaining({ gameName: "Super Smash Bros. Melee", playable: "no" }),
    ]);
    // Listed as online there only for this, and not to be challenged.
    expect(seen(a)?.availability).toBe("away");
    expect(a.brawlback.state().connection).toBe("online");

    // A room that closes leaves the list at the next look.
    third.leave();
    await until(() => a.brawlback.state().rooms?.length === 2, "the list to follow", 8000);
    // The next look finds the same rooms: nothing goes to the page.
    const states = a.states.length;
    await new Promise((resolve) => setTimeout(resolve, 5500));
    expect(a.states.length).toBe(states);

    a.brawlback.watchRooms(false);
    await until(() => seen(a) === undefined, "the link to close");
    expect(a.brawlback.state()).toMatchObject({ rooms: null, connection: "off" });
  }, 22_000);

  it("lists rooms for a player who has not set up, as not playable yet", async () => {
    const a = await player(1, { fresh: true });
    const host = await otherPlayer(2);
    await host.host("project-plus");
    a.brawlback.watchRooms(true);
    await until(() => a.brawlback.state().rooms?.length === 1, "the list");
    expect(a.brawlback.state().rooms?.[0].playable).toBe("setUp");
    await expect(a.brawlback.joinRoom(a.brawlback.state().rooms![0].id)).rejects.toThrow(/not set up/);
    // Signed out: nothing is listed and nothing connects.
    const b = await player(5, { signedIn: false });
    b.brawlback.watchRooms(true);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(b.brawlback.state().rooms).toBeNull();
    expect(fake.players().some((p) => p.id === "test-player-5")).toBe(false);
  });

  it("joins a room, and plays when its host starts: our game closes, Brawlback's Dolphin starts", async () => {
    const a = await player(1);
    const host = await otherPlayer(2);
    const id = await host.host("project-plus", { name: "P+ friendlies" });
    a.brawlback.watchRooms(true);
    await until(() => a.brawlback.state().rooms?.length === 1, "the list");
    await a.brawlback.joinRoom(id);
    expect(a.brawlback.state().room).toMatchObject({
      id,
      name: "P+ friendlies",
      gameName: "Project+",
      players: 2,
      members: [
        { id: "test-player-2", name: "Player 2", host: true, me: false },
        { id: "test-player-1", name: "Player 1", host: false, me: true },
      ],
    });
    // One room at a time.
    await expect(a.brawlback.joinRoom(id)).rejects.toThrow(/Already/);

    host.start();
    await until(() => a.started.length === 1, "Brawlback's Dolphin to start");
    expect(a.closed).toBe(1);
    expect(a.started[0]).toMatchObject({ game: "project-plus", seat: 2 });
    expect(a.games[0]).toMatchObject({
      ticket: {
        gameId: "ID-Project+ Netplay Launcher",
        replayName: "Project+",
        cardBytes: CARD.bytes,
        cardSha256: CARD.sha256,
      },
      card: path.join(a.root, "sd.raw"),
      nand: path.join(a.root, "nand"),
    });
    expect(a.brawlback.state()).toMatchObject({ room: null, match: { opponents: ["Player 2"] } });
    a.dolphin!.status("started");
    a.dolphin!.exit({ result: "closed", started: true, reason: "", exitCode: 0 });
    await until(() => a.brawlback.state().match === null, "the match to end");
    // The page still lists the rooms: the link stays for that.
    expect(seen(a)).toBeDefined();
    expect(a.brawlback.state().connection).toBe("online");
  });

  it("plays a room's match whatever the Unranked switch says, and with our own search over", async () => {
    const a = await player(1);
    a.enabled = false;
    const host = await otherPlayer(2);
    const id = await host.host("project-plus");
    a.brawlback.watchRooms(true);
    await until(() => a.brawlback.state().rooms?.length === 1, "the list");
    await a.brawlback.joinRoom(id);
    a.brawlback.watchRooms(false);
    // In a room: the link stays without the page.
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(seen(a)).toBeDefined();
    host.start();
    await until(() => a.started.length === 1, "Brawlback's Dolphin to start");
    a.dolphin!.exit({ result: "closed", started: true, reason: "", exitCode: 0 });
    await until(() => seen(a) === undefined, "the link to close");
  });

  it("shows the server's reason when a join is refused", async () => {
    const a = await player(1);
    const host = await otherPlayer(2);
    const full = await otherPlayer(3);
    const locked = await host.host("project-plus", { password: "secret" });
    a.brawlback.watchRooms(true);
    await until(() => a.brawlback.state().rooms?.length === 1, "the list");
    await expect(a.brawlback.joinRoom(locked, "wrong")).rejects.toThrow("Incorrect lobby password");
    expect(a.brawlback.state()).toMatchObject({ room: null, error: null });
    full.send({
      action: "game_lobby_join",
      lobby_id: locked,
      password: "secret",
      input_delay_mode: "safe",
      frame_boundary: 1,
    });
    await until(() => fake.lobbies()[0].players === 2, "the room to fill");
    await expect(a.brawlback.joinRoom(locked, "secret")).rejects.toThrow("Lobby is full");
    await expect(a.brawlback.joinRoom("no-such-room")).rejects.toThrow(/gone/);
  });

  it("leaves a room, and is put out of one its host closes", async () => {
    const a = await player(1);
    const host = await otherPlayer(2);
    const id = await host.host("project-plus");
    a.brawlback.watchRooms(true);
    await until(() => a.brawlback.state().rooms?.length === 1, "the list");
    await a.brawlback.joinRoom(id);
    a.brawlback.leaveRoom();
    expect(a.brawlback.state().room).toBeNull();
    await until(() => fake.lobbies()[0].players === 1, "the server to know");

    await a.brawlback.joinRoom(id);
    host.leave();
    await until(() => a.brawlback.state().room === null, "the room to close");
    expect(a.brawlback.state().error).toBe("The host closed the lobby");
  });

  it("gets vanilla Brawl's SD card when a room needs it, then joins", async () => {
    const a = await player(1);
    const host = await otherPlayer(2);
    const id = await host.host("brawl");
    a.brawlback.watchRooms(true);
    await until(() => a.brawlback.state().rooms?.length === 1, "the list");
    expect(a.brawlback.state().rooms![0].playable).toBe("download");
    await a.brawlback.joinRoom(id);
    const card = path.join(a.root, "client", "GameConfigs", "vbrawl", "vBrawl_V4.raw");
    expect((await fs.promises.readFile(card)).equals(VBRAWL_CARD)).toBe(true);
    expect(a.states.some((state) => state.job?.kind === "game")).toBe(true);
    expect(a.brawlback.state()).toMatchObject({
      job: null,
      room: { gameName: "Super Smash Bros. Brawl", playable: "yes" },
    });

    host.start();
    await until(() => a.started.length === 1, "Brawlback's Dolphin to start");
    expect(a.started[0].game).toBe("brawl");
    expect(a.games[0]).toEqual({
      // Not Project+'s card: its size is what the players share, no exact image.
      ticket: {
        gameId: "ID-vBrawl Netplay Launcher",
        replayName: "Brawl",
        cardBytes: VBRAWL_CARD.length,
        cardSha256: null,
      },
      launcher: path.join(a.root, "client", "Dolphin", "User", "Launcher", "vBrawl Netplay Launcher.dol"),
      card,
      geckoCodesFile: path.join(a.root, "client", "GameConfigs", "vbrawl", "codes.ini"),
      nand: path.join(a.root, "client", "GameConfigs", "vbrawl", "nand"),
    });
  });

  it("takes a room game's SD card from v1.0.0's zip when the installed release has none (v1.0.1's)", async () => {
    const a = await player(1);
    await fs.promises.writeFile(
      path.join(dir, "p1", "Brawlback-Windows.zip"),
      makeZip([{ name: "Brawlback Client/GameConfigs/vbrawl/game.json", data: Buffer.from(VBRAWL_CONFIG) }]),
    );
    const earlier = path.join(dir, "earlier.zip");
    await fs.promises.writeFile(earlier, releaseZip());
    const game = (await a.brawlback.files.readGames()).get("brawl")!;
    const card = path.join(game.folder, "vBrawl_V4.raw");
    const fetchFn = withLocalFiles(fetch);
    await expect(ensureGameCard(a.brawlback.files, game, { fetch: fetchFn, earlierZips: [] })).rejects.toThrow(
      "Brawlback's release has no vBrawl_V4.raw for Super Smash Bros. Brawl",
    );
    await ensureGameCard(a.brawlback.files, game, { fetch: fetchFn, earlierZips: [pathToFileURL(earlier).toString()] });
    expect((await fs.promises.readFile(card)).equals(VBRAWL_CARD)).toBe(true);
    // Once there, it stays in use though no release has it.
    await ensureGameCard(a.brawlback.files, game, { fetch: fetchFn, earlierZips: [] });
    expect((await fs.promises.readFile(card)).equals(VBRAWL_CARD)).toBe(true);
  });

  it("keeps the link for the room list when our search ends, and only leaves the queue", async () => {
    const a = await player(1);
    a.brawlback.watchRooms(true);
    searching(a);
    await until(() => seen(a)?.queue === "searching", "the queue join");
    searching(a, "idle");
    await until(() => seen(a)?.queue === "idle", "the queue leave");
    expect(a.brawlback.state()).toMatchObject({ connection: "online", queue: "idle", rooms: [] });
    a.brawlback.watchRooms(false);
    await until(() => seen(a) === undefined, "the link to close");
  });
  // ---- Brawlback's own updates ----

  /**
   * GitHub as the launcher asks it: the latest release (a zip on this computer), and the release's
   * source files at its tag.
   */
  function github(latest: { version: string; zip: string; source?: Record<string, string> }) {
    const local = withLocalFiles(fetch);
    const asked: string[] = [];
    const fetchFn = (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
      if (url.startsWith("https://api.github.com/")) {
        asked.push("latest");
        return new Response(
          JSON.stringify({
            tag_name: latest.version,
            assets: [
              {
                name: "Brawlback-Windows.zip",
                size: 1,
                browser_download_url: `https://github.com/Brawlback-Team/brawlback-client/releases/download/${latest.version}/Brawlback-Windows.zip`,
              },
            ],
          }),
        );
      }
      if (url.startsWith("https://github.com/")) {
        return local(pathToFileURL(latest.zip).toString(), init);
      }
      if (url.startsWith("https://raw.githubusercontent.com/")) {
        const file = url.split(`/${latest.version}/`)[1] ?? "";
        asked.push(file);
        const text = latest.source?.[file];
        return text === undefined ? new Response("", { status: 404 }) : new Response(text);
      }
      return local(input, init);
    }) as typeof fetch;
    return { fetchFn, asked, latest };
  }

  it("looks for a newer Brawlback release before a search, installs it, then searches", async () => {
    const newer = path.join(dir, "v2.zip");
    await fs.promises.writeFile(
      newer,
      makeZip([
        { name: `Brawlback Client/Dolphin/${EXECUTABLE}`, data: Buffer.from("their dolphin, version two") },
        { name: `Brawlback Client/Dolphin/User/Launcher/${BRAWLBACK_PPLUS_LAUNCHER}`, data: LAUNCHER, store: true },
        { name: "Brawlback Client/GameConfigs/project-plus/game.json", data: Buffer.from(GAME_CONFIG) },
        { name: "Brawlback Client/GameConfigs/project-plus/codes.ini", data: Buffer.from(CODES) },
      ]),
    );
    const hub = github({ version: "v2.0.0", zip: newer });
    let now = 1_000_000;
    // No fixed release for this player: GitHub (the stand-in above) says what the latest is.
    const a = await player(1, { options: { release: undefined, fetch: hub.fetchFn, now: () => now } });
    searching(a);
    await until(() => seen(a)?.queue === "searching", "the queue join", 10_000);
    expect(hub.asked.filter((what) => what === "latest")).toHaveLength(1);
    expect(a.brawlback.state().dolphin).toEqual({
      installed: expect.objectContaining({ version: "v2.0.0" }),
      latest: expect.objectContaining({ version: "v2.0.0" }),
    });
    expect(await fs.promises.readFile(path.join(a.root, "client", "Dolphin", EXECUTABLE), "utf8")).toBe(
      "their dolphin, version two",
    );
    // The update came before the queue: nobody searched on the old Dolphin.
    const installed = a.logs.findIndex((line) => /v2\.0\.0 is installed/.test(line));
    const joined = a.logs.findIndex((line) => /Searching Brawlback's queue/.test(line));
    expect(installed).toBeGreaterThanOrEqual(0);
    expect(joined).toBeGreaterThan(installed);

    // A search right after another (within the minute a look counts for) does not ask again; every later one does.
    searching(a, "idle");
    await until(() => seen(a) === undefined, "the link to close");
    now += 30_000;
    searching(a);
    await until(() => seen(a)?.queue === "searching", "the queue join");
    expect(hub.asked.filter((what) => what === "latest")).toHaveLength(1);
    searching(a, "idle");
    await until(() => seen(a) === undefined, "the link to close");
    now += 61_000;
    searching(a);
    await until(() => seen(a)?.queue === "searching", "the queue join");
    expect(hub.asked.filter((what) => what === "latest")).toHaveLength(2);
    // A long search is not taken out of the queue to look again.
    now += 10 * 60_000;
    a.brawlback.enabledChanged();
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(seen(a)?.queue).toBe("searching");
    expect(hub.asked.filter((what) => what === "latest")).toHaveLength(2);
  }, 20_000);

  it("does not search Brawlback while its latest release can't be looked up, and does once it can", async () => {
    const hub = github({ version: "v1.0.0", zip: path.join(dir, "p1", "Brawlback-Windows.zip") });
    let down = true;
    let now = 1_000_000;
    const fetchFn = (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
      if (down && /^https:\/\/(api\.)?github\.com\//.test(url)) {
        throw new Error("getaddrinfo ENOTFOUND github.com");
      }
      return hub.fetchFn(input, init);
    }) as typeof fetch;
    const a = await player(1, { options: { release: undefined, fetch: fetchFn, now: () => now } });
    expect(a.brawlback.state().status).toBe("ready");
    searching(a);
    await new Promise((resolve) => setTimeout(resolve, 300));
    // Ours searches on; Brawlback's queue was never joined, and nothing is shown as broken.
    expect(seen(a)?.queue ?? "idle").toBe("idle");
    expect(fake.events.some((event) => event.event === "queue_join")).toBe(false);
    expect(a.brawlback.state()).toMatchObject({ status: "ready", queue: "idle" });
    expect(a.logs.some((line) => /ENOTFOUND/.test(line))).toBe(true);
    // The same search, a little later, with GitHub back: it looks again and joins.
    down = false;
    now += 16_000;
    searching(a, "idle");
    searching(a);
    await until(() => seen(a)?.queue === "searching", "the queue join");
    expect(hub.asked.filter((what) => what === "latest")).toHaveLength(1);
  });

  it("shows an update of an installed Brawlback as an update, and joins a room only after it", async () => {
    const newer = path.join(dir, "v2.zip");
    await fs.promises.writeFile(
      newer,
      makeZip([
        { name: `Brawlback Client/Dolphin/${EXECUTABLE}`, data: Buffer.from("their dolphin, version two") },
        { name: `Brawlback Client/Dolphin/User/Launcher/${BRAWLBACK_PPLUS_LAUNCHER}`, data: LAUNCHER, store: true },
        { name: "Brawlback Client/GameConfigs/project-plus/game.json", data: Buffer.from(GAME_CONFIG) },
        { name: "Brawlback Client/GameConfigs/project-plus/codes.ini", data: Buffer.from(CODES) },
      ]),
    );
    const hub = github({ version: "v2.0.0", zip: newer });
    let down = true;
    const fetchFn = (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
      if (down && /^https:\/\/(api\.)?github\.com\//.test(url)) {
        throw new Error("getaddrinfo ENOTFOUND github.com");
      }
      return hub.fetchFn(input, init);
    }) as typeof fetch;
    const a = await player(1, { options: { release: undefined, fetch: fetchFn } });
    const host = await otherPlayer(2);
    const id = await host.host("project-plus");
    a.brawlback.watchRooms(true);
    await until(() => a.brawlback.state().rooms?.length === 1, "the list");
    // No look at the latest release, no room.
    await expect(a.brawlback.joinRoom(id)).rejects.toThrow("Could not check for a Brawlback update.");
    expect(a.brawlback.state().room).toBeNull();
    down = false;
    a.states.length = 0;
    await a.brawlback.joinRoom(id);
    expect(a.brawlback.state().dolphin.installed?.version).toBe("v2.0.0");
    expect(a.brawlback.state().room?.id).toBe(id);
    // The download showed as an update, never as the set-up's first download.
    const jobs = new Set(a.states.map((state) => state.job?.kind).filter(Boolean));
    expect(jobs.has("update")).toBe(true);
    expect(jobs.has("dolphin")).toBe(false);
    expect(a.logs).toContain("Updating Brawlback's Dolphin from v1.0.0 to v2.0.0");
  }, 20_000);

  it("plays Brawlback's match with the player's own controller, mapping and name tag", async () => {
    const a = await player(1);
    const b = await player(2, { discMd5: OTHER_LISTED_DISC });
    // Player 1 plays ours on port 2 (an Xbox controller; port 1 is left on our default, the adapter) with the tag
    // NoTap; player 2 never set anything up.
    const ours = path.join(dir, "p1", "User");
    await fs.promises.writeFile(
      path.join(ours, "Config", "Dolphin.ini"),
      "[Core]\nSIDevice1 = 6\n[DSP]\nVolume = 40\n",
    );
    await fs.promises.writeFile(
      path.join(ours, "Config", "GCPadNew.ini"),
      "[GCPad2]\nDevice = XInput/0/Gamepad\nButtons/A = `Button A`\n",
    );
    await fs.promises.mkdir(path.join(ours, "Online", "css-picks"), { recursive: true });
    await fs.promises.writeFile(path.join(ours, "Online", "css-picks", "2.ini"), "[Pick]\n");
    await fs.promises.writeFile(path.join(ours, "Online", "last-tag.json"), JSON.stringify({ tag: "ＮｏＴａｐ" }));
    const save = path.join(ours, "Wii", "title", "00010000", "52534245", "data");
    await fs.promises.mkdir(save, { recursive: true });
    await fs.promises.writeFile(
      path.join(save, "autosv0.bin"),
      saveWithTags([{ name: "Ｏｔｈｅｒ" }, { name: "ＮｏＴａｐ" }]),
    );

    searching(a);
    searching(b);
    await until(() => a.started.length === 1 && b.started.length === 1, "both Dolphins to start", 15_000);
    // Both players' tickets carry player 1's tag and its controls; player 2 has none.
    for (const match of [a.started[0], b.started[0]]) {
      expect(match.players.find((p) => p.player_id === "test-player-1")).toMatchObject({
        controller_type: "gamecube",
        controller_tag: "ＮｏＴａｐ",
        controller_profile: expect.stringMatching(/^000303040a0b0c000105020270[0-9a-f]{66}$/),
      });
      expect(match.players.find((p) => p.player_id === "test-player-2")).toMatchObject({
        controller_type: "gamecube",
        controller_tag: "",
        controller_profile: "",
      });
    }
    // Brawlback's Dolphin reads port 1 only: player 1's port 2 is its port 1, with its mapping.
    const theirs = async (who: Player, file: string) =>
      fs.promises.readFile(path.join(who.brawlback.files.user, "Config", file), "utf8");
    const dolphinIni = await theirs(a, "Dolphin.ini");
    expect(readIniValue(dolphinIni, "Core", "SIDevice0")).toBe("6");
    expect(readIniValue(dolphinIni, "Core", "SIDevice1")).toBe("0");
    expect(readIniValue(dolphinIni, "DSP", "Volume")).toBe("40");
    expect(readIniValue(await theirs(a, "GCPadNew.ini"), "GCPad1", "Device")).toBe("XInput/0/Gamepad");
    expect(a.logs).toContain("Controls: GameCube port 2 (XInput/0/Gamepad) as Brawlback's port 1");
    // Nothing set up: our Dolphin's default (the adapter on port 1), written out for Brawlback's.
    expect(readIniValue(await theirs(b, "Dolphin.ini"), "Core", "SIDevice0")).toBe("12");
    expect(b.logs).toContain("Controls: GameCube port 1 (the adapter) as Brawlback's port 1");
  });

  it("turns crossplay off, with Dolphin's reason, when an update's Dolphin refuses this launcher's tickets", async () => {
    let takes = false;
    let launcherVersion = "0.3.0";
    const zipFile = path.join(dir, "Brawlback-Windows.zip");
    await fs.promises.writeFile(zipFile, releaseZip());
    const options = (): Partial<BrawlbackOptions> => ({
      release: { version: "v1.0.0", url: pathToFileURL(zipFile).toString(), size: 0 },
      launcherVersion,
      validateTicket: async (_files, ticket) => {
        expect(ticket).toMatchObject({ schema_version: 1, mode: "netplay", game: "project-plus" });
        return takes ? { ok: true, reason: "" } : { ok: false, reason: "Unknown managed launch field 'x'" };
      },
    });
    const a = await player(1, { options: options() });
    await a.brawlback.setUp({ checkLatest: true });
    expect(a.brawlback.state()).toMatchObject({ status: "outdated", error: "Unknown managed launch field 'x'" });
    searching(a);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(fake.players()).toEqual([]);
    // Retry asks nothing new of the same Dolphin, and its words stay.
    await a.brawlback.setUp({ checkLatest: true });
    expect(a.brawlback.state()).toMatchObject({ status: "outdated", error: "Unknown managed launch field 'x'" });
    // Its rooms can be looked at, not joined.
    const host = await otherPlayer(2);
    const id = await host.host("project-plus");
    a.brawlback.watchRooms(true);
    await until(() => a.brawlback.state().rooms?.length === 1, "the list");
    expect(a.brawlback.state().rooms![0].playable).toBe("setUp");
    await expect(a.brawlback.joinRoom(id)).rejects.toThrow(/not set up/);
    a.brawlback.dispose();

    // The answer is kept: the next start does not ask the same Dolphin again with the same launcher.
    takes = true;
    const again = new Brawlback({ ...optionsOf(a), ...options() });
    await again.setUp({ checkLatest: true });
    expect(again.state().status).toBe("outdated");
    again.dispose();

    // A launcher update asks again.
    launcherVersion = "0.3.1";
    const updated = new Brawlback({ ...optionsOf(a), ...options() });
    await updated.setUp({ checkLatest: true });
    expect(updated.state().status).toBe("ready");
    updated.dispose();
  });

  it("follows a release that requires another Project+ card", async () => {
    const zipFile = path.join(dir, "Brawlback-Windows.zip");
    await fs.promises.writeFile(zipFile, releaseZip());
    const nextCard = Buffer.from("the card of Project+'s next release");
    const next = { bytes: nextCard.length, sha256: createHash("sha256").update(nextCard).digest("hex") };
    const latestCard = path.join(dir, "latest-sd.raw");
    await fs.promises.writeFile(latestCard, nextCard);
    const local = withLocalFiles(fetch);
    const a = await player(1, {
      options: {
        // No fixed card: the release's own requirement decides.
        card: undefined,
        release: { version: "v1.1.0", url: pathToFileURL(zipFile).toString(), size: 0 },
        releaseSettings: async (version) => {
          expect(version).toBe("v1.1.0");
          return { serverUrl: null, workosClientId: null, card: next };
        },
        // Project+'s pinned release has the old card; its current one is the new.
        pplusZipUrl: pathToFileURL(path.join(dir, "no-such.zip")).toString(),
        fetch: ((input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) =>
          String(input).includes("/PPlusReleases/")
            ? local(pathToFileURL(latestCard).toString(), init)
            : local(input, init)) as typeof fetch,
      },
    });
    await a.brawlback.setUp({ checkLatest: true });
    expect((await fs.promises.readFile(path.join(a.root, "sd.raw"))).equals(nextCard)).toBe(true);
    expect(a.brawlback.state()).toMatchObject({ status: "ready", cardReady: true });
    expect(a.logs.some((line) => /requires another Project\+ card/.test(line))).toBe(true);
    // The queue's game hash is salted with the card the release requires.
    searching(a);
    await until(() => seen(a)?.queue === "searching", "the queue join");
    const join = fake.events.find((event) => event.event === "queue_join")!;
    expect(join.game_hash).toBe(
      gameHashes({ launcher: LAUNCHER, cardSha256: next.sha256, discMd5: null, knownGoodDiscs: [] }).gameHash,
    );
  });

  it("since v1.0.1, pairs any disc by the launcher and its card alone, without reading the disc", async () => {
    const zipFile = path.join(dir, "Brawlback-Windows.zip");
    await fs.promises.writeFile(zipFile, releaseZip());
    const a = await player(1, {
      discMd5: "0".repeat(32),
      options: { release: { version: "v1.0.1", url: pathToFileURL(zipFile).toString(), size: 0 } },
    });
    expect(a.brawlback.state().status).toBe("discUnlisted");
    await a.brawlback.setUp({ checkLatest: true });
    expect(a.brawlback.state()).toMatchObject({ status: "ready", dolphin: { installed: { version: "v1.0.1" } } });
    expect(a.states.some((s) => s.job?.kind === "disc")).toBe(false);
    searching(a);
    await until(() => seen(a)?.queue === "searching", "the queue join");
    const join = fake.events.find((event) => event.event === "queue_join")!;
    expect(join.game_hash).toBe(
      gameHashes({ launcher: LAUNCHER, cardSha256: CARD.sha256, discMd5: null, knownGoodDiscs: [] }).gameHash,
    );
    expect(join.accepted).toBe(0);
  });
});
