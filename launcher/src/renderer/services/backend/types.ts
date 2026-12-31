import type {
  AccountsMe,
  AdminCodeOwner,
  AdminPlayer,
  AdminUser,
  AdminUserUpdate,
  CooldownNotice,
  DiscordLink,
  LeaderboardPage,
  MatchHistoryFilter,
  MatchHistoryPage,
  MatchOpponent,
  MyRulesets,
  PlayerProfile,
  ProfileUpdate,
  PublishRulesetRequest,
  Rank,
  RankCounts,
  RecentRuleset,
  RoomKind,
  RoomList,
  RulesetDraft,
  RulesetDraftRequest,
  RulesetPage,
  RulesetView,
  TwitchLink,
  TwitchStream,
} from "@accounts/types";
import type { PlayKey } from "@dolphin/types";
import type { LauncherSearchStatus } from "@social/types";

export type {
  AdminCodeOwner,
  AdminPlayer,
  AdminUser,
  AdminUserUpdate,
  DiscordLink,
  LeaderboardEntry,
  LeaderboardPage,
  MatchHistoryFilter,
  MatchHistoryItem,
  MatchHistoryPage,
  MatchHistoryPlayer,
  MatchOpponent,
  MyRulesets,
  NameTag,
  PlayerProfile,
  ProfileRanked,
  ProfileSocial,
  ProfileUpdate,
  PublicModRoom,
  PublicRoom,
  PublishRulesetRequest,
  Rank,
  RankCount,
  RankCounts,
  RankTier,
  RecentRuleset,
  RoomKind,
  RoomList,
  RoomMode,
  RoomRuleset,
  Ruleset,
  RulesetDraft,
  RulesetDraftRequest,
  RulesetPage,
  RulesetView,
  SocialPlatform,
  TwitchLink,
  TwitchStream,
  YourRoom,
} from "@accounts/types";

/** The ranked rating: an Elo number on Slippi's scale (server/crates/common/src/ranked.rs), and the rank
 * it gives (docs/design/ranked-tiers.md). */
export type RankedProfile = {
  rating: number;
  /** Rated ranked sets (Slippi's `ratingUpdateCount`). */
  setsPlayed: number;
  /** 1-based leaderboard position; null before the first rated set (or from an older server). */
  position?: number | null;
  /** Players on the leaderboard. */
  rankedPlayers?: number;
  /** The rank held; null while placing (or from an older server). */
  rank?: Rank | null;
  /** Rated sets left before the rank shows; 0 once placed. */
  setsToPlace?: number;
  /** Ranked sets won and lost (the leaderboard's W-L); absent from an older server. */
  wins?: number;
  losses?: number;
};

export type UserData = {
  playKey?: PlayKey;
  rankedNetplayProfile?: RankedProfile;
  /** An admin account (`users.role = 'admin'`): the launcher's admin tools show. The server checks it again on
   * every admin call. */
  admin?: boolean;
};

