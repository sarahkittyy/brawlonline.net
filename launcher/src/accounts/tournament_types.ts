/**
 * The tournaments API as the server answers it (docs/design/tournaments.md §16, §17;
 * server/crates/accounts/src/tournaments.rs `view`, `event_json`, `bracket_json`). Times are Unix seconds unless
 * a field says ISO.
 */

import type { NameBadge } from "@common/badges";

export type TournamentState = "draft" | "open" | "cancelled";
/** Where the furthest of a tournament's events is, for lists. */
export type TournamentPhase = "draft" | "registration" | "check-in" | "running" | "complete" | "cancelled";
export type EventState = "registration" | "check-in" | "running" | "complete";
export type StaffRole = "owner" | "admin" | "mod";

/** A player with what shows beside a name (the server's `NameTag`). */
export type TournamentPerson = {
  uid: string;
  displayName: string;
  connectCode: string | null;
  country?: string;
  main?: string;
  mainIcon?: string;
  mainIconLabel?: string;
  badges?: NameBadge[];
};

export type StaffMember = TournamentPerson & {
  role: StaffRole;
  /** Banned: they cannot act, and the launcher leaves them out of its list. */
  banned?: boolean;
};

export type EntryMember = TournamentPerson & { checkedIn: boolean };

/** One side of the bracket: a player, or a team of two. */
export type Entry = {
  id: number;
  seed: number | null;
  /** False: a doubles player without a partner. */
  whole: boolean;
  /** Every member checked in. */
  checkedIn: boolean;
  place: number | null;
  /** Disqualified. */
  out: boolean;
  /** A linked event's entry: the platform's entrant (members: the accounts it is matched to, maybe none). */
  platformId?: string | null;
  /** Its name on the platform. */
  name?: string | null;
  members: EntryMember[];
};

export type BracketFormat =
  | { type: "single-elimination"; thirdPlace: boolean }
  | { type: "double-elimination"; grandFinalReset: boolean };

export type EventSettings = {
  /** 1: singles. 2: doubles. */
  players: 1 | 2;
  format: BracketFormat;
  /** A published ruleset's code; null: P+'s default with the server's match rules. */
  ruleset: string | null;
  bestOf: number;
  finalsBestOf: number;
  /** The top N the longer sets start at; 0: every set the same. */
  finalsFrom: number;
  cap: number;
  absenceSeconds: number;
  /** True: an absent player forfeits the set. False: staff decide. */
  absenceForfeits: boolean;
  confirmSeconds: number;
  objectSeconds: number;
  /**
   * An Other Games event (docs/design/tournaments.md §19): the game it plays, as rooms name one of the TO's games,
   * and the codes its sets' rooms run. Such an event has no ruleset, and its sets are any odd length up to 9.
   * Absent: a P+ event.
   */
  game?: EventGame | null;
  /**
   * A P+ event's plugin build (mm's games table id, `cobalt-1.34`): its sets' rooms play that build, its ruleset is one
   * of that build's, and seeding reads that build's Ranked ladder. Empty or absent: Project+. Never with `game`.
   */
  pluginGame?: string;
  /** Before the start: everyone sees the bracket as it would be (`preview`), not the staff alone. */
  bracketPublished?: boolean;
};

export type EventGameCode = { name: string; kind: "gecko" | "ar"; lines: string[] };
export type EventGame = {
  build: { hash: string; name: string; disc?: string; discLabel?: string; sd?: string };
  codes: EventGameCode[];
};

export type SetSide = "winners" | "losers" | "grand-final" | "grand-final-reset" | "third-place";
/**
 * The tournament's set a match was played for (`GET /v1/me/matches`, `POST /v1/tournaments/matches`): `event` its
 * number, `set` its id in the event's bracket.
 */
