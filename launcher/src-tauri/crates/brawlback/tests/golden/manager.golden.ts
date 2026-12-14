/**
 * What the Brawlback manager (brawlback.ts' class) does, run for real: against the stand-in Brawlback
 * server (testing.ts' startFakeBrawlback), with stand-ins for our game, Brawlback's Dolphin
 * (startMatch), the connection check (peerPing), GitHub and the clock. Players on Brawlback's own
 * client are raw WebSocket sessions on the stand-in. Each scenario records the log, the states the
 * page was sent (the job's byte counts and the room list left out, then states equal to the one
 * before dropped), what the stand-in server saw, and what each step answered.
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/manager.golden.ts > src-tauri/crates/brawlback/tests/golden/manager.json
 */
import { createHash } from "crypto";
import fs from "fs";
import net from "net";
import os from "os";
import path from "path";
import { pathToFileURL } from "url";

import type { BrawlbackOptions, OurSearch } from "../../../../../src/dolphin/brawlback/brawlback";
import { Brawlback } from "../../../../../src/dolphin/brawlback/brawlback";
import type { CardImage } from "../../../../../src/dolphin/brawlback/install";
import { withLocalFiles } from "../../../../../src/dolphin/brawlback/local_fetch";
import type { MatchEnd, MatchRun } from "../../../../../src/dolphin/brawlback/match";
import type { DolphinStatus, MatchFound } from "../../../../../src/dolphin/brawlback/protocol";
import { BRAWLBACK_PPLUS_LAUNCHER } from "../../../../../src/dolphin/brawlback/protocol";
import type { BrawlbackSession } from "../../../../../src/dolphin/brawlback/server_api";
import { BrawlbackServerApi } from "../../../../../src/dolphin/brawlback/server_api";
import type { FakeBrawlback } from "../../../../../src/dolphin/brawlback/testing";
import { makeZip, until } from "../../../../../src/dolphin/brawlback/testing";
import type { BrawlbackState } from "../../../../../src/dolphin/brawlback/types";
import type { WsConnection } from "../../../../../src/dolphin/brawlback/ws_client";
import { openWebSocket } from "../../../../../src/dolphin/brawlback/ws_client";
import { encode } from "../../../../../src/tauri/codec";

net.setDefaultAutoSelectFamily(false);

/**
 * testing.ts' startFakeBrawlback: its `import()` of the .mjs file is made a `require` by ts-node,
 * which cannot load a file: URL, so the import is made here as Node makes it.
 */
async function startFakeBrawlback(): Promise<FakeBrawlback> {
  const file = path.resolve(__dirname, "../../../../../../tools/staging/fake_brawlback.mjs");
  // eslint-disable-next-line @typescript-eslint/no-implied-eval
  const load = new Function("url", "return import(url)") as (url: string) => Promise<unknown>;
  const module = (await load(pathToFileURL(file).href)) as {
    startFakeBrawlback: (opts?: { port?: number }) => Promise<FakeBrawlback>;
  };
  // A port the system chose can time out on Windows (PORTING.md): the first free one from a fixed number.
  for (let port = 21_400; ; port++) {
    try {
      return await module.startFakeBrawlback({ port });
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== "EADDRINUSE" || port > 21_600) {
        throw err;
      }
    }
  }
}

const WAIT = 60_000;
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

// Every entry stored: Node's zlib and Rust's deflate do not write the same bytes, and the download's
// size is part of the state.
const releaseZip = () =>
  makeZip([
    { name: "Brawlback Client/Brawlback Client.exe", data: Buffer.from("their client"), store: true },
    { name: `Brawlback Client/Dolphin/${EXECUTABLE}`, data: Buffer.from("their dolphin"), store: true },
    { name: "Brawlback Client/Dolphin/Dolphin.pdb", data: Buffer.alloc(5000, 1), store: true },
    { name: "Brawlback Client/Dolphin/Sys/GameSettings/RSBE01.ini", data: Buffer.from("[Core]\n"), store: true },
    { name: `Brawlback Client/Dolphin/User/Launcher/${BRAWLBACK_PPLUS_LAUNCHER}`, data: LAUNCHER, store: true },
    { name: "Brawlback Client/GameConfigs/project-plus/game.json", data: Buffer.from(GAME_CONFIG), store: true },
    { name: "Brawlback Client/GameConfigs/project-plus/codes.ini", data: Buffer.from(CODES), store: true },
    { name: "Brawlback Client/GameConfigs/vbrawl/game.json", data: Buffer.from(VBRAWL_CONFIG), store: true },
    { name: "Brawlback Client/GameConfigs/vbrawl/codes.ini", data: Buffer.from(CODES), store: true },
    { name: "Brawlback Client/GameConfigs/vbrawl/nand/fst.bin", data: Buffer.from("fst"), store: true },
    { name: "Brawlback Client/GameConfigs/vbrawl/vBrawl_V4.raw", data: VBRAWL_CARD, store: true },
  ]);

