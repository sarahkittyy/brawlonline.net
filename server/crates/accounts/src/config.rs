//! Configuration, from flags or environment variables (systemd `EnvironmentFile`,
//! or `server/.env` in development).

use std::net::SocketAddr;

use clap::{Args, Parser, ValueEnum};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum MailerKind {
    /// Send through Resend's HTTP API (needs RESEND_API_KEY).
    Resend,
    /// Send through Brevo's transactional email HTTP API (needs BREVO_API_KEY, an API v3 key).
    Brevo,
    /// Send through an SMTP submission server (needs SMTP_HOST; see SMTP_*).
    Smtp,
    /// Print emails to stdout (development).
    Stdout,
    /// Append emails as JSON lines to MAIL_FILE (development, tests, production before a provider).
    File,
}

/// How the SMTP connection is encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum SmtpTls {
    /// Plain connect, then STARTTLS, which is required (port 587).
    #[default]
    Starttls,
    /// TLS from the first byte ("implicit TLS", SMTPS, port 465).
    Tls,
    /// No encryption. Only allowed for a test server on a loopback address.
    None,
}

/// A configuration value that never appears in logs or `Debug` output.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Secret(s.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_empty() { "Secret(<empty>)" } else { "Secret(<redacted>)" })
    }
}

impl std::str::FromStr for Secret {
    type Err = std::convert::Infallible;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Secret(s.to_string()))
    }
}

/// Outgoing email settings. Shared by `accounts` and the admin CLI
/// (`user reset-password --send-email`), so both send mail the same way.
#[derive(Debug, Clone, Args)]
pub struct MailConfig {
    /// Mail transport. Defaults to `resend` when RESEND_API_KEY is set, else `brevo` when
    /// BREVO_API_KEY is set, else `stdout`.
    #[arg(long, env = "MAILER", value_enum)]
    pub mailer: Option<MailerKind>,

    #[arg(long, env = "RESEND_API_KEY", hide_env_values = true)]
    pub resend_api_key: Option<Secret>,

    /// Resend API endpoint (overridable for tests against a fake server).
    #[arg(long, env = "RESEND_API_URL", default_value = "https://api.resend.com/emails")]
    pub resend_api_url: String,

    /// Brevo API v3 key (`xkeysib-...`) for MAILER=brevo. Not an SMTP key.
    #[arg(long, env = "BREVO_API_KEY", hide_env_values = true)]
    pub brevo_api_key: Option<Secret>,

    /// Brevo transactional email endpoint (overridable for tests against a fake server).
    #[arg(long, env = "BREVO_API_URL", default_value = "https://api.brevo.com/v3/smtp/email")]
    pub brevo_api_url: String,

    /// Sender: `Name <address>` or a bare address. The provider must accept its domain.
    #[arg(long, env = "MAIL_FROM", default_value = "Brawl Online <noreply@brawlonline.net>")]
    pub mail_from: String,

    /// File for the `file` mailer.
    #[arg(long, env = "MAIL_FILE", default_value = "mail.jsonl")]
    pub mail_file: String,

    /// Stop sending after this many emails per UTC day (per process). accounts gives two
    /// thirds of it to verification emails and the rest to password resets. Keep it below the
    /// provider's daily quota (Brevo free: 300), leaving room for the admin CLI.
    #[arg(long, env = "MAIL_DAILY_LIMIT", default_value_t = 90)]
    pub mail_daily_limit: u32,

    /// SMTP server for MAILER=smtp, e.g. smtp-relay.brevo.com.
    #[arg(long, env = "SMTP_HOST")]
    pub smtp_host: Option<String>,

    /// SMTP port. Default 587 (465 with SMTP_TLS=tls).
    #[arg(long, env = "SMTP_PORT")]
    pub smtp_port: Option<u16>,

    /// SMTP login. Leave unset for a server without authentication.
    #[arg(long, env = "SMTP_USERNAME", hide_env_values = true)]
    pub smtp_username: Option<String>,

    #[arg(long, env = "SMTP_PASSWORD", hide_env_values = true)]
    pub smtp_password: Option<Secret>,

