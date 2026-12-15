/**
 * The launcher's social connection (docs/social-protocol.md), main process: one server-sent event
 * stream from accounts (`GET /v1/social/stream`) for the active account, which is the player's
 * presence and carries everything for them; sending is plain requests.
 *
 * Everything that arrives is hostile until checked: the server's lists and events are validated
 * field by field, a DM must come from a listed player with the session key it was listed with,
 * open with the pair key, carry a sequence number above the last one from that key and a valid
 * signature by the player's identity key, and its text goes through the chat cleaner. The renderer
 * only ever sees cleaned text.
 */

import { isIconId, parseBadges } from "@common/badges";
import { characterName, countryName } from "@common/profile";
import { randomUUID } from "crypto";
import electronLog from "electron-log";

import type { ChatHistory } from "./chat_history";
import { MAX_CONVERSATIONS, MAX_SIGNED_TEXT_BYTES, parseProof } from "./chat_history";
import { cleanBytes, cleanText, MAX_NAME_CODE_POINTS } from "./chat_text";
import {
  boxAd,
  dmGroup,
  encodePlaintext,
  fromHex,
  identityPublic,
  isValidIdentityKey,
  kxPublic,
  MAX_BOX_BYTES,
  open,
  pairKey,
  parsePlaintext,
  randomNonce,
  randomSecret,
  seal,
  sessionGroup,
  signKx,
  signMessage,
  toHex,
  verifyKx,
  verifyMessage,
} from "./crypto";
import { applyFeedEvent, diffFeed } from "./feeds";
import { parseSearchFound } from "./search_found";
import {
  hiddenStamp,
  isUid,
  loadIdentitySeed,
  MAX_HIDDEN,
  readHidden,
  readHiddenFile,
  syncedHiddenFile,
  writeHidden,
} from "./shared_files";
import type {
  ChatLine,
  ChatProof,
  Conversation,
  ConversationSummary,
  Feed,
  Friend,
  FriendRequestResult,
  FriendsState,
  GlobalChatLine,
  GlobalChatState,
  HistoryPage,
  Invite,
  InviteResult,
  QueueState,
  SendResult,
  SocialEvent,
  SocialModsRoom,
  SocialPlayer,
  SocialRoom,
  SocialState,
} from "./types";

const log = electronLog.scope("social");

/** Lines kept per conversation. */
export const MAX_LINES = 200;
/** Players listed at most. */
export const MAX_ONLINE = 5000;
/** The server comments every 15 s; nothing for this long means the stream is dead. */
export const IDLE_TIMEOUT_MS = 45_000;
/** How long an invite is shown (the server lets it be answered for 120 s). */
export const INVITE_SHOWN_MS = 110_000;
/** How often the ignore list file is checked for the game's changes. */
const HIDDEN_POLL_MS = 2000;
/** Players in each of the friend lists at most (the server keeps 500 friends, 100 sent requests). */
export const MAX_FRIEND_LIST = 2000;
/** Profiles looked up per messages list or Ignored Users read (players this launcher can't name). */
export const MAX_PLAYER_LOOKUPS = 10;
/** Ignore list changes sent to the server in one go (the rest wait for the next look). */
const MAX_IGNORE_CALLS = 100;
/** An event's size at most: the feeds' whole lists (feeds.ts) are the largest, the live games about 120 KB at 500
 * players online. */
const MAX_EVENT_BYTES = 4 * 1024 * 1024;
/** A feed's list goes to the renderer at most this often (the server sends changes every second). */
export const FEED_EMIT_MS = 2000;
/** Asking for the feeds again after the server refused (an older server has no feeds: the lists are polled). */
const FEED_RETRY_MS = 60_000;
/** Messages in a DM report at most (the server's, as mm's `chat-report`). */
export const MAX_REPORT_MESSAGES = 20;

/** A received DM's signature, kept for a report; `raw` only when the cleaner changed the signed text. */
function proofOf(seq: bigint, sig: Uint8Array, signed: Uint8Array, cleaned: string): ChatProof | undefined {
  let raw: string;
  try {
    raw = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(signed);
  } catch {
    return undefined;
  }
  // A text JSON can't carry as signed (the server reads it as a string) can't be proven.
  if (Buffer.byteLength(raw, "utf8") !== signed.length) {
    return undefined;
  }
  return { seq: seq.toString(), sig: toHex(sig), ...(raw !== cleaned && { raw }) };
}
const MAX_WELCOME_BYTES = 4 * 1024 * 1024;
const BACKOFF_MS = [1000, 2000, 5000, 10_000, 20_000, 30_000];

type Peer = {
  player: SocialPlayer;
  idKey: Uint8Array;
  kx: Uint8Array;
  kxSig: Uint8Array;
  /** undefined until checked; false: the session key isn't signed by the identity key. */
  verified?: boolean;
  key?: Uint8Array;
};

export type SocialClientDeps = {
  baseUrl: string;
  userAgent: string;
  getToken: (uid: string) => Promise<string | undefined>;
  onlineDir: () => string;
  /** Where conversations are kept across launches (none: they last as long as the client). */
  history?: ChatHistory;
  fetch?: typeof fetch;
  now?: () => number;
  sleep?: (ms: number, signal: AbortSignal) => Promise<void>;
};

class StreamEnd extends Error {
  constructor(readonly fatal: boolean, message: string, readonly retryAfterMs?: number) {
    super(message);
  }
}

function abortableSleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const t = setTimeout(resolve, ms);
    signal.addEventListener(
      "abort",
      () => {
        clearTimeout(t);
        resolve();
      },
      { once: true },
    );
  });
}

const noFriends = (): FriendsState => ({ loaded: false, friends: [], incoming: [], outgoing: [] });

function emptyState(): SocialState {
  return {
    status: "off",
    online: [],
    room: null,
    modsRoom: null,
    queue: null,
    ignored: [],
    conversations: {},
    invites: [],
    friends: noFriends(),
    requestPopups: [],
  };
}

function parsePlayer(v: any): SocialPlayer | undefined {
  if (!v || typeof v !== "object" || !isUid(v.uid) || typeof v.displayName !== "string") {
    return undefined;
  }
  const displayName = cleanText(v.displayName.slice(0, 256), MAX_NAME_CODE_POINTS);
  if (!displayName) {
    return undefined;
  }
  const code = typeof v.connectCode === "string" && /^[A-Z]{1,4}#[0-9]{1,4}$/.test(v.connectCode) ? v.connectCode : "";
  const country = typeof v.country === "string" && countryName(v.country) ? v.country : undefined;
  const main = typeof v.main === "string" && characterName(v.main) ? v.main : undefined;
  const mainIcon = isIconId(v.mainIcon) ? v.mainIcon : undefined;
  const mainIconLabel =
    mainIcon && typeof v.mainIconLabel === "string" ? cleanText(v.mainIconLabel.slice(0, 256), 60) : undefined;
  const badges = parseBadges(v.badges);
  return {
    uid: v.uid,
    displayName,
    connectCode: code,
    ...(country && { country }),
    ...(main && { main }),
    ...(mainIcon && { mainIcon }),
    ...(mainIconLabel && { mainIconLabel }),
    ...(badges && { badges }),
  };
}

/** Global chat lines kept in memory: scrolling up reads older ones until this many. */
export const MAX_GLOBAL_LINES = 1000;
/** Lines a page of `GET /v1/social/chat` (or a welcome) has at most. */
const GLOBAL_PAGE = 50;

