/**
 * The launcher's social features (docs/social-protocol.md), as the renderer sees them: who is
 * online, direct message conversations, invites. The app (the social crate's social_client.rs) holds
 * the connection, the keys and this state, and sends the page a fresh copy on every change.
 */

import type { TournamentNotice } from "@accounts/tournament_types";
import type { NameBadge } from "@common/badges";

export type RoomMode = "1v1" | "ffa" | "teams";

/** The player's own room (from mm, through accounts), or the inviter's in an invite. */
export type SocialRoom = {
  code: string;
  players: number;
  openSlots: number;
  mode: RoomMode;
  /** `searching`: a 2v2 party searching the queue. */
  status: "waiting" | "starting" | "in-game" | "searching";
  /** An open slot is empty. */
  joinable: boolean;
  /** A 2v2 party (docs/design/2v2.md), not a room: invites are to "your 2v2". */
  twos?: boolean;
};

/**
 * The player's own Other Games room (from mm, through accounts), or the inviter's in an invite to one (bug report
 * #470): the envelope says "Invite to <game>".
 */
export type SocialModsRoom = {
  code: string;
  /** The room's game, as its host's launcher names it. */
  game: string;
  players: number;
  /** Its open seats. */
  open: number;
  /** An open seat is empty. */
  joinable: boolean;
};

export type SocialPlayer = {
  uid: string;
  displayName: string;
  /** `ABCD#123` */
  connectCode: string;
  /** They play this match on a real Wii (the queue box's opponents). */
  wii?: boolean;
  /** Their flag code, when they show it beside their name (docs/design/profiles.md). */
  country?: string;
  /** Their primary main's character key, when they show it. */
  main?: string;
  /** The icon an admin set in place of their primary main (docs/design/profiles.md §10). */
  mainIcon?: string;
  /** Its hover text. */
  mainIconLabel?: string;
  /** The badges an admin gave them, each with where it shows. */
  badges?: NameBadge[];
};

/**
 * A line of the launchers' global chat (docs/design/global-chat.md): its author as the online list shows them, then
 * the text. Not end-to-end encrypted.
 */
export type GlobalChatLine = {
  /** React key: `g<id>` once the server has it, `p<n>` while the player's own line is on its way. */
  key: string;
  /** The server's id (0 while pending). */
  id: number;
  author: SocialPlayer;
  text: string;
  /** Unix ms. */
  at: number;
  /** The player's own line, shown before the server answered (dropped if it refuses it). */
  pending?: boolean;
};

export type GlobalChatState = {
  /** Oldest first. */
  lines: GlobalChatLine[];
  /** The server keeps older lines than the first (scrolling up reads them). */
  more: boolean;
  /** Older lines are being read. */
  loadingOlder: boolean;
};

export type ChatLine = {
  id: string;
  /** Sent by this launcher (else by the conversation's other player). */
  own: boolean;
  text: string;
  /** Unix ms. */
  at: number;
  /** A received line's signature, kept so the line can be reported (absent on lines saved before it was kept). */
  proof?: ChatProof;
};

/**
 * What proves who sent a DM line (docs/chat-protocol.md §4): its sequence number (decimal), the sender's signature
 * (hex) and, when the cleaner changed the text, the text as it was signed.
 */
export type ChatProof = { seq: string; sig: string; raw?: string };

/**
 * Older lines of a conversation, from the history on disk (docs/social-protocol.md §8), oldest
 * first. `before` asks for the page older than this one; null once the history's start is reached.
 */
export type HistoryPage = { lines: ChatLine[]; before: string | null };

/** A conversation in the messages list (the chat bar's pinned button): its player and newest line. */
export type ConversationSummary = { player: SocialPlayer; last: ChatLine };

export type Conversation = {
  player: SocialPlayer;
  lines: ChatLine[];
  /** Lines from the other player not yet seen. Ignored players' lines never count. */
  unread: number;
  online: boolean;
};

/** A P+ room, an Other Games room, or a Direct 1v1. */
export type InviteKind = "room" | "mods" | "direct";

export type Invite = {
  id: string;
  from: SocialPlayer;
  kind: InviteKind;
  /** `kind: "room"`: the room to join. */
  room?: SocialRoom;
  /** `kind: "mods"`: the Other Games room to join. */
  modsRoom?: SocialModsRoom;
  /** Unix ms. */
  receivedAt: number;
};

/** A friend, or a player in a friend request (docs/design/friends.md). */
export type Friend = SocialPlayer & {
  /** ISO 8601: when they became friends, or when the request was sent. */
  since: string;
};

/** `GET /v1/friends`, as the app last read it. */
export type FriendsState = {
  /** Read at least once since connecting. */
  loaded: boolean;
  /** By name, online or not. */
  friends: Friend[];
  /** Requests to the player, newest first. */
  incoming: Friend[];
  /** The player's own requests waiting for an answer, newest first. */
  outgoing: Friend[];
};