    /// SMTP encryption: starttls (required, port 587), tls (implicit, port 465),
    /// or none (a local test server only).
    #[arg(long, env = "SMTP_TLS", value_enum, default_value_t = SmtpTls::Starttls)]
    pub smtp_tls: SmtpTls,

    /// Give up on one SMTP send (connect to QUIT) after this many seconds.
    #[arg(long, env = "SMTP_TIMEOUT_SECS", default_value_t = 15)]
    pub smtp_timeout_secs: u64,
}

impl MailConfig {
    pub fn mailer_kind(&self) -> MailerKind {
        let set = |k: &Option<Secret>| k.as_ref().is_some_and(|k| !k.is_empty());
        self.mailer.unwrap_or(if set(&self.resend_api_key) {
            MailerKind::Resend
        } else if set(&self.brevo_api_key) {
            MailerKind::Brevo
        } else {
            MailerKind::Stdout
        })
    }

    pub fn smtp_port(&self) -> u16 {
        self.smtp_port.unwrap_or(if self.smtp_tls == SmtpTls::Tls { 465 } else { 587 })
    }

    /// Settings for tests: stdout, and every network endpoint unreachable.
    pub fn for_tests() -> Self {
        MailConfig {
            mailer: Some(MailerKind::Stdout),
            resend_api_key: None,
            resend_api_url: "http://127.0.0.1:9/never".into(),
            brevo_api_key: None,
            brevo_api_url: "http://127.0.0.1:9/never".into(),
            mail_from: "Brawl Online <noreply@brawlonline.net>".into(),
            mail_file: "mail.jsonl".into(),
            mail_daily_limit: 1000,
            smtp_host: None,
            smtp_port: None,
            smtp_username: None,
            smtp_password: None,
            smtp_tls: SmtpTls::Starttls,
            smtp_timeout_secs: 15,
        }
    }
}

/// [`SlurFilterConfig::slur_filter_models`]'s default (chosen on prod's names, 2026-10-26).
pub const DEFAULT_SLUR_FILTER_MODELS: &str = "mistralai/Mistral-Small-3.2-24B-Instruct-2506";

/// The slur check of display names, connect codes and room names (`crate::slur_filter`). Shared by
/// `accounts` and the admin CLI (`user slur-scan`). Off while DEEPINFRA_API_KEY is unset.
#[derive(Debug, Clone, Args)]
pub struct SlurFilterConfig {
    /// DeepInfra API key. Unset or empty: names and codes are not checked.
    #[arg(long, env = "DEEPINFRA_API_KEY", hide_env_values = true)]
    pub deepinfra_api_key: Option<Secret>,

    /// DeepInfra chat models, comma-separated: asked in turn, a slur only when every one says
    /// YES (more models: fewer false alarms, and only flagged names cost the extra requests).
    #[arg(long, env = "SLUR_FILTER_MODELS", value_delimiter = ',', default_value = DEFAULT_SLUR_FILTER_MODELS)]
    pub slur_filter_models: Vec<String>,

    /// DeepInfra's OpenAI-compatible chat completions URL.
    #[arg(long, env = "SLUR_FILTER_URL", default_value = "https://api.deepinfra.com/v1/openai/chat/completions")]
    pub slur_filter_url: String,

    /// Seconds before each background re-check of a name or code stored while DeepInfra did not
    /// answer (tests shorten them).
    #[arg(
        long,
        env = "SLUR_FILTER_RECHECK_SECS",
        value_delimiter = ',',
        default_value = "30,120,600,3600",
        hide = true
    )]
    pub slur_filter_recheck_secs: Vec<u64>,
}

impl Default for SlurFilterConfig {
    fn default() -> Self {
        SlurFilterConfig {
            deepinfra_api_key: None,
            slur_filter_models: DEFAULT_SLUR_FILTER_MODELS.split(',').map(String::from).collect(),
            slur_filter_url: "http://127.0.0.1:9/never".into(),
            slur_filter_recheck_secs: vec![30, 120, 600, 3600],
        }
    }
}

