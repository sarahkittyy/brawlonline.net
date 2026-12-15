// Brawlback crossplay's state and its moves (docs/design/brawlback-crossplay.md): the account, the
// set-up (Brawlback's Dolphin, Project+'s unchanged card, the disc's MD5), and the search on
// Brawlback's side that runs while the game searches Unranked on ours.
//
// The rule both searches follow: the first match found cancels the other. Our own game is the one
// that searches our matchmaking; the launcher only learns of it (`setOurSearch`). So:
//   - our search starts            -> after it has searched alone for OUR_QUEUE_HEAD_START_MS,
//                                     connect to Brawlback's server and join its queue
//   - our search ends or matches   -> leave its queue and disconnect
//   - Brawlback finds a match      -> close our game (that ends our search), then start
//                                     Brawlback's Dolphin on the match's ticket
// The link to Brawlback's server is open only for a search and its match: the player is not
// listed as online there in between, where its other players could challenge them in vain.

import type { SocialState } from "@social/types";
import fs from "fs";
import isEqual from "lodash/isEqual";
import path from "path";
import { throttleProgress } from "utils/copy_file";

import { SignInCancelled, SignInListener, signInWithBrowser } from "./auth";
import { controllerIsHeldByOurGame, NO_TAG, ourPad, ourTag, padNeedsOurGameToLetGo } from "./controls";
import type {
  BrawlbackRelease,
  CardImage,
  InstalledGame,
  InstallState,
  PlatformPackage,
  ReleaseSettings,
} from "./install";
import {
  BrawlbackCancelled,
  BrawlbackFiles,
  cardNeedsBytes,
  cardReady,
  discMd5,
  dolphinDownloadBytes,
  ensureCard,
  ensureGameCard,
  installDolphin,
  latestRelease,
  platformPackage,
  releaseSettings,
  removeAll,
  validateTicket,
} from "./install";
import type { MatchGame, MatchRun } from "./match";
import { carryOverSettings, pplusMatchGame, runMatch } from "./match";
import type { PeerPingRequest, PeerPingResult } from "./peer_ping";
import { runPeerPing } from "./peer_ping";
import type {
  BrawlbackControllerType,
  BrawlbackUser,
  LobbySummary,
  MatchFound,
  MatchProbe,
  ServerEvent,
} from "./protocol";
import {
  BRAWLBACK_PPLUS_CARD,
  BRAWLBACK_PPLUS_GAME,
  discInGameHash,
  gameHashes,
  launchTicket,
  parseServerEvent,
  queueJoinRequest,
} from "./protocol";
import type { BrawlbackSession } from "./server_api";
import { BRAWLBACK_SERVER, BrawlbackNoAnswer, BrawlbackServerApi, BrawlbackSignedOut } from "./server_api";
import type {
  BrawlbackConnection,
  BrawlbackDiscStatus,
  BrawlbackJob,
  BrawlbackJoinedRoom,
  BrawlbackLatency,
  BrawlbackMatch,
  BrawlbackQueue,
  BrawlbackRoom,
  BrawlbackRoomPlayable,
  BrawlbackState,
  BrawlbackStatus,
} from "./types";
import { BRAWLBACK_DEFAULT_MAX_PING_MS } from "./types";
import type { WsConnection, WsHandlers } from "./ws_client";
import { openWebSocket } from "./ws_client";

/** Our own Unranked 1v1 search, as the launcher sees it. */
export type OurSearch = "idle" | "searching" | "playing";

/** Our own search as far as Brawlback's queue follows it: Unranked 1v1 only. */
export function ourSearchOf(state: Pick<SocialState, "queue">, gameOpen: boolean): OurSearch {
  const queue = state.queue;
  if (!gameOpen || !queue || queue.mode !== "unranked") {
    return "idle";
  }
  return queue.state === "searching" ? "searching" : "playing";
}

/** Brawlback's own default for the highest ping a match may have. */
export const MAX_MATCH_PING_MS = BRAWLBACK_DEFAULT_MAX_PING_MS;
const RECONNECT_MS = [1000, 2000, 5000, 10_000];
/**
 * How long a look at Brawlback's latest release counts: a search or a room join later than this
 * looks again first: nobody queues Brawlback on an older version than its latest (2026-12-01).
 */
export const LATEST_FRESH_MS = 60 * 1000;
/** How long until a look that failed is tried again while a search waits for it. */
export const LATEST_RETRY_MS = 15 * 1000;
/**
 * How long our own Unranked search runs alone before Brawlback's queue is joined too, so that our
 * players first have a chance to meet each other (2026-12-02).
 */
export const OUR_QUEUE_HEAD_START_MS = 10 * 1000;
/** How often the room list is asked for while a page shows it. */
const ROOMS_EVERY_MS = 5000;
/** How long the server has to answer a join. */
const JOIN_TIMEOUT_MS = 10_000;

export type BrawlbackOptions = {
  /** `<netplay>/brawlback`. */
  root: string;
  platform?: NodeJS.Platform;
  arch?: string;
  /**
   * Brawlback's server, when it is not the installed release's own (tests and staging: a stand-in).
   * Otherwise the address the installed release's client is built with, else the one known here.
   */
  serverUrl?: string;
  /** This launcher's version: the compatibility check is asked again after a launcher update. */
  launcherVersion?: string;
  userAgent?: string;
  fetch?: typeof fetch;
  /** Opens the sign-in page in the player's browser. */
  openUrl: (url: string) => Promise<void> | void;
  /** The stored session token and account (userData, the token encrypted). */
  loadSession: () => Promise<BrawlbackSession | null>;
  saveSession: (session: BrawlbackSession | null) => Promise<void>;
  /** A test server's numbered player instead of the browser sign-in. */
  testPlayer?: number;
  /** The test player's name (staging: the profile's staging account), else the server's "Player N". */
  testName?: string;
  /** The Brawl disc image of Settings > Game, or null. */
  isoPath: () => string | null;
  /** The netplay User folder: its controller settings, and Project+'s card as installed. */
  netplayUserFolder: () => string;
  localCard: () => string | null;
  /** Settings `brawlbackCrossplay`. */
  enabled: () => boolean;
  saveReplays: () => boolean;
  /** Settings `enableMusic` (on when not given). */
  music?: () => boolean;
  /** Settings `brawlbackDelay`, `brawlbackBuffer`, `brawlbackMaxPing` (their Dolphin's own and 150 ms when not given). */
  latency?: () => BrawlbackLatency;
  /**
   * Closes our own game, whatever it is doing; resolves once it is gone. `patient`: it gets several
   * seconds to close by itself before it is ended, not a second and a half (padNeedsOurGameToLetGo).
   */
  closeOurGame: (opts?: { patient?: boolean }) => Promise<void>;
  /** Extra arguments for Brawlback's Dolphin (tests). */
  dolphinArgs?: readonly string[];
  /** Dolphin.ini settings written over everything else before a match (tests and staging: no sound). */
  dolphinIni?: Record<string, Record<string, string>>;
  /** A local release zip address instead of GitHub's latest (tests). */
  release?: BrawlbackRelease;
  /** Project+'s release zip from another address (tests). */
  pplusZipUrl?: string;
  /** Another card image than Project+ v3.2.1's (tests: a small one). */
  card?: CardImage;
  log: (message: string) => void;
  onChange: (state: BrawlbackState) => void;
  // Test hooks.
  releaseSettings?: typeof releaseSettings;
  validateTicket?: typeof validateTicket;
  now?: () => number;
  /** Instead of `OUR_QUEUE_HEAD_START_MS`. */
  headStartMs?: number;
  openSocket?: (url: string, handlers: WsHandlers) => Promise<WsConnection>;
  peerPing?: (request: PeerPingRequest, signal?: AbortSignal) => Promise<PeerPingResult>;
  startMatch?: typeof runMatch;
  signIn?: typeof signInWithBrowser;
};

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err));

