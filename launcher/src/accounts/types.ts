/**
 * Types for the accounts API (server/crates/accounts, `src/api.rs`).
 *
 * The launcher talks to it from the app, not the page (no CORS, and the session
 * tokens never reach the page's storage). Endpoint names mirror the Slippi
 * operations they replace: `createUserNew` -> signup, `signInWithEmailAndPassword`
 * -> login, `getUser` -> me, `userInitNetplay` -> netplay, `userRename` -> rename.
 * Slippi's `userAcceptRules` has no caller: the launcher shows no rules yet, so
 * the server's accept-rules endpoint and `rulesVersion` fields go unused.
 */

import type { NameBadge } from "@common/badges";
import type { ServiceUrls } from "@common/product";
import type { MatchRules, Ruleset, StageChoice, StageLists } from "@common/rulesets";
import type { LauncherSearchStatus } from "@social/types";

import type { PlayedSet } from "./tournament_types";

export type { Ruleset } from "@common/rulesets";

/** Exactly what Slippi's launcher writes to `user.json` (src-tauri/crates/dolphin_base/src/playkey.rs). */
export type UserJson = {
  uid: string;
  playKey: string;
  connectCode: string;
  displayName: string;
  latestVersion: string;
};

/** `GET /v1/me` */
export type AccountsMe = {
  uid: string;
  email: string;
  emailVerified: boolean;
  emailVerificationRequired: boolean;
  displayName: string;
  connectCode: string | null;
  playKey: string | null;
  latestVersion: string;
  role: string;
  userJson: UserJson | null;
};

/** `GET /user/{uid}?additionalFields=chatMessages,rank` (Slippi's users-rest shape). */
export type AccountsPublicUser = {
  uid: string;
  displayName: string;
  connectCode: string;
  latestVersion: string;
  chatMessages: string[];
  rank: {
    ratingOrdinal: number;
    ratingUpdateCount: number;
    dailyGlobalPlacement: number | null;
    dailyRegionalPlacement: number | null;
    /** 1-based leaderboard position; null before the first rated set. */
    position: number | null;
    /** Players on the leaderboard (at least one rated set). */
    rankedPlayers: number;
    /** The rank held; null while placing (or from an older server). */
    tier?: Rank | null;
    /** Rated sets left before the rank shows; 0 once placed. */
    setsToPlace?: number;
    /** Ranked sets won and lost, placement sets included (absent from an older server). */
    wins?: number;
    losses?: number;
  };
};

/** A ranked tier (docs/design/ranked-tiers.md), lowest first. */
export type RankTier = "bronze" | "silver" | "gold" | "emerald" | "diamond" | "master" | "legendary";

/** The rank a player holds. Division 3 is a tier's lowest and 1 its highest; Legendary has none (null). */
export type Rank = { tier: RankTier; division: 1 | 2 | 3 | null };

/** A player's standing in one game's Ranked, as a profile shows it. */
export type ProfileRanked = {
  /** The rank held; null while placing. */
  rank: Rank | null;
  /** The highest rank held, when it is above `rank`; null otherwise (absent from an older server). */
  peakRank?: Rank | null;
  /** The Elo rating; null while placing (shown as `????`). */
  rating: number | null;
  setsPlayed: number;
  /** Rated sets left before the rank shows; 0 once placed. */
  setsToPlace: number;
  /** Ranked sets won and lost, placement sets included. */
  wins: number;
  losses: number;
  /** 1-based leaderboard position; null while placing. */
  position: number | null;
  /** Players on the leaderboard. */
  rankedPlayers: number;
};

/**
 * `GET /v1/profiles/<id>` (docs/design/profiles.md): a player's public profile, the same one the
 * website's `/profile/<code>` page shows. Fields added here should show in both.
 */
export type PlayerProfile = {
  uid: string;
  displayName: string;
  /** `ABCD#123`; empty before online play is set up. */
  connectCode: string;
  /** The profile's web page (`https://brawlonline.net/profile/abcd-123`); null without a connect code. */
  link: string | null;
  /** The Ranked standing in the game asked for (`?game=`, Project+'s without). */
  ranked: ProfileRanked;
  /**
   * The game whose Ranked the player shows first (docs/design/profiles.md §11): its ladder, as `?game=` takes it
   * (`vbrawl-v4`); "" for Project+, everyone's until they pick another. Absent from an older server (Project+).
   */
  primaryGame?: string;
  /** That game's standing (the same as `ranked` when it is the game asked for); absent from an older server. */
  primaryRanked?: ProfileRanked;
  /** Character keys (src/common/profile.ts CHARACTERS), the primary first; empty for none (absent from an older server). */
  mains?: string[];
  /** A flag-icons country code (`se`, `gb-eng`); null for none. */
  country?: string | null;
  /** The social media accounts set, in SOCIAL_PLATFORMS' order. */
  socials?: ProfileSocial[];
  /** The flag shows beside the player's name around the launcher (leaderboard, online list, rooms, chat). */
  showCountry?: boolean;
  /** The primary main shows beside the player's name (leaderboard, chat). */
  showMain?: boolean;
  /** The badges an admin gave the player (docs/design/profiles.md §10), in order; absent from an older server. */
  badges?: NameBadge[];
  /** The icon an admin set in place of the primary main's stock icon; null for none. */
  mainIcon?: string | null;
  /** Its hover text (as a stock icon's is the character's name). */
  mainIconLabel?: string | null;
};

