//! The names of the accounts endpoints (launcher/src/accounts/ipc.ts, the page's `ipc_accounts*`). Each takes
//! one object and answers an `AccountsResult` (`{ ok: true, value }` or `{ ok: false, error }`),
//! but `accounts_serviceUrls`, which answers the service URLs. What each takes is in
//! [`crate::setup`].

pub const ACCOUNTS_SIGN_UP: &str = "accounts_signUp";
pub const ACCOUNTS_LOGIN: &str = "accounts_login";
pub const ACCOUNTS_LOGOUT: &str = "accounts_logout";
pub const ACCOUNTS_HAS_SESSION: &str = "accounts_hasSession";
pub const ACCOUNTS_ME: &str = "accounts_me";
pub const ACCOUNTS_RESEND_VERIFICATION: &str = "accounts_resendVerification";
pub const ACCOUNTS_CHANGE_EMAIL: &str = "accounts_changeEmail";
pub const ACCOUNTS_REQUEST_PASSWORD_RESET: &str = "accounts_requestPasswordReset";
pub const ACCOUNTS_INIT_NETPLAY: &str = "accounts_initNetplay";
pub const ACCOUNTS_RENAME: &str = "accounts_rename";
pub const ACCOUNTS_PUBLIC_USER: &str = "accounts_publicUser";
pub const ACCOUNTS_PROFILE: &str = "accounts_profile";
pub const ACCOUNTS_UPDATE_PROFILE: &str = "accounts_updateProfile";
pub const ACCOUNTS_COOLDOWN_NOTICE: &str = "accounts_cooldownNotice";
pub const ACCOUNTS_DISMISS_COOLDOWN_NOTICE: &str = "accounts_dismissCooldownNotice";
pub const ACCOUNTS_TWITCH_LINK: &str = "accounts_twitchLink";
pub const ACCOUNTS_TWITCH_CONNECT: &str = "accounts_twitchConnect";
pub const ACCOUNTS_TWITCH_DISCONNECT: &str = "accounts_twitchDisconnect";
pub const ACCOUNTS_TWITCH_STREAMS: &str = "accounts_twitchStreams";
pub const ACCOUNTS_DISCORD_LINK: &str = "accounts_discordLink";
pub const ACCOUNTS_DISCORD_CONNECT: &str = "accounts_discordConnect";
pub const ACCOUNTS_DISCORD_DISCONNECT: &str = "accounts_discordDisconnect";
pub const ACCOUNTS_LAUNCHER_SETTINGS: &str = "accounts_launcherSettings";
pub const ACCOUNTS_LEADERBOARD: &str = "accounts_leaderboard";
pub const ACCOUNTS_OPPONENTS: &str = "accounts_opponents";
pub const ACCOUNTS_FRIENDS_LEADERBOARD: &str = "accounts_friendsLeaderboard";
pub const ACCOUNTS_RANK_COUNTS: &str = "accounts_rankCounts";
pub const ACCOUNTS_MATCH_HISTORY: &str = "accounts_matchHistory";
pub const ACCOUNTS_ROOMS: &str = "accounts_rooms";
pub const ACCOUNTS_START_SEARCH: &str = "accounts_startSearch";
pub const ACCOUNTS_CANCEL_SEARCH: &str = "accounts_cancelSearch";
pub const ACCOUNTS_SEARCH_STATUS: &str = "accounts_searchStatus";
pub const ACCOUNTS_SET_ROOM_NAME: &str = "accounts_setRoomName";
pub const ACCOUNTS_ADMIN_PLAYERS: &str = "accounts_adminPlayers";
pub const ACCOUNTS_ADMIN_USER: &str = "accounts_adminUser";
pub const ACCOUNTS_ADMIN_SET_MUTED: &str = "accounts_adminSetMuted";
pub const ACCOUNTS_ADMIN_SET_BANNED: &str = "accounts_adminSetBanned";
pub const ACCOUNTS_ADMIN_UPDATE_USER: &str = "accounts_adminUpdateUser";
pub const ACCOUNTS_ADMIN_CODE_OWNER: &str = "accounts_adminCodeOwner";
pub const ACCOUNTS_ADMIN_RENAME_ROOM: &str = "accounts_adminRenameRoom";
pub const ACCOUNTS_ADMIN_MODS: &str = "accounts_adminMods";
pub const ACCOUNTS_ADMIN_SAVE_MOD: &str = "accounts_adminSaveMod";
pub const ACCOUNTS_ADMIN_DELETE_MOD: &str = "accounts_adminDeleteMod";
pub const ACCOUNTS_ADMIN_UPLOAD_MOD_FILE: &str = "accounts_adminUploadModFile";
pub const ACCOUNTS_TOURNAMENT: &str = "accounts_tournament";
pub const ACCOUNTS_MOD_ROOM: &str = "accounts_modRoom";
pub const ACCOUNTS_RULESET: &str = "accounts_ruleset";
pub const ACCOUNTS_LATEST_CHANGELOG: &str = "accounts_latestChangelog";
pub const ACCOUNTS_CHANGELOGS: &str = "accounts_changelogs";
pub const ACCOUNTS_BROWSE_RULESETS: &str = "accounts_browseRulesets";
pub const ACCOUNTS_MY_RULESETS: &str = "accounts_myRulesets";
pub const ACCOUNTS_RECENT_RULESETS: &str = "accounts_recentRulesets";
pub const ACCOUNTS_PUBLISH_RULESET: &str = "accounts_publishRuleset";
pub const ACCOUNTS_SET_RULESET_HIDDEN: &str = "accounts_setRulesetHidden";
pub const ACCOUNTS_CREATE_RULESET_DRAFT: &str = "accounts_createRulesetDraft";
pub const ACCOUNTS_UPDATE_RULESET_DRAFT: &str = "accounts_updateRulesetDraft";
pub const ACCOUNTS_DELETE_RULESET_DRAFT: &str = "accounts_deleteRulesetDraft";
pub const ACCOUNTS_REMEMBERED_RULESET: &str = "accounts_rememberedRuleset";
pub const ACCOUNTS_SET_REMEMBERED_RULESET: &str = "accounts_setRememberedRuleset";
pub const ACCOUNTS_SERVICE_URLS: &str = "accounts_serviceUrls";

