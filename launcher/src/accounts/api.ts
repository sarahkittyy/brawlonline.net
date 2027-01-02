/* eslint-disable import/no-default-export */
import {
  ipc_accountsAdminCodeOwner,
  ipc_accountsAdminDeleteMod,
  ipc_accountsAdminMods,
  ipc_accountsAdminPlayers,
  ipc_accountsAdminRenameRoom,
  ipc_accountsAdminSaveMod,
  ipc_accountsAdminSetBanned,
  ipc_accountsAdminSetMuted,
  ipc_accountsAdminUpdateUser,
  ipc_accountsAdminUploadModFile,
  ipc_accountsAdminUser,
  ipc_accountsBrowseRulesets,
  ipc_accountsCancelSearch,
  ipc_accountsChangeEmail,
  ipc_accountsChangelogs,
  ipc_accountsCooldownNotice,
  ipc_accountsCreateRulesetDraft,
  ipc_accountsDeleteRulesetDraft,
  ipc_accountsDiscordConnect,
  ipc_accountsDiscordDisconnect,
  ipc_accountsDiscordLink,
  ipc_accountsDismissCooldownNotice,
  ipc_accountsFriendsLeaderboard,
  ipc_accountsHasSession,
  ipc_accountsInitNetplay,
  ipc_accountsLatestChangelog,
  ipc_accountsLauncherSettings,
  ipc_accountsLeaderboard,
  ipc_accountsLogin,
  ipc_accountsLogout,
  ipc_accountsMatchHistory,
  ipc_accountsMe,
  ipc_accountsModRoom,
  ipc_accountsMyRulesets,
  ipc_accountsOpponents,
  ipc_accountsProfile,
  ipc_accountsPublicUser,
  ipc_accountsPublishRuleset,
  ipc_accountsRankCounts,
  ipc_accountsRecentRulesets,
  ipc_accountsRememberedRuleset,
  ipc_accountsRename,
  ipc_accountsRequestPasswordReset,
  ipc_accountsResendVerification,
  ipc_accountsRooms,
  ipc_accountsRuleset,
  ipc_accountsSearchStatus,
  ipc_accountsServiceUrls,
  ipc_accountsSetRememberedRuleset,
  ipc_accountsSetRoomName,
  ipc_accountsSetRulesetHidden,
  ipc_accountsSignUp,
  ipc_accountsStartSearch,
  ipc_accountsTournament,
  ipc_accountsTwitchConnect,
  ipc_accountsTwitchDisconnect,
  ipc_accountsTwitchLink,
  ipc_accountsTwitchStreams,
  ipc_accountsUpdateProfile,
  ipc_accountsUpdateRulesetDraft,
} from "./ipc";
import type { AccountsApi, AccountsResult } from "./types";
import { AccountsError } from "./types";

function unwrap<T>(res: { result: AccountsResult<T> }): T {
  const r = res.result;
  if (r.ok) {
    return r.value;
  }
  throw new AccountsError(r.error.code, r.error.message, r.error.status, r.error.retryAfter);
}