/** `GET /v1/admin/players`: a player in an admin's online list (the offline part). */
export type AdminPlayer = {
  uid: string;
  displayName: string;
  connectCode: string;
  country?: string;
  main?: string;
  banned: boolean;
};

/** `GET /v1/admin/users/<uid>`: what an admin's player menu and rename box show. */
export type AdminUser = {
  uid: string;
  displayName: string;
  /** Empty before online play is set up. */
  connectCode: string;
  muted: boolean;
  nameLocked: boolean;
  /** They can't change the social media accounts on their profile or connect Twitch. */
  socialsLocked: boolean;
  /** The social media accounts on their profile, as it shows them (Twitch: the connected one). */
  socials: AdminSocial[];
  banned: boolean;
  admin: boolean;
};

/** One of {@link AdminUser.socials}. */
export type AdminSocial = { platform: SocialPlatform; display: string };

/**
 * `PUT /v1/admin/users/<uid>`: each field set is changed; all of them or none. `clearSocials` removes every social
 * media account from their profile and their Twitch connection.
 */
export type AdminUserUpdate = {
  displayName?: string;
  connectCode?: string;
  nameLocked?: boolean;
  socialsLocked?: boolean;
  clearSocials?: boolean;
};

/** `GET /v1/admin/codes`: who has a connect code (`uid` null: nobody). */
export type AdminCodeOwner = { code: string; uid: string | null; displayName: string | null };

/**
 * What shows beside a name in a list: the flag and the primary main, each only when the player shows it; the badges
 * and the custom main icon an admin gave them, always (docs/design/profiles.md §10).
 */
export type NameTag = {
  /** A flag-icons code. */
  country?: string | null;
  /** A character key (the primary main). */
  main?: string | null;
  /** An icon id, shown in place of the primary main's stock icon. */
  mainIcon?: string | null;
  /** Its hover text. */
  mainIconLabel?: string | null;
  /** The badges before the name, each with where it shows. */
  badges?: NameBadge[];
};

export type SocialPlatform = "discord" | "twitter" | "twitch" | "youtube" | "tiktok" | "instagram" | "startgg";

export type ProfileSocial = {
  platform: SocialPlatform;
  /** As stored (`sarahkitty`, YouTube's `@name`, start.gg's `user/1a2b3c4d`). */
  handle: string;
  /** As shown (`@sarahkitty`; Discord's as it is; start.gg's gamer tag). */
  display: string;
  /** The account's page; null for Discord. */
  url: string | null;
  /** A Discord username that was typed, not connected (absent: connected, another platform, or an older server). */
  unverified?: boolean;
};

/**
 * `PUT /v1/me/profile`: each field sent replaces what is stored. `socials` values are what the player typed (a
 * username, `@username` or a link); blank or null removes the account. `country: null` removes the country.
 */
export type ProfileUpdate = {
  mains?: string[];
  country?: string | null;
  showCountry?: boolean;
  showMain?: boolean;
  socials?: Partial<Record<SocialPlatform, string | null>>;
  /** PlayerProfile.primaryGame: a ladder, "" for Project+. */
  primaryGame?: string;
};

/**
 * `GET /v1/me/cooldown`'s `notice`: a cooldown whose popup the launcher still has to show until the
 * player sends a bug report or closes it (`POST /v1/me/cooldown/dismiss`). Reason `desync`: Ranked
 * sets cancelled for desyncs against two opponents in 24 hours (Sarah's board, card 1012).
 */
export type CooldownNotice = {
  id: number;
  reason: string;
  /** ISO time the cooldown ends. */
  endsAt: string;
};

/** `GET /v1/me/discord` (docs/design/coins-backend.md). */
export type DiscordLink = {
  /** The server can connect Discord accounts (it has Discord's keys). */
  available: boolean;
  /** The Discord account connected through Discord's sign-in; null without one. */
  linked: { id: string; username: string; globalName: string | null; avatar: string | null } | null;
};

