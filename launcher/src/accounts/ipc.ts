import type { ServiceUrls } from "@common/product";
import type { LauncherSearchStatus } from "@social/types";
import { _, makeEndpoint } from "utils/ipc";

import type {
  AccountsMe,
  AccountsPublicUser,
  AccountsResult,
  AdminCodeOwner,
  AdminPlayer,
  AdminUser,
  AdminUserUpdate,
  ChangelogPage,
  ChangelogPageQuery,
  CooldownNotice,
  DiscordLink,
  LatestChangelog,
  LauncherSettings,
  LeaderboardPage,
  MatchHistoryFilter,
  MatchHistoryPage,
  MatchOpponent,
  MyRulesets,
  OwnMod,
  OwnModEdit,
  PlayerProfile,
  ProfileUpdate,
  PublicModRoom,
  PublishRulesetRequest,
  RankCounts,
  RecentRuleset,
  RoomKind,
  RoomList,
  RulesetDraft,
  RulesetDraftRequest,
  RulesetPage,
  RulesetView,
  SignUpRequest,
  StoredModFile,
  TwitchLink,
  TwitchStream,
} from "./types";

type R<T> = AccountsResult<T>;

export const ipc_accountsSignUp = makeEndpoint.main("accounts_signUp", <{ req: SignUpRequest }>_, <R<AccountsMe>>_);

export const ipc_accountsLogin = makeEndpoint.main(
  "accounts_login",
  <{ email: string; password: string }>_,
  <R<AccountsMe>>_,
);

export const ipc_accountsLogout = makeEndpoint.main("accounts_logout", <{ uid: string }>_, <R<null>>_);

export const ipc_accountsHasSession = makeEndpoint.main("accounts_hasSession", <{ uid: string }>_, <R<boolean>>_);

export const ipc_accountsMe = makeEndpoint.main("accounts_me", <{ uid: string }>_, <R<AccountsMe>>_);

export const ipc_accountsResendVerification = makeEndpoint.main(
  "accounts_resendVerification",
  <{ uid: string }>_,
  <R<null>>_,
);

export const ipc_accountsChangeEmail = makeEndpoint.main(
  "accounts_changeEmail",
  <{ uid: string; email: string }>_,
  <R<AccountsMe>>_,
);

export const ipc_accountsRequestPasswordReset = makeEndpoint.main(
  "accounts_requestPasswordReset",
  <{ email: string }>_,
  <R<null>>_,
);

export const ipc_accountsInitNetplay = makeEndpoint.main(
  "accounts_initNetplay",
  <{ uid: string; codeStart: string }>_,
  <R<AccountsMe>>_,
);

export const ipc_accountsRename = makeEndpoint.main(
  "accounts_rename",
  <{ uid: string; displayName: string }>_,
  <R<AccountsMe>>_,
);

export const ipc_accountsPublicUser = makeEndpoint.main(
  "accounts_publicUser",
  <{ uid: string; game?: string }>_,
  <R<AccountsPublicUser>>_,
);

export const ipc_accountsProfile = makeEndpoint.main(
  "accounts_profile",
  <{ id: string; game?: string }>_,
  <R<PlayerProfile>>_,
);

export const ipc_accountsUpdateProfile = makeEndpoint.main(
  "accounts_updateProfile",
  <{ uid: string; update: ProfileUpdate }>_,
  <R<PlayerProfile>>_,
);

export const ipc_accountsCooldownNotice = makeEndpoint.main(
  "accounts_cooldownNotice",
  <{ uid: string }>_,
  <R<CooldownNotice | null>>_,
);

export const ipc_accountsDismissCooldownNotice = makeEndpoint.main(
  "accounts_dismissCooldownNotice",
  <{ uid: string }>_,
  <R<void>>_,
);

export const ipc_accountsTwitchLink = makeEndpoint.main("accounts_twitchLink", <{ uid: string }>_, <R<TwitchLink>>_);

export const ipc_accountsTwitchConnect = makeEndpoint.main(
  "accounts_twitchConnect",
  <{ uid: string }>_,
  <R<{ url: string }>>_,
);