const newerZip = () =>
  makeZip([
    { name: `Brawlback Client/Dolphin/${EXECUTABLE}`, data: Buffer.from("their dolphin, version two"), store: true },
    { name: `Brawlback Client/Dolphin/User/Launcher/${BRAWLBACK_PPLUS_LAUNCHER}`, data: LAUNCHER, store: true },
    { name: "Brawlback Client/GameConfigs/project-plus/game.json", data: Buffer.from(GAME_CONFIG), store: true },
    { name: "Brawlback Client/GameConfigs/project-plus/codes.ini", data: Buffer.from(CODES), store: true },
  ]);

/** Files and the stand-in server on this computer only: nothing here asks the network. */
const localOnly = (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
  const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
  if (!url.startsWith("file:") && !url.startsWith("http://127.0.0.1:")) {
    throw new Error(`the script asked the network for ${url}`);
  }
  return withLocalFiles(fetch)(input, init);
}) as typeof fetch;

/**
 * The state as recorded: the job without its byte counts, no room list (it is listed by steps). In the bridge's form
 * (codec.ts encode): the page gets a key whose value is undefined, which JSON.stringify drops.
 */
function shown(state: BrawlbackState): unknown {
  const copy = encode(state) as Record<string, unknown>;
  const job = state.job as Record<string, unknown> | null;
  copy.job = job ? encode(Object.fromEntries(["kind", "phase"].filter((k) => k in job).map((k) => [k, job[k]]))) : null;
  delete copy.rooms;
  return copy;
}

/** Every file under `root`: its path from there with "/", and its size (none for state.json: it holds times). */
function filesOf(root: string): [string, number | null][] {
  const out: [string, number | null][] = [];
  const walk = (folder: string, prefix: string) => {
    for (const name of fs.readdirSync(folder)) {
      const full = path.join(folder, name);
      const relative = prefix ? `${prefix}/${name}` : name;
      if (fs.statSync(full).isDirectory()) {
        walk(full, relative);
      } else {
        out.push([relative, name === "state.json" ? null : fs.statSync(full).size]);
      }
    }
  };
  if (fs.existsSync(root)) {
    walk(root, "");
  }
  return out.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
}

type Player = {
  brawlback: Brawlback;
  logs: string[];
  states: unknown[];
  closed: number;
  started: MatchFound[];
  dolphin: { status: (state: DolphinStatus["state"], reason?: string) => void; exit: (end: MatchEnd) => void } | null;
  stopped: number;
  enabled: boolean;
  session: BrawlbackSession | null;
  root: string;
  iso: string;
};

type PlayerOpts = {
  fresh?: boolean;
  signedIn?: boolean;
  badToken?: boolean;
  discMd5?: string;
  options?: Partial<BrawlbackOptions>;
};

class Harness {
  notes: [string, unknown][] = [];
  players: Player[] = [];
  sockets: WsConnection[] = [];

  constructor(readonly fake: FakeBrawlback, readonly dir: string) {}

  note(step: string, value: unknown) {
    this.notes.push([step, value === undefined ? null : JSON.parse(JSON.stringify(value))]);
  }

  seen(who: Player) {
    return this.fake.players().find((p) => p.id === who.session?.account.id);
  }