export class Brawlback {
  readonly files: BrawlbackFiles;
  private readonly pkg: PlatformPackage | null;
  private serverApi: BrawlbackServerApi | null = null;
  /** Brawlback's latest release as last looked up, and when. */
  private latestSeen: { version: string; at: number } | null = null;
  /** When a look for the latest release (or its install) last failed; 0 when the last one did not. */
  private latestFailedAt = 0;
  private latestRetry: ReturnType<typeof setTimeout> | null = null;

  private session: BrawlbackSession | null = null;
  private loaded: Promise<void> | null = null;
  private install: InstallState = { dolphin: null, card: null, discs: {} };
  private dolphinComplete = false;
  private cardIsReady = false;
  private cardBytes = BRAWLBACK_PPLUS_CARD.bytes;
  private latest: { version: string; downloadBytes: number; release: BrawlbackRelease } | null = null;
  private disc: { status: BrawlbackDiscStatus; md5: string | null; path: string | null } = {
    status: "unknown",
    md5: null,
    path: null,
  };
  private knownGoodDiscs: string[] = [];
  private frameBoundary = 1;
  private job: BrawlbackJob | null = null;
  private error: string | null = null;

  private signIn: AbortController | null = null;
  /** Where the browser comes back to after a sign-in: open and tried from the launcher's start (auth.ts). */
  private signInListener: SignInListener | null = null;
  /**
   * The latest release's settings, read for a sign-in when they are not the installed release's
   * (`readLatestSettings`). They come before the installed release's until the next install or
   * update reads that release's own.
   */
  private latestSettings: (ReleaseSettings & { version: string }) | null = null;
  private setUpRun: { abort: AbortController; done: Promise<void> } | null = null;

  private ourSearch: OurSearch = "idle";
  /** Whether our search has run alone for its head start (`OUR_QUEUE_HEAD_START_MS`). */
  private headStartOver = false;
  private headStartTimer: ReturnType<typeof setTimeout> | null = null;
  private connection: BrawlbackConnection = "off";
  private online: number | null = null;
  private queue: BrawlbackQueue = "idle";
  private socket: WsConnection | null = null;
  /** Bumped whenever the link is dropped on purpose: a late answer of an older link is ignored. */
  private linkId = 0;
  private reconnects = 0;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private probe: AbortController | null = null;
  private match: BrawlbackMatch | null = null;
  private matchRun: MatchRun | null = null;
  /** The installed game configs the launcher can start, by Brawlback's key. */
  private games = new Map<string, InstalledGame>();
  /** Whether each game's own SD card file (vanilla Brawl's) is there. */
  private gameCards = new Map<string, boolean>();
  private watchingRooms = false;
  private rooms: LobbySummary[] | null = null;
  private roomsTimer: ReturnType<typeof setInterval> | null = null;
  private room: { lobby: LobbySummary; hostId: string; members: BrawlbackUser[] } | null = null;
  /** A join waiting for the server's answer. */
  private joining: { resolve: () => void; reject: (err: Error) => void } | null = null;
  /** A game's download for a room. */
  private gameJob: AbortController | null = null;
  private disposed = false;

  constructor(private readonly opts: BrawlbackOptions) {
    this.pkg = platformPackage(opts.platform ?? process.platform, opts.arch ?? process.arch);
    this.files = new BrawlbackFiles(opts.root, this.pkg?.executable ?? "Dolphin");
    this.cardBytes = this.card.bytes;
  }

  /**
   * The Project+ card Brawlback's players use: the one the installed release's client requires,
   * when that could be read, else the one known here.
   */
  private get card(): CardImage {
    return this.opts.card ?? this.install.settings?.card ?? BRAWLBACK_PPLUS_CARD;
  }

  /** Brawlback's server, as the installed release's client is built to find it. */
  private get api(): BrawlbackServerApi {
    const url =
      this.opts.serverUrl ?? this.latestSettings?.serverUrl ?? this.install.settings?.serverUrl ?? BRAWLBACK_SERVER;
    if (this.serverApi?.serverUrl !== url) {
      this.serverApi = new BrawlbackServerApi(url, this.opts.fetch ?? fetch, this.opts.userAgent);
    }
    return this.serverApi;
  }

  private now(): number {
    return this.opts.now?.() ?? Date.now();
  }

  private launcherVersion(): string {
    return this.opts.launcherVersion ?? "dev";
  }

  // ---- state ----

  private status(): BrawlbackStatus {
    if (!this.pkg) {
      return "unsupported";
    }
    if (this.signIn) {
      return "signingIn";
    }
    if (!this.session) {
      return "signedOut";
    }
    if (!this.install.dolphin || !this.dolphinComplete) {
      return "needsDolphin";
    }
    const compat = this.install.dolphin.compat;
    if (compat && !compat.ok && compat.launcher === this.launcherVersion()) {
      return "outdated";
    }
    if (!this.cardIsReady) {
      return "needsCard";
    }
    if (!this.discMd5Needed()) {
      if (this.disc.status === "none") {
        return "needsDisc";
      }
    } else if (this.disc.status === "unlisted") {
      return "discUnlisted";
    } else if (this.disc.status !== "listed") {
      return "needsDisc";
    }
    return this.opts.enabled() ? "ready" : "off";
  }

  state(): BrawlbackState {
    return {
      status: this.status(),
      folder: this.files.root,
      account: this.session?.account ?? null,
      dolphin: {
        installed: this.install.dolphin && this.dolphinComplete ? { ...this.install.dolphin } : null,
        latest: this.latest ? { version: this.latest.version, downloadBytes: this.latest.downloadBytes } : null,
      },
      cardReady: this.cardIsReady,
      cardBytes: this.cardIsReady ? 0 : this.cardBytes,
      disc: { status: this.disc.status, md5: this.disc.md5 },
      job: this.job ? { ...this.job } : null,
      enabled: this.opts.enabled(),
      connection: this.connection,
      online: this.online,
      queue: this.queue,
      match: this.match ? { ...this.match, opponents: [...this.match.opponents] } : null,
      rooms: this.rooms ? this.rooms.map((lobby) => this.roomOf(lobby)) : null,
      room: this.room ? this.joinedRoom(this.room) : null,
      // What its Dolphin said when it refused our tickets stays with the `outdated` state.
      error: this.error ?? (this.status() === "outdated" ? this.install.dolphin?.compat?.reason || null : null),
    };
  }

  private joinedRoom(room: NonNullable<Brawlback["room"]>): BrawlbackJoinedRoom {
    const me = this.session?.account.id;
    return {
      ...this.roomOf(room.lobby),
      players: Math.max(room.lobby.players, room.members.length),
      members: room.members.map((member) => ({
        id: member.id,
        name: member.display_name,
        host: member.id === room.hostId,
        me: member.id === me,
      })),
    };
  }

  private changed(): void {
    if (!this.disposed) {
      this.opts.onChange(this.state());
    }
  }

  /** Reads what is on disk and the stored session. Once; later calls wait for the first. */
  load(): Promise<void> {
    this.loaded ??= (async () => {
      this.session = await this.opts.loadSession().catch(() => null);
      await this.readDisk();
      this.changed();
      // Our game may have been searching before the launcher knew any of this.
      this.reconcile();
    })();
    return this.loaded;
  }