/// Every endpoint of this file.
pub const CHANNELS: [&str; 60] = [
    ACCOUNTS_SIGN_UP,
    ACCOUNTS_LOGIN,
    ACCOUNTS_LOGOUT,
    ACCOUNTS_HAS_SESSION,
    ACCOUNTS_ME,
    ACCOUNTS_RESEND_VERIFICATION,
    ACCOUNTS_CHANGE_EMAIL,
    ACCOUNTS_REQUEST_PASSWORD_RESET,
    ACCOUNTS_INIT_NETPLAY,
    ACCOUNTS_RENAME,
    ACCOUNTS_PUBLIC_USER,
    ACCOUNTS_PROFILE,
    ACCOUNTS_UPDATE_PROFILE,
    ACCOUNTS_COOLDOWN_NOTICE,
    ACCOUNTS_DISMISS_COOLDOWN_NOTICE,
    ACCOUNTS_TWITCH_LINK,
    ACCOUNTS_TWITCH_CONNECT,
    ACCOUNTS_TWITCH_DISCONNECT,
    ACCOUNTS_TWITCH_STREAMS,
    ACCOUNTS_DISCORD_LINK,
    ACCOUNTS_DISCORD_CONNECT,
    ACCOUNTS_DISCORD_DISCONNECT,
    ACCOUNTS_LAUNCHER_SETTINGS,
    ACCOUNTS_LEADERBOARD,
    ACCOUNTS_OPPONENTS,
    ACCOUNTS_FRIENDS_LEADERBOARD,
    ACCOUNTS_RANK_COUNTS,
    ACCOUNTS_MATCH_HISTORY,
    ACCOUNTS_ROOMS,
    ACCOUNTS_START_SEARCH,
    ACCOUNTS_CANCEL_SEARCH,
    ACCOUNTS_SEARCH_STATUS,
    ACCOUNTS_SET_ROOM_NAME,
    ACCOUNTS_ADMIN_PLAYERS,
    ACCOUNTS_ADMIN_USER,
    ACCOUNTS_ADMIN_SET_MUTED,
    ACCOUNTS_ADMIN_SET_BANNED,
    ACCOUNTS_ADMIN_UPDATE_USER,
    ACCOUNTS_ADMIN_CODE_OWNER,
    ACCOUNTS_ADMIN_RENAME_ROOM,
    ACCOUNTS_ADMIN_MODS,
    ACCOUNTS_ADMIN_SAVE_MOD,
    ACCOUNTS_ADMIN_DELETE_MOD,
    ACCOUNTS_ADMIN_UPLOAD_MOD_FILE,
    ACCOUNTS_TOURNAMENT,
    ACCOUNTS_MOD_ROOM,
    ACCOUNTS_RULESET,
    ACCOUNTS_LATEST_CHANGELOG,
    ACCOUNTS_CHANGELOGS,
    ACCOUNTS_BROWSE_RULESETS,
    ACCOUNTS_MY_RULESETS,
    ACCOUNTS_RECENT_RULESETS,
    ACCOUNTS_PUBLISH_RULESET,
    ACCOUNTS_SET_RULESET_HIDDEN,
    ACCOUNTS_CREATE_RULESET_DRAFT,
    ACCOUNTS_UPDATE_RULESET_DRAFT,
    ACCOUNTS_DELETE_RULESET_DRAFT,
    ACCOUNTS_REMEMBERED_RULESET,
    ACCOUNTS_SET_REMEMBERED_RULESET,
    ACCOUNTS_SERVICE_URLS,
];