export type PlayedSet = {
  code: string;
  /** Empty when the tournament (or the event) is gone. */
  name: string;
  event: number;
  eventName: string;
  set: number;
  /** Its round: the `number`th of its side's `of`. Absent when the bracket has no such set, and from an older server. */
  round?: PlayedRound;
  /** Its result in the bracket, the winners' games first (one that was quit can count, and staff can have entered it).
   * Absent until there is one. */
  result?: { winners: string[]; score: [number, number] };
};
export type PlayedRound = { side: SetSide; number: number; of: number; double: boolean };

export type SetSource = { seed: number } | { winnerOf: number } | { loserOf: number };
export type SetStatus = "waiting" | "ready" | "done" | "skipped";
export type SetResult = { winner: 0 | 1; score: [number, number]; how: "played" | "forfeit" | "both-forfeit" };

export type SetGame = {
  winner: 0 | 1;
  stage?: number;
  /** Each slot's characters (a doubles side: both of its players'). */
  characters?: [number[], number[]];
  by: "room" | "players" | "staff";
};

export type LivePlayer = {
  owed: "answer" | "ready" | null;
  /** When their clock runs out; null: they owe nothing, or no clock runs. */
  deadline: number | null;
  absent: boolean;
};

/** A called set's state. */
export type LiveSet = {
  phase: "setup" | "playing" | "over";
  /** The game being set up or played, from 1. */
  game: number;
  score: [number, number];
  /** When its players were last asked to play it: the call, a call again, the end of a hold. */
  calledAt: number;
  players: [LivePlayer, LivePlayer];
  cannotConnect: boolean;
  /** Per slot, the slot they say won the game the room did not count. */
  claims: [0 | 1 | null, 0 | 1 | null];
  /** Its players can report now: a game that was quit; an Other Games set once both were in its room. */
  reportable: boolean;
  disputed: boolean;
  confirmBy: number | null;
  clockStopped: boolean;
  alteredRules: boolean;
  /** An Other Games set, for the tournament's staff: its room's code once one of its players opened it. */
  room?: string | null;
  /** An Other Games set: its room's SD card (its host's) is not the event's. It keeps nobody out. */
  otherCard?: boolean;
};

export type BracketSet = {
  id: number;
  side: SetSide;
  round: number;
  from: [SetSource, SetSource];
  /** The top N this set is part of (8: top 8), or 0. */
  top: number;
  bestOf: number;
  status: SetStatus;
  /** Each slot's entry id, once known. */
  entries: [number | null, number | null];
  result: SetResult | null;
  games: SetGame[] | null;
  held: boolean;
  /** A linked event's set: its id on the platform; held because the platform has it on stream, or because it was
   * called while the platform did not answer. */
  platformId?: string | null;
  onStream?: boolean;
  linkHeld?: boolean;
  endedAt: number | null;
  objection: { slot: 0 | 1; at: number; later: number[] } | null;
  live: LiveSet | null;
  /** For the tournament's staff: what the set is now, sent back with an act on it (`?seen=`), which the server refuses
   * once the set is something else (another TO was first). Absent from an older server. */
  seen?: string;
  /** For the staff: who of them acted on it last. */
  act?: StaffAct;
};

export type StaffActName =
  | "report"
  | "score"
  | "forfeit"
  | "forfeit-both"
  | "dismiss"
  | "reset"
  | "hold"
  | "release"
  | "call"
  | "stop-clock"
  | "start-clock";

/** An act of the staff on a set. `own`: they play in it. `at`: ISO 8601. */
export type StaffAct = { uid: string; name: string; what: StaffActName; own: boolean; at: string };

/**
 * What somebody else, or the start, last did to the caller in an event: staff entered, removed or put them back
 * (`reinstated`); `from` is their partner now (`teamed`) or was (`partner-left`); or the start took them out, for not
 * checking in, for a partner (`from`) who did not, or for having no partner.
 */
export type PlayerNote = {
  what:
    | "entered"
    | "removed"
    | "reinstated"
    | "teamed"
    | "partner-left"
    | "missed-check-in"
    | "partner-missed-check-in"
    | "no-partner";
  from: string | null;
  fromName: string | null;
  /** ISO 8601. */
  at: string;
};

