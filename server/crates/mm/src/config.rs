use std::net::SocketAddr;
use std::time::Duration;

use clap::Parser;

use crate::engine::EngineConfig;
use crate::region::RegionMap;
use crate::games::Games;
use crate::ruleset::Rulesets;

#[derive(Debug, Clone, Parser)]
#[command(name = "mm", about = "Matchmaking server (Slippi ENet + JSON ticket protocol)", version)]
pub struct Config {
    /// Postgres connection string. mm only reads `users` and `ratings` and inserts into
    /// `mm_matches`.
    #[arg(long, env = "DATABASE_URL")]
    pub database_url: String,

    /// UDP address to listen on. The Slippi client uses port 43113.
    #[arg(long, env = "MM_LISTEN", default_value = "0.0.0.0:43113")]
    pub listen: SocketAddr,

    /// UDP address for the games' IPv6 probes (`common::probe6`), e.g. `[::]:43113`: an IPv6
    /// socket of its own (IPv6 only), beside MM_LISTEN. Unset: no IPv6, and every game connects
    /// over IPv4 alone, as before.
    #[arg(long, env = "MM_LISTEN6")]
    pub listen6: Option<SocketAddr>,

    /// Same secret as the accounts service (play keys are derived from it).
    #[arg(long, env = "PLAY_KEY_SECRET", hide_env_values = true)]
    pub play_key_secret: String,

    /// Seconds before a waiting ticket ends with an explicit error.
    #[arg(long, env = "MM_TICKET_TTL_SECS", default_value_t = 600)]
    pub ticket_ttl_secs: u64,

    /// Refuse clients whose `appVersion` is below this.
    #[arg(long, env = "MM_MIN_APP_VERSION")]
    pub min_app_version: Option<String>,

    /// Version named in "out of date" errors.
    #[arg(long, env = "LATEST_VERSION")]
    pub latest_version: Option<String>,

    /// The launcher's update feed folder (electron-builder's latest.yml, latest-mac.yml,
    /// latest-linux.yml, latest-linux-arm64.yml): a game older than its platform's newest build may not play online.
    /// Production: /var/www/brawlonline/updates/launcher.
    #[arg(long, env = "MM_UPDATE_FEED_DIR")]
    pub update_feed_dir: Option<std::path::PathBuf>,

    /// EmissaryRecomp's latest release (GitHub's API), read every 5 minutes along with the update
    /// feed (only with `MM_UPDATE_FEED_DIR`): a recomp is held to the core release of the newest
    /// recomp release, not to the launcher's newest build. `off` (or empty): to the launcher's.
    #[arg(long, env = "MM_EMISSARY_RELEASE_URL", default_value = crate::versions::EMISSARY_RELEASE_URL)]
    pub emissary_release_url: String,

    /// The Android app's releases (GitHub's API), read along with the update feed (only with
    /// `MM_UPDATE_FEED_DIR`): the app's games are held to its newest release, not to the
    /// launcher's newest build. `off` (or empty): to the launcher's.
    #[arg(long, env = "MM_ANDROID_RELEASES_URL", default_value = crate::versions::ANDROID_RELEASES_URL)]
    pub android_releases_url: String,

    /// The PlayStation 3 port's releases, as `MM_ANDROID_RELEASES_URL`.
    #[arg(long, env = "MM_PS3_RELEASES_URL", default_value = crate::versions::PS3_RELEASES_URL)]
    pub ps3_releases_url: String,

    /// The accounts service, on this machine: a real Wii's Ranked reports go to it through mm
    /// (`common::account_call`; its game has no HTTPS).
    #[arg(long, env = "MM_ACCOUNTS_URL", default_value = crate::engine::ACCOUNTS_URL)]
    pub accounts_url: String,

    /// Rulesets JSON (stage lists per mode). Defaults to the built-in config/rulesets.json.
    #[arg(long, env = "MM_RULESETS_FILE")]
    pub rulesets_file: Option<String>,

    /// The builds of the game that may play (P+ and the mods of it, each with its stage lists).
    /// Defaults to the built-in config/games.json.
    #[arg(long, env = "MM_GAMES_FILE")]
    pub games_file: Option<String>,

    /// Region table for the Unranked queue: JSON `{"region": ["a.b.c.d/len", ...]}`. Without it
    /// every ticket is in one region.
    #[arg(long, env = "MM_REGIONS_FILE")]
    pub regions_file: Option<String>,