  private async readDisk(): Promise<void> {
    this.install = await this.files.readState();
    this.dolphinComplete = this.install.dolphin !== null && (await this.files.dolphinComplete());
    this.cardIsReady = await cardReady(this.files, this.install, this.card);
    this.cardBytes = await cardNeedsBytes(this.files, this.card);
    if (this.dolphinComplete) {
      try {
        const { config } = await this.files.readGameConfig();
        this.knownGoodDiscs = config.knownGoodDiscs;
        this.frameBoundary = config.frameBoundary;
      } catch (err) {
        this.opts.log(`Brawlback's game config can't be read: ${messageOf(err)}`);
        this.dolphinComplete = false;
      }
    }
    this.games = this.dolphinComplete ? await this.files.readGames() : new Map();
    this.gameCards = new Map();
    for (const [key, game] of this.games) {
      if (game.config.card?.kind === "file") {
        const stat = await fs.promises.stat(path.join(game.folder, game.config.card.file)).catch(() => null);
        this.gameCards.set(
          key,
          stat?.isFile() === true && !fs.existsSync(`${path.join(game.folder, game.config.card.file)}.part`),
        );
      }
    }
    this.readCachedDisc();
  }

  /** The disc's state from what was read before, without reading the image. */
  private readCachedDisc(): void {
    const iso = this.opts.isoPath();
    if (!iso) {
      this.disc = { status: "none", md5: null, path: null };
      return;
    }
    const cached = this.install.discs[iso];
    let stat: fs.Stats | null = null;
    try {
      stat = fs.statSync(iso);
    } catch {
      stat = null;
    }
    if (!stat) {
      this.disc = { status: "none", md5: null, path: iso };
    } else if (cached && cached.size === stat.size && cached.mtimeMs === stat.mtimeMs && this.dolphinComplete) {
      this.disc = {
        status: this.knownGoodDiscs.includes(cached.md5) ? "listed" : "unlisted",
        md5: cached.md5,
        path: iso,
      };
    } else {
      this.disc = { status: "unknown", md5: null, path: iso };
    }
  }

  // ---- account ----

  /**
   * At the launcher's start: with a stored session, checks it still holds and finishes or
   * refreshes the set-up. Nothing happens for a player who never connected.
   */
  async start(): Promise<void> {
    await this.load();
    this.openSignInListener();
    if (!this.session || !this.pkg) {
      return;
    }
    try {
      const account = await this.api.profile(this.session.token);
      this.session = { token: this.session.token, account };
      await this.opts.saveSession(this.session);
    } catch (err) {
      if (err instanceof BrawlbackSignedOut) {
        this.opts.log(`The Brawlback session ended: ${err.message}`);
        await this.forgetSession();
        return;
      }
      // Offline, or their server is down: the stored account stands.
      this.opts.log(`Could not check the Brawlback session: ${messageOf(err)}`);
    }
    this.changed();
    void this.setUp({ checkLatest: true });
  }

  /**
   * The sign-in's listener, opened once and tried until it can be reached: on some PCs a program's
   * first minutes pass before anything can connect to it, and the browser's way back from the
   * sign-in is such a connection (auth.ts SignInListener). Not for a test player, who has no browser.
   */
  private openSignInListener(): SignInListener | null {
    if (!this.pkg || this.opts.testPlayer !== undefined || this.opts.signIn || this.disposed) {
      return null;
    }
    if (!this.signInListener) {
      this.signInListener = new SignInListener(this.opts.log);
      void this.signInListener
        .ready()
        .catch((err: unknown) => this.opts.log(`Brawlback's sign-in listener: ${messageOf(err)}`));
    }
    return this.signInListener;
  }

  /** Signs in through the browser, then starts the set-up. Resolves once signed in. */
  async connect(mode: "sign-in" | "sign-up" = "sign-in"): Promise<BrawlbackState> {
    await this.load();
    if (!this.pkg) {
      throw new Error("Brawlback has no release for this computer");
    }
    if (this.signIn) {
      throw new Error("The sign-in page is already open");
    }
    const abort = new AbortController();
    this.signIn = abort;
    this.error = null;
    this.changed();
    try {
      await this.readLatestSettings();
      let session: BrawlbackSession;
      if (this.opts.testPlayer !== undefined) {
        session = await this.api.createTestSession(this.opts.testPlayer, this.opts.testName);
      } else {
        const clientId = this.latestSettings?.workosClientId ?? this.install.settings?.workosClientId;
        const answer = await (this.opts.signIn ?? signInWithBrowser)({
          mode,
          openUrl: this.opts.openUrl,
          signal: abort.signal,
          ...(clientId ? { clientId } : {}),
          log: this.opts.log,
          ...(this.openSignInListener() ? { listener: this.signInListener! } : {}),
        });
        this.opts.log(`Brawlback's sign-in: asking ${this.api.serverUrl} for the session`);
        session = await this.api.createSession(answer.code, answer.codeVerifier);
      }
      this.session = session;
      await this.opts.saveSession(session);
      this.opts.log(`Connected the Brawlback account ${session.account.username || session.account.id}`);
    } catch (err) {
      if (!(err instanceof SignInCancelled)) {
        this.error = messageOf(err);
        const cause = err instanceof BrawlbackNoAnswer ? ` (${err.why})` : "";
        this.opts.log(`The Brawlback sign-in failed: ${this.error}${cause}`);
      }
      throw err;
    } finally {
      this.signIn = null;
      this.changed();
    }
    void this.setUp({ checkLatest: true });
    return this.state();
  }

  /**
   * Before a sign-in: the server and sign-in client of Brawlback's latest release, when the
   * installed release is another one or none is installed yet. Brawlback moved its server from
   * wss://15.204.91.26 to wss://mm.brawlback.gg in v1.0.3 (2026-12-11) and the old one stopped
   * answering, so a sign-in on a launcher with no release installed, or with v1.0.2's settings,
   * went to a server that is gone, and the update that would have moved it waits for a session.
   * When the latest release can't be looked up, the sign-in goes where it would have.
   */
  private async readLatestSettings(): Promise<void> {
    if (this.opts.serverUrl || !this.pkg) {
      return;
    }
    // A release from a file (tests, staging) has no tag to read from.
    const read = this.opts.releaseSettings ?? (this.opts.release ? null : releaseSettings);
    if (!read) {
      return;
    }
    const fetchFn = this.opts.fetch ?? fetch;
    try {
      const release = this.opts.release ?? (await latestRelease(this.pkg, fetchFn));
      if (release.version === this.install.settings?.version || release.version === this.latestSettings?.version) {
        return;
      }
      const settings = await read(release.version, fetchFn);
      this.latestSettings = { ...settings, version: release.version };
      this.opts.log(
        `Brawlback's sign-in: the latest release ${release.version} has server ${
          settings.serverUrl ?? "(as known)"
        } (installed: ${
          this.install.settings
            ? `${this.install.settings.version}, ${this.install.settings.serverUrl ?? "(as known)"}`
            : "none"
        })`,
      );
    } catch (err) {
      this.opts.log(`Brawlback's sign-in: could not look up the latest release: ${messageOf(err)}`);
    }
  }

  cancelConnect(): void {
    this.signIn?.abort();
  }

  private async forgetSession(): Promise<void> {
    this.session = null;
    await this.opts.saveSession(null).catch(() => undefined);
    this.dropLink("signed out");
    this.changed();
  }