/** The caller's place in an event. */
export type EventYou = {
  entry: number | null;
  checkedIn: boolean;
  /** The set they are called to, and its room's code once mm has made it. */
  set: { id: number; slot: 0 | 1; room: string | null } | null;
  /** The set they play next, called or not, with the sets it still waits for. */
  next: { id: number; slot: 0 | 1; waitsFor: number[] } | null;
  /** Uids. */
  askedBy: string[];
  asking: string[];
  /** The ones `asking` names: a player asked before they entered is in no entry. Absent from an older server. */
  asked?: { uid: string; displayName: string }[];
  note: PlayerNote | null;
};

export type TournamentEvent = {
  event: number;
  name: string;
  state: EventState;
  settings: EventSettings;
  you: EventYou | null;
  /** Before the start: in the order the start seeds them (staff's order, an entry's `seed`; then by rating; then
   * as entered). */
  entries: Entry[];
  bracket: { sets: BracketSet[] } | null;
  /** Before the start, for the staff and, once published, everyone: the bracket as it would be were the event
   * started now; `order`: the whole entries' ids by seed. Null with fewer than two. */
  preview?: { sets: BracketSet[]; order: number[] } | null;
  /** Played from an event on start.gg or parry.gg (tournaments.md §7.3); null for one that is ours alone. */
  platform?: EventPlatform | null;
};

/** A linked event: what it follows on the platform, and how that goes. */
export type EventPlatform = {
  /** Its name in its address there, its page and its name. */
  event: string;
  url: string;
  name: string;
  /** Its bracket is started there. */
  started: boolean;
  /** Unix seconds of the last read that was answered. */
  readAt: number | null;
  /** The platform cannot be reached (or used): results wait, and sets called meanwhile are held. */
  down: boolean;
  /** Writes waiting to go there. */
  queued: number;
  /** Staff only. */
  problem?: "" | "down" | "token" | "key" | "bot" | "missing" | "shape";
  detail?: string;
  done?: number;
  failed?: number;
  /** Where a TO does there what cannot be done from here (start.gg's admin pages). */
  admin?: string;
  /** What the platform refused, or has not answered yet, newest first. */
  writes?: { set: number; what: string; error: string; at: string }[];
};

export type Tournament = {
  code: string;
  name: string;
  description: string;
  /** ISO 8601, or null. */
  startsAt: string | null;
  state: TournamentState;
  phase: TournamentPhase;
  listed: boolean;
  featured: boolean;
  createdBy: string | null;
  /** Nobody on its staff can act. */
  staffless: boolean;
  /** The server's clock when it answered. */
  now: number;
  you: { role: StaffRole | null } | null;
  staff: StaffMember[];
  events: TournamentEvent[];
  /** The start.gg or parry.gg tournament it is played from (tournaments.md §21); null for one that is ours alone. */
  platform?: TournamentPlatform | null;
};

export type PlatformName = "startgg" | "parry";

/**
 * Who someone signed up on the platform is here: `matched` a TO said which account, for this tournament; `linked`
 * their user there is linked to an account; `asked` (parry.gg) the account whose code they typed has not answered;
 * `declined` it said no; `conflict` it is linked to another parry.gg user; `typo` what they typed is no account's
 * code; `name` added by name there, nobody's account; `unlinked` nothing links them.
 */
export type PlatformPersonState =
  | "matched"
  | "linked"
  | "asked"
  | "declined"
  | "conflict"
  | "typo"
  /** Linked to an account outside the closed beta, which cannot play. */
  | "beta"
  | "name"
  | "unlinked";

export type PlatformPerson = {
  /** Their user on the platform. */
  id: string;
  name: string;
  /** Their page there, when it has one. */
  url: string;
  state: PlatformPersonState;
  /** The account they are, when one is known. */
  person?: TournamentPerson;
  /** Staff only: what they typed for their connect code at sign-up. */
  typed?: string;
  /** Staff only: the account that code is, while it is not theirs. */
  asked?: TournamentPerson;
};