    /// Seconds an Unranked or Ranked ticket waits for an opponent in its own region before any
    /// region will do.
    #[arg(long, env = "MM_REGION_WIDEN_SECS", default_value_t = 30)]
    pub region_widen_secs: u64,

    /// Ranked: the largest rating difference of a pair at first ...
    #[arg(long, env = "MM_RANKED_BAND", default_value_t = 150.0)]
    pub ranked_band: f64,

    /// ... widened by this many points ...
    #[arg(long, env = "MM_RANKED_BAND_STEP", default_value_t = 50.0)]
    pub ranked_band_step: f64,

    /// ... for every this many seconds the longer-waiting player has waited.
    #[arg(long, env = "MM_RANKED_BAND_STEP_SECS", default_value_t = 10)]
    pub ranked_band_step_secs: u64,

    /// Unranked: the largest difference of hidden Unranked ratings of a pair at first ...
    /// (a very large band, say 100000, turns it off)
    #[arg(long, env = "MM_UNRANKED_BAND", default_value_t = 150.0)]
    pub unranked_band: f64,

    /// ... widened by this many points ...
    #[arg(long, env = "MM_UNRANKED_BAND_STEP", default_value_t = 50.0)]
    pub unranked_band_step: f64,

    /// ... for every this many seconds the longer-waiting player has waited.
    #[arg(long, env = "MM_UNRANKED_BAND_STEP_SECS", default_value_t = 15)]
    pub unranked_band_step_secs: u64,

    /// Unranked: once the longer-waiting player has waited this many seconds, any rating gap is
    /// allowed (the ping limit still holds).
    #[arg(long, env = "MM_UNRANKED_BAND_MAX_SECS", default_value_t = 30)]
    pub unranked_band_max_secs: u64,

    /// 2v2 (whose band is Unranked's): once the longest-waiting player has waited this many
    /// seconds, any gap between the teams is allowed.
    #[arg(long, env = "MM_TWOS_BAND_MAX_SECS", default_value_t = 15)]
    pub twos_band_max_secs: u64,

    /// GeoIP database (DB-IP "IP to City Lite", `.mmdb`) for the ping estimate of a pair.
    /// Replace it by renaming a new file over it; mm notices within 10 minutes. Without it no pair
    /// is held back for ping. Production: /var/lib/ppserver/geoip/dbip-city-lite.mmdb.
    #[arg(long, env = "MM_GEOIP_FILE")]
    pub geoip_file: Option<std::path::PathBuf>,

    /// Unranked and Ranked: the highest estimated ping (ms) of a pair at first ...
    #[arg(long, env = "MM_PING_LIMIT_MS", default_value_t = 100.0)]
    pub ping_limit_ms: f64,

    /// ... raised by this many ms ...
    #[arg(long, env = "MM_PING_LIMIT_STEP_MS", default_value_t = 20.0)]
    pub ping_limit_step_ms: f64,

    /// ... for every this many seconds the shorter-waiting player has waited ...
    #[arg(long, env = "MM_PING_LIMIT_STEP_SECS", default_value_t = 20)]
    pub ping_limit_step_secs: u64,

    /// ... up to this many ms in Unranked, however long either has waited ...
    #[arg(long, env = "MM_PING_LIMIT_MAX_MS", default_value_t = 200.0)]
    pub ping_limit_max_ms: f64,

    /// ... and this many in Ranked.
    #[arg(long, env = "MM_RANKED_PING_LIMIT_MAX_MS", default_value_t = 150.0)]
    pub ranked_ping_limit_max_ms: f64,

    /// Ranked, "the best they'll get": a player who has searched this many seconds may take an
    /// opponent above the ping limit (whatever that one's wait) ...
    #[arg(long, env = "MM_RANKED_BOOST_WAIT_SECS", default_value_t = 30)]
    pub ranked_boost_wait_secs: u64,

    /// ... up to this many ms (at or under MM_RANKED_PING_LIMIT_MAX_MS: off) ...
    #[arg(long, env = "MM_RANKED_BOOST_MAX_MS", default_value_t = 200.0)]
    pub ranked_boost_max_ms: f64,

    /// ... when fewer than this many searchers closer than that opponent are expected ...
    #[arg(long, env = "MM_RANKED_BOOST_CLOSER", default_value_t = 0.5)]
    pub ranked_boost_closer: f64,