  /** Signs out. A match in progress plays on; its search and link end. */
  async disconnect(): Promise<void> {
    await this.load();
    const token = this.session?.token;
    this.cancelJob();
    await this.forgetSession();
    if (token) {
      await this.api.deleteSession(token).catch(() => undefined);
    }
  }

  // ---- set-up ----

  private setJob(job: BrawlbackJob | null): void {
    this.job = job;
    this.changed();
  }

  /**
   * Gets what is missing, one after another: Brawlback's Dolphin (also when a newer release is
   * out, with `checkLatest`), the card, the disc's MD5. A second call while one runs waits for it.
   */
  setUp(opts: { checkLatest?: boolean } = {}): Promise<void> {
    if (this.setUpRun) {
      return this.setUpRun.done;
    }
    const abort = new AbortController();
    const done = this.runSetUp(abort.signal, opts.checkLatest === true)
      .catch((err) => {
        if (!(err instanceof BrawlbackCancelled) && !abort.signal.aborted) {
          this.error = messageOf(err);
          this.opts.log(`Brawlback's set-up failed: ${this.error}`);
        }
      })
      .finally(() => {
        if (opts.checkLatest === true && !this.latestIsFresh() && this.latestFailedAt === 0) {
          // Cancelled, or its install failed: a search that waits does not start it again at once.
          this.latestFailedAt = this.now();
        }
        this.setUpRun = null;
        this.job = null;
        this.changed();
        this.reconcile();
      });
    this.setUpRun = { abort, done };
    return done;
  }

  private async runSetUp(signal: AbortSignal, checkLatest: boolean): Promise<void> {
    await this.load();
    if (!this.pkg || !this.session) {
      return;
    }
    this.error = null;
    this.changed();
    const fetchFn = this.opts.fetch ?? fetch;
    const { executable } = this.pkg;

    // 1. Brawlback's Dolphin. Never replaced under a match.
    if ((!this.dolphinComplete || checkLatest) && !this.matchRun) {
      this.latestFailedAt = 0;
      let release: BrawlbackRelease | null = this.opts.release ?? null;
      if (!release) {
        try {
          release = await latestRelease(this.pkg, fetchFn);
        } catch (err) {
          this.latestFailedAt = this.now();
          if (!this.dolphinComplete) {
            throw err;
          }
          // The installed one stays, but no search goes to Brawlback's queue until a look succeeds.
          this.opts.log(messageOf(err));
        }
      }
      if (release) {
        const stale = !this.dolphinComplete || this.install.dolphin?.version !== release.version;
        const bytes = stale ? await dolphinDownloadBytes(release, this.files, executable, fetchFn) : 0;
        this.latest = { version: release.version, downloadBytes: bytes, release };
        if (stale) {
          signal.throwIfAborted();
          // A newer release over an installed one is an update; the first one is part of the set-up.
          const kind = this.install.dolphin ? "update" : "dolphin";
          this.opts.log(
            kind === "update"
              ? `Updating Brawlback's Dolphin from ${this.install.dolphin?.version} to ${release.version}`
              : `Downloading Brawlback's Dolphin ${release.version}`,
          );
          const progress = throttleProgress((current, total) =>
            this.setJob({ kind, phase: "download", current, total }),
          );
          this.dolphinComplete = false;
          this.install = await installDolphin(release, this.files, executable, {
            fetch: fetchFn,
            signal,
            onProgress: progress,
          });
          this.opts.log(`Brawlback's Dolphin ${release.version} is installed`);
        }
        this.latestSeen = { version: release.version, at: this.now() };
      }
      await this.readDisk();
      await this.followRelease();
      this.changed();
    }
    signal.throwIfAborted();

    // 2. Project+'s unchanged card.
    if (!this.cardIsReady) {
      const progress = throttleProgress((current, total) =>
        this.setJob({ kind: "card", phase: this.job?.kind === "card" ? this.job.phase : "verify", current, total }),
      );
      let phase: BrawlbackJob["phase"] = "verify";
      this.install = await ensureCard(this.files, this.opts.localCard(), {
        fetch: fetchFn,
        signal,
        ...(this.opts.pplusZipUrl ? { pplusZipUrl: this.opts.pplusZipUrl } : {}),
        card: this.card,
        log: this.opts.log,
        onProgress: (next, current, total) => {
          if (next !== phase || this.job?.kind !== "card") {
            phase = next;
            this.setJob({ kind: "card", phase, current, total });
          } else {
            progress(current, total);
          }
        },
      });
      this.opts.log("Project+'s unchanged SD card is in place");
      await this.readDisk();
      this.changed();
    }
    signal.throwIfAborted();

    // 3. The disc.
    await this.checkDisc(signal);
  }

  /**
   * After an install or an update, and after a launcher update: what the installed release's own
   * client is built with (its server, its sign-in client id, the Project+ card it requires), read
   * from its source at the release's tag; and whether its Dolphin takes this launcher's tickets,
   * asked of that Dolphin. So a Brawlback release that moves its server or its card is followed by
   * itself, and one that changes its tickets turns crossplay off with its reason (`outdated`)
   * instead of failing matches.
   */
  private async followRelease(): Promise<void> {
    const installed = this.install.dolphin;
    if (!installed || !this.dolphinComplete) {
      return;
    }
    if (this.install.settings?.version !== installed.version) {
      // A release from a file (tests, staging) has no tag to read from.
      const read = this.opts.releaseSettings ?? (this.opts.release ? null : releaseSettings);
      if (read) {
        const settings = await read(installed.version, this.opts.fetch ?? fetch);
        const before = this.card;
        this.install = await this.files.update((state) => {
          state.settings = { ...settings, version: installed.version };
        });
        // The installed release is the latest one looked up now, or newer than the one read for a sign-in.
        this.latestSettings = null;
        this.opts.log(
          `Brawlback ${installed.version}: server ${settings.serverUrl ?? "(as known)"}, card ${
            settings.card?.sha256.slice(0, 12) ?? "(as known)"
          }`,
        );
        if (this.card.sha256 !== before.sha256 || this.card.bytes !== before.bytes) {
          this.opts.log("Brawlback requires another Project+ card now: getting it");
        }
        await this.readDisk();
      }
    }
    const asked = this.install.dolphin?.compat;
    if (!asked || asked.launcher !== this.launcherVersion()) {
      let answer: { ok: boolean; reason: string };
      try {
        const sample = launchTicket({
          match: {
            type: "match_found",
            contract_version: 1,
            match_id: "compatibility-check",
            player_id: "one",
            seat: 1,
            players: ["one", "two"].map((id, index) => ({
              player_id: id,
              display_name: id,
              seat: index + 1,
              controller_type: "gamecube" as const,
              controller_tag: "",
              controller_profile: "",
            })),
            rendezvous_addr: "127.0.0.1:9",
            rendezvous_token: "check",
            expires_at: new Date(this.now() + 60_000).toISOString(),
            test_solo: false,
            game: BRAWLBACK_PPLUS_GAME,
            input_delay_mode: "safe",
            frame_boundary: this.frameBoundary,
          },
          paths: {
            geckoCodes: "",
            card: this.files.card,
            launcher: this.files.launcher,
            disc: this.disc.path ?? "",
            nand: this.files.nand,
            status: `${this.files.tickets}/compatibility-check.status.json`,
            replays: this.files.replays,
          },
          video: {
            backend: process.platform === "win32" ? "D3D" : "Vulkan",
            internalResolution: 1,
            aspectRatio: 5,
            fullscreen: false,
          },
          geckoCodes: null,
          codesHashing: "lf",
          saveReplays: false,
          game: (await pplusMatchGame(this.files)).ticket,
        });
        answer = await (this.opts.validateTicket ?? validateTicket)(this.files, sample);
      } catch (err) {
        // The check itself could not run: nothing is known, so nothing is turned off.
        this.opts.log(`Brawlback's Dolphin could not be asked about tickets: ${messageOf(err)}`);
        return;
      }
      const launcher = this.launcherVersion();
      this.install = await this.files.update((state) => {
        if (state.dolphin) {
          state.dolphin.compat = { launcher, ok: answer.ok, reason: answer.reason };
        }
      });
      if (answer.ok) {
        this.opts.log(`Brawlback's Dolphin ${installed.version} takes this launcher's tickets`);
      } else {
        this.error = answer.reason;
        this.opts.log(
          `Brawlback's Dolphin ${installed.version} does not take this launcher's tickets (${answer.reason}): crossplay is off until the launcher follows`,
        );
      }
    }
  }

