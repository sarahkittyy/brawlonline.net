//! A small keyed sliding-window rate limiter.
//!
//! Design section 3: per-IP and per-account limits on login, sign-up and
//! password reset, and `create-ticket` limited per uid. The window sets for
//! accounts are below; `server/README.md` ("Rate limits") explains them. The
//! state is in memory; one process holds it all. Time is passed in so tests
//! are deterministic.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub max: usize,
    pub per: Duration,
}

impl Window {
    pub const fn new(max: usize, per: Duration) -> Self {
        Window { max, per }
    }
}

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
pub const DAY: Duration = Duration::from_secs(24 * 3600);

/// The design's default for auth endpoints: 5 per minute and 20 per hour.
/// Login (per IP and per email), password-reset requests and sign-up attempts
/// (per IP), password changes (per account).
pub const AUTH_WINDOWS: [Window; 2] = [Window::new(5, MINUTE), Window::new(20, HOUR)];

/// Codes for signing a Wii in (`POST /v1/auth/wii/start` for the app, `wii-signin` at mm for the game, counted apart)
/// per client IP (IPv6 per /64): 10 per minute and 60 per hour.
/// A Wii asks for one when its player opens the screen and every 10 minutes it stays open; a venue's Wiis share an
/// address.
pub const WII_CODE_IP_WINDOWS: [Window; 2] = [Window::new(10, MINUTE), Window::new(60, HOUR)];

/// Accounts created per client IP (an IPv6 /64 counts as one): 3 per hour and
/// 10 per day. Each new account sends one verification email.
pub const SIGNUP_IP_WINDOWS: [Window; 2] = [Window::new(3, HOUR), Window::new(10, DAY)];

/// Emails to one recipient, per kind (verification resends per account,
/// password resets per address): 1 per minute, 3 per hour and 5 per day.
pub const MAIL_RECIPIENT_WINDOWS: [Window; 3] = [Window::new(1, MINUTE), Window::new(3, HOUR), Window::new(5, DAY)];

/// Leaderboard pages per client IP (IPv6 per /64), searches included: 30 per minute and 600 per
/// hour. The launcher loads the pages of 100 the player stops at, so this is 3,000 rows a minute;
/// its search box waits for a pause in typing and sends at most one search a second.
pub const LEADERBOARD_IP_WINDOWS: [Window; 2] = [Window::new(30, MINUTE), Window::new(600, HOUR)];

/// Match history pages per account: 60 per minute.
pub const HISTORY_WINDOWS: [Window; 1] = [Window::new(60, MINUTE)];

/// The launcher's room list (`GET /v1/rooms`) per account: 60 per minute. The launcher polls it
/// every 4 s while Home is open (15 a minute), so this leaves room for a second launcher.
pub const ROOMS_WINDOWS: [Window; 1] = [Window::new(60, MINUTE)];

/// Room names set per account (`PUT /v1/me/room-name`): 10 per minute and 60 per hour. Each new
/// one asks the slur filter's model and is read by mm's account poll.
pub const ROOM_NAME_WINDOWS: [Window; 2] = [Window::new(10, MINUTE), Window::new(60, HOUR)];

/// In-game name tags checked per account (`POST /v1/tag-check`): 20 per minute and 100 per hour.
/// The game asks once per tag and start; each new tag asks the slur filter's model.
pub const TAG_CHECK_WINDOWS: [Window; 2] = [Window::new(20, MINUTE), Window::new(100, HOUR)];

/// Rulesets published per account (`POST /v1/rulesets`): 10 per hour and 30 per day. Each one is
/// a row that is never deleted, so the limit is the store's growth.
pub const RULESET_PUBLISH_WINDOWS: [Window; 2] = [Window::new(10, HOUR), Window::new(30, DAY)];

/// Lines an account writes in tournaments' chat (the room and the threads with the staff,
/// together): 5 in 10 seconds and 30 per minute, the pace of a conversation.
pub const TOURNAMENT_CHAT_WINDOWS: [Window; 2] = [Window::new(5, Duration::from_secs(10)), Window::new(30, MINUTE)];

/// Tournaments created per account (`POST /v1/tournaments`): 5 per hour and 20 per day.
pub const TOURNAMENT_CREATE_WINDOWS: [Window; 2] = [Window::new(5, HOUR), Window::new(20, DAY)];

/// The tournament list and a tournament read without a session (`GET /v1/tournaments`,
/// `GET /v1/tournaments/<code>`: the website's page) per client IP (IPv6 per /64): 120 per minute
/// and 2,000 per hour. A page that follows a live bracket reads it every few seconds.
pub const TOURNAMENT_IP_WINDOWS: [Window; 2] = [Window::new(120, MINUTE), Window::new(2000, HOUR)];