/// start.gg's OAuth app (`crate::links`, `docs/design/tournaments.md` §6.4). Linking is off while
/// the id or the secret is unset.
#[derive(Debug, Clone, Args)]
pub struct StartggConfig {
    /// The OAuth application's id (start.gg > Developer Settings > OAuth Applications).
    #[arg(long, env = "STARTGG_CLIENT_ID")]
    pub startgg_client_id: Option<String>,

    /// The application's secret. Also what the stored tokens are encrypted under: changing it
    /// forgets every link.
    #[arg(long, env = "STARTGG_CLIENT_SECRET", hide_env_values = true)]
    pub startgg_client_secret: Option<Secret>,

    /// start.gg's consent page.
    #[arg(long, env = "STARTGG_AUTHORIZE_URL", default_value = "https://start.gg/oauth/authorize", hide = true)]
    pub startgg_authorize_url: String,

    /// Where a code is traded for tokens.
    #[arg(long, env = "STARTGG_TOKEN_URL", default_value = "https://api.start.gg/oauth/access_token", hide = true)]
    pub startgg_token_url: String,

    /// Where a token is renewed.
    #[arg(long, env = "STARTGG_REFRESH_URL", default_value = "https://api.start.gg/oauth/refresh", hide = true)]
    pub startgg_refresh_url: String,

    /// start.gg's GraphQL API.
    #[arg(long, env = "STARTGG_API_URL", default_value = "https://api.start.gg/gql/alpha", hide = true)]
    pub startgg_api_url: String,

    /// Testing and staging only: a personal start.gg token (start.gg > Developer Settings >
    /// Personal Access Tokens) that linked tournaments read and write with, in place of their
    /// owners' OAuth tokens. Never on prod.
    #[arg(long, env = "STARTGG_TOKEN", hide = true, hide_env_values = true)]
    pub startgg_token: Option<Secret>,
}

impl Default for StartggConfig {
    /// Off, and pointing nowhere.
    fn default() -> Self {
        let never = || "http://127.0.0.1:9/never".to_string();
        StartggConfig {
            startgg_client_id: None,
            startgg_client_secret: None,
            startgg_authorize_url: never(),
            startgg_token_url: never(),
            startgg_refresh_url: never(),
            startgg_api_url: never(),
            startgg_token: None,
        }
    }
}

/// Twitch (`crate::twitch`, docs/design/twitch-live.md): connecting accounts and live streams. Off
/// while TWITCH_CLIENT_ID or TWITCH_CLIENT_SECRET is unset.
#[derive(Debug, Clone, Args)]
pub struct TwitchConfig {
    /// The Twitch application's Client ID (dev.twitch.tv/console). Its OAuth Redirect URL must be
    /// `<PUBLIC_BASE_URL>/v1/twitch/callback`.
    #[arg(long, env = "TWITCH_CLIENT_ID")]
    pub twitch_client_id: Option<String>,

    /// The Twitch application's Client Secret.
    #[arg(long, env = "TWITCH_CLIENT_SECRET", hide_env_values = true)]
    pub twitch_client_secret: Option<Secret>,

    /// Twitch's OAuth endpoints (`/authorize`, `/token`, `/revoke`; overridable for tests).
    #[arg(long, env = "TWITCH_AUTH_URL", default_value = "https://id.twitch.tv/oauth2")]
    pub twitch_auth_url: String,

    /// Twitch's Helix API (`/users`, `/streams`; overridable for tests).
    #[arg(long, env = "TWITCH_API_URL", default_value = "https://api.twitch.tv/helix")]
    pub twitch_api_url: String,

    /// Seconds between asking Twitch who is live.
    #[arg(long, env = "TWITCH_POLL_SECS", default_value_t = 60)]
    pub twitch_poll_secs: u64,
}

impl Default for TwitchConfig {
    fn default() -> Self {
        TwitchConfig {
            twitch_client_id: None,
            twitch_client_secret: None,
            twitch_auth_url: "http://127.0.0.1:9/never".into(),
            twitch_api_url: "http://127.0.0.1:9/never".into(),
            twitch_poll_secs: 60,
        }
    }
}