/** A queue the player can be searching in or playing from (the sidebar's queue box). */
export type QueueMode = "unranked" | "ranked" | "twos" | "direct";

/**
 * The player's own search or match (docs/design/launcher-redesign.md §7), from mm through accounts like
 * `room`. The game searches; the launcher only shows it.
 */
export type QueueState =
  | {
      state: "searching";
      mode: QueueMode;
      /** When this search started (ISO 8601). */
      since: string;
      /** 2v2: the partner searching with the player, if any. */
      partner?: SocialPlayer;
    }
  | {
      state: "playing";
      mode: QueueMode;
      /** The other side (2v2: both opponents). */
      opponents: SocialPlayer[];
      /** The game number the players see. */
      game: number;
      /** Games won in the set so far: the player's side first. */
      wins: [number, number];
      /** The /v1/live stream, when it is listed. */
      liveId?: string;
    };

export type SocialStatus =
  /** Not logged in, or online play not set up. */
  | "off"
  | "connecting"
  | "online"
  /** Lost; retrying. */
  | "reconnecting";

/** An admin's notification (docs/social-protocol.md §11), shown until the player closes it or its time is over. */
export type SocialNotice = {
  id: number;
  text: string;
  /** Unix ms. */
  at: number;
};

export type SocialState = {
  status: SocialStatus;
  /** Why the list is not there (shown while `status` isn't `online`). */
  message?: string;
  you?: string;
  /** Online players, the player excluded, by name. */
  online: SocialPlayer[];
  room: SocialRoom | null;
  /** The player's own Other Games room (null when none, or from an older server). */
  modsRoom?: SocialModsRoom | null;
  /** The player's own search or match; null when neither (absent from an older server). */
  queue?: QueueState | null;
  /** The player's game online is on a real Wii: no sounds here meanwhile (absent: it isn't, or an older server). */
  wii?: boolean;
  /** Ignored uids (shared with the game's chat: `<User>/Online/chat-hidden.json`). */
  ignored: string[];
  /** By the other player's uid. */
  conversations: Record<string, Conversation>;
  invites: Invite[];
  friends: FriendsState;
  /**
   * Friend requests that arrived while the launcher was open, shown as pop-ups until answered or
   * closed (they don't time out; a closed one stays in Friends > Requests).
   */
  requestPopups: Friend[];
  /** The notifications to every launcher, the oldest first (absent before the first welcome, or from an older server). */
  notices?: SocialNotice[];
  /** The global chat under the online list (absent before the first welcome). */
  globalChat?: GlobalChatState;
  /**
   * Which feeds' lists come on the stream (feeds.ts): true once its whole list came this connection; while false (or
   * absent: no stream) the renderer polls that list.
   */
  feeds?: Record<Feed, boolean>;
};

/** The lists the social stream can carry instead of polls (feeds.ts): Home's room list and Spectate's live games. */
export type Feed = "rooms" | "live";

/** Something the renderer may want to make a sound or a toast for. */
export type SocialEvent =
  | { type: "message"; uid: string }
  | { type: "invite"; invite: Invite }
  | { type: "invite-answer"; player: SocialPlayer; kind: InviteKind; accept: boolean }
  | { type: "replaced" }
  /** The account changed on the server (an admin rename): read it again. */
  | { type: "account" }
  /** A Ranked set changed the player's rating (won, lost or abandoned): read it again (rating_sync.tsx). */
  | { type: "rating" }
  /** The account was banned: the stream is over, and the session too. `message`: the server's text (time left, reason). */
  | { type: "banned"; message?: string }
  /** Someone asked the player to be friends (also in `requestPopups`). */
  | { type: "friend-request"; player: Friend }
  /** An admin's notification came (also in `notices`); `sound`: with the invite sound. */
  | { type: "notice"; sound: boolean }
  /** Someone accepted the player's friend request. */
  | { type: "friend-accepted"; player: Friend }
  /**
   * The player's search of several games from the launcher found someone (docs/design/every-game.md §6): `game` is
   * the game both play (mm's id, `pplus` for Project+); the launcher sends its game to that mode's character select.
   */
  | SearchFound
  /** The player's search of several games ended without a match (it waited too long, or its launcher was gone). */
  | { type: "search-ended" }
  /**
   * A feed's list (feeds.ts), at most every FEED_EMIT_MS, as the server's feed carries it: for `rooms` what
   * `GET /v1/rooms` answers (RoomList) with `liveGames` (the live games' count) and the friends-only rooms apart in
   * `friendRooms` (roomListOf puts them first), for `live` what `GET /v1/live?builds=1` does (LiveList). `full` is the
   * whole list (the first send, or after setFeeds asked again for a feed that is on); `patch` what changed since the
   * last event of that feed (applyPatch), only when something did.
   */
  | { type: "feed"; feed: Feed; full: Record<string, unknown> }
  | { type: "feed"; feed: Feed; patch: Record<string, unknown> }
  /** Something of a tournament changed for this player (docs/design/tournaments.md §16, §17). */
  | { type: "tournament"; notice: TournamentNotice }
  /** The account's links to start.gg and parry.gg, or the requests to it, changed (tournaments.md §21). */
  | { type: "link"; platform: string };