/** A global chat line from the server (`chat {line}`, a welcome's `chat`, a history page). */
function parseGlobalLine(v: any): GlobalChatLine | undefined {
  if (!v || typeof v !== "object" || !Number.isSafeInteger(v.id) || v.id <= 0) {
    return undefined;
  }
  const author = parsePlayer(v);
  const text = typeof v.text === "string" ? cleanText(v.text.slice(0, 2000)) : undefined;
  const at = typeof v.at === "string" && v.at.length <= 40 ? Date.parse(v.at) : NaN;
  if (!author || !text || isNaN(at)) {
    return undefined;
  }
  return { key: `g${v.id}`, id: v.id, author, text, at };
}

function parseGlobalLines(v: any): GlobalChatLine[] {
  if (!Array.isArray(v)) {
    return [];
  }
  const seen = new Set<number>();
  const lines: GlobalChatLine[] = [];
  for (const item of v.slice(0, GLOBAL_PAGE * 2)) {
    const line = parseGlobalLine(item);
    if (line && !seen.has(line.id)) {
      seen.add(line.id);
      lines.push(line);
    }
  }
  return lines;
}

function parseFriend(v: any): Friend | undefined {
  const player = parsePlayer(v);
  if (!player || !player.connectCode) {
    return undefined;
  }
  const since = typeof v.since === "string" && v.since.length <= 40 && !isNaN(Date.parse(v.since)) ? v.since : "";
  return { ...player, since };
}

function parseFriendList(v: any): Friend[] {
  if (!Array.isArray(v)) {
    return [];
  }
  const seen = new Set<string>();
  const list: Friend[] = [];
  for (const item of v.slice(0, MAX_FRIEND_LIST)) {
    const f = parseFriend(item);
    if (f && !seen.has(f.uid)) {
      seen.add(f.uid);
      list.push(f);
    }
  }
  return list;
}

/** `GET /v1/friends` (and the answers of the friend requests), checked. */
export function parseFriends(v: any): FriendsState | undefined {
  if (!v || typeof v !== "object" || !Array.isArray(v.friends)) {
    return undefined;
  }
  return {
    loaded: true,
    friends: parseFriendList(v.friends),
    incoming: parseFriendList(v.incoming),
    outgoing: parseFriendList(v.outgoing),
  };
}

function parseUidList(v: any): string[] | undefined {
  return Array.isArray(v) ? [...new Set(v.filter(isUid))] : undefined;
}

function parsePeer(v: any): Peer | undefined {
  const player = parsePlayer(v);
  const idKey = fromHex(v?.idKey, 32);
  const kx = fromHex(v?.kx, 32);
  const kxSig = fromHex(v?.kxSig, 64);
  if (!player || !idKey || !kx || !kxSig) {
    return undefined;
  }
  return { player, idKey, kx, kxSig };
}

const ROOM_MODES = new Set(["1v1", "ffa", "teams"]);
const ROOM_STATUSES = new Set(["waiting", "starting", "in-game", "searching"]);

function parseRoom(v: any): SocialRoom | null | undefined {
  if (v === null) {
    return null;
  }
  if (
    !v ||
    typeof v !== "object" ||
    typeof v.code !== "string" ||
    !/^[BCDFGHJKLMNPQRSTVWXZ]{4}$/.test(v.code) ||
    !Number.isInteger(v.players) ||
    !Number.isInteger(v.openSlots) ||
    v.players < 0 ||
    v.players > 4 ||
    v.openSlots < 0 ||
    v.openSlots > 4 ||
    !ROOM_MODES.has(v.mode) ||
    !ROOM_STATUSES.has(v.status) ||
    typeof v.joinable !== "boolean"
  ) {
    return undefined;
  }
  return {
    code: v.code,
    players: v.players,
    openSlots: v.openSlots,
    mode: v.mode,
    status: v.status,
    joinable: v.joinable,
    ...(v.twos === true ? { twos: true } : {}),
  };
}

/** Longest game name shown (the server's `MAX_BUILD_NAME`). */
const MAX_GAME_NAME_CODE_POINTS = 64;

/** An Other Games room (`modsRoom`, `mods-room`, a `mods` invite); null: none; undefined: not one. */
export function parseModsRoom(v: any): SocialModsRoom | null | undefined {
  if (v === null) {
    return null;
  }
  if (
    !v ||
    typeof v !== "object" ||
    typeof v.code !== "string" ||
    !/^[BCDFGHJKLMNPQRSTVWXZ]{4}$/.test(v.code) ||
    typeof v.game !== "string" ||
    !Number.isInteger(v.players) ||
    !Number.isInteger(v.open) ||
    v.players < 0 ||
    v.players > 4 ||
    v.open < 0 ||
    v.open > 4 ||
    typeof v.joinable !== "boolean"
  ) {
    return undefined;
  }
  const game = cleanText(v.game.slice(0, 1024), MAX_GAME_NAME_CODE_POINTS);
  if (!game) {
    return undefined;
  }
  return { code: v.code, game, players: v.players, open: v.open, joinable: v.joinable };
}

const INVITE_KINDS = new Set(["room", "mods", "direct"]);

const QUEUE_MODES = new Set(["unranked", "ranked", "twos", "direct"]);
const isCount = (n: unknown, max: number): n is number =>
  Number.isInteger(n) && (n as number) >= 0 && (n as number) <= max;

/** The player's own search or match (`queue`); null: neither; undefined: not one. */
export function parseQueue(v: any): QueueState | null | undefined {
  if (v === null) {
    return null;
  }
  if (!v || typeof v !== "object" || !QUEUE_MODES.has(v.mode)) {
    return undefined;
  }
  if (v.state === "searching") {
    if (typeof v.since !== "string" || v.since.length > 40 || isNaN(Date.parse(v.since))) {
      return undefined;
    }
    const partner = v.partner == null ? undefined : parsePlayer(v.partner);
    return { state: "searching", mode: v.mode, since: v.since, ...(partner && { partner }) };
  }
  if (v.state === "playing") {
    if (!Array.isArray(v.opponents) || !isCount(v.game, 999) || v.game < 1) {
      return undefined;
    }
    if (!Array.isArray(v.wins) || v.wins.length !== 2 || !v.wins.every((w: unknown) => isCount(w, 99))) {
      return undefined;
    }
    const opponents = v.opponents
      .slice(0, 3)
      .map(parsePlayer)
      .filter((p: SocialPlayer | undefined): p is SocialPlayer => !!p);
    const liveId = typeof v.liveId === "string" && /^[0-9a-f]{12}$/.test(v.liveId) ? v.liveId : undefined;
    return {
      state: "playing",
      mode: v.mode,
      opponents,
      game: v.game,
      wins: [v.wins[0], v.wins[1]],
      ...(liveId && { liveId }),
    };
  }
  return undefined;
}

