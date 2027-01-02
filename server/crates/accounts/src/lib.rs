//! The accounts web service: sign-up (open to everyone, with email
//! verification), login, sessions, connect codes, play keys and the data the launcher writes
//! to `user.json`. See docs/backend-design.md sections 2.4 and 3.

pub mod admin;
pub mod api;
pub mod blog;
pub mod bug_reports;
pub mod changelog;
pub mod coins;
pub mod config;
pub mod cursor;
pub mod discord_link;
pub mod error;
pub mod feeds;
pub mod friends;
pub mod global_chat;
pub mod history;
pub mod icons;
pub mod launcher;
pub mod leaderboard;
pub mod links;
pub mod live;
pub mod mail;
pub mod mentions;
pub mod notices;
pub mod own_mods;
pub mod pages;
pub mod password;
pub mod profile;
pub mod queue_stats;
pub mod ranked;
pub mod rooms;
pub mod rulesets;
pub mod room_saves;
pub mod sd_cards;
pub mod search;
pub mod slur_filter;
pub mod social;
pub mod staging_fake;
pub mod store;
pub mod tournaments;
pub mod twitch;
pub mod twos;
pub mod unranked;
pub mod wii_signin;

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::routing::{delete, get, post, put};
use axum::Router;
use common::playkey::PlayKeySecret;
use common::ratelimit::{
    RateLimiter, Window, AUTH_WINDOWS, BLOG_IP_WINDOWS, BUG_REPORT_IP_WINDOWS, DAY, HISTORY_WINDOWS,
    MOD_DOWNLOAD_IP_WINDOWS,
    LEADERBOARD_IP_WINDOWS, MAIL_RECIPIENT_WINDOWS, PROFILE_EDIT_WINDOWS, PROFILE_IP_WINDOWS, ROOMS_WINDOWS,
    ROOM_NAME_WINDOWS, RULESET_EDIT_WINDOWS, RULESET_LOOKUP_IP_WINDOWS, RULESET_PUBLISH_WINDOWS,
    ROOM_SAVE_FETCH_WINDOWS, ROOM_SAVE_UPLOAD_WINDOWS, SD_LISTING_FETCH_WINDOWS, SD_LISTING_UPLOAD_WINDOWS,
    SIGNUP_IP_WINDOWS, TAG_CHECK_WINDOWS, FRIEND_REQUEST_WINDOWS, COIN_PAY_WINDOWS, WII_CODE_IP_WINDOWS,
    TOURNAMENT_CHAT_WINDOWS, TOURNAMENT_CREATE_WINDOWS, TOURNAMENT_IP_WINDOWS, TOURNAMENT_VIEW_IP_WINDOWS,
};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;

pub use config::Config;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub cfg: Arc<Config>,
    pub secret: PlayKeySecret,
    pub mailer: Arc<dyn mail::Mailer>,
    pub limits: Arc<Mutex<Limits>>,
    pub hash_params: password::HashParams,
    pub dummy_hash: String,
    /// mm's status (online count, public rooms) for `GET /v1/rooms`.
    pub mm_status: Arc<rooms::MmStatusSource>,
    /// The launchers online: presence, DMs and invites (`GET /v1/social/stream`).
    pub social: Arc<social::SocialHub>,
    /// Spectators and spectator chat (`/v1/live`).
    pub live: Arc<live::LiveHub>,
    /// Each launcher's friends, for the friends-only rooms in `GET /v1/rooms`.
    pub friend_cache: Arc<friends::FriendCache>,
    /// The slur check of names and codes (off without `DEEPINFRA_API_KEY`).
    pub slur_filter: Arc<slur_filter::SlurFilter>,
    /// `GET /v1/rooms`' `queueEta`, refreshed by [`queue_stats::eta_watcher`].
    pub queue_eta: Arc<queue_stats::EtaCache>,
    /// Each tournament set's room in mm, by its key ([`tournaments::set_rooms`], which keeps it).
    pub tournament_rooms: Arc<std::sync::RwLock<tournaments::set_rooms::SetRooms>>,
    /// Tournaments that changed and whose readers are not told yet ([`tournaments::changes`]).
    pub tournament_changes: Arc<tournaments::changes::Changes>,
    /// Tournaments as a reader without a session sees them, shared for a few seconds
    /// ([`tournaments::get`]).
    pub tournament_views: Arc<tournaments::ViewCache>,
    /// Twitch connects and the live streams (`/v1/twitch/streams`), refreshed by [`twitch::poller`].
    pub twitch: Arc<twitch::TwitchHub>,
    /// Discord connects waiting for Discord's sign-in (`/v1/me/discord/connect`).
    pub discord: Arc<discord_link::DiscordHub>,
    /// The launchers' searches of several games (`/v1/me/search`, docs/design/every-game.md).
    pub search: Arc<search::SearchBook>,
}