    /// ... in the next this many seconds, at the last hour's rate of Ranked searches of the game.
    #[arg(long, env = "MM_RANKED_BOOST_LOOKAHEAD_SECS", default_value_t = 60)]
    pub ranked_boost_lookahead_secs: u64,

    /// Two players who just played each other are paired again only once both have waited this
    /// many seconds.
    #[arg(long, env = "MM_REMATCH_HOLD_SECS", default_value_t = 60)]
    pub rematch_hold_secs: u64,

    /// ... and two whose last two or more matches were with each other once both have waited this
    /// many (none if `MM_REMATCH_HOLD_SECS` is 0).
    #[arg(long, env = "MM_REMATCH_REPEAT_HOLD_SECS", default_value_t = 300)]
    pub rematch_repeat_hold_secs: u64,

    /// Maximum simultaneous ENet peers.
    #[arg(long, env = "MM_MAX_PEERS", default_value_t = 4000)]
    pub max_peers: usize,

    /// Seconds between tickets from one account.
    #[arg(long, env = "MM_TICKET_INTERVAL_SECS", default_value_t = 2)]
    pub ticket_interval_secs: u64,

    /// Simultaneous connections from one address (IPv6: one /64). Raise it for venues where many
    /// players share one public address.
    #[arg(long, env = "MM_MAX_CONNS_PER_IP", default_value_t = 8)]
    pub max_conns_per_ip: usize,

    /// Local HTTP address for the status the launcher's room list comes from (`GET /status`:
    /// the online count and the public rooms). accounts reads it (`MM_STATUS_URL`); keep it on
    /// loopback. `off` turns it off.
    #[arg(long, env = "MM_STATUS_LISTEN", default_value = "127.0.0.1:43181")]
    pub status_listen: String,

    /// Seconds a starting room waits for every member's game ticket.
    #[arg(long, env = "MM_ROOM_START_TIMEOUT_SECS", default_value_t = 15)]
    pub room_start_timeout_secs: u64,

    /// Spectating's kill switch (`docs/spectate-protocol.md` §1): `off` (no game uploads
    /// anything), `witness` (only digests, nothing listed) or `on`.
    #[arg(long, env = "MM_SPECTATE", default_value = "off")]
    pub spectate: String,

    /// Ranked games are always streamed (primary and witness), whatever `MM_SPECTATE` says, as the
    /// server's record of the set (2026-10-21): `on` or `off`.
    #[arg(long, env = "MM_RANKED_STREAM", default_value = "on")]
    pub ranked_stream: String,
}

impl Config {
    /// The status listener's address, or None for `off` (or empty).
    pub fn status_addr(&self) -> anyhow::Result<Option<SocketAddr>> {
        let v = self.status_listen.trim();
        if v.is_empty() || v.eq_ignore_ascii_case("off") {
            return Ok(None);
        }
        Ok(Some(v.parse().map_err(|e| anyhow::anyhow!("MM_STATUS_LISTEN {v:?}: {e}"))?))
    }