export class SocialClient {
  private state: SocialState = emptyState();
  private uid?: string;
  private seed?: Uint8Array;
  private kxSecret?: Uint8Array;
  private peers = new Map<string, Peer>();
  /**
   * Each online player's place in this launcher's list: a random number drawn when they come
   * online, so names like "_a" or "1x" can't sort to the top. Kept across reconnects while the
   * player stays online, so the list doesn't reshuffle under the viewer; a player who leaves and
   * comes back gets a new place.
   */
  private listOrder = new Map<string, number>();
  /** Next sequence number per conversation, for this stream's session key. */
  private sendSeq = new Map<string, bigint>();
  /** Highest sequence number accepted per `<uid>:<their kx hex>`. */
  private recvSeq = new Map<string, bigint>();
  private run?: AbortController;
  private stamp = "";
  private timers: NodeJS.Timeout[] = [];
  private stateListeners = new Set<(s: SocialState) => void>();
  private eventListeners = new Set<(e: SocialEvent) => void>();
  private emitQueued = false;
  /** The player as the others see them (the welcome's `self`): their own global chat lines' author. */
  private self?: SocialPlayer;
  private pendingSeq = 0;
  /**
   * The ignore list as the account has it, once read this connection (docs/design/friends.md):
   * until then (or without the server) the game's file is the list, and its changes wait.
   */
  private accountIgnores?: string[];
  /** Ignore list work, one at a time. */
  private ignoreOps: Promise<unknown> = Promise.resolve();
  /** The feeds the renderer wants (feeds.ts): the room list while logged in, the live games while Spectate shows. */
  private feedWant: Record<Feed, boolean> = { rooms: true, live: false };
  /** Each feed's list as the server sent it this connection. */
  private feedCopies: Partial<Record<Feed, Record<string, unknown>>> = {};
  /** Each feed's list as the renderer has it (the last one sent to it), which the next send's changes go from. */
  private feedSent: Partial<Record<Feed, Record<string, unknown>>> = {};
  /** Each feed's next send to the renderer (FEED_EMIT_MS apart). */
  private feedEmits: Partial<Record<Feed, { timer?: NodeJS.Timeout; at: number }>> = {};
  private feedAsk?: NodeJS.Timeout;

  constructor(private readonly deps: SocialClientDeps) {}

  private get fetch(): typeof fetch {
    return this.deps.fetch ?? fetch;
  }

  private now(): number {
    return this.deps.now?.() ?? Date.now();
  }

  getState(): SocialState {
    return this.state;
  }

  onState(fn: (s: SocialState) => void): () => void {
    this.stateListeners.add(fn);
    return () => this.stateListeners.delete(fn);
  }

  onEvent(fn: (e: SocialEvent) => void): () => void {
    this.eventListeners.add(fn);
    return () => this.eventListeners.delete(fn);
  }

  private update(patch: Partial<SocialState>) {
    this.state = { ...this.state, ...patch };
    if (!this.emitQueued) {
      this.emitQueued = true;
      queueMicrotask(() => {
        this.emitQueued = false;
        for (const fn of this.stateListeners) {
          fn(this.state);
        }
      });
    }
  }

  private emit(e: SocialEvent) {
    for (const fn of this.eventListeners) {
      fn(e);
    }
  }

  // ---------------------------------------------------------------- connection

  async connect(uid: string): Promise<void> {
    if (!isUid(uid)) {
      throw new Error("Not a uid");
    }
    if (this.uid === uid && this.run && !this.run.signal.aborted) {
      return;
    }
    this.disconnect();
    this.uid = uid;
    const run = new AbortController();
    this.run = run;
    const dir = this.deps.onlineDir();
    try {
      this.seed = await loadIdentitySeed(dir);
    } catch (err) {
      log.error("chat identity key", err);
      this.update({ status: "off", message: "Can't read the chat key file." });
      return;
    }
    if (run.signal.aborted) {
      return;
    }
    this.stamp = await hiddenStamp(dir);
    this.update({ ...emptyState(), status: "connecting", ignored: await readHidden(dir) });
    this.timers.push(setInterval(() => void this.pollHidden(), HIDDEN_POLL_MS));
    this.timers.push(setInterval(() => this.expireInvites(), 5000));
    void this.loop(run);
  }

  disconnect() {
    this.run?.abort();
    this.run = undefined;
    this.uid = undefined;
    this.timers.forEach(clearInterval);
    this.timers = [];
    this.peers.clear();
    this.sendSeq.clear();
    this.recvSeq.clear();
    this.accountIgnores = undefined;
    this.self = undefined;
    this.resetFeeds();
    this.update(emptyState());
  }

  private async loop(run: AbortController) {
    let attempt = 0;
    while (!run.signal.aborted) {
      let retryAfter: number | undefined;
      try {
        await this.streamOnce(run, () => {
          attempt = 0;
        });
        if (run.signal.aborted) {
          return;
        }
        log.info("social stream ended; reconnecting");
      } catch (err) {
        if (run.signal.aborted) {
          return;
        }
        if (err instanceof StreamEnd && err.fatal) {
          log.info(`social stream stopped: ${err.message}`);
          this.peers.clear();
          this.resetFeeds();
          this.update({
            status: "off",
            message: err.message,
            online: [],
            room: null,
            modsRoom: null,
            queue: null,
            feeds: undefined,
          });
          this.markAllOffline();
          this.run?.abort();
          return;
        }
        retryAfter = err instanceof StreamEnd ? err.retryAfterMs : undefined;
        log.info(`social stream failed: ${err instanceof Error ? err.message : String(err)}`);
      }
      this.peers.clear();
      this.markAllOffline();
      // What the player's game is doing is unknown until the next `welcome`.
      this.resetFeeds();
      this.update({ status: "reconnecting", online: [], queue: null, feeds: undefined });
      const wait = retryAfter ?? BACKOFF_MS[Math.min(attempt, BACKOFF_MS.length - 1)] * (0.75 + Math.random() / 2);
      attempt++;
      await (this.deps.sleep ?? abortableSleep)(wait, run.signal);
    }
  }

  private async streamOnce(run: AbortController, onWelcome: () => void) {
    const uid = this.uid!;
    const token = await this.deps.getToken(uid);
    if (!token) {
      throw new StreamEnd(true, "Log in to see who's online.");
    }
    const seed = this.seed!;
    this.kxSecret = randomSecret();
    this.sendSeq.clear();
    const kx = kxPublic(this.kxSecret);
    const ctl = new AbortController();
    const abort = () => ctl.abort();
    run.signal.addEventListener("abort", abort, { once: true });
    let idle: NodeJS.Timeout | undefined;
    const resetIdle = () => {
      clearTimeout(idle);
      idle = setTimeout(() => ctl.abort(), IDLE_TIMEOUT_MS);
    };
    try {
      resetIdle();
      const resp = await this.fetch(`${this.deps.baseUrl}/v1/social/stream`, {
        headers: {
          Authorization: `Bearer ${token}`,
          Accept: "text/event-stream",
          "User-Agent": this.deps.userAgent,
          "X-Chat-Key": toHex(identityPublic(seed)),
          "X-Chat-Kx": toHex(kx),
          "X-Chat-Kx-Sig": toHex(signKx(seed, sessionGroup(uid), kx)),
        },
        signal: ctl.signal,
      });
      if (!resp.ok) {
        const body = await resp.json().catch(() => null);
        const message: string = body?.error?.message ?? `HTTP ${resp.status}`;
        if (resp.status === 401) {
          throw new StreamEnd(true, "Log in again to see who's online.");
        }
        if (resp.status === 403 || resp.status === 400) {
          throw new StreamEnd(true, message);
        }
        const retry = Number(resp.headers.get("retry-after"));
        throw new StreamEnd(false, message, Number.isFinite(retry) && retry > 0 ? retry * 1000 : undefined);
      }
      if (!resp.body) {
        throw new StreamEnd(false, "No stream");
      }
      const reader = resp.body.getReader();
      const decoder = new TextDecoder();
      let buf = "";
      let welcomed = false;
      for (;;) {
        const { done, value } = await reader.read();
        if (done) {
          return;
        }
        resetIdle();
        buf += decoder.decode(value, { stream: true });
        buf = buf.replace(/\r\n?/g, "\n");
        let end: number;
        while ((end = buf.indexOf("\n\n")) >= 0) {
          const block = buf.slice(0, end);
          buf = buf.slice(end + 2);
          const data = block
            .split("\n")
            .filter((l) => l.startsWith("data:"))
            .map((l) => l.slice(5).replace(/^ /, ""))
            .join("\n");
          if (!data) {
            continue;
          }
          let ev: any;
          try {
            ev = JSON.parse(data);
          } catch {
            continue;
          }
          if (!welcomed) {
            if (ev?.type !== "welcome") {
              continue;
            }
            welcomed = true;
            onWelcome();
          }
          this.handle(ev);
        }
        if (buf.length > (welcomed ? MAX_EVENT_BYTES : MAX_WELCOME_BYTES)) {
          throw new StreamEnd(false, "Event too large");
        }
      }
    } finally {
      clearTimeout(idle);
      run.signal.removeEventListener("abort", abort);
      ctl.abort();
    }
  }

