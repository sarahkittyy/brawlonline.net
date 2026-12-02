// Brawlback crossplay's state and its moves (docs/design/brawlback-crossplay.md): the account, the
// set-up (Brawlback's Dolphin, Project+'s unchanged card, the disc's MD5), and the search on
// Brawlback's side that runs while the game searches Unranked on ours.
//
// The rule both searches follow: the first match found cancels the other. Our own game is the one
// that searches our matchmaking; the launcher only learns of it (`setOurSearch`). So:
//   - our search starts            -> connect to Brawlback's server and join its queue
//   - our search ends or matches   -> leave its queue and disconnect
//   - Brawlback finds a match      -> close our game (that ends our search), then start
//                                     Brawlback's Dolphin on the match's ticket
// The link to Brawlback's server is open only for a search and its match: the player is not
// listed as online there in between, where its other players could challenge them in vain.

import type { SocialState } from "@social/types";
import fs from "fs";
import { throttleProgress } from "utils/copy_file";

import { SignInCancelled, signInWithBrowser } from "./auth";
import type { BrawlbackRelease, CardImage, InstallState } from "./install";
import {
  BrawlbackCancelled,
  BrawlbackFiles,
  cardNeedsBytes,
  cardReady,
  discMd5,
  dolphinDownloadBytes,
  ensureCard,
  installDolphin,
  latestRelease,
  platformPackage,
  removeAll,
} from "./install";
import type { MatchRun } from "./match";
import { carryOverSettings, runMatch } from "./match";
import type { PeerPingRequest, PeerPingResult } from "./peer_ping";
import { runPeerPing } from "./peer_ping";
import type { MatchFound, MatchProbe, ServerEvent } from "./protocol";
import { BRAWLBACK_PPLUS_CARD, BRAWLBACK_PPLUS_GAME, gameHashes, parseServerEvent, queueJoinRequest } from "./protocol";
import type { BrawlbackSession } from "./server_api";
import { BrawlbackServerApi, BrawlbackSignedOut } from "./server_api";
import type {
  BrawlbackConnection,
  BrawlbackDiscStatus,
  BrawlbackJob,
  BrawlbackMatch,
  BrawlbackQueue,
  BrawlbackState,
  BrawlbackStatus,
} from "./types";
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
export const MAX_MATCH_PING_MS = 150;
const RECONNECT_MS = [1000, 2000, 5000, 10_000];

export type BrawlbackOptions = {
  /** `<netplay>/brawlback`. */
  root: string;
  platform?: NodeJS.Platform;
  arch?: string;
  serverUrl: string;
  userAgent?: string;
  fetch?: typeof fetch;
  /** Opens the sign-in page in the player's browser. */
  openUrl: (url: string) => Promise<void> | void;
  /** The stored session token and account (userData, the token encrypted). */
  loadSession: () => Promise<BrawlbackSession | null>;
  saveSession: (session: BrawlbackSession | null) => Promise<void>;
  /** A test server's numbered player instead of the browser sign-in. */
  testPlayer?: number;
  /** The Brawl disc image of Settings > Game, or null. */
  isoPath: () => string | null;
  /** The netplay User folder: its controller settings, and Project+'s card as installed. */
  netplayUserFolder: () => string;
  localCard: () => string | null;
  /** Settings `brawlbackCrossplay`. */
  enabled: () => boolean;
  saveReplays: () => boolean;
  /** Closes our own game, whatever it is doing; resolves once it is gone. */
  closeOurGame: () => Promise<void>;
  /** Extra arguments for Brawlback's Dolphin (tests). */
  dolphinArgs?: readonly string[];
  /** A local release zip address instead of GitHub's latest (tests). */
  release?: BrawlbackRelease;
  /** Project+'s release zip from another address (tests). */
  pplusZipUrl?: string;
  /** Another card image than Project+ v3.2.1's (tests: a small one). */
  card?: CardImage;
  log: (message: string) => void;
  onChange: (state: BrawlbackState) => void;
  // Test hooks.
  openSocket?: (url: string, handlers: WsHandlers) => Promise<WsConnection>;
  peerPing?: (request: PeerPingRequest, signal?: AbortSignal) => Promise<PeerPingResult>;
  startMatch?: typeof runMatch;
  signIn?: typeof signInWithBrowser;
};

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err));

export class Brawlback {
  readonly files: BrawlbackFiles;
  private readonly api: BrawlbackServerApi;
  private readonly pkg: { asset: string; executable: string } | null;
  private readonly card: CardImage;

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
  private setUpRun: { abort: AbortController; done: Promise<void> } | null = null;

