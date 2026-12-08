import { appVersion } from "@common/constants";
import { PRODUCT_SLUG } from "@common/product";
import { readTestMode } from "@common/test_mode";
import { app, safeStorage } from "electron";
import electronLog from "electron-log";

import { AccountsManager } from "./accounts_manager";
import { AccountsHttpClient } from "./client";
import { resolveServiceUrls } from "./config";
import {
  ipc_accountsAdminCodeOwner,
  ipc_accountsAdminPlayers,
  ipc_accountsAdminRenameRoom,
  ipc_accountsAdminSetBanned,
  ipc_accountsAdminSetMuted,
  ipc_accountsAdminUpdateUser,
  ipc_accountsAdminUser,
  ipc_accountsBrowseRulesets,
  ipc_accountsCancelSearch,
  ipc_accountsChangeEmail,
  ipc_accountsChangelogs,
  ipc_accountsCooldownNotice,
  ipc_accountsCreateRulesetDraft,
  ipc_accountsDeleteRulesetDraft,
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
  ipc_accountsMyRulesets,
  ipc_accountsOpponents,
  ipc_accountsProfile,
  ipc_accountsPublicUser,
  ipc_accountsPublishRuleset,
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
  ipc_accountsTwitchConnect,
  ipc_accountsTwitchDisconnect,
  ipc_accountsTwitchLink,
  ipc_accountsTwitchStreams,
  ipc_accountsUpdateProfile,
  ipc_accountsUpdateRulesetDraft,
} from "./ipc";
import { SessionStore } from "./session_store";

const log = electronLog.scope("accounts");