/// parry.gg (`crate::tournaments::parry`, `docs/design/tournaments.md` section 20.2): the key of
/// the Brawl Online account there, which a tournament's organizer adds as a manager. Without it
/// a parry.gg tournament's sign-ups cannot be read.
#[derive(Debug, Clone, Args)]
pub struct ParryConfig {
    /// The Brawl Online parry.gg account's API key (its profile > Developer settings > API Keys).
    #[arg(long, env = "PARRY_API_KEY", hide_env_values = true)]
    pub parry_api_key: Option<Secret>,

    /// parry.gg's API (its JSON form and binary gRPC-web are on one address).
    #[arg(long, env = "PARRY_URL", default_value = "https://grpcweb.parry.gg", hide = true)]
    pub parry_url: String,
}

impl Default for ParryConfig {
    /// Off, and pointing nowhere.
    fn default() -> Self {
        ParryConfig { parry_api_key: None, parry_url: "http://127.0.0.1:9/never".to_string() }
    }
}

impl StartggConfig {
    /// The testing token, when there is one ([`StartggConfig::startgg_token`]).
    pub fn token(&self) -> Option<&str> {
        self.startgg_token.as_ref().map(Secret::expose).filter(|token| !token.is_empty())
    }
}

impl ParryConfig {
    /// The key, when there is one.
    pub fn key(&self) -> Option<&str> {
        self.parry_api_key.as_ref().map(Secret::expose).filter(|key| !key.is_empty())
    }
}

/// Discord connect (`crate::discord_link`, docs/design/coins-backend.md): which Discord account is
/// whose, for the Discord bot. Off while DISCORD_CLIENT_ID or DISCORD_CLIENT_SECRET is unset.
#[derive(Debug, Clone, Args)]
pub struct DiscordConfig {
    /// The Discord application's Client ID (discord.com/developers, OAuth2). Its Redirects must
    /// include `<PUBLIC_BASE_URL>/v1/discord/callback`.
    #[arg(long, env = "DISCORD_CLIENT_ID")]
    pub discord_client_id: Option<String>,

    /// The Discord application's Client Secret.
    #[arg(long, env = "DISCORD_CLIENT_SECRET", hide_env_values = true)]
    pub discord_client_secret: Option<Secret>,

    /// Discord's sign-in page base (`/authorize`; overridable for tests).
    #[arg(long, env = "DISCORD_AUTH_URL", default_value = "https://discord.com/oauth2")]
    pub discord_auth_url: String,

    /// Discord's API (`/oauth2/token`, `/oauth2/token/revoke`, `/users/@me`; overridable for tests).
    #[arg(long, env = "DISCORD_API_URL", default_value = "https://discord.com/api")]
    pub discord_api_url: String,
}

impl Default for DiscordConfig {
    fn default() -> Self {
        DiscordConfig {
            discord_client_id: None,
            discord_client_secret: None,
            discord_auth_url: "http://127.0.0.1:9/never".into(),
            discord_api_url: "http://127.0.0.1:9/never".into(),
        }
    }
}

#[derive(Debug, Clone, Parser)]
#[command(name = "accounts", about = "Accounts web service", version)]
pub struct Config {
    /// Postgres connection string.
    #[arg(long, env = "DATABASE_URL")]
    pub database_url: String,

    /// Address to listen on. Production listens on loopback behind Caddy.
    #[arg(long, env = "ACCOUNTS_LISTEN", default_value = "127.0.0.1:8080")]
    pub listen: SocketAddr,

    /// Secret used to derive play keys (hex or base64url, >= 32 bytes). Must be
    /// the same value the mm server uses. `admin gen-secret` prints one.
    #[arg(long, env = "PLAY_KEY_SECRET", hide_env_values = true)]
    pub play_key_secret: String,

    /// Public base URL of this service, used in email links.
    #[arg(long, env = "PUBLIC_BASE_URL", default_value = "http://127.0.0.1:8080")]
    pub public_base_url: String,