export const ipc_accountsTwitchDisconnect = makeEndpoint.main(
  "accounts_twitchDisconnect",
  <{ uid: string }>_,
  <R<void>>_,
);

export const ipc_accountsDiscordLink = makeEndpoint.main("accounts_discordLink", <{ uid: string }>_, <R<DiscordLink>>_);

export const ipc_accountsDiscordConnect = makeEndpoint.main(
  "accounts_discordConnect",
  <{ uid: string }>_,
  <R<{ url: string }>>_,
);

export const ipc_accountsDiscordDisconnect = makeEndpoint.main(
  "accounts_discordDisconnect",
  <{ uid: string }>_,
  <R<void>>_,
);

export const ipc_accountsTwitchStreams = makeEndpoint.main(
  "accounts_twitchStreams",
  <{ uid: string }>_,
  <R<TwitchStream[]>>_,
);

export const ipc_accountsLauncherSettings = makeEndpoint.main(
  "accounts_launcherSettings",
  <Record<never, never>>_,
  <R<LauncherSettings>>_,
);

export const ipc_accountsLeaderboard = makeEndpoint.main(
  "accounts_leaderboard",
  <{ limit?: number; after?: string; from?: number; q?: string; game?: string }>_,
  <R<LeaderboardPage>>_,
);

export const ipc_accountsOpponents = makeEndpoint.main(
  "accounts_opponents",
  <{ uid: string; q: string }>_,
  <R<MatchOpponent[]>>_,
);

export const ipc_accountsFriendsLeaderboard = makeEndpoint.main(
  "accounts_friendsLeaderboard",
  <{ uid: string; game?: string }>_,
  <R<LeaderboardPage>>_,
);

export const ipc_accountsRankCounts = makeEndpoint.main("accounts_rankCounts", <{ game?: string }>_, <R<RankCounts>>_);

export const ipc_accountsMatchHistory = makeEndpoint.main(
  "accounts_matchHistory",
  <{ uid: string; mode: MatchHistoryFilter; limit?: number; before?: string; opponent?: string; matches?: string }>_,
  <R<MatchHistoryPage>>_,
);

export const ipc_accountsRooms = makeEndpoint.main("accounts_rooms", <{ uid: string }>_, <R<RoomList>>_);

export const ipc_accountsStartSearch = makeEndpoint.main(
  "accounts_startSearch",
  <{ uid: string; mode: "unranked" | "ranked"; games: string[] }>_,
  <R<void>>_,
);

export const ipc_accountsCancelSearch = makeEndpoint.main("accounts_cancelSearch", <{ uid: string }>_, <R<void>>_);

export const ipc_accountsSearchStatus = makeEndpoint.main(
  "accounts_searchStatus",
  <{ uid: string }>_,
  <R<LauncherSearchStatus>>_,
);

export const ipc_accountsSetRoomName = makeEndpoint.main(
  "accounts_setRoomName",
  <{ uid: string; kind: RoomKind; name: string | null }>_,
  <R<string | null>>_,
);

export const ipc_accountsAdminPlayers = makeEndpoint.main(
  "accounts_adminPlayers",
  <{ uid: string; q?: string }>_,
  <R<AdminPlayer[]>>_,
);

export const ipc_accountsAdminUser = makeEndpoint.main(
  "accounts_adminUser",
  <{ uid: string; target: string }>_,
  <R<AdminUser>>_,
);

export const ipc_accountsAdminSetMuted = makeEndpoint.main(
  "accounts_adminSetMuted",
  <{ uid: string; target: string; muted: boolean }>_,
  <R<AdminUser>>_,
);

export const ipc_accountsAdminSetBanned = makeEndpoint.main(
  "accounts_adminSetBanned",
  <{ uid: string; target: string; banned: boolean }>_,
  <R<AdminUser>>_,
);

export const ipc_accountsAdminUpdateUser = makeEndpoint.main(
  "accounts_adminUpdateUser",
  <{ uid: string; target: string; update: AdminUserUpdate }>_,
  <R<AdminUser>>_,
);

export const ipc_accountsAdminCodeOwner = makeEndpoint.main(
  "accounts_adminCodeOwner",
  <{ uid: string; code: string }>_,
  <R<AdminCodeOwner>>_,
);

