import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type {
  ChatLine,
  ConversationSummary,
  Feed,
  FriendRequestResult,
  HistoryPage,
  InviteResult,
  SendResult,
  SocialEvent,
  SocialPlayer,
  SocialState,
} from "./types";

export const ipc_socialConnect = makeEndpoint.main("social_connect", <{ uid: string }>_, <SuccessPayload>_);

export const ipc_socialDisconnect = makeEndpoint.main("social_disconnect", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_socialGetState = makeEndpoint.main("social_getState", <EmptyPayload>_, <{ state: SocialState }>_);

export const ipc_socialSendMessage = makeEndpoint.main(
  "social_sendMessage",
  <{ to: string; text: string }>_,
  <{ result: SendResult }>_,
);

export const ipc_socialInvite = makeEndpoint.main("social_invite", <{ to: string }>_, <{ result: InviteResult }>_);

export const ipc_socialAnswerInvite = makeEndpoint.main(
  "social_answerInvite",
  <{ id: string; accept: boolean }>_,
  <{ result: SendResult }>_,
);

export const ipc_socialDismissInvite = makeEndpoint.main("social_dismissInvite", <{ id: string }>_, <SuccessPayload>_);

export const ipc_socialSetIgnored = makeEndpoint.main(
  "social_setIgnored",
  <{ uid: string; ignored: boolean }>_,
  <SuccessPayload>_,
);

export const ipc_socialSendFriendRequest = makeEndpoint.main(
  "social_sendFriendRequest",
  <{ to: string }>_,
  <{ result: FriendRequestResult }>_,
);

/** accept / decline a request to the player, cancel their own, remove a friend. */
export type FriendAction = "accept" | "decline" | "cancel" | "remove";

export const ipc_socialFriendAction = makeEndpoint.main(
  "social_friendAction",
  <{ action: FriendAction; uid: string }>_,
  <{ result: SendResult }>_,
);

export const ipc_socialDismissRequestPopup = makeEndpoint.main(
  "social_dismissRequestPopup",
  <{ uid: string }>_,
  <SuccessPayload>_,
);

export const ipc_socialMarkRead = makeEndpoint.main("social_markRead", <{ uid: string }>_, <SuccessPayload>_);

export const ipc_socialSetFeeds = makeEndpoint.main(
  "social_setFeeds",
  <{ want: Partial<Record<Feed, boolean>> }>_,
  <SuccessPayload>_,
);

export const ipc_socialHistory = makeEndpoint.main(
  "social_history",
  <{ uid: string; before: string | null }>_,
  <{ page: HistoryPage }>_,
);

export const ipc_socialConversations = makeEndpoint.main(
  "social_conversations",
  <EmptyPayload>_,
  <{ conversations: ConversationSummary[] }>_,
);

export const ipc_socialIgnoredPlayers = makeEndpoint.main(
  "social_ignoredPlayers",
  <EmptyPayload>_,
  <{ players: SocialPlayer[] }>_,
);

/** The parts of the social state that changed (state_changes.ts), which the page puts over the state it has. */
export const ipc_socialStateChangedEvent = makeEndpoint.renderer(
  "social_stateChanged",
  <{ changes: Partial<SocialState> }>_,
);

export const ipc_socialEvent = makeEndpoint.renderer("social_event", <{ event: SocialEvent }>_);

export const ipc_socialSendGlobal = makeEndpoint.main(
  "social_sendGlobal",
  <{ text: string }>_,
  <{ result: SendResult }>_,
);

export const ipc_socialLoadOlderGlobal = makeEndpoint.main(
  "social_loadOlderGlobal",
  <EmptyPayload>_,
  <SuccessPayload>_,
);

export const ipc_socialDeleteGlobal = makeEndpoint.main(
  "social_deleteGlobal",
  <{ id: number }>_,
  <{ result: SendResult }>_,
);

export const ipc_socialReportGlobal = makeEndpoint.main(
  "social_reportGlobal",
  <{ id: number }>_,
  <{ result: SendResult }>_,
);

/** An admin's notification to every launcher, or the player `to`'s (a uid); `sound`: with the invite sound. */
export const ipc_socialSendNotice = makeEndpoint.main(
  "social_sendNotice",
  <{ text: string; sound: boolean; to?: string }>_,
  <{ result: SendResult }>_,
);

export const ipc_socialReportDm = makeEndpoint.main(
  "social_reportDm",
  <{ uid: string; lines: ChatLine[] }>_,
  <{ result: SendResult }>_,
);