/// Every tournament read without a session per client IP (IPv6 per /64), the ones answered from
/// the view shared for a few seconds too (only a read that makes the view counts against
/// [`TOURNAMENT_IP_WINDOWS`]): 600 per minute and 10,000 per hour, so a room full of people
/// behind one address can follow a bracket on the website (one read every 15 s each: 40 viewers
/// at 160 a minute, 9,600 an hour), and a flood still stops.
pub const TOURNAMENT_VIEW_IP_WINDOWS: [Window; 2] = [Window::new(600, MINUTE), Window::new(10_000, HOUR)];

/// Ruleset lookups by code (`GET /v1/rulesets/<code>`, public: the website's /r/ page) per client
/// IP (IPv6 per /64): 60 per minute and 1,000 per hour. Codes are random, so this also keeps
/// anyone from walking the 64 M codes.
pub const RULESET_LOOKUP_IP_WINDOWS: [Window; 2] = [Window::new(60, MINUTE), Window::new(1000, HOUR)];

/// Player profiles (`GET /v1/profiles/<id>` and the website's `/profile/<code>` page, together) per
/// client IP (IPv6 per /64): 60 per minute and 1,000 per hour. The launcher fetches one when a
/// profile is opened; search engines and link previews read the page.
pub const PROFILE_IP_WINDOWS: [Window; 2] = [Window::new(60, MINUTE), Window::new(1000, HOUR)];

/// Friend requests sent per account (`POST /v1/friends/requests`): 10 per minute and 30 per
/// hour. Each can notify another player; the cap on waiting requests is `accounts::friends`.
pub const FRIEND_REQUEST_WINDOWS: [Window; 2] = [Window::new(10, MINUTE), Window::new(30, HOUR)];

/// Coin payments from the launcher per account (`POST /v1/me/coins/pay`): 10 per minute and 100 per
/// hour. Each notifies nobody yet, but each is two ledger rows kept for good. The Discord bot's
/// payments (`/v1/bot/coins/pay`) are not counted: Discord limits its commands.
pub const COIN_PAY_WINDOWS: [Window; 2] = [Window::new(10, MINUTE), Window::new(100, HOUR)];

/// Profile changes per account (`PUT /v1/me/profile`): 30 per minute and 300 per hour. Each social
/// media username asks the slur filter's model.
pub const PROFILE_EDIT_WINDOWS: [Window; 2] = [Window::new(30, MINUTE), Window::new(300, HOUR)];

/// The blog's pages (`/blog`, `/blog/<slug>`; not its images and videos) per client IP (IPv6 per
/// /64): 120 per minute and 2,000 per hour.
pub const BLOG_IP_WINDOWS: [Window; 2] = [Window::new(120, MINUTE), Window::new(2000, HOUR)];

/// Our own mods downloaded (`/v1/mods/{id}/{file}`, each up to 64 MB) per client IP (IPv6 per /64): 60 per minute and 400
/// per hour. A launcher looks at a mod or installs it once.
pub const MOD_DOWNLOAD_IP_WINDOWS: [Window; 2] = [Window::new(60, MINUTE), Window::new(400, HOUR)];

/// The account's own ruleset calls (drafts, hide, the remembered ruleset, lists) per account: 120
/// per minute. The launcher saves a draft when the player stops typing.
pub const RULESET_EDIT_WINDOWS: [Window; 1] = [Window::new(120, MINUTE)];

/// Bug reports (`POST /v1/bug-reports`) per client IP (IPv6 per /64): 5 per hour, 20 per day.
/// Each can carry a logs zip of up to `BUG_REPORT_MAX_LOGS_BYTES`, so this also bounds the disk
/// one address can fill (with `BUG_REPORTS_MAX_TOTAL_BYTES` as the cap for everyone).
pub const BUG_REPORT_IP_WINDOWS: [Window; 2] = [Window::new(5, HOUR), Window::new(20, DAY)];

/// SD card listings a host's launcher uploads (`PUT /v1/sd-cards/<root>/listing`, at each Host of
/// a game with a card) per account: 30 per hour and 100 per day.
pub const SD_LISTING_UPLOAD_WINDOWS: [Window; 2] = [Window::new(30, HOUR), Window::new(100, DAY)];

/// SD card listings a joiner's launcher fetches (`GET /v1/sd-cards/<root>/listing`, at each join
/// whose card differs) per account: 60 per hour and 300 per day.
pub const SD_LISTING_FETCH_WINDOWS: [Window; 2] = [Window::new(60, HOUR), Window::new(300, DAY)];

/// Saves a host's launcher uploads for its lobbies (`PUT /v1/room-saves/<key>`, at each Host of a
/// Brawl game whose save changed) per account: 30 per hour and 100 per day.
pub const ROOM_SAVE_UPLOAD_WINDOWS: [Window; 2] = [Window::new(30, HOUR), Window::new(100, DAY)];