  // ---------------------------------------------------------------- events

  /** Exposed for tests. */
  handle(ev: any) {
    switch (ev?.type) {
      case "welcome":
        return this.onWelcome(ev);
      case "online": {
        const peer = parsePeer(ev.member);
        if (peer && peer.player.uid !== this.uid) {
          this.peers.set(peer.player.uid, peer);
          this.syncOnline();
        }
        return;
      }
      case "offline":
        if (isUid(ev.uid) && this.peers.delete(ev.uid)) {
          this.syncOnline();
        }
        return;
      case "dm":
        return this.onDm(ev);
      case "invite":
        return this.onInvite(ev);
      case "invite-answer":
        return this.onInviteAnswer(ev);
      case "room": {
        const room = parseRoom(ev.room);
        if (room !== undefined) {
          this.update({ room });
        }
        return;
      }
      case "mods-room": {
        const modsRoom = parseModsRoom(ev.room);
        if (modsRoom !== undefined) {
          this.update({ modsRoom });
        }
        return;
      }
      case "queue": {
        const queue = parseQueue(ev.queue);
        if (queue !== undefined) {
          this.update({ queue });
        }
        return;
      }
      case "replaced":
        this.emit({ type: "replaced" });
        throw new StreamEnd(true, "You're signed in on another launcher.");
      case "account":
        this.emit({ type: "account" });
        return;
      case "banned":
        this.emit({ type: "banned" });
        throw new StreamEnd(true, "This account is banned.");
      case "search-found": {
        const found = parseSearchFound(ev);
        if (found) {
          this.emit(found);
        }
        return;
      }
      case "search-ended":
        this.emit({ type: "search-ended" });
        return;
      case "friends":
        return this.onFriendsEvent(ev);
      case "chat":
        return this.onGlobalLine(ev);
      case "rooms":
      case "live":
        return this.onFeed(ev.type, ev);
      case "chat-delete":
        if (Number.isSafeInteger(ev.id)) {
          const g = this.global();
          if (g.lines.some((l) => l.id === ev.id)) {
            this.setGlobal({ lines: g.lines.filter((l) => l.id !== ev.id) });
          }
        }
        return;
    }
  }

  private onWelcome(ev: any) {
    if (ev.you !== this.uid) {
      throw new StreamEnd(false, "Welcome for another account");
    }
    this.peers.clear();
    const list = Array.isArray(ev.online) ? ev.online.slice(0, MAX_ONLINE) : [];
    for (const m of list) {
      const peer = parsePeer(m);
      if (peer && peer.player.uid !== this.uid) {
        this.peers.set(peer.player.uid, peer);
      }
    }
    const room = parseRoom(ev.room);
    // Absent from an older server: none.
    const modsRoom = ev.modsRoom === undefined ? null : parseModsRoom(ev.modsRoom);
    const queue = parseQueue(ev.queue);
    const self = parsePlayer(ev.self);
    this.self = self?.uid === this.uid ? self : undefined;
    // The server's last lines, then the player's own still on their way.
    const lines = parseGlobalLines(ev.chat);
    const pending = (this.state.globalChat?.lines ?? []).filter((l) => l.pending);
    this.update({
      status: "online",
      message: undefined,
      you: this.uid,
      room: room ?? null,
      modsRoom: modsRoom ?? null,
      queue: queue ?? null,
      globalChat: { lines: [...lines, ...pending], more: lines.length > 0, loadingOlder: false },
    });
    this.syncOnline();
    void this.loadFriends();
    void this.queueIgnoreWork(() => this.syncIgnores());
    // The feeds last as long as the stream: asked for again on each one.
    this.resetFeeds();
    this.update({ feeds: { rooms: false, live: false } });
    this.askFeeds(0);
  }

  // ---------------------------------------------------------------- feeds

  /**
   * Which feeds the renderer wants (feeds.ts); a field left out stays. A feed turned on sends its whole list within a
   * second or two; one turned off is dropped at once (its list is polled again). A feed asked for that is on already
   * sends the renderer its whole list again (a renderer that has no copy to apply the changes to).
   */
  setFeeds(want: Partial<Record<Feed, boolean>>) {
    let changed = false;
    for (const feed of ["rooms", "live"] as const) {
      const on = want[feed];
      if (on === true && this.feedWant[feed] === true && this.feedCopies[feed]) {
        delete this.feedSent[feed];
        this.emitFeed(feed);
        continue;
      }
      if (on === undefined || on === this.feedWant[feed]) {
        continue;
      }
      changed = true;
      this.feedWant[feed] = on;
      if (!on) {
        this.dropFeed(feed);
      }
    }
    if (changed && this.state.feeds) {
      this.askFeeds(250);
    }
  }

  /** Tells the server the feeds wanted, after `delayMs` (changes close together go as one). */
  private askFeeds(delayMs: number) {
    clearTimeout(this.feedAsk);
    this.feedAsk = setTimeout(() => void this.sendFeeds(), delayMs);
  }

  private async sendFeeds() {
    this.feedAsk = undefined;
    if (!this.state.feeds) {
      return;
    }
    const res = await this.request("POST", "/v1/social/feeds", { ...this.feedWant });
    if (!res.ok && this.state.feeds) {
      log.info(`feeds refused: ${res.message}`);
      this.askFeeds(FEED_RETRY_MS);
    }
  }

  private onFeed(feed: Feed, ev: any) {
    if (!this.feedWant[feed] || !this.state.feeds) {
      return;
    }
    const copy = applyFeedEvent(this.feedCopies[feed], ev);
    if (!copy) {
      return;
    }
    this.feedCopies[feed] = copy;
    if (!this.state.feeds[feed]) {
      this.update({ feeds: { ...this.state.feeds, [feed]: true } });
    }
    this.emitFeed(feed);
  }

  /**
   * Sends the feed's list to the renderer now, or once FEED_EMIT_MS have gone by since the last time: the whole list the
   * first time, then only what changed since the last send (feeds.ts diffFeed), and nothing when nothing did. The
   * server's whole list every minute and changes that undo each other within FEED_EMIT_MS send nothing.
   */
  private emitFeed(feed: Feed) {
    const e = (this.feedEmits[feed] ??= { at: 0 });
    if (e.timer) {
      return;
    }
    const send = () => {
      e.timer = undefined;
      e.at = this.now();
      const copy = this.feedCopies[feed];
      if (!copy) {
        return;
      }
      const sent = this.feedSent[feed];
      this.feedSent[feed] = copy;
      if (!sent) {
        this.emit({ type: "feed", feed, full: copy });
        return;
      }
      const patch = diffFeed(sent, copy);
      if (patch) {
        this.emit({ type: "feed", feed, patch });
      }
    };
    const wait = e.at + FEED_EMIT_MS - this.now();
    if (wait <= 0) {
      send();
    } else {
      e.timer = setTimeout(send, wait);
    }
  }