  async player(number: number, opts: PlayerOpts = {}): Promise<Player> {
    const root = path.join(this.dir, `p${number}`, "brawlback");
    const iso = path.join(this.dir, `p${number}`, "brawl.iso");
    await fs.promises.mkdir(path.dirname(iso), { recursive: true });
    await fs.promises.writeFile(iso, "RSBE01");
    const netplayUser = path.join(this.dir, `p${number}`, "User");
    await fs.promises.mkdir(path.join(netplayUser, "Config"), { recursive: true });
    const api = new BrawlbackServerApi(this.fake.serverUrl);
    let session = opts.signedIn === false ? null : await api.createTestSession(number);
    if (session && opts.badToken) {
      session = { token: "not a session", account: session.account };
    }
    const self: Player = {
      brawlback: null as unknown as Brawlback,
      logs: [],
      states: [],
      closed: 0,
      started: [],
      dolphin: null,
      stopped: 0,
      enabled: true,
      session,
      root,
      iso,
    };
    const zipFile = path.join(this.dir, `p${number}`, "Brawlback-Windows.zip");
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
      serverUrl: this.fake.serverUrl,
      fetch: localOnly,
      openUrl: () => undefined,
      loadSession: async () => self.session,
      saveSession: async (s) => {
        self.session = s;
      },
      isoPath: () => iso,
      netplayUserFolder: () => netplayUser,
      localCard: () => null,
      enabled: () => self.enabled,
      saveReplays: () => true,
      closeOurGame: async ({ patient }) => {
        self.closed++;
        this.note("our game closes", { patient });
      },
      card: CARD,
      headStartMs: 0,
      release: { version: "v1.0.0", url: pathToFileURL(zipFile).toString(), size: 0 },
      validateTicket: async (_files, ticket) => {
        this.note("ticket asked about", ticket);
        return { ok: true, reason: "" };
      },
      peerPing: async () => ({ state: "complete", pingMs: 42, jitterMs: 1.5, lossPercent: 0 }),
      log: (message) => self.logs.push(message),
      onChange: (state) => {
        const next = shown(state);
        if (JSON.stringify(next) !== JSON.stringify(self.states[self.states.length - 1])) {
          self.states.push(next);
        }
      },
      startMatch: async (run) => {
        self.started.push(run.match);
        this.note("Dolphin starts", {
          match: run.match,
          game: run.game,
          disc: run.disc,
          video: run.video,
          saveReplays: run.saveReplays,
          music: run.music,
          delay: run.delay,
          release: run.release,
          extraArgs: run.extraArgs,
        });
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
    this.players.push(self);
    await self.brawlback.load();
    return self;
  }

  /** A player on Brawlback's own client. */
  async peer(number: number) {
    const api = new BrawlbackServerApi(this.fake.serverUrl);
    const session = await api.createTestSession(number);
    const messages: Record<string, unknown>[] = [];
    const socket = await openWebSocket(await api.socketUrl(session.token), {
      onMessage: (text) => messages.push(JSON.parse(text) as Record<string, unknown>),
      onClose: () => undefined,
    });
    this.sockets.push(socket);
    const send = (message: object) => socket.send(JSON.stringify(message));
    return {
      send,
      next: async (type: string) => {
        await until(() => messages.some((m) => m.type === type), `a ${type}`, WAIT);
        return messages.find((m) => m.type === type)!;
      },
      host: async (game: string, extra: Record<string, unknown> = {}) => {
        const before = this.fake.lobbies().length;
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
        await until(() => this.fake.lobbies().length === before + 1, "the room to open", WAIT);
        return this.fake.lobbies()[before].id;
      },
    };
  }

  /** The other side of a queue match: joins with `who`'s game hash and accepts the candidate. */
  async queueMatch(who: Player, peer: Awaited<ReturnType<Harness["peer"]>>) {
    who.brawlback.setOurSearch("searching");
    await until(() => this.seen(who)?.queue === "searching", "the queue join", WAIT);
    const join = this.fake.events.find((event) => event.event === "queue_join")!;
    peer.send({
      action: "queue_join",
      mode: "unranked",
      players: 2,
      game: "project-plus",
      game_hash: join.game_hash,
      accepted_game_hashes: [],
      input_delay_mode: "safe",
      frame_boundary: 1,
      controller_type: "gamecube",
    });
    const probe = await peer.next("match_probe");
    await until(
      () =>
        this.fake.events.some(
          (event) => event.event === "match_probe_result" && event.player === who.session?.account.id,
        ),
      "the connection check's answer",
      WAIT,
    );
    peer.send({
      action: "match_probe_result",
      candidate_id: probe.candidate_id,
      accepted: true,
      ping_ms: 40,
      jitter_ms: 1,
      loss_percent: 0,
    });
  }
}

/** GitHub as the launcher asks it: the latest release (a zip on this computer). */
function github(version: string, zip: string, down?: { value: boolean }) {
  const local = withLocalFiles(fetch);
  const asked: string[] = [];
  const fetchFn = (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
    const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
    if (down?.value && /^https:\/\/(api\.)?github\.com\//.test(url)) {
      throw new Error("getaddrinfo ENOTFOUND github.com");
    }
    if (url.startsWith("https://api.github.com/")) {
      asked.push("latest");
      return new Response(
        JSON.stringify({
          tag_name: version,
          assets: [
            {
              name: "Brawlback-Windows.zip",
              size: 1,
              browser_download_url: `https://github.com/Brawlback-Team/brawlback-client/releases/download/${version}/Brawlback-Windows.zip`,
            },
          ],
        }),
      );
    }
    if (url.startsWith("https://github.com/")) {
      return local(pathToFileURL(zip).toString(), init);
    }
    if (url.startsWith("https://raw.githubusercontent.com/")) {
      asked.push(url.split(`/${version}/`)[1] ?? "");
      return new Response("", { status: 404 });
    }
    return localOnly(input, init);
  }) as typeof fetch;
  return { fetchFn, asked };
}