    #[command(flatten)]
    pub mail: MailConfig,

    #[command(flatten)]
    pub slur_filter: SlurFilterConfig,

    #[command(flatten)]
    pub startgg: StartggConfig,

    /// Where start.gg sends the browser back to, when not `PUBLIC_BASE_URL`: the address the
    /// OAuth app's redirect URI names (`<this>/v1/link/startgg/callback`, matched exactly), for a
    /// server whose players reach it by another one (a staging server with a "dev" app registered
    /// for `http://localhost:<port>`). The link's first page is served there too, so the browser
    /// carries its cookie back to the callback.
    #[arg(long, env = "STARTGG_CALLBACK_BASE")]
    pub startgg_callback_base: Option<String>,

    #[command(flatten)]
    pub parry: ParryConfig,

    /// Testing and staging: the only tournaments on start.gg and parry.gg that linked events may
    /// write to, as `startgg:<name in its address>` / `parry:<name>`, comma-separated. Empty:
    /// any tournament whose staff linked it.
    #[arg(long, env = "PLATFORM_WRITES_ONLY", default_value = "", hide = true)]
    pub platform_writes_only: String,

    #[command(flatten)]
    pub twitch: TwitchConfig,

    #[command(flatten)]
    pub discord: DiscordConfig,

    /// Require a verified email before a connect code and play key are issued.
    #[arg(long, env = "REQUIRE_EMAIL_VERIFICATION", default_value_t = true, action = clap::ArgAction::Set)]
    pub require_email_verification: bool,

    /// Client version written to user.json `latestVersion`.
    #[arg(long, env = "LATEST_VERSION", default_value = "0.1.0")]
    pub latest_version: String,

    /// Take the client IP from X-Forwarded-For (only behind Caddy).
    #[arg(long, env = "TRUST_PROXY_HEADERS", default_value_t = false, action = clap::ArgAction::Set)]
    pub trust_proxy_headers: bool,

    /// Argon2id memory cost in KiB (design: 64 MiB).
    #[arg(long, env = "ARGON2_MEMORY_KIB", default_value_t = 65536)]
    pub argon2_memory_kib: u32,

    /// Argon2id iterations (design: 3).
    #[arg(long, env = "ARGON2_ITERATIONS", default_value_t = 3)]
    pub argon2_iterations: u32,

    /// Sliding session lifetime in days.
    #[arg(long, env = "SESSION_DAYS", default_value_t = 90)]
    pub session_days: i64,

    /// Run database migrations on startup.
    #[arg(long, env = "RUN_MIGRATIONS", default_value_t = true, action = clap::ArgAction::Set)]
    pub run_migrations: bool,

    /// Disable rate limiting (tests only).
    #[arg(long, env = "DISABLE_RATE_LIMITS", default_value_t = false, action = clap::ArgAction::Set, hide = true)]
    pub disable_rate_limits: bool,

    /// Ranked: seconds a game report or an "opponent left" waits for the other client before it
    /// counts on its own (`common::ranked::Timing`).
    #[arg(long, env = "RANKED_REPORT_GRACE_SECS", default_value_t = 120)]
    pub ranked_report_grace_secs: u64,

    /// Ranked: a set with no report for this many seconds is void (ORPHANED).
    #[arg(long, env = "RANKED_STALE_SECS", default_value_t = 1800)]
    pub ranked_stale_secs: u64,

    /// Ranked: seconds between sweeps that settle sets whose waits have run out.
    #[arg(long, env = "RANKED_SWEEP_SECS", default_value_t = 30)]
    pub ranked_sweep_secs: u64,

    /// The Discord bot's key to `GET /v1/bot/chat` (the global chat it logs in #logs). Unset or
    /// empty: that endpoint answers 404.
    #[arg(long, env = "BOT_FEED_TOKEN", hide_env_values = true)]
    pub bot_feed_token: Option<Secret>,