/** `GET /v1/me/twitch` (docs/design/twitch-live.md). */
export type TwitchLink = {
  /** The server can connect Twitch accounts (it has Twitch's keys). */
  available: boolean;
  /** The Twitch account connected through Twitch's sign-in; null without one. */
  linked: { login: string; displayName: string } | null;
  /** The profile's typed Twitch handle (a link only: it shows nothing as live). */
  handle: string | null;
};

/** One live stream of `GET /v1/twitch/streams`: a connected player streaming while they play. */
export type TwitchStream = {
  uid: string;
  displayName: string;
  connectCode: string | null;
  /** Their primary main, when they show it beside their name. */
  main: string | null;
  /** twitch.tv/<login>. */
  login: string;
  twitchName: string;
  title: string;
  /** Twitch's category. */
  game: string;
  viewers: number;
  /** The stream's picture. */
  thumbnail: string;
  startedAt: string;
};

/** `GET /v1/launcher`: settings production changes with an env var and a restart (docs/trophy-button.md). */
export type LauncherSettings = {
  /** The header's gold trophy opens this page; null: no trophy (`TOURNAMENTS_URL` empty). */
  tournamentsUrl: string | null;
};

/** One row of `GET /v1/ranked/leaderboard`. */
export type LeaderboardEntry = {
  /** 1-based; ties (same rating) are ordered by uid and still get their own positions. */
  position: number;
  uid: string;
  displayName: string;
  connectCode: string;
  rating: number;
  setsPlayed: number;
  /** Sets won and lost. */
  wins: number;
  losses: number;
  /** The rank held; null while placing (or from an older server). */
  rank?: Rank | null;
  /** Rated sets left before the rank shows; 0 once placed. */
  setsToPlace?: number;
  /**
   * Places moved in the last 24 hours (positive up); null if the player placed since. Absent from
   * an older server.
   */
  positionChange?: number | null;
} & NameTag;

/**
 * `GET /v1/ranked/leaderboard?limit=&after=&q=`: `next` is the `after` of the next page, null on the
 * last. `from` starts the page at that position instead (not with `after` or `q`). With `q`, only the players whose name or connect code contains it (positions still on the
 * whole leaderboard).
 */
export type LeaderboardPage = {
  entries: LeaderboardEntry[];
  next: string | null;
  /** Players on the leaderboard (all of them, with `q` too). */
  total: number;
};

/** One rank of {@link RankCounts}: its floor (the lowest rating reaching it; null for Bronze 3) and its players. */
export type RankCount = { rank: Rank; floor: number | null; players: number };

/**
 * `GET /v1/ranked/ranks?game=`: every rank, Bronze 3 first, with the placed players holding it (the rank they see,
 * demotion buffer included), and those players in all.
 */
export type RankCounts = { ranks: RankCount[]; total: number };

/** The `mode` filter of `GET /v1/me/matches`. `unranked` is Unranked and Direct; `rooms` is rooms' games but
 * tournaments' sets, which are `tournaments`. */
export type MatchHistoryFilter = "all" | "ranked" | "unranked" | "rooms" | "tournaments" | "twos";

export type MatchHistoryPlayer = {
  uid: string;
  /** Empty for a deleted account. */
  displayName: string;
  connectCode: string;
  /** Games won in this match. */
  wins: number;
  /** The rating change of a ranked set; null for Unranked and Direct and when the set did not change it. */
  ratingBefore: number | null;
  ratingAfter: number | null;
  ratingChange: number | null;
  /** The set changed this player's rating, but they are still placing: the rating fields are null and the
   * launcher shows `????` (from 2026-10-21; absent from an older server). */
  ratingHidden?: boolean;
  /** The player's rank when the match was made, for the badge beside the name; null while they were placing
   * or had not played Ranked (absent from an older server). */
  rank?: Rank | null;
  /** A room's game: the player's slot (1-4); null for the other modes. */
  port?: number | null;
  /** A room's team battle: 0 red, 1 blue, 2 green. */
  team?: number | null;
  /** A room's game: 1 = first, shared by a tie and by a team; null until the reports agree, and for a player who left. */
  place?: number | null;
};