    pub fn engine_config(&self) -> anyhow::Result<EngineConfig> {
        let defaults = EngineConfig::default();
        Ok(EngineConfig {
            ticket_ttl: Duration::from_secs(self.ticket_ttl_secs),
            ticket_interval: Duration::from_secs(self.ticket_interval_secs),
            min_app_version: self.min_app_version.clone().filter(|s| !s.is_empty()),
            latest_version: self.latest_version.clone().filter(|s| !s.is_empty()),
            update_feed_dir: self.update_feed_dir.clone().filter(|p| !p.as_os_str().is_empty()),
            emissary_release_url: Some(self.emissary_release_url.trim())
                .filter(|u| !u.is_empty() && !u.eq_ignore_ascii_case("off"))
                .filter(|_| self.update_feed_dir.as_ref().is_some_and(|p| !p.as_os_str().is_empty()))
                .map(str::to_string),
            app_releases_urls: [
                (crate::versions::ANDROID, &self.android_releases_url),
                (crate::versions::PS3, &self.ps3_releases_url),
            ]
            .into_iter()
            .map(|(platform, url)| (platform, url.trim()))
            .filter(|(_, u)| !u.is_empty() && !u.eq_ignore_ascii_case("off"))
            .filter(|_| self.update_feed_dir.as_ref().is_some_and(|p| !p.as_os_str().is_empty()))
            .map(|(platform, url)| (platform, url.to_string()))
            .collect(),
            accounts_url: self.accounts_url.trim().to_string(),
            rulesets: Rulesets::load(self.rulesets_file.as_deref())?,
            games: Games::load(self.games_file.as_deref())?,
            published_games: self.games_file.as_deref().is_none_or(str::is_empty),
            published_games_poll: common::db::GAMES_TABLE_POLL,
            regions: RegionMap::load(self.regions_file.as_deref())?,
            region_widen: Duration::from_secs(self.region_widen_secs),
            ranked_band: self.ranked_band.max(0.0),
            ranked_band_step: self.ranked_band_step.max(0.0),
            ranked_band_interval: Duration::from_secs(self.ranked_band_step_secs),
            unranked_band: self.unranked_band.max(0.0),
            unranked_band_step: self.unranked_band_step.max(0.0),
            unranked_band_interval: Duration::from_secs(self.unranked_band_step_secs),
            unranked_band_max_wait: Duration::from_secs(self.unranked_band_max_secs),
            twos_band_max_wait: Duration::from_secs(self.twos_band_max_secs),
            geoip: crate::geo::GeoDb::load(self.geoip_file.as_deref()),
            ping_limit: self.ping_limit_ms.max(0.0),
            ping_limit_step: self.ping_limit_step_ms.max(0.0),
            ping_limit_interval: Duration::from_secs(self.ping_limit_step_secs),
            ping_limit_max: self.ping_limit_max_ms.max(0.0),
            ranked_ping_limit_max: self.ranked_ping_limit_max_ms.max(0.0),
            ranked_boost_wait: Duration::from_secs(self.ranked_boost_wait_secs),
            ranked_boost_max: self.ranked_boost_max_ms.max(0.0),
            ranked_boost_closer: self.ranked_boost_closer.max(0.0),
            ranked_boost_lookahead: Duration::from_secs(self.ranked_boost_lookahead_secs),
            rematch_hold: Duration::from_secs(self.rematch_hold_secs),
            rematch_repeat_hold: Duration::from_secs(self.rematch_repeat_hold_secs),
            max_conns_per_ip: self.max_conns_per_ip.max(1),
            rooms: crate::rooms::RoomsConfig {
                start_timeout: Duration::from_secs(self.room_start_timeout_secs.max(1)),
                settle: Duration::from_secs(3),
                ..defaults.rooms.clone()
            },
            live: crate::live::LiveConfig {
                mode: self.spectate.parse().map_err(|e: String| anyhow::anyhow!(e))?,
                ranked: match self.ranked_stream.trim().to_ascii_lowercase().as_str() {
                    "" | "on" => true,
                    "off" => false,
                    other => anyhow::bail!("MM_RANKED_STREAM must be on or off, not {other:?}"),
                },
                ..defaults.live.clone()
            },
            ..defaults
        })
    }

    pub fn for_tests(database_url: &str, play_key_secret: &str) -> Self {
        Config {
            database_url: database_url.into(),
            listen: "127.0.0.1:0".parse().unwrap(),
            listen6: None,
            play_key_secret: play_key_secret.into(),
            ticket_ttl_secs: 600,
            min_app_version: None,
            latest_version: None,
            update_feed_dir: None,
            emissary_release_url: String::new(),
            android_releases_url: String::new(),
            accounts_url: crate::engine::ACCOUNTS_URL.into(),
            ps3_releases_url: String::new(),
            rulesets_file: None,
            games_file: None,
            regions_file: None,
            region_widen_secs: 30,
            ranked_band: 150.0,
            ranked_band_step: 50.0,
            ranked_band_step_secs: 10,
            unranked_band: 150.0,
            unranked_band_step: 50.0,
            unranked_band_step_secs: 15,
            unranked_band_max_secs: 30,
            twos_band_max_secs: 15,
            geoip_file: None,
            ping_limit_ms: 100.0,
            ping_limit_step_ms: 20.0,
            ping_limit_step_secs: 20,
            ping_limit_max_ms: 200.0,
            ranked_ping_limit_max_ms: 150.0,
            ranked_boost_wait_secs: 30,
            ranked_boost_max_ms: 200.0,
            ranked_boost_closer: 0.5,
            ranked_boost_lookahead_secs: 60,
            rematch_hold_secs: 60,
            rematch_repeat_hold_secs: 300,
            max_peers: 64,
            ticket_interval_secs: 2,
            max_conns_per_ip: 8,
            status_listen: "127.0.0.1:0".into(),
            room_start_timeout_secs: 15,
            spectate: "off".into(),
            ranked_stream: "on".into(),
        }
    }
}