    /// mm's status listener (`MM_STATUS_LISTEN` on mm), read for `GET /v1/rooms`.
    #[arg(long, env = "MM_STATUS_URL", default_value = "http://127.0.0.1:43181/status")]
    pub mm_status_url: String,

    /// Where bug reports' logs zips go (`bug-<id>.zip`). Relative to the working directory
    /// (on prod /var/lib/ppserver, so /var/lib/ppserver/bug-reports, the unit's StateDirectory).
    #[arg(long, env = "BUG_REPORTS_DIR", default_value = "bug-reports")]
    pub bug_reports_dir: std::path::PathBuf,

    /// The largest logs zip one bug report may send (bytes; default 32 MiB).
    #[arg(long, env = "BUG_REPORT_MAX_LOGS_BYTES", default_value_t = 32 * 1024 * 1024)]
    pub bug_report_max_logs_bytes: u64,

    /// All bug reports' zips together (bytes; default 4 GiB). Past it a report keeps its text
    /// and its zip is refused (507) until `admin bug clear` / `admin bug delete` makes room.
    #[arg(long, env = "BUG_REPORTS_MAX_TOTAL_BYTES", default_value_t = 4 * 1024 * 1024 * 1024)]
    pub bug_reports_max_total_bytes: u64,

    /// The largest SD card listing one upload may send (bytes; default 64 MiB): an 8 GB card's is
    /// about 3 MB, a 64 GB card's manifest alone about 17 MB.
    #[arg(long, env = "SD_LISTING_MAX_BYTES", default_value_t = 64 * 1024 * 1024)]
    pub sd_listing_max_bytes: u64,

    /// All SD card listings together (bytes; default 4 GiB). Past it new cards' listings are
    /// refused (507) until unused ones (90 days) are deleted; joiners then ask without the sizes.
    #[arg(long, env = "SD_LISTINGS_MAX_TOTAL_BYTES", default_value_t = 4 * 1024 * 1024 * 1024)]
    pub sd_listings_max_total_bytes: u64,

    /// The launcher header's gold trophy opens this page (`GET /v1/launcher`, `tournamentsUrl`).
    /// Empty or unset: no trophy. An http(s) URL; anything else counts as empty. Read at start, so
    /// a change needs `systemctl restart pp-accounts` (docs/trophy-button.md).
    #[arg(long, env = "TOURNAMENTS_URL", default_value = "")]
    pub tournaments_url: String,

    /// The website's folder (`website/` in the repository), for a server with nothing in front of
    /// it (staging, local runs): the profile pages' stylesheet and images (`/profile/profile.css`,
    /// `/assets/...`) are then served from it. Unset in production, where nginx serves the site.
    #[arg(long, env = "WEBSITE_DIR")]
    pub website_dir: Option<std::path::PathBuf>,

    /// Where the blog's images and videos go (served at `/blog/media/<name>`). Relative to the
    /// working directory (on prod /var/lib/ppserver, so /var/lib/ppserver/blog-media).
    #[arg(long, env = "BLOG_MEDIA_DIR", default_value = "blog-media")]
    pub blog_media_dir: std::path::PathBuf,

    /// The largest image or video one upload may send (bytes; default 95 MiB, under Cloudflare's
    /// 100 MB request limit in front of prod). nginx's `/v1/blog/` location allows a bit more.
    #[arg(long, env = "BLOG_MEDIA_MAX_BYTES", default_value_t = 95 * 1024 * 1024)]
    pub blog_media_max_bytes: u64,

    /// All the blog's media together (bytes; default 20 GiB). Past it uploads are refused (507).
    #[arg(long, env = "BLOG_MEDIA_MAX_TOTAL_BYTES", default_value_t = 20 * 1024 * 1024 * 1024)]
    pub blog_media_max_total_bytes: u64,

    /// Where our own mods' files and pictures go (own_mods.rs). Relative to the working directory (on prod
    /// /var/lib/ppserver, so /var/lib/ppserver/mods).
    #[arg(long, env = "MODS_DIR", default_value = "mods")]
    pub mods_dir: std::path::PathBuf,