export type MatchHistoryItem = {
  matchId: string;
  mode: "ranked" | "unranked" | "direct" | "room" | "twos";
  /** RFC 3339. */
  createdAt: string;
  /** `ASSIGNED` (undecided, and always for Unranked and Direct), `COMPLETE`, `ABANDONED`, `TERMINATED`, `ERROR`, `ORPHANED`. */
  status: string;
  ranked: boolean;
  players: MatchHistoryPlayer[];
  /** The set's winner (ranked only). */
  winner: string | null;
  /** For example `abandoned by <uid>`, or why a set was void. */
  /** The build of the game it was played on when that is a mod of P+, mm's id (`cobalt-1.34`); absent for P+
   * (docs/design/pplus-mods.md). */
  game?: string;
  endReason: string | null;
  /** A room's game: the room's code and how it played; null for the other modes. */
  room?: {
    code: string;
    mode: RoomMode;
    /** The published ruleset it played (as it was then) and its page; null for P+'s default, custom rules and older games. */
    ruleset?: { code: string; name: string; version: number; link: string } | null;
    /** The room's best-of set it was a game of: a set's games share `id` (its first game's match id). Absent for a
     * single game, for games from before sets were recorded and from an older server. */
    set?: { id: string; bestOf: number } | null;
    /** The tournament's set the room was. Absent otherwise and from an older server. */
    tournament?: PlayedSet | null;
  } | null;
  /** A 2v2 match: its games (each player's `wins` are the ones their team won; the teams change every game).
   * Absent for the other modes, except a room's free-for-all or team battle games that Match history shows as one
   * row (its room runs): the games somebody won. */
  games?: number;
};

/** `GET /v1/me/opponents?q=`: a player the account has played with (Match history's player filter). */
export type MatchOpponent = {
  uid: string;
  displayName: string;
  connectCode: string;
} & NameTag;

/** `GET /v1/me/matches?mode=&limit=&before=`: newest first; `next` is the `before` of the next page. */
export type MatchHistoryPage = {
  matches: MatchHistoryItem[];
  next: string | null;
};

/** How a room plays: two open slots are 1v1 whatever the Teams switch says. */
export type RoomMode = "1v1" | "ffa" | "teams";

/** One public room (`GET /v1/rooms`). */
export type PublicRoom = {
  /** 4 letters, no vowels (e.g. `KFQB`). */
  code: string;
  /** The host's display name. */
  host: string;
  /** Players in the room. */
  players: number;
  /** Open slots: the most players the room takes (2-4). */
  openSlots: number;
  mode: RoomMode;
  /** `in-game` while a game is being played. */
  status: "waiting" | "in-game";
  /** Every player's display name, by slot. */
  names: string[];
  /** Every player's account, by slot (as `names`); absent from an older server. */
  uids?: string[];
  /** Every player's flag code, by slot (as `names`), when they show it beside their name; null when not. */
  countries?: (string | null)[];
  /** An open slot is empty (also during a game: the joiner waits for it to end). */
  joinable: boolean;
  /** What the room plays (common::rooms::RoomRuleset). Absent from an older server. */
  ruleset?: RoomRuleset;
  /** The name its host gave it (docs/design/rooms.md §1.4); absent: none ("alice's room"). */
  name?: string | null;
  /** Friends only (docs/design/friends.md): listed to the friends of its players. */
  friends?: boolean;
  /** Every player's primary main (character key), by slot (as `names`), when they show it beside their name;
   * null when not. Absent from an older server. */
  mains?: (string | null)[];
  /** Every player's custom main icon, by slot (as `names`); absent when nobody in the room has one. */
  mainIcons?: (string | null)[];
  /** Their hover texts, by slot (as `mainIcons`). */
  mainIconLabels?: (string | null)[];
  /** Every player's badges for the room list, by slot (as `names`); absent when nobody in the room has one. */
  badges?: NameBadge[][];
  /** Who plays on a real Wii, by slot (as `names`); absent when nobody does. */
  wii?: boolean[];
  /** The build of the game it plays, mm's id (`cobalt-1.34`); absent or empty: Project+ (docs/design/pplus-mods.md). */
  game?: string | null;
  /** That build's name ("Cobalt 1.34"). */
  gameName?: string | null;
  /**
   * The launcher's own: a lobby of a machine game shown in Home's list (docs/design/every-game.md §1), not one of
   * mm's rooms: no mode or ruleset of P+'s; a click joins it as the Games page does.
   */
  lobby?: boolean;
};

/** P+ rooms or Other Games (Brawl Mods) rooms: each has its own room name. */
export type RoomKind = "pplus" | "mods";

/** The room the player is in (`GET /v1/rooms`'s `yourRoom`), public or private. */
export type YourRoom = {
  kind: RoomKind;
  code: string;
  /** The player hosts it: only the host names it. */
  host: boolean;
  name: string | null;
};