  private dropFeed(feed: Feed) {
    delete this.feedCopies[feed];
    delete this.feedSent[feed];
    clearTimeout(this.feedEmits[feed]?.timer);
    delete this.feedEmits[feed];
    if (this.state.feeds?.[feed]) {
      this.update({ feeds: { ...this.state.feeds, [feed]: false } });
    }
  }

  private resetFeeds() {
    clearTimeout(this.feedAsk);
    this.feedAsk = undefined;
    this.dropFeed("rooms");
    this.dropFeed("live");
  }

  private syncOnline() {
    for (const uid of this.listOrder.keys()) {
      if (!this.peers.has(uid)) {
        this.listOrder.delete(uid);
      }
    }
    for (const uid of this.peers.keys()) {
      if (!this.listOrder.has(uid)) {
        this.listOrder.set(uid, Math.random());
      }
    }
    const order = (p: SocialPlayer) => this.listOrder.get(p.uid)!;
    const online = [...this.peers.values()].map((p) => p.player).sort((a, b) => order(a) - order(b));
    const conversations = { ...this.state.conversations };
    for (const [uid, c] of Object.entries(conversations)) {
      const peer = this.peers.get(uid);
      const player = peer?.player ?? c.player;
      if (c.online !== !!peer || player !== c.player) {
        conversations[uid] = { ...c, online: !!peer, player };
      }
    }
    // Invites from players who left can't be answered.
    const invites = this.state.invites.filter((i) => this.peers.has(i.from.uid));
    this.update({ online, conversations, invites });
  }

  private markAllOffline() {
    const conversations: Record<string, Conversation> = {};
    for (const [uid, c] of Object.entries(this.state.conversations)) {
      conversations[uid] = c.online ? { ...c, online: false } : c;
    }
    this.update({ conversations, invites: [] });
  }

  private peerKey(peer: Peer): Uint8Array | undefined {
    if (peer.verified === undefined) {
      peer.verified =
        isValidIdentityKey(peer.idKey) && verifyKx(peer.idKey, sessionGroup(peer.player.uid), peer.kx, peer.kxSig);
    }
    if (!peer.verified || !this.kxSecret || !this.uid) {
      return undefined;
    }
    peer.key ??= pairKey(dmGroup(this.uid, peer.player.uid), this.kxSecret, peer.kx);
    return peer.key;
  }

  private onDm(ev: any) {
    const me = this.uid;
    const peer = isUid(ev.from) ? this.peers.get(ev.from) : undefined;
    const kx = fromHex(ev.kx, 32);
    const sealed = fromHex(ev.box);
    if (!me || !peer || !kx || !sealed || sealed.length > MAX_BOX_BYTES || toHex(kx) !== toHex(peer.kx)) {
      return;
    }
    const key = this.peerKey(peer);
    if (!key) {
      return;
    }
    const from = peer.player.uid;
    const group = dmGroup(me, from);
    const plain = open(key, boxAd(group, from, me), sealed);
    const parsed = plain && parsePlaintext(plain);
    if (!parsed) {
      return;
    }
    const seqKey = `${from}:${toHex(peer.kx)}`;
    if (parsed.seq <= (this.recvSeq.get(seqKey) ?? 0n)) {
      return;
    }
    if (!verifyMessage(peer.idKey, group, from, parsed.seq, parsed.text, parsed.sig)) {
      return;
    }
    this.recvSeq.set(seqKey, parsed.seq);
    const text = cleanBytes(parsed.text);
    if (!text) {
      return;
    }
    const ignored = this.state.ignored.includes(from);
    const proof = proofOf(parsed.seq, parsed.sig, parsed.text, text);
    this.addLine(
      peer.player,
      { id: randomUUID(), own: false, text, at: this.now(), ...(proof && { proof }) },
      !ignored,
    );
    if (!ignored) {
      this.emit({ type: "message", uid: from });
    }
  }

  private addLine(player: SocialPlayer, line: ChatLine, unread: boolean) {
    if (this.uid) {
      this.deps.history?.append(this.uid, player.uid, line);
      this.deps.history?.setPlayer(this.uid, player.uid, player);
    }
    const prev = this.state.conversations[player.uid];
    const lines = [...(prev?.lines ?? []), line].slice(-MAX_LINES);
    const conv: Conversation = {
      player,
      lines,
      unread: (prev?.unread ?? 0) + (unread ? 1 : 0),
      online: this.peers.has(player.uid),
    };
    this.update({ conversations: { ...this.state.conversations, [player.uid]: conv } });
  }

  private onInvite(ev: any) {
    const peer = isUid(ev.from) ? this.peers.get(ev.from) : undefined;
    if (!peer || this.state.ignored.includes(peer.player.uid)) {
      return;
    }
    let invite: Invite;
    if (ev.kind === "room") {
      const room = parseRoom(ev.room);
      if (!room) {
        return;
      }
      invite = { id: randomUUID(), from: peer.player, kind: "room", room, receivedAt: this.now() };
    } else if (ev.kind === "mods") {
      const modsRoom = parseModsRoom(ev.room);
      if (!modsRoom) {
        return;
      }
      invite = { id: randomUUID(), from: peer.player, kind: "mods", modsRoom, receivedAt: this.now() };
    } else if (ev.kind === "direct") {
      if (ev.connectCode !== peer.player.connectCode || !peer.player.connectCode) {
        return;
      }
      invite = { id: randomUUID(), from: peer.player, kind: "direct", receivedAt: this.now() };
    } else {
      return;
    }
    const invites = [...this.state.invites.filter((i) => i.from.uid !== invite.from.uid), invite];
    this.update({ invites });
    this.emit({ type: "invite", invite });
  }

  private onInviteAnswer(ev: any) {
    const peer = isUid(ev.by) ? this.peers.get(ev.by) : undefined;
    if (!peer || !INVITE_KINDS.has(ev.kind) || typeof ev.accept !== "boolean") {
      return;
    }
    if (ev.connectCode !== peer.player.connectCode) {
      return;
    }
    this.emit({ type: "invite-answer", player: peer.player, kind: ev.kind, accept: ev.accept });
  }

  private expireInvites() {
    const now = this.now();
    const invites = this.state.invites.filter((i) => now - i.receivedAt < INVITE_SHOWN_MS);
    if (invites.length !== this.state.invites.length) {
      this.update({ invites });
    }
  }

  // ---------------------------------------------------------------- ignore list

  /*
   * The list lives on the account (docs/design/friends.md); the game reads and writes its own file
   * (`chat-hidden.json`). On connecting, the launcher uploads the file once per account, or sends
   * what the game changed since the last time the two were in step (the per-account copy,
   * `syncedHiddenFile`), and writes the account's list back to the file. While connected, the
   * game's changes go to the account as they are seen.
   */

  private queueIgnoreWork(work: () => Promise<void>): Promise<void> {
    const run = this.ignoreOps.then(work, work);
    this.ignoreOps = run.catch((err) => log.warn("ignore list", err));
    return run;
  }

  private async syncIgnores() {
    const uid = this.uid;
    if (!uid) {
      return;
    }
    const got = await this.call("GET", "/v1/me/ignores");
    const account = got.ok ? parseUidList(got.json?.ignored) : undefined;
    if (!account || this.uid !== uid) {
      return;
    }
    const dir = this.deps.onlineDir();
    const file = await readHidden(dir);
    let list = account;
    if (got.ok && got.json?.imported !== true) {
      const res = await this.call("POST", "/v1/me/ignores/import", { uids: file });
      list = (res.ok && parseUidList(res.json?.ignored)) || account;
    } else {
      // What the game changed since the two were last in step; with no copy (another computer, or
      // the first look since updating), only what this file adds.
      const synced = await readHiddenFile(dir, syncedHiddenFile(uid));
      const added = file.filter((u) => !(synced ?? account).includes(u));
      const removed = synced ? synced.filter((u) => !file.includes(u)) : [];
      list = await this.sendIgnoreChanges(added, removed, account);
    }
    if (this.uid !== uid) {
      return;
    }
    await this.adoptAccountIgnores(uid, list);
  }

