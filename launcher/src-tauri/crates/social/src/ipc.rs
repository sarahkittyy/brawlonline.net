//! The channels between the page and the social client (launcher/src/social/ipc.ts). What each takes and
//! answers is in setup.rs, beside its handler.

/// `{ uid }` → `{ success: true }`
pub const SOCIAL_CONNECT: &str = "social_connect";
/// `{}` → `{ success: true }`
pub const SOCIAL_DISCONNECT: &str = "social_disconnect";
/// `{}` → `{ state }`
pub const SOCIAL_GET_STATE: &str = "social_getState";
/// `{ to, text }` → `{ result: SendResult }`
pub const SOCIAL_SEND_MESSAGE: &str = "social_sendMessage";
/// `{ to }` → `{ result: InviteResult }`
pub const SOCIAL_INVITE: &str = "social_invite";
/// `{ id, accept }` → `{ result: SendResult }`
pub const SOCIAL_ANSWER_INVITE: &str = "social_answerInvite";
/// `{ id }` → `{ success: true }`
pub const SOCIAL_DISMISS_INVITE: &str = "social_dismissInvite";
/// `{ uid, ignored }` → `{ success: true }`
pub const SOCIAL_SET_IGNORED: &str = "social_setIgnored";
/// `{ to }` → `{ result: FriendRequestResult }`
pub const SOCIAL_SEND_FRIEND_REQUEST: &str = "social_sendFriendRequest";
/// accept / decline a request to the player, cancel their own, remove a friend:
/// `{ action: "accept" | "decline" | "cancel" | "remove", uid }` → `{ result: SendResult }`
pub const SOCIAL_FRIEND_ACTION: &str = "social_friendAction";
/// `{ uid }` → `{ success: true }`
pub const SOCIAL_DISMISS_REQUEST_POPUP: &str = "social_dismissRequestPopup";
/// `{ uid }` → `{ success: true }`
pub const SOCIAL_MARK_READ: &str = "social_markRead";
/// `{ want: { rooms?, live? } }` → `{ success: true }`
pub const SOCIAL_SET_FEEDS: &str = "social_setFeeds";
/// `{ uid, before: string | null }` → `{ page: HistoryPage }`
pub const SOCIAL_HISTORY: &str = "social_history";
/// `{}` → `{ conversations: ConversationSummary[] }`
pub const SOCIAL_CONVERSATIONS: &str = "social_conversations";
/// `{}` → `{ players: SocialPlayer[] }`
pub const SOCIAL_IGNORED_PLAYERS: &str = "social_ignoredPlayers";
/// To the page: `{ state }`
pub const SOCIAL_STATE_CHANGED: &str = "social_stateChanged";
/// To the page: `{ event }`
pub const SOCIAL_EVENT: &str = "social_event";
/// `{ text }` → `{ result: SendResult }`
pub const SOCIAL_SEND_GLOBAL: &str = "social_sendGlobal";
/// `{}` → `{ success: true }`
pub const SOCIAL_LOAD_OLDER_GLOBAL: &str = "social_loadOlderGlobal";
/// `{ id }` → `{ result: SendResult }`
pub const SOCIAL_DELETE_GLOBAL: &str = "social_deleteGlobal";
/// `{ text, sound }` → `{ result: SendResult }`
pub const SOCIAL_SEND_NOTICE: &str = "social_sendNotice";
/// `{ id }` → `{ result: SendResult }`
pub const SOCIAL_REPORT_GLOBAL: &str = "social_reportGlobal";
/// `{ uid, lines: ChatLine[] }` → `{ result: SendResult }`
pub const SOCIAL_REPORT_DM: &str = "social_reportDm";