/** A room's ruleset as the room list has it: a published one (`code`), custom rules (`basedOn`) or P+ default. */
export type RoomRuleset = {
  /** The published ruleset's code; null for P+ default or custom rules. */
  code: string | null;
  name: string;
  version: number;
  by: string;
  /** Custom rules made from a published ruleset: "NorCal Weekly v3". */
  basedOn: string | null;
  bestOf: number;
  stageChoice: StageChoice;
  /** The rest of the ruleset (absent from an older server). */
  stages?: StageLists;
  alternateStages?: boolean;
  strikes?: number[];
  bans?: number;
  dsr?: boolean;
  /** Custom rules' match rules: with the fields above the whole ruleset, shown on a click on "Custom". Absent from an
   * older server, for P+ default and for a published ruleset (looked up by its `code`). */
  rules?: MatchRules;
};

/**
 * `GET /v1/rooms`: players online (games running and logged in), the public rooms, the queues and
 * the players in their matches.
 */
/** Searches or players in matches per queue (`GET /v1/rooms`). */
export type QueueCounts = { unranked: number; ranked: number; twos?: number };

export type RoomList = {
  online: number;
  /** Joinable first, then waiting before in game, then fuller first. */
  rooms: PublicRoom[];
  /** Players searching Unranked, Ranked and 2v2 (only 2v2's shown under its Home Play button since 2026-11-09). Absent from an older server; `twos` from one before 2v2. */
  queues?: { unranked: number; ranked: number; twos?: number };
  /** Players in an Unranked, a Ranked and a 2v2 match (only 2v2's shown since 2026-11-09). Absent from an older server. */
  playing?: { unranked: number; ranked: number; twos?: number };
  /**
   * How long a search waits now (docs/design/launcher-redesign.md §7): the median wait in seconds of the
   * current UTC hour of the day over the last 14 days (`pp-admin stats`' ETA). null: "10+ min" (most
   * searches that hour gave up, the median is 10 minutes or more, or under 5 searches). Absent from an
   * older server.
   */
  queueEta?: { unranked: number | null; ranked: number | null };
  /** Each game's searches and players in matches, by mm's id (`pplus` for Project+; docs/design/every-game.md).
   * Absent from an older server. */
  byGame?: Record<string, { queues: QueueCounts; playing: QueueCounts }>;
  /** The modes each game of mm's games table plays now, by its id (`pplus` for Project+): the table's `modes` are
   * each game's switch (docs/design/every-game.md). Absent from an older server. */
  gameModes?: Record<string, string[]>;
  updatedAt: string;
  /** Public Brawl Mods rooms (docs/design/brawl-mods.md §5), fuller first. Absent from an older server. */
  modRooms?: PublicModRoom[];
  /** The room the player is in; absent when in none (or from an older server). */
  yourRoom?: YourRoom | null;
  /** The live games' count (Spectate's sidebar badge): only from the social stream's room list feed (social/feeds.ts). */
  liveGames?: number;
};

/** A public Brawl Mods room: its build, its host and how full it is. */
export type PublicModRoom = {
  code: string;
  /** With its parts from a launcher that sends them (docs/design/brawl-mods.md §6.5), and the names
   * of the host's codes (docs/design/room-codes.md). */
  build: {
    hash: string;
    name: string;
    disc?: string;
    discLabel?: string;
    sd?: string;
    codes?: string[];
    /** Each code's key (docs/design/room-lobby.md). */
    codeKeys?: string[];
    /** The key of the save a lobby's game starts from (docs/design/room-lobby.md); absent: none. */
    save?: string;
  };
  hostName: string;
  /** The host's account; absent from an older server. */
  hostUid?: string;
  /** The host's flag code when they show it beside their name. */
  hostCountry?: string | null;
  /** The host's badges for the room list. */
  hostBadges?: NameBadge[];
  players: number;
  /** Open slots (the room's size). */
  open: number;
  /** Its players' names in slot order, the host's among them. Absent from an older server. */
  playerNames?: string[];
  /** The name its host gave it; absent: none. */
  name?: string | null;
  /** Its game runs (joining loads the host's); false: a lobby waiting for its start. Absent: an older server. */
  started?: boolean;
};

/** A published ruleset (docs/rulesets-protocol.md §3). */
export type RulesetView = {
  code: string;
  /** With `version` and `by` (the publisher) filled. */
  ruleset: Ruleset;
  hash: string;
  createdAt: string;
  /** The newest later version that is not hidden. */
  newer: { code: string; version: number } | null;
  /** `https://brawlonline.net/r/<code>`: the page to share. */
  link: string;
  /** Only in the account's own lists. */
  hidden?: boolean;
  /** Games played with this version (each game of a set; a game without one that lasted 30 s). */
  games: number;
};