export const ipc_accountsAdminRenameRoom = makeEndpoint.main(
  "accounts_adminRenameRoom",
  <{ uid: string; code: string; name: string | null }>_,
  <R<string | null>>_,
);

export const ipc_accountsAdminMods = makeEndpoint.main(
  "accounts_adminMods",
  <{ uid: string }>_,
  <R<{ mods: OwnMod[] }>>_,
);

export const ipc_accountsAdminSaveMod = makeEndpoint.main(
  "accounts_adminSaveMod",
  <{ uid: string; id: number | null; edit: OwnModEdit }>_,
  <R<OwnMod>>_,
);

export const ipc_accountsAdminDeleteMod = makeEndpoint.main(
  "accounts_adminDeleteMod",
  <{ uid: string; id: number }>_,
  <R<void>>_,
);

export const ipc_accountsAdminUploadModFile = makeEndpoint.main(
  "accounts_adminUploadModFile",
  <{ uid: string; path: string }>_,
  <R<StoredModFile>>_,
);

export const ipc_accountsTournament = makeEndpoint.main(
  "accounts_tournament",
  <{ uid: string | null; method: "GET" | "POST" | "PUT" | "DELETE"; path: string; body?: unknown }>_,
  <R<unknown>>_,
);

export const ipc_accountsModRoom = makeEndpoint.main(
  "accounts_modRoom",
  <{ uid: string; code: string }>_,
  <R<PublicModRoom>>_,
);

export const ipc_accountsRuleset = makeEndpoint.main("accounts_ruleset", <{ code: string }>_, <R<RulesetView>>_);

export const ipc_accountsLatestChangelog = makeEndpoint.main(
  "accounts_latestChangelog",
  <Record<never, never>>_,
  <R<LatestChangelog | null>>_,
);

export const ipc_accountsChangelogs = makeEndpoint.main(
  "accounts_changelogs",
  <ChangelogPageQuery>_,
  <R<ChangelogPage>>_,
);

export const ipc_accountsBrowseRulesets = makeEndpoint.main(
  "accounts_browseRulesets",
  <{ q?: string; game?: string; limit?: number; after?: string }>_,
  <R<RulesetPage>>_,
);

export const ipc_accountsMyRulesets = makeEndpoint.main("accounts_myRulesets", <{ uid: string }>_, <R<MyRulesets>>_);

export const ipc_accountsRecentRulesets = makeEndpoint.main(
  "accounts_recentRulesets",
  <{ uid: string }>_,
  <R<RecentRuleset[]>>_,
);

export const ipc_accountsPublishRuleset = makeEndpoint.main(
  "accounts_publishRuleset",
  <{ uid: string; req: PublishRulesetRequest }>_,
  <R<RulesetView>>_,
);

export const ipc_accountsSetRulesetHidden = makeEndpoint.main(
  "accounts_setRulesetHidden",
  <{ uid: string; code: string; hidden: boolean }>_,
  <R<null>>_,
);

export const ipc_accountsCreateRulesetDraft = makeEndpoint.main(
  "accounts_createRulesetDraft",
  <{ uid: string; req: RulesetDraftRequest }>_,
  <R<RulesetDraft>>_,
);

export const ipc_accountsUpdateRulesetDraft = makeEndpoint.main(
  "accounts_updateRulesetDraft",
  <{ uid: string; id: string; req: RulesetDraftRequest }>_,
  <R<RulesetDraft>>_,
);

export const ipc_accountsDeleteRulesetDraft = makeEndpoint.main(
  "accounts_deleteRulesetDraft",
  <{ uid: string; id: string }>_,
  <R<null>>_,
);

export const ipc_accountsRememberedRuleset = makeEndpoint.main(
  "accounts_rememberedRuleset",
  <{ uid: string }>_,
  <R<RulesetView | null>>_,
);

export const ipc_accountsSetRememberedRuleset = makeEndpoint.main(
  "accounts_setRememberedRuleset",
  <{ uid: string; code: string | null }>_,
  <R<RulesetView | null>>_,
);

export const ipc_accountsServiceUrls = makeEndpoint.main(
  "accounts_serviceUrls",
  <Record<never, never>>_,
  <ServiceUrls>_,
);
