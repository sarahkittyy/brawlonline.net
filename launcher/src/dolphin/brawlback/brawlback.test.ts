import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";
import { pathToFileURL } from "url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import type { BrawlbackOptions, OurSearch } from "./brawlback";
import { Brawlback } from "./brawlback";
import type { CardImage } from "./install";
import { withLocalFiles } from "./local_fetch";
import type { MatchEnd, MatchRun } from "./match";
import type { PeerPingRequest } from "./peer_ping";
import { runPeerPing } from "./peer_ping";
import type { DolphinStatus, MatchFound } from "./protocol";
import { BRAWLBACK_PPLUS_LAUNCHER, gameHashes } from "./protocol";
import type { BrawlbackSession } from "./server_api";
import { BrawlbackServerApi } from "./server_api";
import type { FakeBrawlback } from "./testing";
import { makeZip, startFakeBrawlback, until } from "./testing";
import type { BrawlbackState } from "./types";

const LISTED_DISC = "52ce7160ced2505ad5e397477d0ea4fe";
const OTHER_LISTED_DISC = "d18726e6dfdc8bdbdad540b561051087";
const GAME_CONFIG = JSON.stringify({
  schema_version: 2,
  type: "brawl_mod",
  name: "Project+",
  key: "project-plus",
  game_id: "ID-Project+ Netplay Launcher",
  revision: 0,
  frame_boundary: "vi_begin_field",
  gecko_codes: "codes.ini",
  known_good_hashes: [OTHER_LISTED_DISC, LISTED_DISC],
});
const CODES = "[Gecko]\r\n$Example\r\n04000000 60000000\r\n";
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
    { name: "Brawlback Client/GameConfigs/vbrawl/vBrawl_V4.raw", data: Buffer.alloc(9000, 2), store: true },
  ]);

type Player = {
  brawlback: Brawlback;
  states: BrawlbackState[];
  logs: string[];
  closed: number;
  started: MatchFound[];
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

  beforeEach(async () => {
    fake = await startFakeBrawlback();
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "brawlback-"));
    players = [];
  });

  afterEach(async () => {
    players.forEach((player) => player.brawlback.dispose());
    await fake.close();
    await fs.promises.rm(dir, { recursive: true, force: true });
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
      await fs.promises.writeFile(path.join(root, "sd.raw"), CARD_DATA);
      const card = await fs.promises.stat(path.join(root, "sd.raw"));
      const disc = await fs.promises.stat(iso);
      await fs.promises.writeFile(
        path.join(root, "state.json"),
        JSON.stringify({
          dolphin: { version: "v1.0.0", bytes: 13 },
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
        release: { version: "v9.9.9", url: pathToFileURL(zipFile).toString(), size: 0 },
        pplusZipUrl: pathToFileURL(pplusZip).toString(),
      },
    });
    expect(a.brawlback.state().status).toBe("signedOut");
    const state = await a.brawlback.connect();
    expect(state.account).toMatchObject({ id: "test-player-7", displayName: "Player 7" });
    expect(a.saved[a.saved.length - 1]?.account.id).toBe("test-player-7");

    // The disc is read by Brawlback's Dolphin, which this test has none of: the set-up gets that far.
    await a.brawlback.setUp();
    const client = path.join(a.root, "client");
    expect(await fs.promises.readFile(path.join(client, "Dolphin", EXECUTABLE), "utf8")).toBe("their dolphin");
    expect(fs.existsSync(path.join(client, "Dolphin", "Dolphin.pdb"))).toBe(false);
    expect(fs.existsSync(path.join(client, "Dolphin", "Updater.exe"))).toBe(false);
    expect(fs.existsSync(path.join(client, "Brawlback Client.exe"))).toBe(false);
    expect(fs.existsSync(path.join(client, "GameConfigs", "vbrawl"))).toBe(false);
    expect(await fs.promises.readFile(path.join(client, "GameConfigs", "project-plus", "codes.ini"), "utf8")).toBe(
      CODES,
    );
    expect((await fs.promises.readFile(path.join(a.root, "sd.raw"))).equals(CARD_DATA)).toBe(true);
    expect(a.brawlback.state()).toMatchObject({
      status: "needsDisc",
      dolphin: { installed: { version: "v9.9.9" }, latest: { version: "v9.9.9" } },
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
});