/** An unpublished ruleset of the account's. */
export type RulesetDraft = {
  id: string;
  /** The published version it edits. */
  basedOn: string | null;
  ruleset: Ruleset;
  /** Why it can't be published yet, or null. */
  problem: string | null;
  createdAt: string;
  updatedAt: string;
};

/** `GET /v1/rulesets`: a page of the public list (most played first, then newest); `next` is the cursor of the page after it. */
export type RulesetPage = { rulesets: RulesetView[]; next: string | null };

/** `GET /v1/me/rulesets`. */
export type MyRulesets = { drafts: RulesetDraft[]; published: RulesetView[] };

/** `GET /v1/me/rulesets/recent`: newest first. */
export type RecentRuleset = RulesetView & { usedAt: string };

/** `POST /v1/rulesets`: a draft, or a ruleset (and the published version it edits). */
export type PublishRulesetRequest = { draftId: string } | { ruleset: Ruleset; basedOn?: string | null };

/** `POST`/`PUT /v1/me/ruleset-drafts`. */
export type RulesetDraftRequest = { ruleset: Ruleset; basedOn?: string | null };

export type SignUpRequest = {
  email: string;
  password: string;
  displayName: string;
};

/** `POST /v1/bug-reports` (the launcher's bug button). */
export type BugReportRequest = { description: string; launcherVersion: string; platform: string };

/** Its answer: the report's id and the one-time token for its logs zip. */
export type BugReportCreated = { id: number; uploadToken: string };

/** What a bug report got to the server: its id, and whether the logs zip went too (else why not). */
export type BugReportSent = { id: number; logsSent: boolean; logsError?: string };

/** Error body: `{"error": {"code": "...", "message": "..."}}`. */
export type AccountsErrorBody = { code: string; message: string; status?: number; retryAfter?: number };

/**
 * Results cross the IPC boundary as values, not thrown errors, so the page
 * can show the server's message without the "Error invoking remote method" prefix of a failed call.
 */
export type AccountsResult<T> = { ok: true; value: T } | { ok: false; error: AccountsErrorBody };

/** The page's API of the accounts module, `window.launcher.accounts` (main/preload.ts). */
/** The newest published launcher changelog (`GET /v1/changelogs/latest`, docs/design/changelog.md). */
export type LatestChangelog = {
  id: number;
  /** The blog's renderer's HTML; its images and videos are on the accounts server, relative (`/blog/media/...`). */
  html: string;
  /** ISO time it was published. */
  publishedAt: string;
  /** Staging only (the agent board's "show on staging"): shown at every start of a test-mode launcher. */
  everyStart?: boolean;
  /** `emissary`: EmissaryRecomp's patch notes (only asked for with `emissary`); absent from an older server. */
  product?: "launcher" | "emissary";
  /** An EmissaryRecomp one's release (`v0.7.2`). */
  version?: string;
  /**
   * The Brawl Online players it mentions (the agent board's `@`), as their names show: each goes in place of its
   * `<span class="mention" data-uid>` in `html`. Absent from an older server, and when it mentions nobody.
   */
  mentions?: ChangelogMention[];
};

/** A player a changelog mentions. */
export type ChangelogMention = NameTag & { uid: string; displayName: string; connectCode: string };

/** A page of the changelog feed (`GET /v1/changelogs`): newest first; `next` is the `after` of the page after. */
export type ChangelogPage = { changelogs: LatestChangelog[]; next: string | null };

/**
 * `GET /v1/changelogs`: `before` (ISO) leaves out the launcher's published after it; ignored with `after`. `emissary`:
 * EmissaryRecomp's patch notes too (Play plays with it), whatever `before` says.
 */
export type ChangelogPageQuery = { limit?: number; before?: string; after?: string; emissary?: 1 };