  /**
   * Whether the installed release pairs players by their disc's MD5 (`discInGameHash`): then the
   * disc is read, and only the ones its config lists play. Later ones take any Brawl disc.
   */
  private discMd5Needed(): boolean {
    return discInGameHash(this.install.dolphin?.version);
  }

  private async checkDisc(signal: AbortSignal): Promise<void> {
    this.readCachedDisc();
    const iso = this.disc.path;
    if (this.disc.status !== "unknown" || !iso || !this.dolphinComplete || !this.discMd5Needed()) {
      this.changed();
      return;
    }
    this.disc = { status: "checking", md5: null, path: iso };
    // Brawlback's Dolphin reads the image and says nothing until it is done.
    this.setJob({ kind: "disc", phase: "verify", current: 0, total: 0 });
    try {
      const md5 = await discMd5(this.files, iso, signal);
      this.install = await this.files.readState();
      this.disc = { status: this.knownGoodDiscs.includes(md5) ? "listed" : "unlisted", md5, path: iso };
      this.opts.log(`The disc's MD5 is ${md5}: ${this.disc.status === "listed" ? "one" : "not one"} Brawlback pairs`);
    } catch (err) {
      this.disc = { status: "unknown", md5: null, path: iso };
      throw err;
    } finally {
      this.job = null;
      this.changed();
    }
  }

  /** Settings > Game has another disc: its MD5 is read (when signed in and installed). */
  discChanged(): void {
    void this.load().then(() => {
      this.readCachedDisc();
      this.changed();
      this.reconcile();
      if (this.session && this.dolphinComplete && this.disc.status === "unknown" && this.discMd5Needed()) {
        void this.setUp();
      }
    });
  }

  /** The `brawlbackCrossplay` switch changed. */
  enabledChanged(): void {
    this.changed();
    this.reconcile();
  }

  /** Resolves once no set-up is running (a cancelled one has let go of its files). */
  async settled(): Promise<void> {
    await this.setUpRun?.done;
  }

  cancelJob(): void {
    this.setUpRun?.abort.abort();
    this.gameJob?.abort();
  }

  /** Deletes Brawlback's Dolphin and the card. Not during a match. */
  async remove(): Promise<void> {
    await this.load();
    if (this.matchRun) {
      throw new Error("A Brawlback match is being played");
    }
    this.cancelJob();
    await this.setUpRun?.done;
    this.dropLink("removed");
    await removeAll(this.files);
    this.latest = null;
    await this.readDisk();
    this.changed();
  }

  /**
   * Whether the installed Dolphin is Brawlback's latest release as looked up just now. Nothing goes
   * to Brawlback's queue or into one of its rooms without it: its players are on the latest, and
   * Dolphins of two releases do not play each other.
   */
  private latestIsFresh(): boolean {
    const seen = this.latestSeen;
    return (
      seen !== null &&
      this.dolphinComplete &&
      this.install.dolphin?.version === seen.version &&
      this.now() - seen.at < LATEST_FRESH_MS
    );
  }

  /**
   * Looks at Brawlback's latest release now and installs it when it is newer (the set-up, with
   * `checkLatest`); what waited for it is taken up again when it ends. A look that just failed is
   * tried again after `LATEST_RETRY_MS`.
   */
  private lookForLatest(): void {
    if (this.setUpRun || this.matchRun || this.gameJob || this.room || !this.session || !this.dolphinComplete) {
      return;
    }
    const since = this.now() - this.latestFailedAt;
    if (this.latestFailedAt !== 0 && since >= 0 && since < LATEST_RETRY_MS) {
      if (!this.latestRetry) {
        this.latestRetry = setTimeout(() => {
          this.latestRetry = null;
          this.latestFailedAt = 0;
          this.reconcile();
        }, LATEST_RETRY_MS - since);
      }
      return;
    }
    void this.setUp({ checkLatest: true });
  }

  /** A newer release, looked up now and then (and installed when nothing is being played). */
  async checkForUpdate(): Promise<void> {
    await this.load();
    if (
      this.session &&
      this.dolphinComplete &&
      !this.matchRun &&
      this.queue === "idle" &&
      !this.room &&
      !this.gameJob
    ) {
      await this.setUp({ checkLatest: true });
    }
  }

  // ---- the link: the search beside ours, and Brawlback's rooms ----

  /** True while Brawlback's Dolphin runs a match (or our game is closing for one). */
  inMatch(): boolean {
    return this.match !== null;
  }

  /** What our own Unranked 1v1 search is doing (from our matchmaking, through the social link). */
  setOurSearch(search: OurSearch): void {
    if (search !== this.ourSearch) {
      this.ourSearch = search;
      this.startHeadStart();
      this.reconcile();
    }
  }

  /** Our search (re)starts or stops: it has Brawlback's queue to itself for a while first. */
  private startHeadStart(): void {
    if (this.headStartTimer) {
      clearTimeout(this.headStartTimer);
      this.headStartTimer = null;
    }
    const ms = this.opts.headStartMs ?? OUR_QUEUE_HEAD_START_MS;
    this.headStartOver = this.ourSearch === "searching" && ms <= 0;
    if (this.ourSearch === "searching" && ms > 0) {
      this.headStartTimer = setTimeout(() => {
        this.headStartTimer = null;
        this.headStartOver = true;
        this.reconcile();
      }, ms);
    }
  }

  /** Whether our search is one Brawlback's queue will join (now, or after the head start). */
  private searchComing(): boolean {
    return this.status() === "ready" && this.ourSearch === "searching" && !this.match && !this.setUpRun;
  }

  /** Whether Brawlback's queue should be searched right now. */
  private searchWanted(): boolean {
    return this.searchComing() && this.headStartOver;
  }

  /** Whether the link is needed for Brawlback's rooms: a page lists them, or the player is in one. */
  private roomsWanted(): boolean {
    return (
      this.session !== null && this.pkg !== null && (this.watchingRooms || this.room !== null || this.joining !== null)
    );
  }

  private linkWanted(): boolean {
    return this.searchWanted() || this.roomsWanted() || this.match !== null;
  }

  /** Opens or closes the link as needed, and brings the queue and the room list in line. */
  private reconcile(): void {
    if (this.disposed) {
      return;
    }
    if (this.searchComing() && this.queue === "idle" && !this.latestIsFresh()) {
      // Before the queue (during the head start, so the join need not wait for it): is the
      // installed Dolphin still Brawlback's latest?
      this.lookForLatest();
    }
    if (this.linkWanted()) {
      if (!this.socket && this.connection === "off") {
        void this.openLink();
      } else if (this.socket && this.connection === "online") {
        this.syncLink();
      }
    } else if (this.socket || this.connection !== "off") {
      this.dropLink("nothing to do there");
      this.changed();
    }
  }