impl AppState {
    pub fn new(pool: PgPool, cfg: Config, mailer: Arc<dyn mail::Mailer>) -> anyhow::Result<Self> {
        let secret = PlayKeySecret::parse(&cfg.play_key_secret)?;
        let hash_params = password::HashParams { memory_kib: cfg.argon2_memory_kib, iterations: cfg.argon2_iterations };
        let slur_filter = Arc::new(slur_filter::SlurFilter::new(&cfg.slur_filter, pool.clone())?);
        Ok(AppState {
            pool,
            secret,
            mailer,
            limits: Arc::new(Mutex::new(Limits::new(cfg.mail.mail_daily_limit))),
            hash_params,
            dummy_hash: password::dummy_hash(hash_params),
            mm_status: Arc::new(rooms::MmStatusSource::new(&cfg.mm_status_url)),
            social: Arc::new(social::SocialHub::new(!cfg.disable_rate_limits)),
            live: Arc::new(live::LiveHub::new(!cfg.disable_rate_limits)),
            friend_cache: Arc::new(friends::FriendCache::default()),
            slur_filter,
            queue_eta: Arc::new(queue_stats::EtaCache::default()),
            tournament_rooms: Arc::default(),
            tournament_changes: Arc::default(),
            tournament_views: Arc::default(),
            twitch: Arc::new(twitch::TwitchHub::default()),
            discord: Arc::new(discord_link::DiscordHub::default()),
            search: Arc::new(search::SearchBook::default()),
            cfg: Arc::new(cfg),
        })
    }
}

/// The rate limiters (in memory, per process). Values and reasons: `server/README.md`, "Rate limits".
pub struct Limits {
    /// [`AUTH_WINDOWS`], keyed `<what>:<ip, email or uid>`.
    pub auth: RateLimiter<String>,
    /// Accounts created per client IP (IPv6 per /64): [`SIGNUP_IP_WINDOWS`].
    pub signup_ip: RateLimiter<IpAddr>,
    /// Wii sign-in codes per client IP (IPv6 per /64): [`WII_CODE_IP_WINDOWS`].
    pub wii_code_ip: RateLimiter<IpAddr>,
    /// Emails to one recipient: [`MAIL_RECIPIENT_WINDOWS`], keyed `verify:<uid>` or `reset:<email>`.
    pub mail_to: RateLimiter<String>,
    /// Verification emails (sign-ups and resends) from all clients together.
    pub verify_mail: RateLimiter<()>,
    /// Password-reset emails from all clients together.
    pub reset_mail: RateLimiter<()>,
    /// Leaderboard pages per client IP (IPv6 per /64): [`LEADERBOARD_IP_WINDOWS`].
    pub leaderboard_ip: RateLimiter<IpAddr>,
    /// Match history pages per account: [`HISTORY_WINDOWS`].
    pub history: RateLimiter<uuid::Uuid>,
    /// Room list requests per account: [`ROOMS_WINDOWS`].
    pub rooms: RateLimiter<uuid::Uuid>,
    /// Room names set per account: [`ROOM_NAME_WINDOWS`].
    pub room_name: RateLimiter<uuid::Uuid>,
    /// In-game name tags checked per account: [`TAG_CHECK_WINDOWS`].
    pub tag_check: RateLimiter<uuid::Uuid>,
    /// Live game list requests per account: [`ROOMS_WINDOWS`] as well.
    pub live: RateLimiter<uuid::Uuid>,
    /// Tournament chat lines per account: [`TOURNAMENT_CHAT_WINDOWS`].
    pub tournament_chat: RateLimiter<uuid::Uuid>,
    /// Tournaments created per account: [`TOURNAMENT_CREATE_WINDOWS`].
    pub tournament_create: RateLimiter<uuid::Uuid>,
    /// Tournament reads without a session per client IP (IPv6 per /64): [`TOURNAMENT_IP_WINDOWS`].
    pub tournament_ip: RateLimiter<IpAddr>,
    /// Every tournament read without a session per client IP, the shared ones too:
    /// [`TOURNAMENT_VIEW_IP_WINDOWS`].
    pub tournament_view_ip: RateLimiter<IpAddr>,
    /// Rulesets published per account: [`RULESET_PUBLISH_WINDOWS`].
    pub ruleset_publish: RateLimiter<uuid::Uuid>,
    /// Ruleset lookups per client IP (IPv6 per /64): [`RULESET_LOOKUP_IP_WINDOWS`].
    pub ruleset_lookup_ip: RateLimiter<IpAddr>,
    /// Profile lookups and pages per client IP (IPv6 per /64): [`PROFILE_IP_WINDOWS`].
    pub profile_ip: RateLimiter<IpAddr>,
    /// Profile changes per account: [`PROFILE_EDIT_WINDOWS`].
    pub profile_edit: RateLimiter<uuid::Uuid>,
    /// The account's own ruleset calls: [`RULESET_EDIT_WINDOWS`].
    pub ruleset_edit: RateLimiter<uuid::Uuid>,
    /// Bug reports per client IP (IPv6 per /64): [`BUG_REPORT_IP_WINDOWS`].
    pub bug_report_ip: RateLimiter<IpAddr>,
    /// SD card listings uploaded per account: [`SD_LISTING_UPLOAD_WINDOWS`].
    pub sd_listing_upload: RateLimiter<uuid::Uuid>,
    /// SD card listings fetched per account: [`SD_LISTING_FETCH_WINDOWS`].
    pub sd_listing_fetch: RateLimiter<uuid::Uuid>,
    /// Lobby saves uploaded per account: [`ROOM_SAVE_UPLOAD_WINDOWS`].
    pub room_save_upload: RateLimiter<uuid::Uuid>,
    /// Lobby saves fetched per account: [`ROOM_SAVE_FETCH_WINDOWS`].
    pub room_save_fetch: RateLimiter<uuid::Uuid>,
    /// Our own mods downloaded per client IP (IPv6 per /64): [`MOD_DOWNLOAD_IP_WINDOWS`].
    pub mod_download_ip: RateLimiter<IpAddr>,
    /// Blog pages per client IP (IPv6 per /64): [`BLOG_IP_WINDOWS`].
    pub blog_ip: RateLimiter<IpAddr>,
    /// Friend requests sent per account: [`FRIEND_REQUEST_WINDOWS`].
    pub friend_requests: RateLimiter<uuid::Uuid>,
    /// Coin payments from the launcher per account: [`COIN_PAY_WINDOWS`].
    pub coin_pay: RateLimiter<uuid::Uuid>,
}