/**
 * A launcher search's match (docs/design/every-game.md §6): `pair` is its id (`search_pairs.id`; absent from an
 * older server), so a match told twice (the stream and `GET /v1/me/search`) is acted on once.
 */
export type SearchFound = {
  type: "search-found";
  pair?: number;
  mode: "unranked" | "ranked";
  game: string;
  opponent: SearchOpponent;
};

/** `GET /v1/me/search`: the player's launcher search as the server has it. */
export type LauncherSearchStatus = { state: "searching" } | { state: "none" } | { state: "found"; found: SearchFound };

/** Who a launcher search found. */
export type SearchOpponent = { uid: string; displayName: string; connectCode: string };

export type SendResult = { ok: true } | { ok: false; message: string };

/**
 * A friend request sent: `sent` waits for them; `friends`: they had asked too, so they are friends
 * now (or already were).
 */
export type FriendRequestResult =
  | { ok: true; status: "sent" | "friends"; player: Friend }
  | { ok: false; message: string };

export type InviteResult = { ok: true; kind: InviteKind } | { ok: false; message: string };

export interface SocialApi {
  /** Connects for this account (the active one); a different uid replaces the connection. */
  connect(uid: string): Promise<void>;
  disconnect(): Promise<void>;
  getState(): Promise<SocialState>;
  sendMessage(to: string, text: string): Promise<SendResult>;
  invite(to: string): Promise<InviteResult>;
  /** Answers an invite (and drops it from the list). */
  answerInvite(id: string, accept: boolean): Promise<SendResult>;
  /** Drops an invite without telling the inviter (the notification's X). */
  dismissInvite(id: string): Promise<void>;
  setIgnored(uid: string, ignored: boolean): Promise<void>;
  /** `to`: a connect code, a profile address or link, or a uid. */
  sendFriendRequest(to: string): Promise<FriendRequestResult>;
  acceptFriend(uid: string): Promise<SendResult>;
  /** Hides their request (they aren't told). */
  declineFriend(uid: string): Promise<SendResult>;
  /** Takes back the player's own request. */
  cancelFriendRequest(uid: string): Promise<SendResult>;
  removeFriend(uid: string): Promise<SendResult>;
  /** Closes a request's pop-up (the request stays in Friends > Requests). */
  dismissRequestPopup(uid: string): Promise<void>;
  markRead(uid: string): Promise<void>;
  /**
   * Which feeds' lists the stream should carry (feeds.ts); a field left out stays as it is. A feed set on that is on
   * already sends its whole list to the renderer again.
   */
  setFeeds(want: Partial<Record<Feed, boolean>>): Promise<void>;
  /**
   * A page of the conversation's history from disk: `before` null for the newest page (the lines
   * the conversation has this session left out), else the last page's `before`.
   */
  history(uid: string, before: string | null): Promise<HistoryPage>;
  /** Every conversation kept on disk (and this launch's), the newest first. */
  conversations(): Promise<ConversationSummary[]>;
  /** The ignored players, named (the account's list; the most recently ignored first). */
  ignoredPlayers(): Promise<SocialPlayer[]>;
  /** A line to the global chat: shown at once, dropped again if the server refuses it. */
  sendGlobal(text: string): Promise<SendResult>;
  /** Reads the global chat's next older page (scrolling up). */
  loadOlderGlobal(): Promise<void>;
  /** An admin removes a global chat line for everyone. */
  deleteGlobal(id: number): Promise<SendResult>;
  /** Reports a global chat line (it goes to the server's chat reports, with the lines before it). */
  reportGlobal(id: number): Promise<SendResult>;
  /** An admin's notification to every launcher, or only the player `to`'s (a uid); `sound`: with the invite sound. */
  sendNotice(text: string, sound: boolean, to?: string): Promise<SendResult>;
  /** Reports `uid`'s DMs: the newest signed lines they sent among `lines` (up to the reported one), at most 20. */
  reportDm(uid: string, lines: ChatLine[]): Promise<SendResult>;
  /** The parts of the state that changed since the last call (every part at the first), to put over `getState`'s. */
  onStateChange(handle: (changes: Partial<SocialState>) => void): () => void;
  onEvent(handle: (event: SocialEvent) => void): () => void;
}