  /** On an open link: join or leave the queue, and list the rooms while a page shows them. */
  private syncLink(): void {
    if (this.searchWanted()) {
      void this.joinQueue();
    } else if (this.queue !== "idle") {
      this.probe?.abort();
      this.probe = null;
      this.send({ action: "queue_leave" });
      this.queue = "idle";
      this.changed();
    }
    if (this.watchingRooms) {
      if (!this.roomsTimer) {
        this.requestRooms();
        this.roomsTimer = setInterval(() => this.requestRooms(), ROOMS_EVERY_MS);
      }
    } else {
      this.stopListingRooms();
    }
  }

  private requestRooms(): void {
    this.send({ action: "game_lobbies_list", query: "" });
  }

  private stopListingRooms(): void {
    if (this.roomsTimer) {
      clearInterval(this.roomsTimer);
      this.roomsTimer = null;
    }
    if (this.rooms !== null) {
      this.rooms = null;
      this.changed();
    }
  }

  private send(message: object): boolean {
    return this.socket?.send(JSON.stringify(message)) ?? false;
  }

  /** What a lost or closed link takes with it. */
  private linkGone(why: string): void {
    this.probe?.abort();
    this.probe = null;
    if (this.roomsTimer) {
      clearInterval(this.roomsTimer);
      this.roomsTimer = null;
    }
    this.queue = "idle";
    this.rooms = null;
    // The server takes a player who is gone out of their room.
    this.room = null;
    this.joining?.reject(new Error(why));
  }