impl Limits {
    /// Splits the daily email cap (`MAIL_DAILY_LIMIT`) between the two kinds of email, so a
    /// flood of one cannot use up the other's share: two thirds for verification emails, the
    /// rest for password resets (60 and 30 with the default 90). Sign-up answers 429 once the
    /// verification share of the last 24 hours is used up, rather than creating accounts whose
    /// email cannot be sent.
    pub fn new(mail_daily_limit: u32) -> Self {
        let (verify, reset) = Self::mail_budgets(mail_daily_limit);
        Limits {
            auth: RateLimiter::new(&AUTH_WINDOWS),
            signup_ip: RateLimiter::new(&SIGNUP_IP_WINDOWS),
            wii_code_ip: RateLimiter::new(&WII_CODE_IP_WINDOWS),
            mail_to: RateLimiter::new(&MAIL_RECIPIENT_WINDOWS),
            verify_mail: RateLimiter::new(&[Window::new(verify, DAY)]),
            reset_mail: RateLimiter::new(&[Window::new(reset, DAY)]),
            leaderboard_ip: RateLimiter::new(&LEADERBOARD_IP_WINDOWS),
            history: RateLimiter::new(&HISTORY_WINDOWS),
            rooms: RateLimiter::new(&ROOMS_WINDOWS),
            room_name: RateLimiter::new(&ROOM_NAME_WINDOWS),
            tag_check: RateLimiter::new(&TAG_CHECK_WINDOWS),
            live: RateLimiter::new(&ROOMS_WINDOWS),
            tournament_chat: RateLimiter::new(&TOURNAMENT_CHAT_WINDOWS),
            tournament_create: RateLimiter::new(&TOURNAMENT_CREATE_WINDOWS),
            tournament_ip: RateLimiter::new(&TOURNAMENT_IP_WINDOWS),
            tournament_view_ip: RateLimiter::new(&TOURNAMENT_VIEW_IP_WINDOWS),
            ruleset_publish: RateLimiter::new(&RULESET_PUBLISH_WINDOWS),
            ruleset_lookup_ip: RateLimiter::new(&RULESET_LOOKUP_IP_WINDOWS),
            profile_ip: RateLimiter::new(&PROFILE_IP_WINDOWS),
            profile_edit: RateLimiter::new(&PROFILE_EDIT_WINDOWS),
            ruleset_edit: RateLimiter::new(&RULESET_EDIT_WINDOWS),
            bug_report_ip: RateLimiter::new(&BUG_REPORT_IP_WINDOWS),
            sd_listing_upload: RateLimiter::new(&SD_LISTING_UPLOAD_WINDOWS),
            sd_listing_fetch: RateLimiter::new(&SD_LISTING_FETCH_WINDOWS),
            room_save_upload: RateLimiter::new(&ROOM_SAVE_UPLOAD_WINDOWS),
            room_save_fetch: RateLimiter::new(&ROOM_SAVE_FETCH_WINDOWS),
            mod_download_ip: RateLimiter::new(&MOD_DOWNLOAD_IP_WINDOWS),
            blog_ip: RateLimiter::new(&BLOG_IP_WINDOWS),
            friend_requests: RateLimiter::new(&FRIEND_REQUEST_WINDOWS),
            coin_pay: RateLimiter::new(&COIN_PAY_WINDOWS),
        }
    }