/// Lobby saves a starter's launcher fetches (`GET /v1/room-saves/<key>`, at each join of a lobby)
/// per account: 120 per hour and 600 per day.
pub const ROOM_SAVE_FETCH_WINDOWS: [Window; 2] = [Window::new(120, HOUR), Window::new(600, DAY)];

#[derive(Debug)]
pub struct RateLimiter<K> {
    windows: Vec<Window>,
    hits: HashMap<K, VecDeque<Instant>>,
    longest: Duration,
    last_prune: Option<Instant>,
}

impl<K: Hash + Eq + Clone> RateLimiter<K> {
    pub fn new(windows: &[Window]) -> Self {
        let longest = windows.iter().map(|w| w.per).max().unwrap_or_default();
        RateLimiter { windows: windows.to_vec(), hits: HashMap::new(), longest, last_prune: None }
    }

    /// Records a hit for `key` if allowed. Returns `Err(retry_after)` when any
    /// window is full (the hit is then not recorded).
    pub fn check(&mut self, key: &K, now: Instant) -> Result<(), Duration> {
        self.maybe_prune(now);
        let longest = self.longest;
        let q = self.hits.entry(key.clone()).or_default();
        while q.front().is_some_and(|t| now.saturating_duration_since(*t) >= longest) {
            q.pop_front();
        }
        let mut retry = Duration::ZERO;
        for w in &self.windows {
            let in_window: Vec<&Instant> = q.iter().filter(|t| now.saturating_duration_since(**t) < w.per).collect();
            if in_window.len() >= w.max {
                // The oldest hit in this window decides when a slot frees up.
                let oldest = in_window[in_window.len() - w.max];
                retry = retry.max(w.per - now.saturating_duration_since(*oldest));
            }
        }
        if retry > Duration::ZERO {
            return Err(retry);
        }
        q.push_back(now);
        Ok(())
    }

    /// Takes back the latest hit for `key`, for an action refused after its check passed.
    pub fn undo(&mut self, key: &K) {
        if let Some(q) = self.hits.get_mut(key) {
            q.pop_back();
        }
    }

    /// Forgets a key (for example after a successful login).
    pub fn reset(&mut self, key: &K) {
        self.hits.remove(key);
    }

    fn maybe_prune(&mut self, now: Instant) {
        let due = self.last_prune.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(60));
        if !due {
            return;
        }
        self.last_prune = Some(now);
        let longest = self.longest;
        self.hits.retain(|_, q| q.back().is_some_and(|t| now.saturating_duration_since(*t) < longest));
    }

    pub fn tracked_keys(&self) -> usize {
        self.hits.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_minute_and_per_hour() {
        let mut rl = RateLimiter::new(&AUTH_WINDOWS);
        let t0 = Instant::now();
        let k = "1.2.3.4".to_string();
        for i in 0..5 {
            assert!(rl.check(&k, t0 + Duration::from_secs(i)).is_ok());
        }
        let retry = rl.check(&k, t0 + Duration::from_secs(5)).unwrap_err();
        assert_eq!(retry, Duration::from_secs(55));
        // Other keys are independent.
        assert!(rl.check(&"5.6.7.8".to_string(), t0).is_ok());
        // After a minute the minute window frees up; after 20 hits the hour window bites.
        let mut t = t0;
        let mut ok = 5;
        for _ in 0..100 {
            t += Duration::from_secs(61);
            while rl.check(&k, t).is_ok() {
                ok += 1;
            }
            if ok >= 20 {
                break;
            }
        }
        assert_eq!(ok, 20);
        assert!(rl.check(&k, t + Duration::from_secs(61)).is_err());
        assert!(rl.check(&k, t0 + Duration::from_secs(3601 + 61 * 4)).is_ok());
    }

    #[test]
    fn reset_and_prune() {
        let mut rl = RateLimiter::new(&[Window::new(1, Duration::from_secs(2))]);
        let t0 = Instant::now();
        let k = 7u64;
        assert!(rl.check(&k, t0).is_ok());
        assert!(rl.check(&k, t0 + Duration::from_secs(1)).is_err());
        rl.reset(&k);
        assert!(rl.check(&k, t0 + Duration::from_secs(1)).is_ok());
        rl.undo(&k);
        assert!(rl.check(&k, t0 + Duration::from_secs(1)).is_ok());
        rl.undo(&99);
        for i in 0..100u64 {
            let _ = rl.check(&i, t0);
        }
        let _ = rl.check(&1000, t0 + Duration::from_secs(120));
        assert_eq!(rl.tracked_keys(), 1);
    }
}