export type PlatformAlert = { kind: "bot" | "question" | "token" | "key" | "missing" | "down"; fix?: boolean };

export type TournamentPlatform = {
  platform: PlatformName;
  /** The tournament's name in its address there, and the address. */
  ref: string;
  url: string;
  /** Its name there. */
  name: string;
  readAt: string | null;
  people: PlatformPerson[];
  /** How many of them no account is known for. */
  unlinked: number;
  /** The caller: whether they linked that platform, who they are here, the request to them that came from here. */
  you?: { linked: boolean; entrant: string | null; request: number | null };
  /** Staff only: what is still to set up. */
  alerts?: PlatformAlert[];
  /** Staff only: its events there, which an event here can be played from. */
  events?: { slug: string; name: string }[];
};

/** An account's link to its account on a platform (`GET /v1/me/links`). */
export type LinkedAccount = {
  platform: PlatformName;
  id: string;
  name: string;
  slug: string;
  url: string;
  manage: boolean;
  linkedAt: string;
};

/** A parry.gg user says they are this account: "Is this you?". */
export type LinkRequest = {
  id: number;
  platform: "parry";
  userId: string;
  name: string;
  url: string;
  tournament: { code: string; name: string } | null;
  at: string;
};

export type Links = {
  /** The platforms a button here can link (start.gg where the server has its app). */
  available: PlatformName[];
  links: LinkedAccount[];
  requests: LinkRequest[];
  /** How many requests the account said No to. */
  declined: number;
};

export type TournamentListEvent = {
  event: number;
  name: string;
  state: EventState;
  players: 1 | 2;
  cap: number;
  entries: number;
  /** What it plays: `pluginGame` as in its settings (empty: Project+), or `game`, its Other Games game's name. Absent
   * from an older server. */
  pluginGame?: string;
  game?: string | null;
  /** Where the caller stands in it, while that is news (a week after it ended it no longer is). */
  you?: TournamentListYou | null;
};

export type TournamentListYou = {
  entered: boolean;
  checkedIn: boolean;
  place: number | null;
  /** Disqualified. */
  out: boolean;
  /** Who asks them to team. */
  askedBy: { uid: string; displayName: string }[];
  note: PlayerNote | null;
};

export type TournamentListItem = {
  code: string;
  name: string;
  state: TournamentState;
  phase: TournamentPhase;
  startsAt: string | null;
  listed: boolean;
  featured: boolean;
  /** Its owner's name. */
  by: string | null;
  owner?: { uid: string; displayName: string | null; connectCode: string | null } | null;
  /** The platform it is played from, when it is. */
  platform?: PlatformName | null;
  /** What the caller is on its staff; `newStaff`: somebody made them that lately. */
  role?: StaffRole | null;
  newStaff?: boolean;
  events: TournamentListEvent[];
};

/** A tournament held on another site (start.gg, parry.gg, its own) that `pp-admin tournament promo` promotes. */
export type PromotedTournament = {
  id: number;
  name: string;
  /** Its page there, a web address. */
  url: string;
  /** Its first and last day, `YYYY-MM-DD`: the same day for a tournament of one day. */
  startsOn: string;
  endsOn: string;
};

export type TournamentList = {
  /** False while tournaments are hidden from this player (`pp-admin tournament who-sees testers`, tournaments.md
   * §12.1): the list is empty and the launcher leaves out its Tournaments page. Absent from an older server. */
  visible?: boolean;
  /** Whether this player may create a tournament (`pp-admin tournament who-creates`). Absent from an older server. */
  canCreate?: boolean;
  mine: TournamentListItem[];
  featured: TournamentListItem[];
  /** The soonest first. Absent from an older server. */
  promoted?: PromotedTournament[];
  others: TournamentListItem[];
};

export type TournamentChatLine = {
  id: number;
  from: { uid: string; displayName: string; connectCode: string | null; role: StaffRole | null };
  text: string;
  /** ISO 8601. */
  at: string;
  pinned: boolean;
  event: number | null;
  set: number | null;
};