    /// All of them together (bytes; default 5 GiB). Past it uploads are refused (507).
    #[arg(long, env = "MODS_MAX_TOTAL_BYTES", default_value_t = 5 * 1024 * 1024 * 1024)]
    pub mods_max_total_bytes: u64,
}

impl Config {
    pub fn mailer_kind(&self) -> MailerKind {
        self.mail.mailer_kind()
    }

    pub fn ranked_timing(&self) -> common::ranked::Timing {
        common::ranked::Timing {
            report_grace: chrono::Duration::seconds(self.ranked_report_grace_secs as i64),
            stale_after: chrono::Duration::seconds(self.ranked_stale_secs as i64),
        }
    }

    /// A config for tests: everything local, cheap password hashing.
    pub fn for_tests(database_url: &str) -> Self {
        Config {
            database_url: database_url.into(),
            listen: "127.0.0.1:0".parse().unwrap(),
            play_key_secret: "11".repeat(32),
            public_base_url: "http://127.0.0.1:0".into(),
            mail: MailConfig::for_tests(),
            slur_filter: SlurFilterConfig::default(),
            startgg: StartggConfig::default(),
            startgg_callback_base: None,
            parry: ParryConfig::default(),
            platform_writes_only: String::new(),
            twitch: TwitchConfig::default(),
            discord: DiscordConfig::default(),
            require_email_verification: true,
            latest_version: "0.1.0".into(),
            tournaments_url: String::new(),
            trust_proxy_headers: false,
            argon2_memory_kib: 8192,
            argon2_iterations: 1,
            session_days: 90,
            run_migrations: true,
            disable_rate_limits: false,
            ranked_report_grace_secs: 120,
            ranked_stale_secs: 1800,
            ranked_sweep_secs: 30,
            bot_feed_token: None,
            mm_status_url: "http://127.0.0.1:9/never".into(),
            bug_reports_dir: std::env::temp_dir().join("pp-accounts-test-bug-reports"),
            bug_report_max_logs_bytes: 32 * 1024 * 1024,
            bug_reports_max_total_bytes: 4 * 1024 * 1024 * 1024,
            sd_listing_max_bytes: 64 * 1024 * 1024,
            sd_listings_max_total_bytes: 4 * 1024 * 1024 * 1024,
            website_dir: None,
            blog_media_dir: std::env::temp_dir().join("pp-accounts-test-blog-media"),
            blog_media_max_bytes: 95 * 1024 * 1024,
            blog_media_max_total_bytes: 20 * 1024 * 1024 * 1024,
            mods_dir: std::env::temp_dir().join("pp-accounts-test-mods"),
            mods_max_total_bytes: 5 * 1024 * 1024 * 1024,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_redacted_in_debug() {
        let mut cfg = Config::for_tests("postgres://x");
        cfg.mail.smtp_password = Some(Secret::new("hunter2-smtp"));
        cfg.mail.resend_api_key = Some(Secret::new("re_live_key"));
        cfg.mail.brevo_api_key = Some(Secret::new("xkeysib-test-key"));
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("hunter2-smtp"));
        assert!(!dbg.contains("re_live_key"));
        assert!(!dbg.contains("xkeysib-test-key"));
        assert!(dbg.contains("Secret(<redacted>)"));
    }

    #[test]
    fn smtp_defaults() {
        let cfg = Config::try_parse_from(["accounts", "--database-url", "x", "--play-key-secret", "y"]).unwrap();
        assert_eq!(cfg.mail.smtp_tls, SmtpTls::Starttls);
        assert_eq!(cfg.mail.smtp_port(), 587);
        assert_eq!(cfg.mail.smtp_timeout_secs, 15);
        let cfg = Config::try_parse_from([
            "accounts",
            "--database-url",
            "x",
            "--play-key-secret",
            "y",
            "--mailer",
            "smtp",
            "--smtp-tls",
            "tls",
        ])
        .unwrap();
        assert_eq!(cfg.mailer_kind(), MailerKind::Smtp);
        assert_eq!(cfg.mail.smtp_port(), 465);
    }
}