const scenarios: [string, (h: Harness) => Promise<void>][] = [
  [
    "connects, sets up and is removed",
    async (h) => {
      const zipFile = path.join(h.dir, "Brawlback-Windows.zip");
      await fs.promises.writeFile(zipFile, releaseZip());
      const pplusZip = path.join(h.dir, "pplus.zip");
      await fs.promises.writeFile(pplusZip, makeZip([{ name: "user/Wii/sd.raw", data: CARD_DATA, store: true }]));
      const a = await h.player(1, {
        fresh: true,
        signedIn: false,
        options: {
          testPlayer: 7,
          release: { version: "v1.0.1", url: pathToFileURL(zipFile).toString(), size: 0 },
          pplusZipUrl: pathToFileURL(pplusZip).toString(),
        },
      });
      h.note("before", shown(a.brawlback.state()));
      h.note("connected", shown(await a.brawlback.connect()));
      await a.brawlback.setUp();
      h.note("set up", shown(a.brawlback.state()));
      h.note("files", filesOf(a.root));
      h.note("state.json", JSON.parse(await fs.promises.readFile(path.join(a.root, "state.json"), "utf8")));
      await a.brawlback.disconnect();
      h.note("disconnected", shown(a.brawlback.state()));
      await a.brawlback.remove();
      h.note("removed", fs.existsSync(a.root));
    },
  ],
  [
    "a set-up whose card can't be had",
    async (h) => {
      const zipFile = path.join(h.dir, "Brawlback-Windows.zip");
      await fs.promises.writeFile(zipFile, releaseZip());
      const a = await h.player(1, {
        fresh: true,
        options: {
          release: { version: "v1.0.1", url: pathToFileURL(zipFile).toString(), size: 0 },
          pplusZipUrl: pathToFileURL(path.join(h.dir, "missing.zip")).toString(),
        },
      });
      await a.brawlback.setUp();
      h.note("state", shown(a.brawlback.state()));
    },
  ],
  [
    "searches, is matched and plays",
    async (h) => {
      const a = await h.player(1);
      const peer = await h.peer(2);
      await h.queueMatch(a, peer);
      await until(() => a.started.length === 1, "Dolphin to start", WAIT);
      h.note("in match", a.brawlback.inMatch());
      a.dolphin!.status("connecting");
      a.dolphin!.status("synchronizing");
      a.dolphin!.status("started");
      a.brawlback.setOurSearch("idle");
      h.note("still linked", h.seen(a) !== undefined);
      a.dolphin!.exit({ result: "closed", started: true, reason: "", exitCode: 0 });
      await until(() => a.brawlback.state().match === null, "the match to end", WAIT);
      await until(() => h.seen(a) === undefined, "the link to close", WAIT);
      h.note("closed", a.closed);
      h.note("in match", a.brawlback.inMatch());
    },
  ],
  [
    "a match the server cancels before the game",
    async (h) => {
      const a = await h.player(1);
      const peer = await h.peer(2);
      await h.queueMatch(a, peer);
      await until(() => a.started.length === 1, "Dolphin to start", WAIT);
      a.dolphin!.status("connecting");
      h.fake.cancelMatch(a.started[0].match_id, "The other player left");
      await until(() => a.brawlback.state().match === null, "the match to end", WAIT);
      // Our game was closed for the match, so its search is over.
      a.brawlback.setOurSearch("idle");
      await until(() => h.seen(a) === undefined, "the link to close", WAIT);
      h.note("stopped", a.stopped);
    },
  ],
  [
    "Brawlback's Dolphin fails before the game",
    async (h) => {
      const a = await h.player(1);
      const peer = await h.peer(2);
      await h.queueMatch(a, peer);
      await until(() => a.started.length === 1, "Dolphin to start", WAIT);
      a.dolphin!.status("connecting");
      a.dolphin!.exit({
        result: "failed",
        started: false,
        reason: "Brawlback rendezvous failed: Timed out",
        exitCode: 1,
      });
      await until(() => a.brawlback.state().match === null, "the match to end", WAIT);
      h.note("error", a.brawlback.state().error);
      a.brawlback.setOurSearch("idle");
      await until(() => h.seen(a) === undefined, "the link to close", WAIT);
    },
  ],
  [
    "a candidate declined when our search is over",
    async (h) => {
      const holder: { a?: Player } = {};
      const a = await h.player(1, {
        options: {
          peerPing: async () => {
            (holder.a!.brawlback as unknown as { ourSearch: OurSearch }).ourSearch = "playing";
            return { state: "complete", pingMs: 42, jitterMs: 1.5, lossPercent: 0 };
          },
        },
      });
      holder.a = a;
      const peer = await h.peer(2);
      await h.queueMatch(a, peer);
      await until(() => h.fake.events.some((event) => event.event === "match_declined"), "the decline", WAIT);
      h.note("started", a.started.length);
      a.brawlback.setOurSearch("idle");
      await until(() => h.seen(a) === undefined, "the link to close", WAIT);
    },
  ],
  [
    "a match that comes after ours",
    async (h) => {
      const holder: { a?: Player } = {};
      const a = await h.player(1, {
        options: {
          peerPing: async () => {
            setImmediate(() => {
              (holder.a!.brawlback as unknown as { ourSearch: OurSearch }).ourSearch = "playing";
            });
            return { state: "complete", pingMs: 42, jitterMs: 1.5, lossPercent: 0 };
          },
        },
      });
      holder.a = a;
      const peer = await h.peer(2);
      await h.queueMatch(a, peer);
      await until(() => h.seen(a) === undefined, "the link to close", WAIT);
      h.note("started", a.started.length);
      h.note("closed", a.closed);
    },
  ],
  [
    "a session the server no longer knows",
    async (h) => {
      const a = await h.player(1, { badToken: true });
      a.brawlback.setOurSearch("searching");
      await until(() => a.brawlback.state().status === "signedOut", "the sign-out", WAIT);
      h.note("session", a.session);
    },
  ],
  [
    "rooms: listed, refused, joined, left and closed",
    async (h) => {
      const a = await h.player(1);
      const host = await h.peer(2);
      const other = await h.peer(3);
      const id = await host.host("project-plus", { name: "P+ friendlies" });
      const locked = await other.host("brawl", { name: "vanilla", password: "secret", max_players: 4 });
      a.brawlback.watchRooms(true);
      await until(() => a.brawlback.state().rooms?.length === 2, "the list", WAIT);
      h.note("rooms", a.brawlback.state().rooms);
      h.note(
        "wrong password",
        await a.brawlback.joinRoom(locked, "wrong").then(
          () => "joined",
          (err: Error) => err.message,
        ),
      );
      h.note(
        "gone",
        await a.brawlback.joinRoom("no-such-room").then(
          () => "joined",
          (err: Error) => err.message,
        ),
      );
      await a.brawlback.joinRoom(id);
      h.note("room", a.brawlback.state().room);
      h.note(
        "again",
        await a.brawlback.joinRoom(id).then(
          () => "joined",
          (err: Error) => err.message,
        ),
      );
      a.brawlback.leaveRoom();
      await until(() => h.fake.lobbies().find((l) => l.id === id)?.players === 1, "the server to know", WAIT);
      await a.brawlback.joinRoom(id);
      host.send({ action: "game_lobby_leave" });
      await until(() => a.brawlback.state().room === null, "the room to close", WAIT);
      h.note("error", a.brawlback.state().error);
      a.brawlback.watchRooms(false);
      await until(() => h.seen(a) === undefined, "the link to close", WAIT);
    },
  ],
  [
    "a room's match",
    async (h) => {
      const a = await h.player(1);
      const host = await h.peer(2);
      const id = await host.host("project-plus", { name: "P+ friendlies" });
      a.brawlback.watchRooms(true);
      await until(() => a.brawlback.state().rooms?.length === 1, "the list", WAIT);
      await a.brawlback.joinRoom(id);
      host.send({ action: "game_lobby_start" });
      await until(() => a.started.length === 1, "Dolphin to start", WAIT);
      a.dolphin!.status("started");
      a.dolphin!.exit({ result: "closed", started: true, reason: "", exitCode: 0 });
      await until(() => a.brawlback.state().match === null, "the match to end", WAIT);
      h.note("linked", h.seen(a) !== undefined);
      a.brawlback.watchRooms(false);
      await until(() => h.seen(a) === undefined, "the link to close", WAIT);
    },
  ],
  [
    "an update before a search",
    async (h) => {
      const newer = path.join(h.dir, "v2.zip");
      await fs.promises.writeFile(newer, newerZip());
      const hub = github("v2.0.0", newer);
      const a = await h.player(1, { options: { release: undefined, fetch: hub.fetchFn, now: () => 1_000_000 } });
      a.brawlback.setOurSearch("searching");
      await until(() => h.seen(a)?.queue === "searching", "the queue join", WAIT);
      h.note("asked", hub.asked);
      h.note("files", filesOf(path.join(a.root, "client")));
      a.brawlback.setOurSearch("idle");
      await until(() => h.seen(a) === undefined, "the link to close", WAIT);
    },
  ],
  [
    "GitHub down, then back",
    async (h) => {
      const down = { value: true };
      let now = 1_000_000;
      const hub = github("v1.0.0", path.join(h.dir, "p1", "Brawlback-Windows.zip"), down);
      const a = await h.player(1, { options: { release: undefined, fetch: hub.fetchFn, now: () => now } });
      a.brawlback.setOurSearch("searching");
      await until(() => a.logs.some((line) => /ENOTFOUND/.test(line)), "the failed look", WAIT);
      await a.brawlback.settled();
      h.note(
        "joined",
        h.fake.events.some((event) => event.event === "queue_join"),
      );
      down.value = false;
      now += 16_000;
      a.brawlback.setOurSearch("idle");
      a.brawlback.setOurSearch("searching");
      await until(() => h.seen(a)?.queue === "searching", "the queue join", WAIT);
      h.note("asked", hub.asked);
      a.brawlback.setOurSearch("idle");
      await until(() => h.seen(a) === undefined, "the link to close", WAIT);
    },
  ],
  [
    "tickets refused",
    async (h) => {
      const a = await h.player(1, {
        options: {
          launcherVersion: "0.3.0",
          validateTicket: async () => ({ ok: false, reason: "Unknown managed launch field 'x'" }),
        },
      });
      await a.brawlback.setUp({ checkLatest: true });
      h.note("state", shown(a.brawlback.state()));
      a.brawlback.setOurSearch("searching");
      await new Promise((resolve) => setTimeout(resolve, 150));
      h.note("online there", h.fake.players().length);
    },
  ],
];