  /** Leaves the queue and closes the link, for good (no reconnect). */
  private dropLink(why: string): void {
    this.linkId++;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.socket) {
      if (this.queue !== "idle") {
        this.send({ action: "queue_leave" });
      }
      if (this.room) {
        this.send({ action: "game_lobby_leave" });
      }
      this.opts.log(`Leaving Brawlback's server (${why})`);
      this.socket.close();
      this.socket = null;
    }
    this.linkGone("Brawlback's server did not answer.");
    this.connection = "off";
    this.online = null;
    this.reconnects = 0;
  }

  private async openLink(): Promise<void> {
    const session = this.session;
    if (!session) {
      return;
    }
    const id = ++this.linkId;
    this.connection = this.reconnects > 0 ? "retrying" : "connecting";
    this.changed();
    try {
      const url = await this.api.socketUrl(session.token);
      if (id !== this.linkId) {
        return;
      }
      const socket = await (this.opts.openSocket ?? openWebSocket)(url, {
        onMessage: (text) => {
          if (id === this.linkId) {
            this.onMessage(text);
          }
        },
        onClose: (reason) => {
          if (id === this.linkId) {
            this.onLinkLost(reason);
          }
        },
      });
      if (id !== this.linkId) {
        socket.close();
        return;
      }
      this.socket = socket;
    } catch (err) {
      if (id !== this.linkId) {
        return;
      }
      if (err instanceof BrawlbackSignedOut) {
        this.opts.log(`The Brawlback session ended: ${err.message}`);
        this.error = err.message;
        await this.forgetSession();
        return;
      }
      this.onLinkLost(messageOf(err));
    }
  }

  /** The link went away by itself: try again while something still needs it. */
  private onLinkLost(reason: string): void {
    this.opts.log(`The link to Brawlback's server was lost: ${reason}`);
    this.socket = null;
    this.linkGone("Brawlback's server did not answer.");
    if (this.disposed || !this.linkWanted()) {
      this.connection = "off";
      this.changed();
      return;
    }
    this.connection = "retrying";
    const wait = RECONNECT_MS[Math.min(this.reconnects, RECONNECT_MS.length - 1)];
    this.reconnects++;
    this.changed();
    const id = this.linkId;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      if (id === this.linkId && this.linkWanted()) {
        void this.openLink();
      } else if (id === this.linkId) {
        this.connection = "off";
        this.changed();
      }
    }, wait);
  }

  private onMessage(text: string): void {
    let event: ServerEvent;
    try {
      event = parseServerEvent(JSON.parse(text));
    } catch (err) {
      this.opts.log(`Brawlback's server: ${messageOf(err)}`);
      return;
    }
    switch (event.type) {
      case "hello":
        this.connection = "online";
        this.reconnects = 0;
        this.online = event.online_count;
        // Do Not Disturb: the launcher shows none of Brawlback's challenges or invites.
        this.send({ action: "availability_update", availability: "away" });
        this.changed();
        this.syncLink();
        break;
      case "presence_summary":
        this.online = event.online_count;
        this.changed();
        break;
      case "queue":
        this.queue = this.match ? "idle" : event.state;
        this.changed();
        break;
      case "match_probe":
        void this.onProbe(event);
        break;
      case "match_found":
        void this.onMatchFound(event);
        break;
      case "match_cancelled":
        this.onMatchCancelled(event.match_id, event.reason);
        break;
      case "game_lobby_list":
        // Asked for every ROOMS_EVERY_MS while a page lists the rooms (Brawlback's server has no feed of them): the
        // same list again changes nothing, and sends the page nothing.
        if (this.watchingRooms && !isEqual(this.rooms, event.lobbies)) {
          this.rooms = event.lobbies;
          this.changed();
        }
        break;
      case "game_lobby_snapshot":
        this.room = { lobby: event.lobby, hostId: event.hostId, members: event.members };
        this.joining?.resolve();
        this.changed();
        break;
      case "game_lobby_left":
        this.room = null;
        this.changed();
        this.reconcile();
        break;
      case "game_lobby_closed":
        if (!this.room || this.room.lobby.id === event.lobbyId || !event.lobbyId) {
          this.room = null;
          this.error = event.reason || null;
          this.changed();
          this.reconcile();
        }
        break;
      case "moderation_notice":
        if (event.command === "ban") {
          this.error = `Brawlback: ${event.reason}`;
          this.dropLink("banned");
          this.changed();
        }
        break;
      case "error":
        this.opts.log(`Brawlback's server says: ${event.error}`);
        if (this.joining) {
          // The answer to the join: whoever asked shows it.
          this.joining.reject(new Error(event.error));
        } else {
          this.error = event.error;
          this.changed();
        }
        break;
      default:
        break;
    }
  }

  private async joinQueue(): Promise<void> {
    const discMd5 = this.discMd5Needed() ? this.disc.md5 : null;
    if (
      !this.searchWanted() ||
      !this.socket ||
      this.queue !== "idle" ||
      (this.discMd5Needed() ? !discMd5 : !this.disc.path || this.disc.status === "none")
    ) {
      return;
    }
    if (!this.latestIsFresh()) {
      this.lookForLatest();
      return;
    }
    const id = this.linkId;
    try {
      const controls = await this.proposedControls(BRAWLBACK_PPLUS_GAME);
      const hashes = gameHashes({
        launcher: await fs.promises.readFile(this.files.launcher),
        cardSha256: this.card.sha256,
        discMd5,
        knownGoodDiscs: this.knownGoodDiscs,
      });
      if (id !== this.linkId || !this.searchWanted() || !this.socket || this.queue !== "idle") {
        return;
      }
      this.send(
        queueJoinRequest(BRAWLBACK_PPLUS_GAME, hashes, 2, {
          input_delay_mode: "safe",
          ...this.bufferProposal(),
          frame_boundary: this.frameBoundary,
          ...controls,
        }),
      );
      this.queue = "searching";
      this.opts.log(
        `Searching Brawlback's queue too (game hash ${hashes.gameHash.slice(0, 12)}, ${controls.controller_type}, ${
          controls.controller_tag ? `tag ${controls.controller_tag}` : "no tag"
        })`,
      );
      this.changed();
    } catch (err) {
      this.error = messageOf(err);
      this.opts.log(`Could not join Brawlback's queue: ${this.error}`);
      this.changed();
    }
  }

  /**
   * What a search or a room join says of the player's controls: the kind of controller they play
   * ours with, and their name tag with its controls where the game takes tags (controls.ts).
   */
  private async proposedControls(
    game: string,
  ): Promise<{ controller_type: BrawlbackControllerType; controller_tag?: string; controller_profile?: string }> {
    const ourUser = this.opts.netplayUserFolder();
    try {
      const pad = await ourPad(ourUser);
      const takesTags = this.games.get(game)?.config.controllerTags ?? game === BRAWLBACK_PPLUS_GAME;
      const tag = takesTags ? await ourTag(ourUser) : NO_TAG;
      return { controller_type: pad.kind, ...(tag.controller_tag ? tag : {}) };
    } catch (err) {
      this.opts.log(`The player's controls could not be read: ${messageOf(err)}`);
      return { controller_type: "gamecube" };
    }
  }

  /** The player's delay, buffer frames and maximum ping (Settings > Add-ons > Brawlback). */
  private latency(): BrawlbackLatency {
    return this.opts.latency?.() ?? { delay: null, buffer: null, maxPing: MAX_MATCH_PING_MS };
  }

  /**
   * The buffer frames a search or a room join proposes, as Brawlback's client does (rollbackWindowProposal): none
   * while their Dolphin picks them. The server settles one value per match; it is in the session fingerprint.
   */
  private bufferProposal(): { rollback_window_override?: number } {
    const buffer = this.latency().buffer;
    return buffer != null ? { rollback_window_override: buffer } : {};
  }

  /** The server has a candidate: ping them, and say whether the connection will do. */
  private async onProbe(probe: MatchProbe): Promise<void> {
    const id = this.linkId;
    this.probe?.abort();
    const abort = new AbortController();
    this.probe = abort;
    this.queue = "checking";
    this.changed();
    const result = await (this.opts.peerPing ?? runPeerPing)(
      {
        probeId: probe.ping_probe_id,
        playerId: probe.ping_player_id,
        token: probe.ping_probe_token,
        secret: probe.ping_probe_secret,
        rendezvousAddr: probe.ping_rendezvous_addr,
      },
      abort.signal,
    );
    if (id !== this.linkId || abort.signal.aborted) {
      return;
    }
    this.probe = null;
    const maxPing = this.latency().maxPing;
    const accepted = result.state === "complete" && result.pingMs <= maxPing && this.searchWanted();
    this.opts.log(
      `Brawlback connection check ${probe.candidate_id.slice(0, 8)}: ${
        result.state === "complete" ? `${result.pingMs} ms` : result.reason
      } (limit ${maxPing} ms), ${accepted ? "accepted" : "declined"}`,
    );
    this.send({
      action: "match_probe_result",
      candidate_id: probe.candidate_id,
      accepted,
      ...(result.state === "complete"
        ? { ping_ms: result.pingMs, jitter_ms: result.jitterMs, loss_percent: result.lossPercent }
        : {}),
    });
  }

  // ---- rooms ----

  /** Whether this launcher can play a room's game right now. */
  private playable(game: string): BrawlbackRoomPlayable {
    if (
      !this.session ||
      !this.dolphinComplete ||
      this.disc.status === "none" ||
      !this.disc.path ||
      this.status() === "outdated"
    ) {
      return "setUp";
    }
    const installed = this.games.get(game);
    if (!installed) {
      return "no";
    }
    const card = installed.config.card;
    if (card?.kind === "pplus") {
      return this.cardIsReady ? "yes" : "setUp";
    }
    if (card?.kind === "file") {
      return this.gameCards.get(game) ? "yes" : "download";
    }
    return "yes";
  }

  private roomOf(lobby: LobbySummary): BrawlbackRoom {
    return {
      id: lobby.id,
      name: lobby.name,
      game: lobby.game,
      gameName: this.games.get(lobby.game)?.config.name ?? (lobby.gameName || lobby.game),
      players: lobby.players,
      maxPlayers: lobby.maxPlayers,
      locked: lobby.locked,
      playable: this.playable(lobby.game),
    };
  }

  /** A game as a match starts it: its launcher, card, codes and NAND. */
  private async matchGame(key: string): Promise<MatchGame> {
    const installed = this.games.get(key);
    if (!installed) {
      throw new Error("This launcher can't start that game.");
    }
    const { config, folder } = installed;
    let card = "";
    let cardBytes: number | null = null;
    let cardSha256: string | null = null;
    if (config.card?.kind === "pplus") {
      card = this.files.card;
      cardBytes = this.card.bytes;
      cardSha256 = this.card.sha256;
    } else if (config.card?.kind === "file") {
      card = path.join(folder, config.card.file);
      cardBytes = (await fs.promises.stat(card)).size;
    }
    return {
      ticket: { gameId: config.gameId, replayName: config.replayFolder, cardBytes, cardSha256 },
      launcher: path.join(this.files.launchers, config.launcher),
      card,
      geckoCodesFile: config.geckoCodes ? path.join(folder, config.geckoCodes) : "",
      nand: config.nand ? path.join(folder, config.nand) : this.files.gameNand(key),
    };
  }

  /** A page that lists Brawlback's rooms opened (true) or closed (false). */
  watchRooms(watching: boolean): void {
    if (watching === this.watchingRooms) {
      return;
    }
    this.watchingRooms = watching;
    void this.load().then(() => {
      if (watching && !this.latestIsFresh()) {
        // The page that lists the rooms shows an update before a room is picked.
        this.lookForLatest();
      }
      this.reconcile();
      this.changed();
    });
  }

  /** A game's files that come only when a room needs them (vanilla Brawl's SD card). */
  private async downloadGame(key: string): Promise<void> {
    const installed = this.games.get(key);
    if (!installed) {
      return;
    }
    const abort = new AbortController();
    this.gameJob = abort;
    this.error = null;
    const progress = throttleProgress((current, total) =>
      this.setJob({ kind: "game", phase: this.job?.kind === "game" ? this.job.phase : "download", current, total }),
    );
    let phase: BrawlbackJob["phase"] = "download";
    this.setJob({ kind: "game", phase, current: 0, total: 0 });
    try {
      this.opts.log(`Downloading ${installed.config.name}'s SD card from Brawlback's release`);
      await ensureGameCard(this.files, installed, {
        fetch: this.opts.fetch ?? fetch,
        signal: abort.signal,
        onProgress: (next, current, total) => {
          if (next !== phase || this.job?.kind !== "game") {
            phase = next;
            this.setJob({ kind: "game", phase, current, total });
          } else {
            progress(current, total);
          }
        },
      });
      await this.readDisk();
    } catch (err) {
      if (abort.signal.aborted) {
        throw new BrawlbackCancelled();
      }
      throw err;
    } finally {
      this.gameJob = null;
      this.job = null;
      this.changed();
    }
  }

  /**
   * Joins a room. Its game's missing files are downloaded first. Resolves once the server put the
   * player in it; rejects with the server's reason, or when its game can't be played here.
   */
  async joinRoom(id: string, password = ""): Promise<void> {
    await this.load();
    if (this.match) {
      throw new Error("A Brawlback match is being played");
    }
    if (this.room || this.joining || this.gameJob) {
      throw new Error("Already in a Brawlback room.");
    }
    // An update of its Dolphin that is being installed finishes first: the match starts that Dolphin.
    await this.setUpRun?.done;
    // And no room without Brawlback's latest release, looked up now.
    if (!this.latestIsFresh() && this.session && this.dolphinComplete) {
      await this.setUp({ checkLatest: true });
      if (!this.latestIsFresh()) {
        throw new Error("Could not check for a Brawlback update.");
      }
    }
    const lobby = this.rooms?.find((candidate) => candidate.id === id);
    if (!lobby) {
      throw new Error("That room is gone.");
    }
    let playable = this.playable(lobby.game);
    if (playable === "setUp") {
      throw new Error("Brawlback is not set up yet.");
    }
    if (playable === "download") {
      await this.downloadGame(lobby.game);
      playable = this.playable(lobby.game);
    }
    const installed = this.games.get(lobby.game);
    if (playable !== "yes" || !installed) {
      throw new Error("This launcher can't start that game.");
    }
    const controls = await this.proposedControls(lobby.game);
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await new Promise<void>((resolve, reject) => {
        this.joining = { resolve, reject };
        timer = setTimeout(() => reject(new Error("Brawlback's server did not answer.")), JOIN_TIMEOUT_MS);
        const ask = () =>
          this.send({
            action: "game_lobby_join",
            lobby_id: id,
            password,
            input_delay_mode: "safe",
            ...this.bufferProposal(),
            frame_boundary: installed.config.frameBoundary,
            ...controls,
          });
        // The link is there while the list shows; without it, it opens for the join.
        if (!ask()) {
          this.reconcile();
          const waited = setInterval(() => {
            if (this.joining === null) {
              clearInterval(waited);
            } else if (this.connection === "online" && ask()) {
              clearInterval(waited);
            }
          }, 100);
        }
      });
      this.opts.log(`Joined the Brawlback room ${lobby.name || id} (${installed.config.name})`);
    } finally {
      clearTimeout(timer);
      this.joining = null;
      this.reconcile();
    }
  }

  /** Leaves the room the player is in. */
  leaveRoom(): void {
    if (!this.room) {
      return;
    }
    this.send({ action: "game_lobby_leave" });
    this.room = null;
    this.changed();
    this.reconcile();
  }

  // ---- a match ----

  /** A match from Brawlback's side (its queue, or a room's host starting): our game closes, its Dolphin starts. */
  private async onMatchFound(found: MatchFound): Promise<void> {
    const iso = this.disc.path;
    const fromRoom = this.room !== null;
    const tooLate = !fromRoom && (this.ourSearch === "playing" || this.status() !== "ready");
    if (this.match || tooLate || !iso) {
      // Ours matched first (or the player turned this off) in the same moment: this one is given up.
      this.opts.log(`Brawlback match ${found.match_id} came too late: given up`);
      this.send({ action: "match_ended", match_id: found.match_id });
      this.reconcile();
      return;
    }
    this.probe?.abort();
    this.probe = null;
    this.queue = "idle";
    // The room has become the match.
    this.room = null;
    this.error = null;
    const match: BrawlbackMatch = {
      id: found.match_id,
      opponents: found.players.filter((player) => player.player_id !== found.player_id).map((p) => p.display_name),
      phase: "closing",
    };
    this.match = match;
    this.changed();
    this.opts.log(`Brawlback match ${found.match_id} against ${match.opponents.join(", ")}: closing our game`);
    let end: { result: string; reason: string; started: boolean } = { result: "error", reason: "", started: false };
    try {
      const game = await this.matchGame(found.game);
      // The kind the match was made with: both Dolphins read this seat that way.
      const kind = found.players.find((player) => player.player_id === found.player_id)?.controller_type;
      // Our game is asked to close at once. Its shutdown takes seconds (measured: 2 to 4), and
      // Brawlback's Dolphin needs about as long to show its window, so the two run side by side
      // unless the player's controller is one only one program can hold (the GameCube adapter, a
      // real Wii Remote): then Brawlback's Dolphin waits for ours to be gone.
      const patient = await padNeedsOurGameToLetGo(
        this.opts.netplayUserFolder(),
        kind,
        this.install.dolphin?.version,
      ).catch(() => false);
      if (patient) {
        this.opts.log("Our game closes by itself: SDL gives the Switch Pro Controller back to Windows as it closes");
      }
      const closing = this.opts.closeOurGame({ patient });
      const held = await controllerIsHeldByOurGame(this.opts.netplayUserFolder(), kind).catch(() => true);
      if (held) {
        await closing;
      } else {
        this.opts.log("Starting Brawlback's Dolphin while our game closes: the controller is shared");
        closing.catch((err: unknown) => this.opts.log(`Our game did not close: ${messageOf(err)}`));
      }
      if (this.match !== match) {
        return;
      }
      match.phase = "starting";
      this.changed();
      const video = await carryOverSettings(this.opts.netplayUserFolder(), this.files.user, this.opts.dolphinIni, {
        kind,
        log: this.opts.log,
        release: this.install.dolphin?.version,
      });
      const run = await (this.opts.startMatch ?? runMatch)({
        files: this.files,
        match: found,
        game,
        disc: iso,
        video,
        saveReplays: this.opts.saveReplays(),
        music: this.opts.music?.() ?? true,
        delay: this.latency().delay,
        release: this.install.dolphin?.version,
        extraArgs: this.opts.dolphinArgs,
        log: this.opts.log,
        onStatus: (status) => {
          if (this.match !== match) {
            return;
          }
          if (status.state === "started") {
            match.phase = "playing";
          } else if (status.state === "synchronizing") {
            match.phase = "synchronizing";
          } else if (status.state === "preparing" || status.state === "connecting") {
            match.phase = "connecting";
          }
          this.changed();
        },
      });
      this.matchRun = run;
      end = await run.done;
    } catch (err) {
      end = { result: "error", reason: messageOf(err), started: false };
      this.opts.log(`Brawlback match ${found.match_id} could not start: ${end.reason}`);
    } finally {
      this.matchRun = null;
      if (this.match === match) {
        this.match = null;
      }
      this.send({ action: "match_ended", match_id: found.match_id });
      if (!end.started && end.result !== "stopped" && end.reason) {
        this.error = end.reason;
      }
      this.changed();
      // The link stays only while a page still lists the rooms: our game is closed, nothing searches.
      this.reconcile();
    }
  }

  private onMatchCancelled(matchId: string, reason: string): void {
    if (this.match?.id !== matchId) {
      return;
    }
    this.opts.log(`Brawlback cancelled match ${matchId}: ${reason}`);
    // A game that already runs is the players' to end.
    if (this.match.phase !== "playing") {
      this.error = reason || null;
      this.matchRun?.stop();
      if (!this.matchRun) {
        this.match = null;
        this.changed();
      }
    }
  }

  /** The launcher is quitting. */
  dispose(): void {
    this.cancelJob();
    this.signIn?.abort();
    this.matchRun?.stop();
    this.signInListener?.close();
    this.signInListener = null;
    if (this.latestRetry) {
      clearTimeout(this.latestRetry);
      this.latestRetry = null;
    }
    if (this.headStartTimer) {
      clearTimeout(this.headStartTimer);
      this.headStartTimer = null;
    }
    this.dropLink("quitting");
    this.disposed = true;
  }
}