  /** Sends ignores added and removed (those that change the account's list) and returns the list after them. */
  private async sendIgnoreChanges(added: string[], removed: string[], account: string[]): Promise<string[]> {
    const changes = [
      ...added.filter((u) => !account.includes(u)).map((u) => [u, true] as const),
      ...removed.filter((u) => account.includes(u)).map((u) => [u, false] as const),
    ];
    let list = account;
    for (const [uid, add] of changes.slice(0, MAX_IGNORE_CALLS)) {
      if (uid === this.uid) {
        continue;
      }
      const res = await this.call(add ? "PUT" : "DELETE", `/v1/me/ignores/${uid}`);
      const next = res.ok ? parseUidList(res.json?.ignored) : undefined;
      if (next) {
        list = next;
      }
    }
    return list;
  }

  /** The account's list is the list: written to the game's file and to the copy. */
  private async adoptAccountIgnores(uid: string, list: string[]) {
    const dir = this.deps.onlineDir();
    this.accountIgnores = list;
    const current = await readHidden(dir);
    if (current.length !== list.length || current.some((u) => !list.includes(u))) {
      await writeHidden(dir, list);
    }
    await writeHidden(dir, list, syncedHiddenFile(uid));
    this.stamp = await hiddenStamp(dir);
    this.applyIgnored(list.slice(-MAX_HIDDEN));
  }

  private async pollHidden() {
    const dir = this.deps.onlineDir();
    const stamp = await hiddenStamp(dir);
    if (stamp === this.stamp) {
      return;
    }
    this.stamp = stamp;
    const file = await readHidden(dir);
    this.applyIgnored(file);
    // The game ignored or unignored someone: the account follows.
    const uid = this.uid;
    if (uid && this.accountIgnores) {
      void this.queueIgnoreWork(async () => {
        const before = this.accountIgnores;
        if (!before || this.uid !== uid) {
          return;
        }
        const file = await readHidden(dir);
        const added = file.filter((u) => !before.includes(u));
        const removed = before.filter((u) => !file.includes(u));
        const list = await this.sendIgnoreChanges(added, removed, before);
        if (this.uid === uid) {
          await this.adoptAccountIgnores(uid, list);
          void this.loadFriends();
        }
      });
    }
  }

  private applyIgnored(ignored: string[]) {
    const invites = this.state.invites.filter((i) => !ignored.includes(i.from.uid));
    const requestPopups = this.state.requestPopups.filter((p) => !ignored.includes(p.uid));
    const conversations = { ...this.state.conversations };
    for (const uid of ignored) {
      if (conversations[uid]?.unread) {
        conversations[uid] = { ...conversations[uid], unread: 0 };
      }
    }
    this.update({ ignored, invites, conversations, requestPopups });
  }

  async setIgnored(uid: string, ignored: boolean): Promise<void> {
    if (!isUid(uid) || uid === this.uid) {
      return;
    }
    const me = this.uid;
    await this.queueIgnoreWork(async () => {
      if (me && this.accountIgnores && this.uid === me) {
        const res = await this.call(ignored ? "PUT" : "DELETE", `/v1/me/ignores/${uid}`);
        const list = res.ok ? parseUidList(res.json?.ignored) : undefined;
        if (list) {
          await this.adoptAccountIgnores(me, list);
          // Ignoring a friend ends the friendship.
          void this.loadFriends();
          return;
        }
      }
      // Offline (or the server didn't answer): the file only; the change goes to the account the
      // next time the two are put in step.
      const dir = this.deps.onlineDir();
      // The game may have changed the file since the last look.
      const current = await readHidden(dir);
      const next = ignored
        ? [...current.filter((u) => u !== uid), uid].slice(-MAX_HIDDEN)
        : current.filter((u) => u !== uid);
      await writeHidden(dir, next);
      this.stamp = await hiddenStamp(dir);
      this.applyIgnored(next);
    });
  }

  // ---------------------------------------------------------------- friends

  private applyFriends(friends: FriendsState) {
    const incoming = new Set(friends.incoming.map((f) => f.uid));
    const requestPopups = this.state.requestPopups.filter((p) => incoming.has(p.uid));
    this.update({ friends, requestPopups });
  }

  /** Reads `GET /v1/friends` again. */
  async loadFriends(): Promise<void> {
    const uid = this.uid;
    const res = await this.call("GET", "/v1/friends");
    const friends = res.ok ? parseFriends(res.json) : undefined;
    if (friends && this.uid === uid) {
      this.applyFriends(friends);
    }
  }

  private onFriendsEvent(ev: any) {
    const player = ev.player === undefined ? undefined : parseFriend(ev.player);
    if (ev.change === "request" && player && player.uid !== this.uid && !this.state.ignored.includes(player.uid)) {
      const requestPopups = [...this.state.requestPopups.filter((p) => p.uid !== player.uid), player];
      this.update({ requestPopups });
      this.emit({ type: "friend-request", player });
    } else if (ev.change === "accepted" && player && player.uid !== this.uid) {
      this.emit({ type: "friend-accepted", player });
    }
    void this.loadFriends();
  }

  /** A friends call that answers with the lists. */
  private async friendsCall(method: "POST" | "DELETE", path: string, popup?: string): Promise<SendResult> {
    if (popup) {
      this.dismissRequestPopup(popup);
    }
    const res = await this.call(method, path, method === "POST" ? {} : undefined);
    if (!res.ok) {
      void this.loadFriends();
      return res;
    }
    const friends = parseFriends(res.json);
    if (friends) {
      this.applyFriends(friends);
    }
    return { ok: true };
  }

  async sendFriendRequest(to: string): Promise<FriendRequestResult> {
    const typed = typeof to === "string" ? to.trim().slice(0, 200) : "";
    if (!typed) {
      return { ok: false, message: "Type a player's code." };
    }
    const res = await this.call("POST", "/v1/friends/requests", { to: typed });
    if (!res.ok) {
      return res;
    }
    const friends = parseFriends(res.json);
    const player = parseFriend(res.json?.player);
    if (friends) {
      this.applyFriends(friends);
    }
    if (!player) {
      return { ok: false, message: "Something went wrong." };
    }
    return { ok: true, status: res.json?.status === "friends" ? "friends" : "sent", player };
  }

  acceptFriend(uid: string): Promise<SendResult> {
    return isUid(uid)
      ? this.friendsCall("POST", `/v1/friends/requests/${uid}/accept`, uid)
      : Promise.resolve({ ok: false, message: "Not a player." });
  }

  declineFriend(uid: string): Promise<SendResult> {
    return isUid(uid)
      ? this.friendsCall("POST", `/v1/friends/requests/${uid}/decline`, uid)
      : Promise.resolve({ ok: false, message: "Not a player." });
  }

  cancelFriendRequest(uid: string): Promise<SendResult> {
    return isUid(uid)
      ? this.friendsCall("DELETE", `/v1/friends/requests/${uid}`)
      : Promise.resolve({ ok: false, message: "Not a player." });
  }

  removeFriend(uid: string): Promise<SendResult> {
    return isUid(uid)
      ? this.friendsCall("DELETE", `/v1/friends/${uid}`)
      : Promise.resolve({ ok: false, message: "Not a player." });
  }