/** A page of one of a tournament's chats, oldest first. `pinned`: the room's. `read`: the last line the caller read. */
export type TournamentChatPage = {
  messages: TournamentChatLine[];
  pinned?: TournamentChatLine[];
  read?: number | null;
};

/**
 * What waits for the caller in one tournament (`GET /v1/tournaments/chats/unread`): chats with lines they have not
 * read (`chat`: `@<uid>` or `<event>/<set>`; never the room), and for its staff the sets that wait for a TO.
 */
export type TournamentUnread = {
  code: string;
  name: string;
  chats: { chat: string; unread: number; last: number }[];
  needs: { event: number; set: number; why: "disputed" | "objected" | "absent" }[];
};

export type TournamentThread = {
  uid: string;
  displayName: string | null;
  connectCode: string | null;
  last: TournamentChatLine;
};

/** One player of the closed beta's lists (`GET /v1/admin/tournaments/beta`). */
export type BetaPlayer = {
  uid: string;
  displayName: string;
  connectCode: string;
  main?: string;
  /** In `testers`: on that list itself. */
  tester?: boolean;
  /** In `testers`: there as an organizer (they see tournaments without being on the testers' own list). */
  organizer?: boolean;
};
export type BetaLists = { testers: BetaPlayer[]; organizers: BetaPlayer[] };

/** `{"type": "tournament", ...}` on the social stream. */
export type TournamentNotice = {
  code: string;
  event?: number;
  change:
    | "called"
    | "partner"
    | "teamed"
    | "partner-left"
    | "entered"
    | "removed"
    | "disqualified"
    | "reinstated"
    | "check-in"
    | "started"
    | "cancelled"
    /** They were made one of its staff. */
    | "staff"
    | "disputed"
    | "objected"
    /** A game or the set got a score from somebody (the other player, a TO), not from its room. */
    | "reported"
    /** For staff: what start.gg or parry.gg says of the tournament changed (its alerts, its events). */
    | "platform"
    /** For staff: which of its sets need a TO changed. */
    | "needs"
    /** What the launcher has open changed (`tournamentApi.watch`), or a set of the player's: read it again. */
    | "changed"
    /** `code` is empty: the list changed. */
    | "list"
    /** `code` is empty: whether tournaments are there for this player, or may be created by them, changed. */
    | "access"
    | "chat";
  /** The tournament's name (the notices of what happened to the player carry it). */
  name?: string;
  set?: number;
  /** A player's uid and name: who asked to team, who the partner is. */
  from?: string;
  fromName?: string;
  /** `chat`: which of its chats (`room`, `@<uid>`, `<event>/<set>`), and the new line, or the id of one taken down. */
  chat?: string;
  message?: TournamentChatLine;
  removed?: number;
};

/** What a set takes from its players (`answer`, `game`, `object`) and from mods (the rest). */
export type SetAction =
  | { do: "answer" }
  | { do: "game"; winner: 0 | 1 }
  /** An Other Games set's player: the whole set's score (games won by slot 0 and slot 1). It is the result at once. */
  | { do: "result"; score: [number, number] }
  | { do: "object" }
  | { do: "report"; winner: 0 | 1; score: [number, number]; games?: (0 | 1)[]; withLater?: boolean }
  | { do: "score"; score: [number, number]; games?: number[]; withLater?: boolean }
  | { do: "forfeit"; loser: 0 | 1 }
  | { do: "forfeit-both" }
  | { do: "dismiss" }
  | { do: "reset"; withLater?: boolean }
  | { do: "hold" }
  | { do: "release" }
  | { do: "call" }
  | { do: "stop-clock" }
  | { do: "start-clock" };

export type PlayerAction =
  | { do: "enter"; partner?: string }
  | { do: "decline"; partner: string }
  | { do: "leave" }
  | { do: "check-in" }
  | { do: "substitute"; for: string }
  | { do: "disqualify" }
  | { do: "reinstate" };