export interface AccountsApi {
  /** Creates the account, stores its session and returns the user. */
  signUp(req: SignUpRequest): Promise<AccountsMe>;
  /** Logs in, stores the session and returns the user. */
  login(email: string, password: string): Promise<AccountsMe>;
  /** Ends the stored session for this account (best effort) and forgets it. */
  logout(uid: string): Promise<void>;
  /** True if a session token is stored for this account. */
  hasSession(uid: string): Promise<boolean>;
  me(uid: string): Promise<AccountsMe>;
  resendVerificationEmail(uid: string): Promise<void>;
  /** A new email for an account that has not verified its own (the verify step's "Wrong email?"). */
  changeEmail(uid: string, email: string): Promise<AccountsMe>;
  requestPasswordReset(email: string): Promise<void>;
  initNetplay(uid: string, codeStart: string): Promise<AccountsMe>;
  rename(uid: string, displayName: string): Promise<AccountsMe>;
  /** `game`: a mod's Ranked (mm's id), P+'s without it; also on profile and the leaderboards. */
  publicUser(uid: string, game?: string): Promise<AccountsPublicUser>;
  /** A player's public profile by uid or connect code. */
  profile(id: string, game?: string): Promise<PlayerProfile>;
  /** Changes this account's mains, country and social media accounts; resolves to the new profile. */
  updateProfile(uid: string, update: ProfileUpdate): Promise<PlayerProfile>;
  /** Settings from the server (public): whether the header shows the tournaments trophy. */
  launcherSettings(): Promise<LauncherSettings>;
  /** The cooldown popup this account still has to see, or null. */
  cooldownNotice(uid: string): Promise<CooldownNotice | null>;
  /** The popup was answered (a bug report sent, or closed): it does not come back. */
  dismissCooldownNotice(uid: string): Promise<void>;
  /** This account's Twitch connection and its profile's typed Twitch handle. */
  twitchLink(uid: string): Promise<TwitchLink>;
  /** The Twitch sign-in address that connects this account (opened in the browser). */
  twitchConnect(uid: string): Promise<{ url: string }>;
  /** Disconnects this account's Twitch account. */
  twitchDisconnect(uid: string): Promise<void>;
  /** The live streams of players playing Brawl Online, most viewers first. */
  twitchStreams(uid: string): Promise<TwitchStream[]>;
  /** This account's Discord connection. */
  discordLink(uid: string): Promise<DiscordLink>;
  /** The Discord sign-in address that connects this account (opened in the browser). */
  discordConnect(uid: string): Promise<{ url: string }>;
  /** Disconnects this account's Discord account. */
  discordDisconnect(uid: string): Promise<void>;
  /** One leaderboard page (public); `q` searches names and connect codes. */
  leaderboard(query: {
    limit?: number;
    after?: string;
    from?: number;
    q?: string;
    game?: string;
  }): Promise<LeaderboardPage>;
  /** Players this account has played with whose name or code contains `q` (Match history's player filter). */
  opponents(uid: string, q: string): Promise<MatchOpponent[]>;
  /** The leaderboard rows of this account and its friends (positions on the whole leaderboard), best first. */
  friendsLeaderboard(uid: string, game?: string): Promise<LeaderboardPage>;
  /** Every rank of a game's Ranked with its floor and the placed players holding it (public). */
  rankCounts(game?: string): Promise<RankCounts>;
  /** One page of this account's match history; `opponent` (comma-separated uids): only the matches all of them played
   * in; `matches` (comma-separated match ids): only these and the other games of their room sets. */
  matchHistory(
    uid: string,
    query: { mode: MatchHistoryFilter; limit?: number; before?: string; opponent?: string; matches?: string },
  ): Promise<MatchHistoryPage>;
  /** Players online and the public rooms. */
  rooms(uid: string): Promise<RoomList>;
  /** Names the rooms of this kind the player hosts (null: no name); what was stored comes back
   * (a slur is replaced by a kind name). */
  setRoomName(uid: string, kind: RoomKind, name: string | null): Promise<string | null>;
  /** A search of several games from the launcher (docs/design/every-game.md): `games` are mm's ids. */
  startSearch(uid: string, mode: "unranked" | "ranked", games: string[]): Promise<void>;
  /** Ends the search, and its pair if that still holds on mm (a cancel, or a hand-off that failed). */
  cancelSearch(uid: string): Promise<void>;
  searchStatus(uid: string): Promise<LauncherSearchStatus>;
  /** Admin accounts only (`/v1/admin/...`; anyone else gets 403 `not_admin`). Accounts with a code: the
   * most recently seen, or those whose name or code contains `q`. */
  adminPlayers(uid: string, q?: string): Promise<AdminPlayer[]>;
  adminUser(uid: string, target: string): Promise<AdminUser>;
  adminSetMuted(uid: string, target: string, muted: boolean): Promise<AdminUser>;
  adminSetBanned(uid: string, target: string, banned: boolean): Promise<AdminUser>;
  /** 409 `code_taken` for another account's code. */
  adminUpdateUser(uid: string, target: string, update: AdminUserUpdate): Promise<AdminUser>;
  adminCodeOwner(uid: string, code: string): Promise<AdminCodeOwner>;
  /** Renames an open room (P+ or Other Games) as its host would; what was stored comes back. */
  adminRenameRoom(uid: string, code: string, name: string | null): Promise<string | null>;
  /** The mods on our own server (docs/design/own-mods.md), the hidden ones too: an admin's. */
  adminMods(uid: string): Promise<OwnMod[]>;
  /** Puts a mod there (`id` null), or changes what `edit` has of it. */
  adminSaveMod(uid: string, id: number | null, edit: OwnModEdit): Promise<OwnMod>;
  adminDeleteMod(uid: string, id: number): Promise<void>;
  /** Puts a file of this machine there, a mod's or a picture, for `adminSaveMod` to name. */
  adminUploadModFile(uid: string, path: string): Promise<StoredModFile>;
  /** Any call of the tournaments API (docs/design/tournaments.md §16, §17), under `/v1/tournaments` or
   * `/v1/admin/tournaments`; `uid` null reads without a session. The shapes are `@accounts/tournament_types`. */
  tournament<T>(
    uid: string | null,
    method: "GET" | "POST" | "PUT" | "DELETE",
    path: string,
    body?: unknown,
  ): Promise<T>;
  /** The Other Games room with this exact code, private ones too (`GET /v1/mod-rooms/{code}`): 404 `unknown_room`
   * when no room has it, `pplus_room` when it is a P+ room's (bug report #767). */
  modRoom(uid: string, code: string): Promise<PublicModRoom>;
  /** A published ruleset by code (public). */
  ruleset(code: string): Promise<RulesetView>;
  /** The newest published launcher changelog (public); null when there is none. */
  latestChangelog(): Promise<LatestChangelog | null>;
  /** A page of every published changelog, newest first (public); staging's every-start one leads the first. */
  changelogs(query: ChangelogPageQuery): Promise<ChangelogPage>;
  /** A page of the public list (`q` searches the name, publisher and code). */
  browseRulesets(query: { q?: string; game?: string; limit?: number; after?: string }): Promise<RulesetPage>;
  myRulesets(uid: string): Promise<MyRulesets>;
  recentRulesets(uid: string): Promise<RecentRuleset[]>;
  publishRuleset(uid: string, req: PublishRulesetRequest): Promise<RulesetView>;
  setRulesetHidden(uid: string, code: string, hidden: boolean): Promise<void>;
  createRulesetDraft(uid: string, req: RulesetDraftRequest): Promise<RulesetDraft>;
  updateRulesetDraft(uid: string, id: string, req: RulesetDraftRequest): Promise<RulesetDraft>;
  deleteRulesetDraft(uid: string, id: string): Promise<void>;
  /** The remembered ruleset (null: P+ default). */
  rememberedRuleset(uid: string): Promise<RulesetView | null>;
  setRememberedRuleset(uid: string, code: string | null): Promise<RulesetView | null>;
  /** The resolved service URLs (for display and links). */
  getServiceUrls(): Promise<ServiceUrls>;
}