export default function setupAccountsIpc() {
  const urls = resolveServiceUrls();
  log.info(`Accounts API: ${urls.accountsApi}`);
  const client = new AccountsHttpClient(urls.accountsApi, `${PRODUCT_SLUG}-launcher/${appVersion}`);
  // macOS test mode runs on Chromium's mock keychain (main.ts), whose key is not the same from one
  // start to the next: every token it encrypted failed to decrypt at the next start, so a staging
  // Mac client was logged out each time. There the tokens are kept as they are (`plain:`), as on a
  // system without encryption.
  const mockKeychain = readTestMode(process.env, app.isPackaged).active && process.platform === "darwin";
  const sessions = new SessionStore(
    SessionStore.defaultPath(app.getPath("userData")),
    mockKeychain ? null : safeStorage,
  );
  sessions.loadSync();
  const manager = new AccountsManager(client, sessions);

  ipc_accountsSignUp.main!.handle(async ({ req }) => await manager.signUp(req));
  ipc_accountsLogin.main!.handle(async ({ email, password }) => await manager.login(email, password));
  ipc_accountsLogout.main!.handle(async ({ uid }) => await manager.logout(uid));
  ipc_accountsHasSession.main!.handle(async ({ uid }) => await manager.hasSession(uid));
  ipc_accountsMe.main!.handle(async ({ uid }) => await manager.me(uid));
  ipc_accountsResendVerification.main!.handle(async ({ uid }) => await manager.resendVerification(uid));
  ipc_accountsChangeEmail.main!.handle(async ({ uid, email }) => await manager.changeEmail(uid, email));
  ipc_accountsRequestPasswordReset.main!.handle(async ({ email }) => manager.requestPasswordReset(email));
  ipc_accountsInitNetplay.main!.handle(async ({ uid, codeStart }) => manager.initNetplay(uid, codeStart));
  ipc_accountsRename.main!.handle(async ({ uid, displayName }) => await manager.rename(uid, displayName));
  ipc_accountsPublicUser.main!.handle(async ({ uid, game }) => await manager.publicUser(uid, game));
  ipc_accountsProfile.main!.handle(async ({ id, game }) => await manager.profile(id, game));
  ipc_accountsUpdateProfile.main!.handle(async ({ uid, update }) => await manager.updateProfile(uid, update));
  ipc_accountsLauncherSettings.main!.handle(async () => await manager.launcherSettings());
  ipc_accountsCooldownNotice.main!.handle(async ({ uid }) => await manager.cooldownNotice(uid));
  ipc_accountsDismissCooldownNotice.main!.handle(async ({ uid }) => await manager.dismissCooldownNotice(uid));
  ipc_accountsTwitchLink.main!.handle(async ({ uid }) => await manager.twitchLink(uid));
  ipc_accountsTwitchConnect.main!.handle(async ({ uid }) => await manager.twitchConnect(uid));
  ipc_accountsTwitchDisconnect.main!.handle(async ({ uid }) => await manager.twitchDisconnect(uid));
  ipc_accountsTwitchStreams.main!.handle(async ({ uid }) => await manager.twitchStreams(uid));
  ipc_accountsLeaderboard.main!.handle(
    async ({ limit, after, q, game }) => await manager.leaderboard({ limit, after, q, game }),
  );
  ipc_accountsMatchHistory.main!.handle(
    async ({ uid, mode, limit, before, opponent }) =>
      await manager.matchHistory(uid, { mode, limit, before, opponent }),
  );
  ipc_accountsFriendsLeaderboard.main!.handle(async ({ uid, game }) => await manager.friendsLeaderboard(uid, game));
  ipc_accountsOpponents.main!.handle(async ({ uid, q }) => await manager.opponents(uid, q));
  ipc_accountsRooms.main!.handle(async ({ uid }) => await manager.rooms(uid));
  ipc_accountsSetRoomName.main!.handle(async ({ uid, kind, name }) => await manager.setRoomName(uid, kind, name));
  ipc_accountsStartSearch.main!.handle(async ({ uid, mode, games }) => await manager.startSearch(uid, mode, games));
  ipc_accountsCancelSearch.main!.handle(async ({ uid }) => await manager.cancelSearch(uid));
  ipc_accountsSearchStatus.main!.handle(async ({ uid }) => await manager.searchStatus(uid));
  ipc_accountsAdminPlayers.main!.handle(async ({ uid, q }) => await manager.adminPlayers(uid, q));
  ipc_accountsAdminUser.main!.handle(async ({ uid, target }) => await manager.adminUser(uid, target));
  ipc_accountsAdminSetMuted.main!.handle(
    async ({ uid, target, muted }) => await manager.adminSetMuted(uid, target, muted),
  );
  ipc_accountsAdminSetBanned.main!.handle(
    async ({ uid, target, banned }) => await manager.adminSetBanned(uid, target, banned),
  );
  ipc_accountsAdminUpdateUser.main!.handle(
    async ({ uid, target, update }) => await manager.adminUpdateUser(uid, target, update),
  );
  ipc_accountsAdminCodeOwner.main!.handle(async ({ uid, code }) => await manager.adminCodeOwner(uid, code));
  ipc_accountsAdminRenameRoom.main!.handle(
    async ({ uid, code, name }) => await manager.adminRenameRoom(uid, code, name),
  );
  ipc_accountsRuleset.main!.handle(async ({ code }) => await manager.ruleset(code));
  ipc_accountsLatestChangelog.main!.handle(async () => await manager.latestChangelog());
  ipc_accountsChangelogs.main!.handle(
    async ({ limit, before, after, emissary }) => await manager.changelogs({ limit, before, after, emissary }),
  );
  ipc_accountsBrowseRulesets.main!.handle(
    async ({ q, game, limit, after }) => await manager.browseRulesets({ q, game, limit, after }),
  );
  ipc_accountsMyRulesets.main!.handle(async ({ uid }) => await manager.myRulesets(uid));
  ipc_accountsRecentRulesets.main!.handle(async ({ uid }) => await manager.recentRulesets(uid));
  ipc_accountsPublishRuleset.main!.handle(async ({ uid, req }) => await manager.publishRuleset(uid, req));
  ipc_accountsSetRulesetHidden.main!.handle(
    async ({ uid, code, hidden }) => await manager.setRulesetHidden(uid, code, hidden),
  );
  ipc_accountsCreateRulesetDraft.main!.handle(async ({ uid, req }) => await manager.createRulesetDraft(uid, req));
  ipc_accountsUpdateRulesetDraft.main!.handle(
    async ({ uid, id, req }) => await manager.updateRulesetDraft(uid, id, req),
  );
  ipc_accountsDeleteRulesetDraft.main!.handle(async ({ uid, id }) => await manager.deleteRulesetDraft(uid, id));
  ipc_accountsRememberedRuleset.main!.handle(async ({ uid }) => await manager.rememberedRuleset(uid));
  ipc_accountsSetRememberedRuleset.main!.handle(async ({ uid, code }) => await manager.setRememberedRuleset(uid, code));
  ipc_accountsServiceUrls.main!.handle(async () => urls);

  return { accountsManager: manager, serviceUrls: urls };
}