  private ourSearch: OurSearch = "idle";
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
  private disposed = false;

  constructor(private readonly opts: BrawlbackOptions) {
    this.pkg = platformPackage(opts.platform ?? process.platform, opts.arch ?? process.arch);
    this.files = new BrawlbackFiles(opts.root, this.pkg?.executable ?? "Dolphin");
    this.api = new BrawlbackServerApi(opts.serverUrl, opts.fetch ?? fetch, opts.userAgent);
    this.card = opts.card ?? BRAWLBACK_PPLUS_CARD;
    this.cardBytes = this.card.bytes;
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
    if (!this.cardIsReady) {
      return "needsCard";
    }
    if (this.disc.status === "unlisted") {
      return "discUnlisted";
    }
    if (this.disc.status !== "listed") {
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
      error: this.error,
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
      let session: BrawlbackSession;
      if (this.opts.testPlayer !== undefined) {
        session = await this.api.createTestSession(this.opts.testPlayer);
      } else {
        const answer = await (this.opts.signIn ?? signInWithBrowser)({
          mode,
          openUrl: this.opts.openUrl,
          signal: abort.signal,
        });
        session = await this.api.createSession(answer.code, answer.codeVerifier);
      }
      this.session = session;
      await this.opts.saveSession(session);
      this.opts.log(`Connected the Brawlback account ${session.account.username || session.account.id}`);
    } catch (err) {
      if (!(err instanceof SignInCancelled)) {
        this.error = messageOf(err);
        this.opts.log(`The Brawlback sign-in failed: ${this.error}`);
      }
      throw err;
    } finally {
      this.signIn = null;
      this.changed();
    }
    void this.setUp({ checkLatest: true });
    return this.state();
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
    const { executable, asset } = this.pkg;

    // 1. Brawlback's Dolphin. Never replaced under a match.
    if ((!this.dolphinComplete || checkLatest) && !this.matchRun) {
      let release: BrawlbackRelease | null = this.opts.release ?? null;
      if (!release) {
        try {
          release = await latestRelease(asset, fetchFn);
        } catch (err) {
          if (!this.dolphinComplete) {
            throw err;
          }
          // An installed one plays on when the newest can't be looked up.
          this.opts.log(messageOf(err));
        }
      }
      if (release) {
        const stale = !this.dolphinComplete || this.install.dolphin?.version !== release.version;
        const bytes = stale ? await dolphinDownloadBytes(release, this.files, executable, fetchFn) : 0;
        this.latest = { version: release.version, downloadBytes: bytes, release };
        if (stale) {
          signal.throwIfAborted();
          this.opts.log(`Downloading Brawlback's Dolphin ${release.version}`);
          const progress = throttleProgress((current, total) =>
            this.setJob({ kind: "dolphin", phase: "download", current, total }),
          );
          this.dolphinComplete = false;
          this.install = await installDolphin(release, this.files, executable, {
            fetch: fetchFn,
            signal,
            onProgress: progress,
          });
          this.opts.log(`Brawlback's Dolphin ${release.version} is installed`);
        }
      }
      await this.readDisk();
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

  private async checkDisc(signal: AbortSignal): Promise<void> {
    this.readCachedDisc();
    const iso = this.disc.path;
    if (this.disc.status !== "unknown" || !iso || !this.dolphinComplete) {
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
      if (this.session && this.dolphinComplete && this.disc.status === "unknown") {
        void this.setUp();
      }
    });
  }

  /** The `brawlbackCrossplay` switch changed. */
  enabledChanged(): void {
    this.changed();
    this.reconcile();
  }

  cancelJob(): void {
    this.setUpRun?.abort.abort();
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

  /** A newer release, looked up now and then (and installed when nothing is being played). */
  async checkForUpdate(): Promise<void> {
    await this.load();
    if (this.session && this.dolphinComplete && !this.matchRun && this.queue === "idle") {
      await this.setUp({ checkLatest: true });
    }
  }

  // ---- the two searches ----

  /** True while Brawlback's Dolphin runs a match (or our game is closing for one). */
  inMatch(): boolean {
    return this.match !== null;
  }

  /** What our own Unranked 1v1 search is doing (from our matchmaking, through the social link). */
  setOurSearch(search: OurSearch): void {
    if (search !== this.ourSearch) {
      this.ourSearch = search;
      this.reconcile();
    }
  }

  /** Whether Brawlback's queue should be searched right now. */
  private wanted(): boolean {
    return this.status() === "ready" && this.ourSearch === "searching" && !this.match && !this.setUpRun;
  }

  /** Brings the link and the queue in line with `wanted()`. */
  private reconcile(): void {
    if (this.disposed || this.match) {
      return;
    }
    if (this.wanted()) {
      if (!this.socket && this.connection === "off") {
        void this.openLink();
      }
    } else if (this.socket || this.connection !== "off") {
      this.dropLink("no search");
      this.changed();
    }
  }

  private send(message: object): boolean {
    return this.socket?.send(JSON.stringify(message)) ?? false;
  }

  /** Leaves the queue and closes the link, for good (no reconnect). */
  private dropLink(why: string): void {
    this.linkId++;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    this.probe?.abort();
    this.probe = null;
    if (this.socket) {
      if (this.queue !== "idle") {
        this.send({ action: "queue_leave" });
      }
      this.opts.log(`Leaving Brawlback's server (${why})`);
      this.socket.close();
      this.socket = null;
    }
    this.connection = "off";
    this.queue = "idle";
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

  /** The link went away by itself: try again while it is still wanted (or a match needs it). */
  private onLinkLost(reason: string): void {
    this.opts.log(`The link to Brawlback's server was lost: ${reason}`);
    this.socket = null;
    this.queue = "idle";
    this.probe?.abort();
    this.probe = null;
    if (this.disposed || !(this.wanted() || this.match)) {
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
      if (id === this.linkId && (this.wanted() || this.match)) {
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
        void this.joinQueue();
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
      case "moderation_notice":
        if (event.command === "ban") {
          this.error = `Brawlback: ${event.reason}`;
          this.dropLink("banned");
          this.changed();
        }
        break;
      case "error":
        this.opts.log(`Brawlback's server says: ${event.error}`);
        this.error = event.error;
        this.changed();
        break;
      default:
        break;
    }
  }

  private async joinQueue(): Promise<void> {
    if (!this.wanted() || !this.socket || this.queue !== "idle" || !this.disc.md5) {
      return;
    }
    const id = this.linkId;
    try {
      const hashes = gameHashes({
        launcher: await fs.promises.readFile(this.files.launcher),
        cardSha256: this.card.sha256,
        discMd5: this.disc.md5,
        knownGoodDiscs: this.knownGoodDiscs,
      });
      if (id !== this.linkId || !this.wanted() || !this.socket) {
        return;
      }
      this.send(
        queueJoinRequest(BRAWLBACK_PPLUS_GAME, hashes, 2, {
          input_delay_mode: "safe",
          frame_boundary: this.frameBoundary,
          controller_type: "gamecube",
        }),
      );
      this.queue = "searching";
      this.opts.log(`Searching Brawlback's queue too (game hash ${hashes.gameHash.slice(0, 12)})`);
      this.changed();
    } catch (err) {
      this.error = messageOf(err);
      this.opts.log(`Could not join Brawlback's queue: ${this.error}`);
      this.changed();
    }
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
    const accepted = result.state === "complete" && result.pingMs <= MAX_MATCH_PING_MS && this.wanted();
    this.opts.log(
      `Brawlback connection check ${probe.candidate_id.slice(0, 8)}: ${
        result.state === "complete" ? `${result.pingMs} ms` : result.reason
      }, ${accepted ? "accepted" : "declined"}`,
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

  /** Brawlback found the match first: our game closes, its Dolphin starts. */
  private async onMatchFound(found: MatchFound): Promise<void> {
    const iso = this.disc.path;
    if (this.match || this.ourSearch === "playing" || this.status() !== "ready" || !iso) {
      // Ours matched first (or the player turned this off) in the same moment: this one is given up.
      this.opts.log(`Brawlback match ${found.match_id} came too late: given up`);
      this.send({ action: "match_ended", match_id: found.match_id });
      if (!this.match) {
        this.dropLink("our match came first");
        this.changed();
      }
      return;
    }
    this.probe?.abort();
    this.probe = null;
    this.queue = "idle";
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
      await this.opts.closeOurGame();
      if (this.match !== match) {
        return;
      }
      match.phase = "starting";
      this.changed();
      const video = await carryOverSettings(this.opts.netplayUserFolder(), this.files.user);
      const run = await (this.opts.startMatch ?? runMatch)({
        files: this.files,
        match: found,
        disc: iso,
        video,
        saveReplays: this.opts.saveReplays(),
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
      // Our game is closed, so nothing searches: the link goes until the next search.
      this.dropLink("match over");
      this.changed();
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
    this.dropLink("quitting");
    this.disposed = true;
  }
}