/** Thrown in the renderer for a failed accounts call; `message` is the server's text. */
export class AccountsError extends Error {
  /** `retryAfter`: seconds to wait, from a 429's `Retry-After`. */
  constructor(readonly code: string, message: string, readonly status?: number, readonly retryAfter?: number) {
    super(message);
    this.name = "AccountsError";
  }
}

/** Codes that mean the stored session is gone and the user has to log in again. */
export const SESSION_EXPIRED_CODES = new Set(["unauthorized", "no_session"]);

/** A mod on our own server, as an admin sees it (accounts' own_mods.rs). */
export type OwnMod = {
  id: number;
  /** gmCharacterKind. */
  fighter: number;
  name: string;
  author: string;
  /** The author's own page, or "". */
  authorPage: string;
  description: string;
  /** One a line: a name, or "name: what they did". */
  credits: string;
  nsfw: boolean;
  /** Only admins see it. */
  hidden: boolean;
  /** An admin took the Verified mark away. */
  unverified: boolean;
  /** What the check found in its file. */
  costumes: number;
  online: number;
  offline: number;
  /** The file's stored name, the name it was uploaded under, and its size. */
  file: string;
  fileName: string;
  fileBytes: number;
  /** Stored names, the first one first. */
  pictures: string[];
  downloads: number;
  /** Seconds since 1970, as the next two. */
  addedAt: number;
  refreshedAt: number;
  updatedAt: number;
};

/** What changes of a mod; a new one needs its name, fighter and file. */
export type OwnModEdit = Partial<
  Pick<
    OwnMod,
    | "fighter"
    | "name"
    | "author"
    | "authorPage"
    | "description"
    | "credits"
    | "nsfw"
    | "hidden"
    | "unverified"
    | "pictures"
  >
> & { file?: { stored: string; name: string; costumes: number; online: number; offline: number } };

export type StoredModFile = { name: string; bytes: number; picture: boolean };