    /// (verification, reset) emails per 24 hours for a daily cap. Each at least 1.
    pub fn mail_budgets(mail_daily_limit: u32) -> (usize, usize) {
        let total = mail_daily_limit as usize;
        let verify = (total * 2 / 3).max(1);
        (verify, total.saturating_sub(verify).max(1))
    }
}

pub fn router(state: AppState) -> Router {
    // A bug report's logs zip is the one large body; everything else stays at 16 KiB. The upload
    // checks BUG_REPORT_MAX_LOGS_BYTES itself (with a message the launcher shows); this is a
    // backstop above it.
    let logs_limit = usize::try_from(state.cfg.bug_report_max_logs_bytes.saturating_mul(2)).unwrap_or(usize::MAX);
    let uploads = Router::new()
        .route("/v1/bug-reports/{id}/logs", put(bug_reports::upload_logs))
        .layer(RequestBodyLimitLayer::new(logs_limit));
    // An SD card listing (a few MB for an 8 GB card): its own limit, checked in the upload too.
    let listing_limit = usize::try_from(state.cfg.sd_listing_max_bytes).unwrap_or(usize::MAX);
    let listings = Router::new()
        .route("/v1/sd-cards/{root}/listing", get(sd_cards::download).put(sd_cards::upload))
        .layer(RequestBodyLimitLayer::new(listing_limit));
    // A lobby's save (room_saves.rs): a few hundred KB, checked in the upload too.
    let room_saves = Router::new()
        .route("/v1/room-saves/{key}", get(room_saves::download).put(room_saves::upload))
        .layer(RequestBodyLimitLayer::new(room_saves::MAX_PACK_BYTES + 64 * 1024));
    // The blog's editor calls: a post's Markdown (up to 1 MiB) and the image and video uploads
    // (BLOG_MEDIA_MAX_BYTES, checked in the upload; this is a backstop above it).
    let blog_posts = Router::new()
        .route("/v1/blog/posts", get(blog::list_posts).post(blog::create_post))
        .route("/v1/blog/posts/{id}", get(blog::get_post).put(blog::update_post).delete(blog::delete_post))
        .route("/v1/blog/posts/{id}/publish", post(blog::publish_post))
        .route("/v1/blog/posts/{id}/unpublish", post(blog::unpublish_post))
        .route("/v1/blog/render", post(blog::render_preview))
        .layer(RequestBodyLimitLayer::new(blog::MAX_POST_BYTES + 64 * 1024));
    let media_limit = usize::try_from(state.cfg.blog_media_max_bytes.saturating_add(1024 * 1024)).unwrap_or(usize::MAX);
    let blog_media =
        Router::new().route("/v1/blog/media", put(blog::upload_media)).layer(RequestBodyLimitLayer::new(media_limit));
    // Our own mods (own_mods.rs): an upload is a mod's file or a picture, checked there too.
    let mod_edits = Router::new()
        .route("/v1/admin/mods", get(own_mods::admin_list).post(own_mods::admin_add))
        .route("/v1/admin/mods/{id}", put(own_mods::admin_change).delete(own_mods::admin_remove))
        .layer(RequestBodyLimitLayer::new(own_mods::MAX_BODY));
    let mod_files = Router::new()
        .route("/v1/admin/mods/files", put(own_mods::upload))
        .layer(RequestBodyLimitLayer::new(own_mods::MAX_MOD_BYTES as usize + 1024 * 1024));
    // Tournaments: while they are hidden from a caller (`pp-admin tournament who-sees testers`),
    // tournaments::access::gate answers for every one of these.
    let tournament_routes = Router::new()
        .route("/v1/tournaments", get(tournaments::list).post(tournaments::create))
        .route("/v1/tournaments/{code}", get(tournaments::get).put(tournaments::update).delete(tournaments::delete))
        .route("/v1/tournaments/{code}/preview", get(tournaments::preview))
        .route("/v1/tournaments/{code}/state", post(tournaments::set_state))
        .route("/v1/tournaments/{code}/staff/{uid}", put(tournaments::set_staff).delete(tournaments::remove_staff))
        .route("/v1/tournaments/{code}/events", post(tournaments::add_event))
        .route(
            "/v1/tournaments/{code}/events/{event}",
            put(tournaments::update_event).delete(tournaments::delete_event),
        )
        .route("/v1/tournaments/{code}/events/{event}/state", post(tournaments::set_event_state))
        .route("/v1/tournaments/{code}/events/{event}/seeds", put(tournaments::set_seeds))
        .route("/v1/tournaments/{code}/events/{event}/platform", put(tournaments::follow::set))
        .route("/v1/tournaments/{code}/events/{event}/players/{uid}", post(tournaments::player_action))
        .route("/v1/tournaments/{code}/events/{event}/sets/{id}", post(tournaments::set))
        .route("/v1/tournaments/{code}/chat", get(tournaments::chat::room).post(tournaments::chat::say))
        .route("/v1/tournaments/{code}/chat/{id}", put(tournaments::chat::pin).delete(tournaments::chat::remove))
        .route("/v1/tournaments/{code}/threads", get(tournaments::chat::threads))
        .route(
            "/v1/tournaments/{code}/threads/{uid}",
            get(tournaments::chat::thread).post(tournaments::chat::say_to_staff),
        )
        .route(
            "/v1/tournaments/{code}/events/{event}/sets/{id}/chat",
            get(tournaments::chat::set_chat).post(tournaments::chat::say_in_set),
        )
        .route("/v1/tournaments/{code}/read", put(tournaments::chat::mark_read))
        .route("/v1/tournaments/chats/unread", get(tournaments::chat::unread))
        .route("/v1/tournaments/matches", post(tournaments::played::of_matches))
        .route("/v1/tournaments/{code}/platform", put(tournaments::platform::set))
        .route("/v1/tournaments/{code}/platform/check", post(tournaments::platform::check))
        .route("/v1/tournaments/{code}/platform/match", put(tournaments::platform::match_))
        .route("/v1/tournaments/{code}/platform/fix", post(tournaments::platform::fix))
        .route("/v1/admin/tournaments/{code}/featured", put(tournaments::set_featured))
        .route("/v1/admin/tournaments/beta", get(tournaments::access::lists))
        .route(
            "/v1/admin/tournaments/beta/{list}/{uid}",
            put(tournaments::access::add).delete(tournaments::access::remove),
        )
        .route("/v1/tournaments/watch", post(tournaments::changes::watch))
        .route_layer(axum::middleware::from_fn_with_state(state.clone(), tournaments::changes::note))
        .route_layer(axum::middleware::from_fn_with_state(state.clone(), tournaments::access::gate));
    Router::new()
        .route("/v1/auth/signup", post(api::signup))
        .route("/v1/auth/login", post(api::login))
        .route("/v1/auth/logout", post(api::logout))
        .route("/v1/auth/verify-email", post(api::verify_email))
        .route("/v1/auth/verify-email/resend", post(api::resend_verification))
        .route("/v1/auth/password-reset/request", post(api::password_reset_request))
        .route("/v1/auth/password-reset/confirm", post(api::password_reset_confirm))
        .route("/v1/auth/change-password", post(api::change_password))
        .route("/v1/auth/change-email", post(api::change_email))
        .route("/v1/auth/wii/start", post(wii_signin::start))
        .route("/v1/auth/wii/approve", post(wii_signin::approve))
        .route("/v1/auth/wii/poll", post(wii_signin::poll))
        .route("/v1/me", get(api::get_me))
        .route("/v1/me/netplay", post(api::init_netplay))
        .route("/v1/me/rename", post(api::rename))
        .route("/v1/me/accept-rules", post(api::accept_rules))
        .route("/v1/me/links", get(links::list))
        .route("/v1/me/links/startgg", post(links::start_startgg).delete(links::unlink_startgg))
        .route("/v1/me/links/parry", delete(links::unlink_parry))
        .route("/v1/me/links/parry/reset", post(links::reset_parry))
        .route("/v1/me/links/requests/{id}", post(links::answer))
        .route("/v1/link/startgg/start", get(links::startgg_start))
        .route("/v1/link/startgg/callback", get(links::startgg_callback))
        .route(
            "/v1/link/startgg/pending",
            get(links::pending_startgg).post(links::approve_startgg).delete(links::cancel_startgg),
        )
        .route("/v1/me/user-json", get(api::user_json))
        .route("/v1/me/cooldown", get(api::get_cooldown))
        .route("/v1/me/cooldown/dismiss", post(api::dismiss_cooldown))
        .route("/v1/me/matches", get(history::my_matches))
        .route("/v1/me/opponents", get(history::my_opponents))
        .route("/user/{uid}", get(api::public_user))
        .route("/v1/profiles/{id}", get(profile::lookup))
        .route("/v1/icons/{file}", get(icons::file))
        .route("/v1/me/profile", put(profile::update))
        .route("/profile/{slug}", get(profile::page))
        .route("/profile/profile.css", get(profile::site_file))
        .route("/assets/{*path}", get(profile::site_file))
        .route("/v1/blog/latest", get(blog::latest_post))
        .route("/blog", get(blog::index_page))
        .route("/blog/", get(blog::index_redirect))
        .route("/blog/sitemap.xml", get(blog::sitemap))
        .route("/blog/{slug}", get(blog::post_page))
        .route("/blog/media/{name}", get(blog::media_file))
        .route("/blog/blog.css", get(profile::site_file))
        .route("/blog/write/", get(profile::site_file))
        .route("/blog/write/{file}", get(profile::site_file))
        .route("/v1/changelogs", get(changelog::page))
        .route("/v1/changelogs/latest", get(changelog::latest))
        .route("/login", get(blog::login_redirect))
        // The website's tournament page, for a server without nginx (staging): its files, and the
        // page itself for any code.
        .route("/t/tournament.css", get(profile::site_file))
        .route("/t/tournament.js", get(profile::site_file))
        .route("/t/{code}", get(tournaments::site_page))
        .route("/link", get(links::link_redirect))
        .route("/link/", get(profile::site_file))
        .route("/link/{file}", get(profile::site_file))
        .route("/login/", get(profile::site_file))
        .route("/login/{file}", get(profile::site_file))
        .route("/auth/{file}", get(profile::site_file))
        .route("/wii/signin/", get(profile::site_file))
        .route("/wii/signin/{file}", get(profile::site_file))
        .route("/v1/ranked/report-game", post(ranked::report_game))
        .route("/v1/ranked/report-leave", post(ranked::report_leave))
        .route("/v1/ranked/result", get(ranked::result))
        .route("/v1/ranked/leaderboard", get(leaderboard::leaderboard))
        .route("/v1/ranked/ranks", get(leaderboard::ranks))
        .route("/v1/me/friends/leaderboard", get(leaderboard::friends_leaderboard))
        .route("/v1/rooms", get(rooms::rooms))
        .route("/v1/me/search", get(search::status).post(search::start).delete(search::cancel))
        .route("/v1/mod-rooms/{code}", get(rooms::mod_room))
        .route("/v1/me/room-name", put(rooms::set_room_name))
        .route("/v1/tag-check", post(slur_filter::check_tag))
        .route("/v1/friends", get(friends::list))
        .route("/v1/friends/requests", post(friends::request))
        .route("/v1/friends/requests/{uid}", delete(friends::cancel))
        .route("/v1/friends/requests/{uid}/accept", post(friends::accept))
        .route("/v1/friends/requests/{uid}/decline", post(friends::decline))
        .route("/v1/friends/{uid}", delete(friends::remove))
        .route("/v1/me/ignores", get(friends::ignores_list))
        .route("/v1/me/ignores/import", post(friends::import))
        .route("/v1/me/ignores/{uid}", put(friends::ignore).delete(friends::unignore))
        .merge(tournament_routes)
        .route("/v1/admin/players", get(admin::players))
        .route("/v1/admin/users/{uid}", get(admin::user).put(admin::update_user))
        .route("/v1/admin/users/{uid}/muted", put(admin::set_muted))
        .route("/v1/admin/users/{uid}/banned", put(admin::set_banned))
        .route("/v1/admin/users/{uid}/chat", get(global_chat::user_lines))
        .route("/v1/admin/codes", get(admin::code_owner))
        .route("/v1/admin/rooms/{code}/name", put(admin::rename_room))
        .route("/v1/admin/chat/{id}", delete(global_chat::delete))
        .route("/v1/admin/notices", post(notices::post))
        .route("/v1/bot/chat", get(global_chat::bot_feed))
        .route("/v1/bot/bug-reports", get(bug_reports::bot_list))
        .route("/v1/bot/bug-reports/{id}/logs", get(bug_reports::bot_logs))
        .route("/v1/bot/coins/top", get(coins::bot_top))
        .route("/v1/bot/coins/pay", post(coins::bot_pay))
        .route("/v1/bot/coins/{discord_id}", get(coins::bot_balance))
        .route("/v1/me/coins", get(coins::me))
        .route("/v1/me/coins/pay", post(coins::me_pay))
        .route("/v1/rulesets", get(rulesets::browse).post(rulesets::publish))
        .route("/v1/rulesets/{code}", get(rulesets::lookup))
        .route("/v1/rulesets/{code}/preview", get(rulesets::preview))
        .route("/v1/me/rulesets", get(rulesets::mine))
        .route("/v1/me/rulesets/recent", get(rulesets::recent))
        .route("/v1/me/rulesets/{code}/hidden", put(rulesets::set_hidden))
        .route("/v1/me/ruleset-drafts", post(rulesets::create_draft))
        .route(
            "/v1/me/ruleset-drafts/{id}",
            get(rulesets::get_draft).put(rulesets::update_draft).delete(rulesets::delete_draft),
        )
        .route("/v1/me/ruleset", get(rulesets::remembered).put(rulesets::set_remembered))
        .route("/v1/social/stream", get(social::stream))
        .route("/v1/social/feeds", post(social::feeds))
        .route("/v1/social/alive", post(social::alive))
        .route("/v1/social/dm", post(social::dm))
        .route("/v1/social/dm/report", post(social::report_dm))
        .route("/v1/social/chat", get(global_chat::history).post(global_chat::send))
        .route("/v1/social/chat/{id}/report", post(global_chat::report))
        .route("/v1/social/invite", post(social::invite))
        .route("/v1/social/invite/answer", post(social::answer))
        .route("/v1/me/twitch", get(twitch::me).delete(twitch::disconnect))
        .route("/v1/me/twitch/connect", post(twitch::connect))
        .route("/v1/twitch/callback", get(twitch::callback))
        .route("/v1/twitch/streams", get(twitch::streams))
        .route("/v1/me/discord", get(discord_link::me).delete(discord_link::disconnect))
        .route("/v1/me/discord/connect", post(discord_link::connect))
        .route("/v1/discord/callback", get(discord_link::callback))
        .route("/v1/live", get(live::list))
        .route("/v1/live/{id}/watch", get(live::watch))
        .route("/v1/live/{id}/chat", post(live::chat))
        .route("/v1/live/{id}/report", post(live::report))
        .route("/v1/live/{id}/spectators", get(live::spectators))
        .route("/verify-email", get(pages::verify_email_page))
        .route("/reset-password", get(pages::reset_password_page).post(pages::reset_password_submit))
        .route("/healthz", get(api::healthz))
        .route("/v1/launcher", get(launcher::settings))
        .route("/v1/games", get(launcher::games))
        .route("/v1/mods", get(own_mods::list))
        .route("/v1/mods/pictures/{name}", get(own_mods::picture))
        .route("/v1/mods/{id}/{file}", get(own_mods::download))
        .route("/v1/bug-reports", post(bug_reports::create))
        .layer(RequestBodyLimitLayer::new(16 * 1024))
        .merge(uploads)
        .merge(listings)
        .merge(room_saves)
        .merge(blog_posts)
        .merge(blog_media)
        .merge(mod_edits)
        .merge(mod_files)
        .layer(json_gzip())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// The test [`json_gzip`] compresses by: a response's content type.
type ResponseTest =
    fn(axum::http::StatusCode, axum::http::Version, &axum::http::HeaderMap, &axum::http::Extensions) -> bool;

/// Gzips JSON answers of 1 KB or more for clients that accept it (launchers' fetch and browsers do): the room list and
/// the live games shrink about 5x. Nothing else: not the event streams, which go out as they come, nor zips, images and
/// videos, which are packed already.
fn json_gzip() -> tower_http::compression::CompressionLayer<
    tower_http::compression::predicate::And<tower_http::compression::predicate::SizeAbove, ResponseTest>,
> {
    use tower_http::compression::predicate::{Predicate, SizeAbove};
    fn is_json(
        _: axum::http::StatusCode,
        _: axum::http::Version,
        h: &axum::http::HeaderMap,
        _: &axum::http::Extensions,
    ) -> bool {
        h.get(axum::http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("application/json"))
    }
    tower_http::compression::CompressionLayer::new()
        .gzip(true)
        .compress_when(SizeAbove::new(1024).and(is_json as ResponseTest))
}

pub async fn connect_db(url: &str) -> anyhow::Result<PgPool> {
    Ok(PgPoolOptions::new().max_connections(10).connect(url).await?)
}

/// Serves on an already-bound listener, with the ranked sweeper ([`ranked::sweeper`]) alongside.
pub async fn serve(listener: tokio::net::TcpListener, state: AppState) -> anyhow::Result<()> {
    let sweeper = ranked::sweeper(
        state.pool.clone(),
        state.social.clone(),
        state.cfg.ranked_timing(),
        std::time::Duration::from_secs(state.cfg.ranked_sweep_secs),
    );
    global_chat::restore(&state).await;
    notices::restore(&state).await;
    let chat_pruner = global_chat::pruner(state.pool.clone());
    let room_watcher = social::room_watcher(state.clone());
    let account_watcher = social::account_watcher(state.clone());
    let live_ticker = live::ticker(state.live.clone());
    let eta_watcher = queue_stats::eta_watcher(state.pool.clone(), state.queue_eta.clone());
    let tournament_ticker = tournaments::ticker(state.clone());
    let tournament_rooms = tournaments::set_rooms::ticker(state.clone());
    let tournament_changes = tournaments::changes::sender(state.clone());
    let tournament_access = tournaments::changes::access_watcher(state.clone());
    let tournament_platforms = tournaments::platform::poller(state.clone());
    let tournament_links = tournaments::follow::follower(state.clone());
    let twitch_poller = twitch::poller(state.clone());
    let search_ticker = search::ticker(state.clone());
    let notice_watcher = notices::watcher(state.clone());
    let mod_sweeper = own_mods::sweeper(state.clone());
    let app = router(state).into_make_service_with_connect_info::<SocketAddr>();
    tokio::select! {
        r = axum::serve(listener, app) => r?,
        () = sweeper => {}
        () = room_watcher => {}
        () = account_watcher => {}
        () = live_ticker => {}
        () = eta_watcher => {}
        () = tournament_ticker => {}
        () = tournament_rooms => {}
        () = tournament_changes => {}
        () = tournament_access => {}
        () = tournament_platforms => {}
        () = tournament_links => {}
        () = twitch_poller => {}
        () = search_ticker => {}
        () = chat_pruner => {}
        () = notice_watcher => {}
        () = mod_sweeper => {}
    }
    Ok(())
}

/// Everything `main` does: connect, migrate, build the mailer, serve.
pub async fn run(cfg: Config) -> anyhow::Result<()> {
    let pool = connect_db(&cfg.database_url).await?;
    if cfg.run_migrations {
        common::db::MIGRATOR.run(&pool).await?;
        ranked::backfill_tiers(&pool).await?;
        unranked::backfill(&pool).await?;
    }
    let mailer = mail::from_config(&cfg.mail)?;
    tracing::info!(
        mailer = ?cfg.mailer_kind(),
        mail = %mail::describe(&cfg.mail),
        mail_daily_limit = cfg.mail.mail_daily_limit,
        "accounts starting"
    );
    let listener = tokio::net::TcpListener::bind(cfg.listen).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    let state = AppState::new(pool, cfg, mailer)?;
    tracing::info!("slur filter {}", state.slur_filter.describe());
    serve(listener, state).await
}

#[cfg(test)]
mod tests {
    use super::Limits;

    #[test]
    fn mail_budgets_split_the_daily_cap() {
        assert_eq!(Limits::mail_budgets(90), (60, 30));
        assert_eq!(Limits::mail_budgets(250), (166, 84));
        // Never a zero-sized window.
        assert_eq!(Limits::mail_budgets(1), (1, 1));
        assert_eq!(Limits::mail_budgets(0), (1, 1));
    }
}