export interface BackendService {
  validateUserId(userId: string): Promise<{ displayName: string; connectCode: string }>;
  /** `account`: the record the start's session restore just got (takeRestoredUser), not asked for again. */
  fetchUserData(options?: { account?: AccountsMe }): Promise<UserData | undefined>;
  /** `game`: a mod's Ranked (mm's id; common/online_games.ts), P+'s without it (also below). */
  fetchRankedNetplayProfile(userId: string, game?: string): Promise<RankedProfile | undefined>;
  /** A player's public profile (docs/design/profiles.md) by uid or connect code; anyone's, no login needed. */
  fetchProfile(id: string, game?: string): Promise<PlayerProfile>;
  /** Changes the logged-in player's mains, country and social media accounts (docs/design/profiles.md). */
  updateProfile(update: ProfileUpdate): Promise<PlayerProfile>;
  /** The page the header's gold trophy opens, or null for no trophy: the server's `TOURNAMENTS_URL`
   * (docs/trophy-button.md). No login needed. */
  fetchTournamentsUrl(): Promise<string | null>;
  /** The cooldown popup the logged-in player still has to see (card 1012), or null. */
  fetchCooldownNotice(): Promise<CooldownNotice | null>;
  /** The logged-in player sent the bug report or closed that popup. */
  dismissCooldownNotice(): Promise<void>;
  /** The logged-in player's Twitch connection (docs/design/twitch-live.md). */
  fetchTwitchLink(): Promise<TwitchLink>;
  /** The Twitch sign-in address that connects the logged-in player's Twitch account. */
  twitchConnectUrl(): Promise<string>;
  /** Disconnects the logged-in player's Twitch account. */
  disconnectTwitch(): Promise<void>;
  /** The logged-in player's Discord connection (docs/design/coins-backend.md). */
  fetchDiscordLink(): Promise<DiscordLink>;
  /** The Discord sign-in address that connects the logged-in player's Discord account. */
  discordConnectUrl(): Promise<string>;
  /** Disconnects the logged-in player's Discord account. */
  disconnectDiscord(): Promise<void>;
  /** The live streams of players playing Brawl Online, most viewers first. */
  fetchTwitchStreams(): Promise<TwitchStream[]>;
  /**
   * One leaderboard page; `after` is the previous page's `next`. With `search`, only the players whose
   * name or connect code contains it. {@link fetchLeaderboardFrom}: the `limit` rows (at most
   * 100) from a position (from 1) on.
   */
  fetchLeaderboard(after?: string, search?: string, game?: string): Promise<LeaderboardPage>;
  fetchLeaderboardFrom(from: number, limit: number, game?: string): Promise<LeaderboardPage>;
  /**
   * One page of the logged-in player's matches, newest first; `before` is the previous page's `next`. With `matches`
   * (match ids), only these and the other games of their room sets.
   */
  fetchMatchHistory(
    mode: MatchHistoryFilter,
    before?: string,
    options?: { opponent?: string; limit?: number; matches?: readonly string[] },
  ): Promise<MatchHistoryPage>;
  /** Players the logged-in player has played with whose name or code contains `q` (Match history's filter). */
  fetchOpponents(q: string): Promise<MatchOpponent[]>;
  /** The logged-in player's and their friends' leaderboard rows (the leaderboard's Friends filter). */
  fetchFriendsLeaderboard(game?: string): Promise<LeaderboardPage>;
  /** Every rank of a game's Ranked (Project+'s without `game`) with its floor and the placed players holding it. */
  fetchRankCounts(game?: string): Promise<RankCounts>;
  /** Players online and the public rooms (Home > Overview); needs a login. */
  fetchRooms(): Promise<RoomList>;
  /** Names the rooms of this kind the player hosts, the one they host now too (null: no name;
   * docs/design/rooms.md §1.4). Resolves to what was stored: a slur comes back as a kind name. */
  setRoomName(kind: RoomKind, name: string | null): Promise<string | null>;
  /** A search of several games from the launcher (docs/design/every-game.md): `games` are mm's ids. */
  startSearch(mode: "unranked" | "ranked", games: string[]): Promise<void>;
  /** Ends the search, and its pair if that still holds on mm (a cancel, or a hand-off that failed). */
  cancelSearch(): Promise<void>;
  /** The search as the server has it: a match or an end the social stream missed. */
  searchStatus(): Promise<LauncherSearchStatus>;
  /** Admin accounts only (the server refuses anyone else): accounts with a connect code, the most recently seen
   * or those whose name or code contains `q`. */
  adminPlayers(q?: string): Promise<AdminPlayer[]>;
  adminUser(uid: string): Promise<AdminUser>;
  adminSetMuted(uid: string, muted: boolean): Promise<AdminUser>;
  adminSetBanned(uid: string, banned: boolean): Promise<AdminUser>;
  /** Renames the account, changes its connect code and locks its name; refused (`code_taken`) for a code another
   * account has. */
  adminUpdateUser(uid: string, update: AdminUserUpdate): Promise<AdminUser>;
  adminCodeOwner(code: string): Promise<AdminCodeOwner>;
  /** Renames any open room as its host would; resolves to what was stored. */
  adminRenameRoom(code: string, name: string | null): Promise<string | null>;
  /** Whether this room code is an Other Games room's, private ones too (bug report #767: P+ and Other Games room codes
   * typed in each other's room code box); false when no room has it or a P+ room does. */
  isOtherGamesRoom(code: string): Promise<boolean>;
  /** A published ruleset by code (anyone's; docs/rulesets-protocol.md). */
  fetchRuleset(code: string): Promise<RulesetView>;
  /** A page of the public list, newest first; `q` searches the name, publisher and code. */
  /** The public list; `game`: one game's (mm's id, `pplus` for Project+'s), else every game's. */
  fetchPublicRulesets(q: string, after?: string, game?: string): Promise<RulesetPage>;
  /** The logged-in account's drafts and published rulesets. */
  fetchMyRulesets(): Promise<MyRulesets>;
  /** The rulesets the account used lately, newest first. */
  fetchRecentRulesets(): Promise<RecentRuleset[]>;
  publishRuleset(req: PublishRulesetRequest): Promise<RulesetView>;
  setRulesetHidden(code: string, hidden: boolean): Promise<void>;
  /** Saves a draft: a new one without `id`, else replaces it. */
  saveRulesetDraft(req: RulesetDraftRequest, id?: string): Promise<RulesetDraft>;
  deleteRulesetDraft(id: string): Promise<void>;
  /** The remembered ruleset (Home's ruleset box and in-game Create Room); null: P+ default. */
  fetchRememberedRuleset(): Promise<RulesetView | null>;
  setRememberedRuleset(code: string | null): Promise<RulesetView | null>;
  assertPlayKey(playKey: PlayKey): Promise<void>;
  deletePlayKey(): Promise<void>;
  changeDisplayName(name: string): Promise<void>;
  initializeNetplay(codeStart: string): Promise<void>;
}
