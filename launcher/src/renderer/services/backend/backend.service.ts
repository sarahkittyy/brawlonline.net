import type {
  AccountsMe,
  AccountsPublicUser,
  AdminCodeOwner,
  AdminPlayer,
  AdminUser,
  AdminUserUpdate,
  CooldownNotice,
  DiscordLink,
  LeaderboardPage,
  MatchHistoryFilter,
  MatchHistoryPage,
  MyRulesets,
  PlayerProfile,
  ProfileUpdate,
  PublishRulesetRequest,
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
import { AccountsError } from "@accounts/types";
import { Preconditions } from "@common/preconditions";
import type { DolphinService, PlayKey } from "@dolphin/types";
import type { LauncherSearchStatus } from "@social/types";
import log from "electron-log";

import type { AuthService } from "../auth/types";
import type { BackendService, MatchOpponent, RankedProfile, UserData } from "./types";

/**
 * The online backend, over our accounts API (server/crates/accounts). Replaces
 * Slippi's GraphQL client. Operation mapping (backend-design.md section 2.4):
 *
 * | Slippi GraphQL                 | accounts API                      |
 * |--------------------------------|-----------------------------------|
 * | getUser (incl. private.playKey)| GET /v1/me                        |
 * | validateUserIdQuery            | GET /user/{uid}                   |
 * | rankedNetplayProfile           | GET /user/{uid} `rank`            |
 * | userRename                     | POST /v1/me/rename                |
 * | userInitNetplay                | POST /v1/me/netplay               |
 * | (none: slippi.gg's site)       | GET /v1/ranked/leaderboard        |
 * | (none: slippi.gg's site)       | GET /v1/me/matches                |
 * | (none: slippi.gg's site)       | GET /v1/profiles/{id}             |
 * | (none: ours)                   | GET /v1/rooms                     |
 * | (none: ours)                   | GET /v1/launcher                  |
 * | (none: ours)                   | /v1/rulesets, /v1/me/ruleset*     |
 * | getLatestDolphin.version       | `latestVersion` in /v1/me         |
 */

/** A leaderboard search's rows per page (the server's most). */
export const LEADERBOARD_PAGE_SIZE = 100;
/** Public ruleset list rows per page (at most 100). */
export const PUBLIC_RULESETS_PAGE_SIZE = 30;
/** Match history rows per page (at most 50). */
export const MATCH_HISTORY_PAGE_SIZE = 20;

function mapRankedProfile(user: AccountsPublicUser): RankedProfile {
  return {
    rating: user.rank.ratingOrdinal ?? 0,
    setsPlayed: user.rank.ratingUpdateCount ?? 0,
    position: user.rank.position ?? null,
    rankedPlayers: user.rank.rankedPlayers ?? 0,
    rank: user.rank.tier ?? null,
    setsToPlace: user.rank.setsToPlace ?? 0,
    wins: user.rank.wins,
    losses: user.rank.losses,
  };
}

/** user.json content in Slippi's key order: uid, playKey, connectCode, displayName, latestVersion. */
export function playKeyFromAccount(me: AccountsMe): PlayKey | undefined {
  const json = me.userJson;
  if (!json) {
    return undefined;
  }
  return {
    uid: json.uid,
    playKey: json.playKey,
    connectCode: json.connectCode,
    displayName: json.displayName,
    latestVersion: json.latestVersion,
  };
}

class AccountsBackendClient implements BackendService {
  constructor(private readonly authService: AuthService, private readonly dolphinService: DolphinService) {}

  private get _api() {
    return window.launcher.accounts;
  }

  private _activeUid(): string {
    const user = this.authService.getCurrentUser();
    Preconditions.checkExists(user, "User is not logged in");
    return user.uid;
  }

  async validateUserId(userId: string): Promise<{ displayName: string; connectCode: string }> {
    const user = await this._api.publicUser(userId);
    if (user.connectCode) {
      return { connectCode: user.connectCode, displayName: user.displayName ?? "" };
    }
    throw new Error("No user with that ID");
  }

  async fetchUserData(options: { account?: AccountsMe } = {}): Promise<UserData | undefined> {
    this._activeUid();
    const me = options.account ?? (await this.authService.getMultiAccountService().refreshActiveUser());
    if (!me) {
      return undefined;
    }

    let rankedNetplayProfile: RankedProfile | undefined;
    try {
      rankedNetplayProfile = mapRankedProfile(await this._api.publicUser(me.uid));
    } catch (err) {
      log.warn("Could not fetch the ranked profile", err);
    }

    return {
      // If we don't have a connect code or play key, this is undefined so that the
      // logic handling it asks the user to set them up.
      playKey: playKeyFromAccount(me),
      rankedNetplayProfile,
      admin: me.role === "admin",
    };
  }

  async fetchRankedNetplayProfile(userId: string, game?: string): Promise<RankedProfile | undefined> {
    return mapRankedProfile(await this._api.publicUser(userId, game));
  }

  async fetchProfile(id: string, game?: string): Promise<PlayerProfile> {
    return await this._api.profile(id, game);
  }

  async updateProfile(update: ProfileUpdate): Promise<PlayerProfile> {
    return await this._api.updateProfile(this._activeUid(), update);
  }

  async fetchCooldownNotice(): Promise<CooldownNotice | null> {
    return await this._api.cooldownNotice(this._activeUid());
  }

  async dismissCooldownNotice(): Promise<void> {
    await this._api.dismissCooldownNotice(this._activeUid());
  }

  async fetchTwitchLink(): Promise<TwitchLink> {
    return await this._api.twitchLink(this._activeUid());
  }

  async twitchConnectUrl(): Promise<string> {
    return (await this._api.twitchConnect(this._activeUid())).url;
  }

  async disconnectTwitch(): Promise<void> {
    await this._api.twitchDisconnect(this._activeUid());
  }

  async fetchDiscordLink(): Promise<DiscordLink> {
    return await this._api.discordLink(this._activeUid());
  }

  async discordConnectUrl(): Promise<string> {
    return (await this._api.discordConnect(this._activeUid())).url;
  }

  async disconnectDiscord(): Promise<void> {
    await this._api.discordDisconnect(this._activeUid());
  }

  async fetchTwitchStreams(): Promise<TwitchStream[]> {
    return await this._api.twitchStreams(this._activeUid());
  }

  async fetchTournamentsUrl(): Promise<string | null> {
    return (await this._api.launcherSettings()).tournamentsUrl;
  }

  async fetchLeaderboard(after?: string, search?: string, game?: string): Promise<LeaderboardPage> {
    return await this._api.leaderboard({ limit: LEADERBOARD_PAGE_SIZE, after, q: search, game });
  }

  async fetchLeaderboardFrom(from: number, limit: number, game?: string): Promise<LeaderboardPage> {
    return await this._api.leaderboard({ limit, from, game });
  }

  async fetchMatchHistory(
    mode: MatchHistoryFilter,
    before?: string,
    options?: { opponent?: string; limit?: number; matches?: readonly string[] },
  ): Promise<MatchHistoryPage> {
    const uid = this._activeUid();
    return await this._api.matchHistory(uid, {
      mode,
      limit: options?.limit ?? MATCH_HISTORY_PAGE_SIZE,
      before,
      opponent: options?.opponent,
      matches: options?.matches?.join(","),
    });
  }

  async fetchOpponents(q: string): Promise<MatchOpponent[]> {
    return await this._api.opponents(this._activeUid(), q);
  }

  async fetchFriendsLeaderboard(game?: string): Promise<LeaderboardPage> {
    return await this._api.friendsLeaderboard(this._activeUid(), game);
  }

  async fetchRankCounts(game?: string): Promise<RankCounts> {
    return await this._api.rankCounts(game);
  }

  async fetchRooms(): Promise<RoomList> {
    return await this._api.rooms(this._activeUid());
  }

  async startSearch(mode: "unranked" | "ranked", games: string[]): Promise<void> {
    await this._api.startSearch(this._activeUid(), mode, games);
  }

  async cancelSearch(): Promise<void> {
    await this._api.cancelSearch(this._activeUid());
  }

  async searchStatus(): Promise<LauncherSearchStatus> {
    return await this._api.searchStatus(this._activeUid());
  }

  async setRoomName(kind: RoomKind, name: string | null): Promise<string | null> {
    return await this._api.setRoomName(this._activeUid(), kind, name);
  }

  async adminPlayers(q?: string): Promise<AdminPlayer[]> {
    return await this._api.adminPlayers(this._activeUid(), q?.trim() || undefined);
  }

  async adminUser(uid: string): Promise<AdminUser> {
    return await this._api.adminUser(this._activeUid(), uid);
  }

  async adminSetMuted(uid: string, muted: boolean): Promise<AdminUser> {
    return await this._api.adminSetMuted(this._activeUid(), uid, muted);
  }

  async adminSetBanned(uid: string, banned: boolean): Promise<AdminUser> {
    return await this._api.adminSetBanned(this._activeUid(), uid, banned);
  }

  async adminUpdateUser(uid: string, update: AdminUserUpdate): Promise<AdminUser> {
    return await this._api.adminUpdateUser(this._activeUid(), uid, update);
  }

  async adminCodeOwner(code: string): Promise<AdminCodeOwner> {
    return await this._api.adminCodeOwner(this._activeUid(), code);
  }

  async adminRenameRoom(code: string, name: string | null): Promise<string | null> {
    return await this._api.adminRenameRoom(this._activeUid(), code, name);
  }

  async isOtherGamesRoom(code: string): Promise<boolean> {
    try {
      await this._api.modRoom(this._activeUid(), code);
      return true;
    } catch (err) {
      if (err instanceof AccountsError && (err.code === "unknown_room" || err.code === "pplus_room")) {
        return false;
      }
      throw err;
    }
  }

  async fetchRuleset(code: string): Promise<RulesetView> {
    return await this._api.ruleset(code);
  }

  async fetchPublicRulesets(q: string, after?: string, game?: string): Promise<RulesetPage> {
    return await this._api.browseRulesets({ q: q.trim() || undefined, game, limit: PUBLIC_RULESETS_PAGE_SIZE, after });
  }

  async fetchMyRulesets(): Promise<MyRulesets> {
    return await this._api.myRulesets(this._activeUid());
  }

  async fetchRecentRulesets(): Promise<RecentRuleset[]> {
    return await this._api.recentRulesets(this._activeUid());
  }

  async publishRuleset(req: PublishRulesetRequest): Promise<RulesetView> {
    return await this._api.publishRuleset(this._activeUid(), req);
  }

  async setRulesetHidden(code: string, hidden: boolean): Promise<void> {
    await this._api.setRulesetHidden(this._activeUid(), code, hidden);
  }

  async saveRulesetDraft(req: RulesetDraftRequest, id?: string): Promise<RulesetDraft> {
    const uid = this._activeUid();
    return id ? await this._api.updateRulesetDraft(uid, id, req) : await this._api.createRulesetDraft(uid, req);
  }

  async deleteRulesetDraft(id: string): Promise<void> {
    await this._api.deleteRulesetDraft(this._activeUid(), id);
  }

  async fetchRememberedRuleset(): Promise<RulesetView | null> {
    return await this._api.rememberedRuleset(this._activeUid());
  }

  async setRememberedRuleset(code: string | null): Promise<RulesetView | null> {
    return await this._api.setRememberedRuleset(this._activeUid(), code);
  }

  async assertPlayKey(playKey: PlayKey) {
    const playKeyExists = await this.dolphinService.checkPlayKeyExists(playKey);
    if (playKeyExists) {
      return;
    }

    await this.dolphinService.storePlayKeyFile(playKey);
  }

  async deletePlayKey(): Promise<void> {
    await this.dolphinService.removePlayKeyFile();
  }

  async changeDisplayName(name: string) {
    this._activeUid();
    await this.authService.updateDisplayName(name);
    const user = this.authService.getCurrentUser();
    if (user?.displayName !== name) {
      throw new Error("Could not change name.");
    }
  }

  async initializeNetplay(codeStart: string): Promise<void> {
    const uid = this._activeUid();
    const me = await this._api.initNetplay(uid, codeStart);
    this.authService.getMultiAccountService().setUserRecord(me);
  }
}

export default function createBackendClient(
  authService: AuthService,
  dolphinService: DolphinService,
  _clientVersion?: string,
): BackendService {
  return new AccountsBackendClient(authService, dolphinService);
}