const accountsApi: AccountsApi = {
  async signUp(req) {
    return unwrap(await ipc_accountsSignUp.renderer!.trigger({ req }));
  },
  async login(email, password) {
    return unwrap(await ipc_accountsLogin.renderer!.trigger({ email, password }));
  },
  async logout(uid) {
    unwrap(await ipc_accountsLogout.renderer!.trigger({ uid }));
  },
  async hasSession(uid) {
    return unwrap(await ipc_accountsHasSession.renderer!.trigger({ uid }));
  },
  async me(uid) {
    return unwrap(await ipc_accountsMe.renderer!.trigger({ uid }));
  },
  async resendVerificationEmail(uid) {
    unwrap(await ipc_accountsResendVerification.renderer!.trigger({ uid }));
  },
  async changeEmail(uid, email) {
    return unwrap(await ipc_accountsChangeEmail.renderer!.trigger({ uid, email }));
  },
  async requestPasswordReset(email) {
    unwrap(await ipc_accountsRequestPasswordReset.renderer!.trigger({ email }));
  },
  async initNetplay(uid, codeStart) {
    return unwrap(await ipc_accountsInitNetplay.renderer!.trigger({ uid, codeStart }));
  },
  async rename(uid, displayName) {
    return unwrap(await ipc_accountsRename.renderer!.trigger({ uid, displayName }));
  },
  async publicUser(uid, game) {
    return unwrap(await ipc_accountsPublicUser.renderer!.trigger({ uid, game }));
  },
  async updateProfile(uid, update) {
    return unwrap(await ipc_accountsUpdateProfile.renderer!.trigger({ uid, update }));
  },
  async profile(id, game) {
    return unwrap(await ipc_accountsProfile.renderer!.trigger({ id, game }));
  },
  async launcherSettings() {
    return unwrap(await ipc_accountsLauncherSettings.renderer!.trigger({}));
  },
  async cooldownNotice(uid) {
    return unwrap(await ipc_accountsCooldownNotice.renderer!.trigger({ uid }));
  },
  async dismissCooldownNotice(uid) {
    unwrap(await ipc_accountsDismissCooldownNotice.renderer!.trigger({ uid }));
  },
  async twitchLink(uid) {
    return unwrap(await ipc_accountsTwitchLink.renderer!.trigger({ uid }));
  },
  async twitchConnect(uid) {
    return unwrap(await ipc_accountsTwitchConnect.renderer!.trigger({ uid }));
  },
  async twitchDisconnect(uid) {
    unwrap(await ipc_accountsTwitchDisconnect.renderer!.trigger({ uid }));
  },
  async twitchStreams(uid) {
    return unwrap(await ipc_accountsTwitchStreams.renderer!.trigger({ uid }));
  },
  async discordLink(uid) {
    return unwrap(await ipc_accountsDiscordLink.renderer!.trigger({ uid }));
  },
  async discordConnect(uid) {
    return unwrap(await ipc_accountsDiscordConnect.renderer!.trigger({ uid }));
  },
  async discordDisconnect(uid) {
    unwrap(await ipc_accountsDiscordDisconnect.renderer!.trigger({ uid }));
  },
  async leaderboard(query) {
    return unwrap(await ipc_accountsLeaderboard.renderer!.trigger(query));
  },
  async opponents(uid, q) {
    return unwrap(await ipc_accountsOpponents.renderer!.trigger({ uid, q }));
  },
  async friendsLeaderboard(uid, game) {
    return unwrap(await ipc_accountsFriendsLeaderboard.renderer!.trigger({ uid, game }));
  },
  async rankCounts(game) {
    return unwrap(await ipc_accountsRankCounts.renderer!.trigger({ game }));
  },
  async matchHistory(uid, query) {
    return unwrap(await ipc_accountsMatchHistory.renderer!.trigger({ uid, ...query }));
  },
  async rooms(uid) {
    return unwrap(await ipc_accountsRooms.renderer!.trigger({ uid }));
  },
  async startSearch(uid, mode, games) {
    return unwrap(await ipc_accountsStartSearch.renderer!.trigger({ uid, mode, games }));
  },
  async cancelSearch(uid) {
    return unwrap(await ipc_accountsCancelSearch.renderer!.trigger({ uid }));
  },
  async searchStatus(uid) {
    return unwrap(await ipc_accountsSearchStatus.renderer!.trigger({ uid }));
  },
  async setRoomName(uid, kind, name) {
    return unwrap(await ipc_accountsSetRoomName.renderer!.trigger({ uid, kind, name }));
  },
  async adminPlayers(uid, q) {
    return unwrap(await ipc_accountsAdminPlayers.renderer!.trigger({ uid, q }));
  },
  async adminUser(uid, target) {
    return unwrap(await ipc_accountsAdminUser.renderer!.trigger({ uid, target }));
  },
  async adminSetMuted(uid, target, muted) {
    return unwrap(await ipc_accountsAdminSetMuted.renderer!.trigger({ uid, target, muted }));
  },
  async adminSetBanned(uid, target, banned) {
    return unwrap(await ipc_accountsAdminSetBanned.renderer!.trigger({ uid, target, banned }));
  },
  async adminUpdateUser(uid, target, update) {
    return unwrap(await ipc_accountsAdminUpdateUser.renderer!.trigger({ uid, target, update }));
  },
  async adminCodeOwner(uid, code) {
    return unwrap(await ipc_accountsAdminCodeOwner.renderer!.trigger({ uid, code }));
  },
  async adminRenameRoom(uid, code, name) {
    return unwrap(await ipc_accountsAdminRenameRoom.renderer!.trigger({ uid, code, name }));
  },
  async adminMods(uid) {
    return unwrap(await ipc_accountsAdminMods.renderer!.trigger({ uid })).mods;
  },
  async adminSaveMod(uid, id, edit) {
    return unwrap(await ipc_accountsAdminSaveMod.renderer!.trigger({ uid, id, edit }));
  },
  async adminDeleteMod(uid, id) {
    unwrap(await ipc_accountsAdminDeleteMod.renderer!.trigger({ uid, id }));
  },
  async adminUploadModFile(uid, path) {
    return unwrap(await ipc_accountsAdminUploadModFile.renderer!.trigger({ uid, path }));
  },
  async tournament<T>(uid: string | null, method: "GET" | "POST" | "PUT" | "DELETE", path: string, body?: unknown) {
    return unwrap(await ipc_accountsTournament.renderer!.trigger({ uid, method, path, body })) as T;
  },

  async modRoom(uid, code) {
    return unwrap(await ipc_accountsModRoom.renderer!.trigger({ uid, code }));
  },
  async ruleset(code) {
    return unwrap(await ipc_accountsRuleset.renderer!.trigger({ code }));
  },
  async latestChangelog() {
    return unwrap(await ipc_accountsLatestChangelog.renderer!.trigger({}));
  },
  async changelogs(query) {
    return unwrap(await ipc_accountsChangelogs.renderer!.trigger(query));
  },
  async browseRulesets(query) {
    return unwrap(await ipc_accountsBrowseRulesets.renderer!.trigger(query));
  },
  async myRulesets(uid) {
    return unwrap(await ipc_accountsMyRulesets.renderer!.trigger({ uid }));
  },
  async recentRulesets(uid) {
    return unwrap(await ipc_accountsRecentRulesets.renderer!.trigger({ uid }));
  },
  async publishRuleset(uid, req) {
    return unwrap(await ipc_accountsPublishRuleset.renderer!.trigger({ uid, req }));
  },
  async setRulesetHidden(uid, code, hidden) {
    unwrap(await ipc_accountsSetRulesetHidden.renderer!.trigger({ uid, code, hidden }));
  },
  async createRulesetDraft(uid, req) {
    return unwrap(await ipc_accountsCreateRulesetDraft.renderer!.trigger({ uid, req }));
  },
  async updateRulesetDraft(uid, id, req) {
    return unwrap(await ipc_accountsUpdateRulesetDraft.renderer!.trigger({ uid, id, req }));
  },
  async deleteRulesetDraft(uid, id) {
    unwrap(await ipc_accountsDeleteRulesetDraft.renderer!.trigger({ uid, id }));
  },
  async rememberedRuleset(uid) {
    return unwrap(await ipc_accountsRememberedRuleset.renderer!.trigger({ uid }));
  },
  async setRememberedRuleset(uid, code) {
    return unwrap(await ipc_accountsSetRememberedRuleset.renderer!.trigger({ uid, code }));
  },
  async getServiceUrls() {
    const { result } = await ipc_accountsServiceUrls.renderer!.trigger({});
    return result;
  },
};

export default accountsApi;