  dismissRequestPopup(uid: string) {
    if (this.state.requestPopups.some((p) => p.uid === uid)) {
      this.update({ requestPopups: this.state.requestPopups.filter((p) => p.uid !== uid) });
    }
  }

  markRead(uid: string) {
    const c = this.state.conversations[uid];
    if (c?.unread) {
      this.update({ conversations: { ...this.state.conversations, [uid]: { ...c, unread: 0 } } });
    }
  }

  /** A page of a conversation's history on disk, without the lines the conversation has now. */
  async history(uid: string, before: string | null): Promise<HistoryPage> {
    const me = this.uid;
    if (!me || !this.deps.history || !isUid(uid) || (before !== null && typeof before !== "string")) {
      return { lines: [], before: null };
    }
    return this.deps.history.page(me, uid, before, () => {
      // Read once the writes before it are done, so lines that arrived meanwhile are left out too.
      const lines = this.uid === me ? this.state.conversations[uid]?.lines ?? [] : [];
      return new Set(lines.map((l) => l.id));
    });
  }

  /** The players this launcher knows now: online, in the friends lists, in this launch's chats. */
  private knownPlayers(): Map<string, SocialPlayer> {
    const known = new Map<string, SocialPlayer>();
    const { friends, conversations } = this.state;
    for (const p of [...friends.friends, ...friends.incoming, ...friends.outgoing]) {
      known.set(p.uid, p);
    }
    for (const c of Object.values(conversations)) {
      known.set(c.player.uid, c.player);
    }
    for (const peer of this.peers.values()) {
      known.set(peer.player.uid, peer.player);
    }
    return known;
  }

  /** A player by uid from their public profile (`GET /v1/profiles/<uid>`), as the lists show them. */
  private async lookUpPlayer(uid: string): Promise<SocialPlayer | undefined> {
    const res = await this.call("GET", `/v1/profiles/${uid}`);
    if (!res.ok || !res.json || res.json.uid !== uid) {
      return undefined;
    }
    const p = res.json;
    return parsePlayer({
      uid,
      displayName: p.displayName,
      connectCode: p.connectCode,
      ...(p.showCountry === true && { country: p.country }),
      ...(p.showMain === true && Array.isArray(p.mains) && { main: p.mains[0] }),
      mainIcon: p.mainIcon,
      mainIconLabel: p.mainIconLabel,
      badges: p.badges,
    });
  }

  /**
   * The messages list (the chat bar's pinned button): every conversation on disk, with this
   * launch's newer lines, the newest first. A player is named as they are known now, else as their
   * conversation last saw them (`player.json`), else from their profile (a conversation from before
   * player.json, a few per call; found ones are saved).
   */
  async conversations(): Promise<ConversationSummary[]> {
    const me = this.uid;
    if (!me) {
      return [];
    }
    const stored = (await this.deps.history?.conversations(me)) ?? [];
    if (this.uid !== me) {
      return [];
    }
    const known = this.knownPlayers();
    const byUid = new Map<string, ConversationSummary>();
    let lookups = 0;
    for (const c of stored) {
      let player = known.get(c.uid) ?? parsePlayer(c.player);
      if (player && player.uid !== c.uid) {
        player = undefined;
      }
      if (!player && lookups < MAX_PLAYER_LOOKUPS) {
        lookups++;
        player = await this.lookUpPlayer(c.uid);
        if (player && this.uid === me) {
          this.deps.history?.setPlayer(me, c.uid, player);
        }
      }
      if (player) {
        byUid.set(c.uid, { player, last: c.last });
      }
    }
    for (const [uid, c] of Object.entries(this.state.conversations)) {
      const last = c.lines[c.lines.length - 1];
      const had = byUid.get(uid);
      if (last && (!had || last.at > had.last.at)) {
        byUid.set(uid, { player: known.get(uid) ?? c.player, last });
      }
    }
    return [...byUid.values()].sort((a, b) => b.last.at - a.last.at).slice(0, MAX_CONVERSATIONS);
  }

  /**
   * The ignored players, named (Settings > Social's Ignored Users): the account's list as
   * `GET /v1/me/ignores` names it, the most recently ignored first; an ignored uid it doesn't name
   * (a change the account doesn't have yet, an older server) after them, as this launcher knows
   * the player, or by profile.
   */
  async ignoredPlayers(): Promise<SocialPlayer[]> {
    const me = this.uid;
    if (!me) {
      return [];
    }
    const res = await this.call("GET", "/v1/me/ignores");
    const ignored = new Set(this.state.ignored);
    const out: SocialPlayer[] = [];
    const seen = new Set<string>();
    if (res.ok && Array.isArray(res.json?.players)) {
      for (const item of res.json.players.slice(0, MAX_HIDDEN * 2)) {
        const p = parsePlayer(item);
        if (p && ignored.has(p.uid) && !seen.has(p.uid)) {
          seen.add(p.uid);
          out.push(p);
        }
      }
    }
    const known = this.knownPlayers();
    let lookups = 0;
    for (const uid of [...this.state.ignored].reverse()) {
      if (seen.has(uid)) {
        continue;
      }
      let player = known.get(uid);
      if (!player && lookups < MAX_PLAYER_LOOKUPS) {
        lookups++;
        player = await this.lookUpPlayer(uid);
      }
      seen.add(uid);
      out.push(player ?? { uid, displayName: uid.slice(0, 8), connectCode: "" });
    }
    return this.uid === me ? out : [];
  }

  // ---------------------------------------------------------------- global chat

  private global(): GlobalChatState {
    return this.state.globalChat ?? { lines: [], more: false, loadingOlder: false };
  }

  private setGlobal(patch: Partial<GlobalChatState>) {
    const next = { ...this.global(), ...patch };
    if (next.lines.length > MAX_GLOBAL_LINES) {
      // The oldest go; the server still has them.
      next.lines = next.lines.slice(next.lines.length - MAX_GLOBAL_LINES);
      next.more = true;
    }
    this.update({ globalChat: next });
  }

  private onGlobalLine(ev: any) {
    const line = parseGlobalLine(ev.line);
    const lines = this.global().lines;
    if (!line || lines.some((l) => l.id === line.id)) {
      return;
    }
    // The player's own line, back before the answer to their request: it takes the pending one's place.
    const pending = line.author.uid === this.uid ? lines.findIndex((l) => l.pending && l.text === line.text) : -1;
    if (pending >= 0) {
      this.setGlobal({ lines: lines.map((l, i) => (i === pending ? line : l)) });
      return;
    }
    this.setGlobal({ lines: [...lines, line] });
  }

  /**
   * A line to the global chat (`POST /v1/social/chat`): shown at once as pending, then the server's line in its place.
   * A line the server refuses goes again; one the name filter flags goes without a word (removed, on the client side
   * too).
   */
  async sendGlobal(typed: string): Promise<SendResult> {
    const me = this.uid;
    if (!me || this.state.status !== "online") {
      return { ok: false, message: "You're not connected." };
    }
    const text = cleanText(typeof typed === "string" ? typed : "");
    if (!text) {
      return { ok: false, message: "Nothing to send." };
    }
    const key = `p${++this.pendingSeq}`;
    const author = this.self ?? { uid: me, displayName: "", connectCode: "" };
    this.setGlobal({ lines: [...this.global().lines, { key, id: 0, author, text, at: this.now(), pending: true }] });
    const res = await this.request("POST", "/v1/social/chat", { text });
    const lines = this.global().lines;
    const line = res.ok ? parseGlobalLine(res.json?.line) : undefined;
    if (!line || lines.some((l) => l.id === line.id)) {
      this.setGlobal({ lines: lines.filter((l) => l.key !== key) });
    } else {
      this.setGlobal({ lines: lines.map((l) => (l.key === key ? line : l)) });
    }
    if (!res.ok) {
      return res.code === "filtered" ? { ok: true } : { ok: false, message: res.message };
    }
    return { ok: true };
  }