/** The temporary folder, the ports and the server's random ids, masked. */
function mask(text: string, dir: string): string {
  const escaped = JSON.stringify(dir).slice(1, -1);
  return text
    .split(escaped)
    .join("<dir>")
    .split(pathToFileURL(dir).toString())
    .join("<dir-url>")
    .replace(/127\.0\.0\.1:\d+/g, "127.0.0.1:<port>")
    .replace(/\b[0-9a-f]{24}\b/g, "<id>")
    .replace(/connection check [0-9a-f]{8}:/g, "connection check <id>:")
    .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z/g, "<date>")
    .replace(/"mtimeMs":[0-9.e+-]+/g, '"mtimeMs":0');
}

async function main() {
  const out: unknown[] = [];
  for (const [name, body] of scenarios) {
    const fake = await startFakeBrawlback();
    const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "bbgold-"));
    const h = new Harness(fake, dir);
    let error: string | null = null;
    try {
      await body(h);
    } catch (err) {
      error = String(err);
      process.stderr.write(`${name}: ${(err as Error).stack} ${String((err as Error).cause)}\n`);
    }
    const record = {
      name,
      error,
      notes: h.notes,
      players: h.players.map((p) => ({ logs: p.logs, states: p.states })),
      events: fake.events,
    };
    out.push(JSON.parse(mask(JSON.stringify(record), dir)));
    h.players.forEach((p) => p.brawlback.dispose());
    h.sockets.forEach((s) => s.close());
    await Promise.all(h.players.map((p) => p.brawlback.settled()));
    await fake.close();
    await fs.promises.rm(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  }
  process.stdout.write(`${JSON.stringify(out, null, 1)}\n`);
  process.exit(0);
}

void main();
