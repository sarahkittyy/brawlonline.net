import type { AccountsManager } from "@accounts/accounts_manager";
import { appVersion } from "@common/constants";
import { PRODUCT_SLUG } from "@common/product";
import type { DolphinManager } from "@dolphin/manager";
import { app } from "electron";
import path from "path";

import { ChatHistory } from "./chat_history";
import {
  ipc_socialAnswerInvite,
  ipc_socialConnect,
  ipc_socialConversations,
  ipc_socialDeleteGlobal,
  ipc_socialDisconnect,
  ipc_socialDismissInvite,
  ipc_socialDismissRequestPopup,
  ipc_socialEvent,
  ipc_socialFriendAction,
  ipc_socialGetState,
  ipc_socialHistory,
  ipc_socialIgnoredPlayers,
  ipc_socialInvite,
  ipc_socialLoadOlderGlobal,
  ipc_socialMarkRead,
  ipc_socialReportDm,
  ipc_socialReportGlobal,
  ipc_socialSendFriendRequest,
  ipc_socialSendGlobal,
  ipc_socialSendMessage,
  ipc_socialSetFeeds,
  ipc_socialSetIgnored,
  ipc_socialStateChangedEvent,
} from "./ipc";
import { SocialClient } from "./social_client";
import { stateChanges } from "./state_changes";
import type { SocialState } from "./types";

export default function setupSocialIpc({
  accountsManager,
  accountsApi,
  dolphinManager,
}: {
  accountsManager: AccountsManager;
  accountsApi: string;
  dolphinManager: DolphinManager;
}) {
  const client = new SocialClient({
    baseUrl: accountsApi.replace(/\/+$/, ""),
    userAgent: `${PRODUCT_SLUG}-launcher/${appVersion}`,
    getToken: (uid) => accountsManager.sessionToken(uid),
    onlineDir: () => dolphinManager.netplayOnlineDir(),
    history: new ChatHistory(path.join(app.getPath("userData"), "chat-history")),
  });
  // Only the parts that changed go to the page, which keeps the whole (state_changes.ts).
  let sent: SocialState | null = null;
  client.onState((state) => {
    const changes = stateChanges(sent, state);
    sent = state;
    if (Object.keys(changes).length > 0) {
      void ipc_socialStateChangedEvent.main!.trigger({ changes });
    }
  });
  client.onEvent((event) => void ipc_socialEvent.main!.trigger({ event }));

  ipc_socialConnect.main!.handle(async ({ uid }) => {
    await client.connect(uid);
    return { success: true };
  });
  ipc_socialDisconnect.main!.handle(async () => {
    client.disconnect();
    return { success: true };
  });
  ipc_socialGetState.main!.handle(async () => ({ state: client.getState() }));
  ipc_socialSendMessage.main!.handle(async ({ to, text }) => ({ result: await client.sendMessage(to, text) }));
  ipc_socialInvite.main!.handle(async ({ to }) => ({ result: await client.invite(to) }));
  ipc_socialAnswerInvite.main!.handle(async ({ id, accept }) => ({ result: await client.answerInvite(id, accept) }));
  ipc_socialDismissInvite.main!.handle(async ({ id }) => {
    client.dismissInvite(id);
    return { success: true };
  });
  ipc_socialSetIgnored.main!.handle(async ({ uid, ignored }) => {
    await client.setIgnored(uid, ignored);
    return { success: true };
  });
  ipc_socialSendFriendRequest.main!.handle(async ({ to }) => ({ result: await client.sendFriendRequest(to) }));
  ipc_socialFriendAction.main!.handle(async ({ action, uid }) => {
    switch (action) {
      case "accept":
        return { result: await client.acceptFriend(uid) };
      case "decline":
        return { result: await client.declineFriend(uid) };
      case "cancel":
        return { result: await client.cancelFriendRequest(uid) };
      case "remove":
        return { result: await client.removeFriend(uid) };
      default:
        return { result: { ok: false, message: "Unknown action." } };
    }
  });
  ipc_socialDismissRequestPopup.main!.handle(async ({ uid }) => {
    client.dismissRequestPopup(uid);
    return { success: true };
  });
  ipc_socialMarkRead.main!.handle(async ({ uid }) => {
    client.markRead(uid);
    return { success: true };
  });
  ipc_socialSetFeeds.main!.handle(async ({ want }) => {
    client.setFeeds(want);
    return { success: true };
  });
  ipc_socialHistory.main!.handle(async ({ uid, before }) => ({ page: await client.history(uid, before) }));
  ipc_socialConversations.main!.handle(async () => ({ conversations: await client.conversations() }));
  ipc_socialIgnoredPlayers.main!.handle(async () => ({ players: await client.ignoredPlayers() }));
  ipc_socialSendGlobal.main!.handle(async ({ text }) => ({ result: await client.sendGlobal(text) }));
  ipc_socialLoadOlderGlobal.main!.handle(async () => {
    await client.loadOlderGlobal();
    return { success: true };
  });
  ipc_socialDeleteGlobal.main!.handle(async ({ id }) => ({ result: await client.deleteGlobal(id) }));
  ipc_socialReportGlobal.main!.handle(async ({ id }) => ({ result: await client.reportGlobal(id) }));
  ipc_socialReportDm.main!.handle(async ({ uid, lines }) => ({ result: await client.reportDm(uid, lines) }));
  return client;
}