  /** Reads the page of lines before the oldest one shown (`GET /v1/social/chat?before=`), as the player scrolls up. */
  async loadOlderGlobal(): Promise<void> {
    const g = this.global();
    if (!this.uid || this.state.status !== "online" || g.loadingOlder || !g.more) {
      return;
    }
    const first = g.lines.find((l) => !l.pending);
    this.setGlobal({ loadingOlder: true });
    const res = await this.call("GET", `/v1/social/chat?limit=${GLOBAL_PAGE}${first ? `&before=${first.id}` : ""}`);
    const now = this.global();
    if (!res.ok) {
      this.setGlobal({ loadingOlder: false });
      return;
    }
    const known = new Set(now.lines.map((l) => l.id));
    const room = Math.max(0, MAX_GLOBAL_LINES - now.lines.length);
    const older = parseGlobalLines(res.json?.lines).filter((l) => !known.has(l.id));
    const kept = room > 0 ? older.slice(Math.max(0, older.length - room)) : [];
    const lines = [...kept, ...now.lines];
    this.update({
      globalChat: { lines, more: res.json?.more === true && lines.length < MAX_GLOBAL_LINES, loadingOlder: false },
    });
  }

  /** An admin removes a line for everyone (`DELETE /v1/admin/chat/<id>`); every launcher gets `chat-delete`. */
  async deleteGlobal(id: number): Promise<SendResult> {
    if (!Number.isSafeInteger(id) || id <= 0) {
      return { ok: false, message: "Invalid message." };
    }
    const res = await this.call("DELETE", `/v1/admin/chat/${id}`);
    if (!res.ok) {
      return res;
    }
    const lines = this.global().lines;
    this.setGlobal({ lines: lines.filter((l) => l.id !== id) });
    return { ok: true };
  }

  /**
   * Reports a global chat line (`POST /v1/social/chat/<id>/report`): the server stores it with the lines before it in
   * its chat reports (2026-12-04).
   */
  async reportGlobal(id: number): Promise<SendResult> {
    if (!Number.isSafeInteger(id) || id <= 0) {
      return { ok: false, message: "Invalid message." };
    }
    const res = await this.call("POST", `/v1/social/chat/${id}/report`, {});
    return res.ok ? { ok: true } : res;
  }

  /**
   * Reports `uid`'s DMs (`POST /v1/social/dm/report`): the newest MAX_REPORT_MESSAGES of `lines` they sent that kept
   * their signature, which the server checks against their identity keys (docs/chat-protocol.md §3's `chat-report`).
   * Lines saved before signatures were kept are left out; the report goes even with none.
   */
  async reportDm(uid: string, lines: ChatLine[]): Promise<SendResult> {
    if (!isUid(uid) || uid === this.uid || !Array.isArray(lines)) {
      return { ok: false, message: "Invalid message." };
    }
    const messages = lines
      .flatMap((l) => {
        const p = l && !l.own && l.proof ? parseProof(l.proof.seq, l.proof.sig, l.proof.raw) : undefined;
        const text = p?.raw ?? (typeof l?.text === "string" ? l.text : "");
        const bytes = Buffer.byteLength(text, "utf8");
        return p && bytes >= 1 && bytes <= MAX_SIGNED_TEXT_BYTES ? [{ seq: Number(p.seq), text, sig: p.sig }] : [];
      })
      .slice(-MAX_REPORT_MESSAGES);
    const res = await this.call("POST", "/v1/social/dm/report", { from: uid, messages });
    return res.ok ? { ok: true } : res;
  }

  // ---------------------------------------------------------------- sending

  private post(path: string, body: unknown): Promise<{ ok: true; json: any } | { ok: false; message: string }> {
    return this.call("POST", path, body);
  }

  private async call(
    method: "GET" | "POST" | "PUT" | "DELETE",
    path: string,
    body?: unknown,
  ): Promise<{ ok: true; json: any } | { ok: false; message: string }> {
    const res = await this.request(method, path, body);
    return res.ok ? res : { ok: false, message: res.message };
  }

  /** A request with the session; a refusal keeps the server's error code too. */
  private async request(
    method: "GET" | "POST" | "PUT" | "DELETE",
    path: string,
    body?: unknown,
  ): Promise<{ ok: true; json: any } | { ok: false; message: string; code?: string }> {
    const uid = this.uid;
    const token = uid && (await this.deps.getToken(uid));
    if (!token) {
      return { ok: false, message: "Log in again." };
    }
    try {
      const resp = await this.fetch(`${this.deps.baseUrl}${path}`, {
        method,
        headers: {
          Authorization: `Bearer ${token}`,
          ...(body !== undefined && { "Content-Type": "application/json" }),
          "User-Agent": this.deps.userAgent,
        },
        ...(body !== undefined && { body: JSON.stringify(body) }),
        signal: AbortSignal.timeout(10_000),
      });
      const json = await resp.json().catch(() => null);
      if (!resp.ok) {
        const code = typeof json?.error?.code === "string" ? json.error.code : undefined;
        return { ok: false, message: json?.error?.message ?? `Something went wrong (HTTP ${resp.status}).`, code };
      }
      return { ok: true, json };
    } catch {
      return { ok: false, message: "Can't reach the server." };
    }
  }

  async sendMessage(to: string, typed: string): Promise<SendResult> {
    const me = this.uid;
    const peer = isUid(to) ? this.peers.get(to) : undefined;
    if (!me || this.state.status !== "online") {
      return { ok: false, message: "You're not connected." };
    }
    if (!peer) {
      return { ok: false, message: "That player is offline." };
    }
    const text = cleanText(typeof typed === "string" ? typed : "");
    if (!text) {
      return { ok: false, message: "Nothing to send." };
    }
    const key = this.peerKey(peer);
    if (!key) {
      return { ok: false, message: "Can't message that player." };
    }
    const group = dmGroup(me, to);
    const seq = (this.sendSeq.get(to) ?? 0n) + 1n;
    this.sendSeq.set(to, seq);
    const bytes = new TextEncoder().encode(text);
    const sig = signMessage(this.seed!, group, me, seq, bytes);
    const sealed = seal(key, randomNonce(), boxAd(group, me, to), encodePlaintext(seq, sig, bytes));
    const res = await this.post("/v1/social/dm", { to, box: toHex(sealed) });
    if (!res.ok) {
      return res;
    }
    this.addLine(peer.player, { id: randomUUID(), own: true, text, at: this.now() }, false);
    return { ok: true };
  }

  async invite(to: string): Promise<InviteResult> {
    if (!isUid(to) || !this.peers.has(to)) {
      return { ok: false, message: "That player is offline." };
    }
    const res = await this.post("/v1/social/invite", { to });
    if (!res.ok) {
      return res;
    }
    const kind = res.json?.kind;
    return { ok: true, kind: kind === "room" || kind === "mods" ? kind : "direct" };
  }

  async answerInvite(id: string, accept: boolean): Promise<SendResult> {
    const invite = this.state.invites.find((i) => i.id === id);
    if (!invite) {
      return { ok: false, message: "That invite has expired." };
    }
    this.update({ invites: this.state.invites.filter((i) => i.id !== id) });
    const res = await this.post("/v1/social/invite/answer", { from: invite.from.uid, accept });
    return res.ok ? { ok: true } : res;
  }

  dismissInvite(id: string) {
    this.update({ invites: this.state.invites.filter((i) => i.id !== id) });
  }
}
