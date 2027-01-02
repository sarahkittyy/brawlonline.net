//! `admin`: operator CLI for the accounts database. Every change is written to
//! `audit_log`. Reads DATABASE_URL (and, for `reset-password --send-email`,
//! the mail settings) from the environment or `server/.env`.

mod badges;
mod changelog;
mod filter;
mod own_mods;
mod tournament;

use std::time::Duration as StdDuration;

use accounts::config::{MailConfig, SlurFilterConfig};
use accounts::mail;
use accounts::store::{self, UserRow};
use chrono::{Duration, Utc};
use clap::{Parser, Subcommand};
use sqlx::PgPool;

#[derive(Parser)]
#[command(name = "admin", version, about = "Admin CLI: users, password resets, bans")]
struct Cli {
    #[arg(long, env = "DATABASE_URL", global = true, hide_env_values = true)]
    database_url: Option<String>,
    /// Where accounts keeps bug reports' logs zips (as accounts reads it; relative to the
    /// working directory, which pp-admin sets to /var/lib/ppserver).
    #[arg(long, env = "BUG_REPORTS_DIR", global = true, default_value = "bug-reports")]
    bug_reports_dir: std::path::PathBuf,
    /// Where accounts keeps our own mods' files, and its limit for all of them (as accounts reads them).
    #[arg(long, env = "MODS_DIR", global = true, default_value = "mods")]
    mods_dir: std::path::PathBuf,
    #[arg(long, env = "MODS_MAX_TOTAL_BYTES", global = true, default_value_t = 5 * 1024 * 1024 * 1024)]
    mods_max_total_bytes: u64,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Apply database migrations.
    Migrate,
    /// Print a new random PLAY_KEY_SECRET.
    GenSecret,
    /// Accounts. IDENT is a uid, an email or a connect code.
    #[command(subcommand)]
    User(UserCmd),
    /// Chat reports nobody has handled yet, newest first: who reported whom in which group, the
    /// reason, and each message (cleaned) with whether its signature checked out.
    ChatReports {
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// Mark a chat report handled (it leaves `chat-reports`).
    ChatReportDone { id: i64 },
    /// Shadowban an account from chat (IDENT as for `user`): its room, match and spectator chat
    /// messages and launcher DMs reach nobody, while its own game and launcher show them as sent
    /// and it still sees everyone else's. Takes effect within seconds, also mid-conversation.
    Mute {
        ident: String,
        /// Why (kept in audit_log).
        #[arg(long)]
        reason: Option<String>,
    },
    /// Lift a `mute`.
    Unmute { ident: String },
    /// Rooms open now, and the names their hosts give them.
    #[command(subcommand)]
    Room(RoomCmd),
    /// The name filter's rules (display names, code starts, room names, social media
    /// usernames): add, test against every name players have now, turn on and off.
    #[command(subcommand)]
    Filter(filter::FilterCmd),
    /// PNG icons for badges and main icons (docs/design/profiles.md §10).
    #[command(subcommand)]
    Icon(badges::IconCmd),
    /// Badges before players' names (an icon from `icon add`, with hover text and where it shows).
    #[command(subcommand)]
    Badge(badges::BadgeCmd),
    /// The icon shown in place of a player's primary main.
    #[command(subcommand)]
    MainIcon(badges::MainIconCmd),
    /// Tournaments: who sees them (testers or everyone), who creates them (admins or everyone),
    /// the testers, and tournaments on other sites to promote (docs/design/tournaments.md 12.1,
    /// 12.3). No restart needed.
    #[command(subcommand, alias = "tournaments")]
    Tournament(tournament::TournamentCmd),
    /// Bug reports from the launcher's bug button, with their logs zips.
    #[command(subcommand)]
    Bug(BugCmd),
    /// The launcher's changelogs, shown once after an update (docs/design/changelog.md). The agent
    /// board publishes them.
    #[command(subcommand)]
    Changelog(changelog::ChangelogCmd),
    /// mm's games table published without a deploy: a new release of a mod (docs/design/mod-releases.md
    /// section 11).
    #[command(subcommand)]
    Games(admin::games::GamesCmd),
    /// Ranked: ranks and placement (docs/design/ranked-tiers.md).
    #[command(subcommand)]
    Ranked(RankedCmd),
    /// Cooldowns: a time an account may not search Ranked. The server starts some itself (Ranked
    /// sets cancelled for desyncs against two opponents in 24 h: 12 h). DURATION as 12h, 24h,
    /// 5h30m, 60s or 2d.
    #[command(subcommand)]
    Cooldown(CooldownCmd),
    /// Unranked's hidden rating, which only matchmaking reads (common::unranked).
    #[command(subcommand)]
    Unranked(UnrankedCmd),
    /// Coins (internal name; docs/design/coins-backend.md): balances players pay each other from.
    /// Only these commands add or take away coins. IDENT is a uid, an email or a connect code.
    #[command(subcommand)]
    Coins(CoinsCmd),
    /// The launchers' global chat (docs/design/global-chat.md). Deleting is the launcher's (an
    /// admin account's trash button), which tells every launcher.
    #[command(subcommand)]
    Chat(ChatCmd),
    /// Notifications to every player's launcher (docs/social-protocol.md section 11): shown until
    /// the player closes them.
    #[command(subcommand)]
    Notify(NotifyCmd),
    /// Mods on our own server, which the Skins page lists beside GameBanana's (docs/design/own-mods.md).
    #[command(subcommand)]
    Mods(own_mods::ModsCmd),
    /// Published rulesets (docs/rulesets-protocol.md). CODE is a ruleset code (one version).
    #[command(subcommand)]
    Ruleset(RulesetCmd),
    /// How fast players' PCs run the game (docs/design/speed-check.md). Log only: nothing is
    /// refused yet; this shows what the Ranked rule would do.
    #[command(subcommand)]
    Speed(SpeedCmd),
    /// The queues now (mm's counts, as Home's Play buttons showed them until 2026-11-09: players
    /// searching and players in a match, per mode) and the estimated wait by hour of day: the
    /// median search of that hour over the last DAYS days, with the searches given up counted as
    /// still waiting when they stopped (`queue_searches`).
    Stats {
        #[arg(long, default_value_t = 14)]
        days: i64,
        /// Also print the hours shifted by this many hours (-5: US Eastern in winter).
        #[arg(long, default_value_t = -5, allow_negative_numbers = true)]
        offset: i64,
        /// mm's status listener, as accounts reads it.
        #[arg(long, env = "MM_STATUS_URL", default_value = "http://127.0.0.1:43181/status")]
        mm_status_url: String,
        /// The game whose waits to print: mm's id of a build (`cobalt-1.34`) or its Ranked ladder
        /// (every release of the mod). Project+ when not given (`pplus`).
        #[arg(long, default_value = "pplus")]
        game: String,
    },
}

#[derive(Subcommand)]
enum RoomCmd {
    /// Every room open now (mm's status), P+ and Brawl Mods, public and private: its code, the
    /// name it shows and its host.
    List {
        /// mm's status listener, as accounts reads it.
        #[arg(long, env = "MM_STATUS_URL", default_value = "http://127.0.0.1:43181/status")]
        mm_status_url: String,
    },
    /// Rename a room, as its host would in the launcher: the name is kept on the host's account
    /// for their rooms of that kind, and mm renames the room open now within a few seconds. No
    /// NAME (or "") clears it: the room shows "alice's room". The host can still rename it.
    Rename {
        /// A room code open now (`room list`), or the host's account (a uid, an email or a
        /// connect code) to name its next rooms.
        target: String,
        name: Option<String>,
        /// With an account: its Brawl Mods (Other Games) rooms' name, not its P+ rooms'. A room
        /// code says which kind it is.
        #[arg(long)]
        mods: bool,
        /// mm's status listener, as accounts reads it (for a room code).
        #[arg(long, env = "MM_STATUS_URL", default_value = "http://127.0.0.1:43181/status")]
        mm_status_url: String,
    },
}

#[derive(Subcommand)]
enum SpeedCmd {
    /// Games reported per mode and engine, how many were slow and how many desynced; games by the
    /// engines of their players (dolphin+emissary, ...) and how many desynced; waiting-room checks
    /// per platform, engine and video backend; how many players the Ranked rule would lock now.
    Summary {
        #[arg(long, default_value_t = 7)]
        days: i64,
        /// Only this engine (`dolphin`, `emissary`): its reports and checks, and the games one of
        /// whose players ran it.
        #[arg(long)]
        engine: Option<String>,
    },
    /// Players the rule would lock out of Ranked now (two slow Ranked games in a row, no passing
    /// waiting-room check since), latest first.
    Locked {
        #[arg(long, default_value_t = 30)]
        days: i64,
        /// Only players with a slow Ranked game on this engine (`dolphin`, `emissary`).
        #[arg(long)]
        engine: Option<String>,
    },
    /// One player's games and checks, oldest first, and what the rule says. IDENT as for `user`.
    Show {
        ident: String,
        #[arg(long, default_value_t = 30)]
        days: i64,
    },
}

#[derive(Subcommand)]
enum RulesetCmd {
    /// Delete a published version for good (its /r/ link stops working): its game count, and
    /// every account's remembered or recent use of it; drafts made from it keep their rules.
    Delete {
        code: String,
        /// Every version of the ruleset, not only CODE.
        #[arg(long)]
        all_versions: bool,
        /// Required: confirms the deletion.
        #[arg(long)]
        yes: bool,
    },
    /// Rename a published version (its JSON and hash too). The name must pass the publisher's
    /// own rule. Match history keeps the name it was played under.
    Rename {
        code: String,
        name: String,
        /// Every version of the ruleset, not only CODE.
        #[arg(long)]
        all_versions: bool,
    },
}

#[derive(Subcommand)]
enum UnrankedCmd {
    /// Rate every Unranked game reported so far again, from each player's Ranked rating at their
    /// first game, replacing all Unranked ratings (accounts does it once by itself, at the first
    /// start with none). Run it after changing the rules in common::unranked.
    Rebuild,
}

#[derive(Subcommand)]
enum RankedCmd {
    /// Recompute every player's rank and placement from the rating history. Run it after changing
    /// the rank cutoffs, or after a manual correction of ratings or rating_events.
    Recompute,
    /// Void a rated set (COMPLETE or ABANDONED) as if it was never played: its rating changes are
    /// taken back and every set settled since is re-rated without it, ranks recomputed, all in one
    /// transaction and audit-logged. Refused if the stored history does not replay exactly.
    Void {
        /// The set's match id (mm_matches.match_id).
        match_id: String,
        /// Why (stored in the set's end_reason and the audit row).
        #[arg(long)]
        reason: String,
        /// Do everything, print what changes, and roll it back.
        #[arg(long)]
        dry_run: bool,
    },
    /// Sets that ended on a player's own end (their PC or connection, known for a fact), newest
    /// first: 3 in 24 h are a 1 h Ranked cooldown from the last.
    Faults {
        /// Only this player's (uid, email, name or connect code).
        ident: Option<String>,
        #[arg(long, default_value_t = 7)]
        days: i64,
    },
    /// Take a set off its player's fault count (its result stays): ends a cooldown it was part of.
    Unfault {
        /// The set's match id (mm_matches.match_id).
        match_id: String,
        /// Why (the audit row).
        #[arg(long)]
        reason: String,
    },
}

#[derive(Subcommand)]
enum ChatCmd {
    /// The newest lines (kept a week), newest last: deleted ones (by whom), filtered ones
    /// (slur-filter) and lines sent while muted (only the author saw them) are marked.
    Log {
        /// Only this player's (uid, email, name or connect code).
        ident: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
}

#[derive(Subcommand)]
enum NotifyCmd {
    /// Send TEXT to every launcher open now, and to the ones opened in the next 24 hours by accounts
    /// that exist now; then it disappears from all of them. A ruleset link in it
    /// (brawlonline.net/r/CODE) shows as the ruleset's name and opens it in the launcher, a link to
    /// an image as the image. With --to only that player's launcher gets it, for 7 days. Without
    /// --yes it only prints what would be sent.
    Send {
        text: String,
        /// Play the invite sound in the launchers that are open.
        #[arg(long)]
        sound: bool,
        /// Only this player (uid, email or connect code).
        #[arg(long)]
        to: Option<String>,
        /// Required: confirms sending it.
        #[arg(long)]
        yes: bool,
    },
    /// The newest notifications, newest first: id, when, who sent it, and whether launchers opened
    /// now still get it.
    List {
        #[arg(long, default_value_t = 20)]
        limit: i64,
    },
    /// Take one back: it disappears from every launcher within seconds.
    Withdraw { id: i64 },
}

#[derive(Subcommand)]
enum CoinsCmd {
    /// Add AMOUNT to a player's balance (audit-logged as coins.grant).
    Grant {
        ident: String,
        amount: i64,
        /// Why (kept on the ledger row and in audit_log; players don't see it).
        note: Option<String>,
    },
    /// Take AMOUNT from a player's balance (audit-logged as coins.revoke); refused when the
    /// balance is lower.
    Revoke {
        ident: String,
        amount: i64,
        /// Why (kept on the ledger row and in audit_log; players don't see it).
        note: Option<String>,
    },
    /// A player's balance and latest ledger rows, newest first.
    Show {
        ident: String,
        #[arg(long, default_value_t = 20)]
        limit: i64,
    },
}

#[derive(Subcommand)]
enum CooldownCmd {
    /// Running cooldowns (with --ended, also those that ended in the last 30 days), the latest end
    /// first, and the match quality's own ones (3 faults in 24 h, ended by `ranked unfault`).
    List {
        /// Only this player's (uid, email, name or connect code).
        ident: Option<String>,
        #[arg(long)]
        ended: bool,
    },
    /// Keep a player out of Ranked for DURATION from now.
    Add {
        /// uid, email, name or connect code.
        ident: String,
        /// 12h, 24h, 5h30m, 60s, 2d, ...
        duration: String,
        /// Why (kept with it and in audit_log).
        #[arg(long, default_value = "")]
        note: String,
    },
    /// End a cooldown now: by its id (from `list`), or every running one of a player.
    Remove {
        /// A cooldown id, or a player (uid, email, name or connect code).
        target: String,
    },
}

#[derive(Subcommand)]
enum BugCmd {
    /// Unresolved reports, newest first: id, when, who, launcher version, zip size, first line.
    List {
        /// Resolved ones too.
        #[arg(long)]
        all: bool,
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// One report in full, with the path of its logs zip.
    Show { id: i64 },
    /// Mark a report resolved (it leaves `bug list`). The zip stays until `bug delete` / `bug clear`.
    Resolve {
        id: i64,
        /// What fixed it (kept with the report).
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Put a resolved report back on the list.
    Reopen { id: i64 },
    /// Delete reports and their zips for good.
    Delete {
        #[arg(required = true)]
        ids: Vec<i64>,
    },
    /// Delete every resolved report and its zip for good.
    Clear {
        /// Required: confirms the deletion.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum UserCmd {
    List,
    /// Every account with a connect code and not banned, one JSON object a line: uid, code, name
    /// and the Discord username its profile shows, connected or typed (or null). The agent board's `@` autocomplete for
    /// patch notes reads it (docs/design/changelog.md, "Mentions").
    Directory,
    Show {
        ident: String,
    },
    /// Issue a one-time password-reset link (valid 24 h). Prints it, or with --send-email
    /// sends it through the mailer the MAILER/SMTP_*/MAIL_* settings select, as accounts does.
    ResetPassword {
        ident: String,
        #[arg(long)]
        send_email: bool,
        #[arg(long, env = "PUBLIC_BASE_URL", default_value = "http://127.0.0.1:8080")]
        public_base_url: String,
        #[command(flatten)]
        mail: Box<MailConfig>,
    },
    /// Ban an account (permanent unless --days). The player sees the time left and the --reason at login. Ends its sessions and rotates its play key, and
    /// within seconds takes it out of its room (forfeiting a set that is on), queue, chat and
    /// running game; its launcher logs out and its game stops reconnecting.
    Ban {
        ident: String,
        #[arg(long)]
        days: Option<i64>,
        #[arg(long)]
        reason: Option<String>,
    },
    Unban {
        ident: String,
    },
    /// Mark the email verified (when mail delivery failed).
    VerifyEmail {
        ident: String,
    },
    /// Invalidate the current play key (the launcher fetches the new one).
    RotatePlayKey {
        ident: String,
    },
    /// Change the display name, with the launcher's rule (at most 15 characters the game's font
    /// draws). Rooms, chat, the online list and the player's own launcher show it within seconds
    /// (their running game shows it after a restart); the player can still rename themselves.
    Rename {
        ident: String,
        name: String,
    },
    /// Change the connect code (the one admin-approved change).
    SetCode {
        ident: String,
        code: String,
    },
    /// Stop the account from changing its display name (the launcher's rename is refused) until
    /// `unlock-name`. Only ever set by hand; the slur filter never locks anyone.
    LockName {
        ident: String,
        /// Why (kept in audit_log).
        #[arg(long)]
        reason: Option<String>,
    },
    /// Lift a `lock-name`.
    UnlockName {
        ident: String,
    },
    /// Stop the account from setting or changing the social media accounts on its profile and from
    /// connecting Twitch, until `unlock-socials` (it can still remove them). What it has stays
    /// (`clear-socials` removes it).
    LockSocials {
        ident: String,
        /// Why (kept in audit_log).
        #[arg(long)]
        reason: Option<String>,
    },
    /// Lift a `lock-socials`.
    UnlockSocials {
        ident: String,
    },
    /// Remove every social media account from the account's profile and its Twitch connection
    /// (its stream leaves the live list within a minute). Prints what was removed (also kept in
    /// audit_log). The player can set them again unless `lock-socials`.
    ClearSocials {
        ident: String,
    },
    /// Set the account's role: `admin` may write the blog (brawlonline.net/blog/write/) and use
    /// the launcher's admin tools (/v1/admin/...); `writer` may write the blog and nothing else
    /// (a player everywhere else); `user` is everyone else.
    Role {
        ident: String,
        #[arg(value_parser = ["user", "writer", "admin"])]
        role: String,
    },
    /// Check every account's display name and connect code start with the name filter's rules
    /// that are on (`filter list`; ai ones need DEEPINFRA_API_KEY, as accounts), and list the
    /// ones it flags. With --apply, give those a
    /// kind name or code start, as accounts does at sign-up. Banned accounts and admins are skipped.
    SlurScan {
        /// Replace the flagged names and codes (default: only list them).
        #[arg(long)]
        apply: bool,
        /// Requests to DeepInfra at once.
        #[arg(long, default_value_t = 16)]
        concurrency: usize,
        #[command(flatten)]
        filter: Box<SlurFilterConfig>,
    },
    /// Every slur the filter replaced (sign-up, rename, code pick, room name, the late
    /// re-check; an in-game tag is hidden, so it became "") or `slur-scan --apply` did, newest
    /// first: when, by whom, what was typed, what it became, and the account's code and name now.
    SlurLog {
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// Delete an account with its sessions and email tokens. Its connect code is free again
    /// at once. Cannot be undone.
    Delete {
        ident: String,
        /// Required: confirms the deletion.
        #[arg(long)]
        yes: bool,
    },
}

fn actor() -> String {
    let who = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "unknown".into());
    format!("admin-cli:{who}")
}

async fn find(pool: &PgPool, ident: &str) -> anyhow::Result<UserRow> {
    admin::find(pool, ident).await
}

fn who(uid: Option<uuid::Uuid>, code: &Option<String>, name: &Option<String>) -> String {
    match uid {
        Some(uid) => format!("{} ({}) {uid}", code.as_deref().unwrap_or("-"), name.as_deref().unwrap_or("")),
        None => "(deleted account)".into(),
    }
}

fn print_chat_report(r: &admin::ChatReportRow) {
    println!("#{}  {}  {}", r.id, r.created_at.format("%Y-%m-%d %H:%M UTC"), r.group_id);
    println!("  reporter: {}", who(r.reporter, &r.reporter_code, &r.reporter_name));
    println!("  reported: {}", who(r.reported, &r.reported_code, &r.reported_name));
    if !r.reason.is_empty() {
        println!("  reason:   {}", r.reason);
    }
    println!("  messages: {} of {} verified", r.verified, r.total);
    for m in r.messages.as_array().into_iter().flatten() {
        let mark = if m["verified"] == true { "verified  " } else { "NOT SIGNED" };
        println!("    [{mark}] #{:<4} {}", m["seq"], m["text"].as_str().unwrap_or(""));
    }
}

fn print_bug_report(r: &admin::BugReportRow, dir: &std::path::Path, full: bool) {
    let who = match r.uid {
        Some(_) => who(r.uid, &r.connect_code, &r.display_name),
        None => "(logged out or deleted account)".into(),
    };
    let logs = match r.logs_bytes {
        Some(n) if n < 1024 * 1024 => format!("{} KB", (n + 1023) / 1024),
        Some(n) => format!("{:.1} MB", n as f64 / (1024.0 * 1024.0)),
        None => "no logs".into(),
    };
    let state = match r.resolved_at {
        Some(t) => format!("  RESOLVED {}", t.format("%Y-%m-%d %H:%M UTC")),
        None => String::new(),
    };
    println!("#{}  {}  {}  [{}]{state}", r.id, r.created_at.format("%Y-%m-%d %H:%M UTC"), who, logs);
    if !full {
        let first = r.description.lines().find(|l| !l.trim().is_empty()).unwrap_or("(no description)");
        let mut first: String = first.chars().take(100).collect();
        if r.description.trim().chars().count() > first.chars().count() {
            first.push_str(" ...");
        }
        println!("  {first}");
        return;
    }
    println!("  launcher:   {}", r.launcher_version);
    println!("  platform:   {}", r.platform);
    if r.logs_bytes.is_some() {
        let path = accounts::bug_reports::logs_path(dir, r.id);
        let path = std::path::absolute(&path).unwrap_or(path);
        println!("  logs:       {}", path.display());
    }
    if r.resolved_at.is_some() && !r.resolution.is_empty() {
        println!("  resolution: {}", r.resolution);
    }
    println!();
    if r.description.trim().is_empty() {
        println!("  (no description)");
    }
    for line in r.description.lines() {
        println!("  {line}");
    }
}

fn print_user(u: &UserRow) {
    println!("uid:            {}", u.uid);
    println!("email:          {} ({})", u.email, if u.email_verified() { "verified" } else { "not verified" });
    println!("display name:   {}", u.display_name);
    println!("connect code:   {}", u.connect_code.as_deref().unwrap_or("-"));
    println!("role:           {}", u.role);
    println!("play key ver.:  {}", u.play_key_version);
    println!("rules version:  {}", u.rules_version);
    println!("created:        {}", u.created_at.format("%Y-%m-%d %H:%M UTC"));
    match (&u.banned_until, u.is_banned()) {
        (Some(t), true) if *t >= store::permanent_ban() => {
            println!("banned:         permanently ({})", u.ban_reason.as_deref().unwrap_or(""))
        }
        (Some(t), true) => println!(
            "banned:         until {} ({})",
            t.format("%Y-%m-%d %H:%M UTC"),
            u.ban_reason.as_deref().unwrap_or("")
        ),
        _ => println!("banned:         no"),
    }
    match u.chat_muted_at {
        Some(t) => println!("chat muted:     since {}", t.format("%Y-%m-%d %H:%M UTC")),
        None => println!("chat muted:     no"),
    }
    match u.rename_locked_at {
        Some(t) => println!("name locked:    since {}", t.format("%Y-%m-%d %H:%M UTC")),
        None => println!("name locked:    no"),
    }
    match u.socials_locked_at {
        Some(t) => println!("socials locked: since {}", t.format("%Y-%m-%d %H:%M UTC")),
        None => println!("socials locked: no"),
    }
}

/// A room name as `room list` and `room rename` print it.
fn room_name(name: &Option<String>) -> String {
    match name {
        Some(n) => format!("{n:?}"),
        None => "(no name)".into(),
    }
}

/// `room list`: every room open now, from mm's status.
async fn print_rooms(pool: &PgPool, mm_status_url: &str) -> anyhow::Result<()> {
    let s = accounts::rooms::MmStatusSource::new(mm_status_url).get().await?;
    let mut rows = Vec::new();
    for m in s.members.iter().filter(|m| m.host && !m.twos) {
        rows.push(("P+", m.code.clone(), m.uid.clone(), m.name.clone(), format!("{}/{}", m.players, m.open_slots)));
    }
    for m in s.mod_members.iter().filter(|m| m.host) {
        let players = s.mod_room_index.iter().find(|r| r.code == m.code).map(|r| format!("{}/{}", r.players, r.open));
        rows.push(("Mods", m.code.clone(), m.uid.clone(), m.name.clone(), players.unwrap_or_default()));
    }
    println!("now ({}): {} room(s)", s.updated_at, rows.len());
    println!("{:<5} {:<5} {:<7} {:<34} host", "kind", "code", "players", "name");
    for (kind, code, uid, name, players) in rows {
        let host = match uuid::Uuid::parse_str(&uid) {
            Ok(uid) => match store::user_by_uid(pool, uid).await? {
                Some(u) => format!("{} ({})", u.connect_code.as_deref().unwrap_or("-"), u.display_name),
                None => uid.to_string(),
            },
            Err(_) => uid,
        };
        println!("{kind:<5} {code:<5} {players:<7} {:<34} {host}", room_name(&name));
    }
    Ok(())
}

/// `stats`: mm's counts now (all games, then each game's), each game's searches, then one game's
/// estimated wait per mode by hour of day (`game`: `pplus` or empty for Project+).
async fn print_stats(pool: &PgPool, days: i64, offset: i64, mm_status_url: &str, game: &str) -> anyhow::Result<()> {
    use chrono::Timelike;
    const MODES: [(&str, &str); 3] = [("unranked", "Unranked"), ("ranked", "Ranked"), ("twos", "2v2")];
    match accounts::rooms::MmStatusSource::new(mm_status_url).get().await {
        Ok(s) => {
            println!("now ({}): {} online", s.updated_at, s.online);
            let counts = [
                (s.queues.unranked, s.playing.unranked),
                (s.queues.ranked, s.playing.ranked),
                (s.queues.twos, s.playing.twos),
            ];
            for ((_, name), (queue, playing)) in MODES.iter().zip(counts) {
                println!("  {name:<9} {queue:>4} in queue  {playing:>4} in game");
            }
            // Each game's (Home's game chips), searching + in a match per mode.
            for (id, c) in &s.by_game {
                let (q, p) = (&c.queues, &c.playing);
                println!(
                    "  {id:<22} unranked {}+{}  ranked {}+{}  2v2 {}+{}",
                    q.unranked, p.unranked, q.ranked, p.ranked, q.twos, p.twos
                );
            }
        }
        Err(e) => println!("mm's counts: not available ({mm_status_url}: {e})"),
    }
    let game = if game == "pplus" { "" } else { game };
    let by_game = admin::searches_by_game(pool, days).await?;
    if !by_game.is_empty() {
        let list: Vec<String> =
            by_game.iter().map(|(g, n)| format!("{} {n}", if g.is_empty() { "pplus" } else { g })).collect();
        println!("searches by game, last {days} days: {}", list.join(", "));
    }
    let searches = admin::queue_searches(pool, days, game).await?;
    let hours: Vec<Vec<admin::HourWait>> = MODES.iter().map(|(m, _)| admin::hourly_waits(&searches, m)).collect();
    use admin::MIN_SEARCHES;
    let mmss = |s: Option<f64>| s.map_or("never".to_string(), |s| format!("{}:{:02}", s as u64 / 60, s as u64 % 60));
    let local = if offset < 0 { format!("UTC{offset}") } else { format!("UTC+{offset}") };
    println!();
    // Searches a day over the days the table covers (fewer than `days` while it fills).
    let first = searches.iter().map(|s| s.started).min();
    let span = first
        .map_or(days as f64, |f| ((chrono::Utc::now() - f).num_seconds() as f64 / 86400.0).clamp(1.0, days as f64));
    let since = match first {
        Some(f) if span < days as f64 => format!(", recorded since {}", f.format("%Y-%m-%d %H:%M UTC")),
        _ => String::new(),
    };
    let name = if game.is_empty() { "pplus" } else { game };
    println!("{name}: estimated wait by hour of day, last {days} days{since}, {} searches", searches.len());
    println!("ETA = the median wait, 3/4 = 3 in 4 matched by then, /day = searches a day in that hour;");
    println!("searches given up count as still waiting (never = most gave up), - = under {MIN_SEARCHES} searches");
    print!("{:12}", "");
    for (_, name) in MODES {
        print!("| {name:<19}");
    }
    println!();
    print!("{:>3} {:>7} ", "UTC", local);
    for _ in MODES {
        print!("| {:>5} {:>6} {:>6}", "/day", "ETA", "3/4");
    }
    println!();
    let now_hour = chrono::Utc::now().hour() as usize;
    for h in 0..24 {
        print!(
            "{}{h:02} {:>7} ",
            if h == now_hour { ">" } else { " " },
            format!("{:02}", (h as i64 + offset).rem_euclid(24))
        );
        for w in hours.iter().map(|m| &m[h]) {
            let per_day = w.searches as f64 / span;
            let (eta, most) = if w.searches < MIN_SEARCHES {
                ("-".to_string(), "-".to_string())
            } else {
                (mmss(w.median), mmss(w.p75))
            };
            print!("| {per_day:>5.1} {eta:>6} {most:>6}");
        }
        println!();
    }
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    let cli = Cli::parse();
    if let Cmd::GenSecret = cli.cmd {
        println!("{}", common::playkey::PlayKeySecret::generate_hex());
        return Ok(());
    }
    if let Cmd::Changelog(changelog::ChangelogCmd::Render) = cli.cmd {
        return changelog::render();
    }
    let url = cli.database_url.ok_or_else(|| anyhow::anyhow!("DATABASE_URL is not set"))?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(StdDuration::from_secs(5))
        .connect(&url)
        .await?;
    let actor = actor();

    match cli.cmd {
        Cmd::GenSecret => unreachable!(),
        Cmd::Migrate => {
            common::db::MIGRATOR.run(&pool).await?;
            println!("migrations applied");
            if let Some(done) = accounts::ranked::backfill_tiers(&pool).await? {
                println!("ranked tiers filled: {} players from {} rating changes", done.players, done.sets);
            }
            if let Some(done) = accounts::unranked::backfill(&pool).await? {
                println!("unranked ratings filled: {} players from {} games", done.players, done.games);
            }
        }
        Cmd::Unranked(UnrankedCmd::Rebuild) => {
            let done = admin::rebuild_unranked_ratings(&pool, &actor).await?;
            println!("unranked ratings rebuilt: {} players from {} games", done.players, done.games);
        }
        Cmd::Ranked(RankedCmd::Recompute) => {
            let done = admin::recompute_ranked_tiers(&pool, &actor).await?;
            println!(
                "ranked tiers recomputed: {} players from {} rating changes, {} rank(s) changed",
                done.players, done.sets, done.ranks_changed
            );
        }
        Cmd::Ranked(RankedCmd::Faults { ident, days }) => {
            let uid = match ident {
                Some(i) => Some(find(&pool, &i).await?.uid),
                None => None,
            };
            let rows = admin::ranked_faults(&pool, uid, days.clamp(1, 365)).await?;
            for r in &rows {
                println!(
                    "{}  {:<10} {:<10} {}  {}",
                    r.ended_at.format("%Y-%m-%d %H:%M UTC"),
                    r.connect_code.as_deref().unwrap_or("?"),
                    r.status,
                    r.match_id,
                    r.end_reason.as_deref().unwrap_or("")
                );
            }
            println!("{} set(s)", rows.len());
        }
        Cmd::Chat(ChatCmd::Log { ident, limit }) => {
            let uid = match ident {
                Some(i) => Some(find(&pool, &i).await?.uid),
                None => None,
            };
            type Line = (i64, chrono::DateTime<Utc>, Option<String>, String, String, bool, bool, Option<String>);
            let mut rows: Vec<Line> = sqlx::query_as(
                "SELECT l.id, l.created_at, u.connect_code, u.display_name, l.text, l.muted, l.flagged, l.deleted_by
                   FROM global_chat_lines l JOIN users u USING (uid)
                  WHERE $1::uuid IS NULL OR l.uid = $1
                  ORDER BY l.id DESC LIMIT $2",
            )
            .bind(uid)
            .bind(limit.clamp(1, 10_000))
            .fetch_all(&pool)
            .await?;
            rows.reverse();
            for (id, at, code, name, text, muted, flagged, deleted_by) in &rows {
                let mut marks = Vec::new();
                if *flagged {
                    marks.push("filtered".to_string());
                }
                if let Some(by) = deleted_by.as_deref().filter(|_| !*flagged) {
                    marks.push(format!("deleted by {by}"));
                }
                if *muted {
                    marks.push("muted".to_string());
                }
                println!(
                    "#{id:<7} {} {:<10} {name}: {text}{}",
                    at.format("%Y-%m-%d %H:%M:%S"),
                    code.as_deref().unwrap_or("-"),
                    if marks.is_empty() { String::new() } else { format!("  [{}]", marks.join(", ")) },
                );
            }
            println!("{} line(s)", rows.len());
        }
        Cmd::Coins(CoinsCmd::Grant { ident, amount, note }) => {
            let u = find(&pool, &ident).await?;
            let (id, balance) = accounts::coins::grant(&pool, u.uid, amount, &actor, note.as_deref())
                .await
                .map_err(|e| anyhow::anyhow!("not granted: {e}"))?;
            println!(
                "#{id}: {} ({}) +{amount}, balance {balance}",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-")
            );
        }
        Cmd::Coins(CoinsCmd::Revoke { ident, amount, note }) => {
            let u = find(&pool, &ident).await?;
            let (id, balance) = accounts::coins::revoke(&pool, u.uid, amount, &actor, note.as_deref())
                .await
                .map_err(|e| anyhow::anyhow!("not revoked: {e}"))?;
            println!(
                "#{id}: {} ({}) -{amount}, balance {balance}",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-")
            );
        }
        Cmd::Coins(CoinsCmd::Show { ident, limit }) => {
            let u = find(&pool, &ident).await?;
            let balance = accounts::coins::balance(&pool, u.uid).await?;
            let discord: Option<(String, String)> =
                sqlx::query_as("SELECT discord_id, username FROM discord_links WHERE uid = $1")
                    .bind(u.uid)
                    .fetch_optional(&pool)
                    .await?;
            println!("{} ({}) {}", u.display_name, u.connect_code.as_deref().unwrap_or("-"), u.uid);
            println!("balance: {balance}");
            match discord {
                Some((id, name)) => println!("discord: {name} ({id})"),
                None => println!("discord: not connected"),
            }
            for r in accounts::coins::history(&pool, u.uid, limit.clamp(1, 1000)).await? {
                let other = match (r.counterparty, r.counterparty_name.as_deref()) {
                    (Some(_), Some(name)) => {
                        format!("  {} {name}", r.counterparty_code.as_deref().unwrap_or("-"))
                    }
                    (Some(uid), None) => format!("  {uid}"),
                    (None, _) if r.kind.starts_with("pay") => "  (deleted account)".into(),
                    (None, _) => String::new(),
                };
                println!(
                    "#{:<7} {}  {:<7} {:>+12} -> {:<12} by {}{other}{}",
                    r.id,
                    r.created_at.format("%Y-%m-%d %H:%M UTC"),
                    r.kind,
                    r.delta,
                    r.balance_after,
                    r.actor,
                    r.note.as_deref().map(|n| format!("  \"{n}\"")).unwrap_or_default(),
                );
            }
        }
        Cmd::Cooldown(CooldownCmd::List { ident, ended }) => {
            let uid = match ident {
                Some(i) => Some(find(&pool, &i).await?.uid),
                None => None,
            };
            let now = Utc::now();
            let rows = common::cooldown::list(&pool, uid, ended, now).await?;
            for c in &rows {
                let left = c.ends_at - now;
                println!(
                    "#{:<5} {:<10} {:<16} {:<6} {:<7} {:<10} until {}  by {}{}{}",
                    c.id,
                    c.connect_code.as_deref().unwrap_or("-"),
                    c.display_name,
                    c.scope,
                    c.reason,
                    if left > Duration::zero() {
                        common::cooldown::format_duration(left) + " left"
                    } else {
                        "ended".into()
                    },
                    c.ends_at.format("%Y-%m-%d %H:%M UTC"),
                    c.created_by,
                    if c.notice_pending { "  [popup pending]" } else { "" },
                    if c.note.is_empty() { String::new() } else { format!("\n       {}", c.note) },
                );
            }
            let faults: Vec<_> = admin::fault_cooldowns(&pool)
                .await?
                .into_iter()
                .filter(|(u, _, _)| uid.is_none_or(|x| x == *u))
                .collect();
            for (_, code, until) in &faults {
                println!(
                    "(faults) {:<10} ranked  {} left, until {}  (3 sets ended on their own end; `ranked faults`, `ranked unfault`)",
                    code.as_deref().unwrap_or("-"),
                    common::cooldown::format_duration(*until - now),
                    until.format("%Y-%m-%d %H:%M UTC"),
                );
            }
            println!("{} cooldown(s){}", rows.len() + faults.len(), if ended { "" } else { " running" });
        }
        Cmd::Cooldown(CooldownCmd::Add { ident, duration, note }) => {
            let length = common::cooldown::parse_duration(&duration).map_err(|e| anyhow::anyhow!(e))?;
            let u = find(&pool, &ident).await?;
            let id = admin::add_cooldown(&pool, &actor, u.uid, length, &note).await?;
            println!(
                "#{id}: {} ({}) may not search Ranked for {} (until {})",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-"),
                common::cooldown::format_duration(length),
                (Utc::now() + length).format("%Y-%m-%d %H:%M UTC")
            );
        }
        Cmd::Cooldown(CooldownCmd::Remove { target }) => {
            let (id, uid) = match target.trim_start_matches('#').parse::<i64>() {
                Ok(id) => (Some(id), None),
                Err(_) => (None, Some(find(&pool, &target).await?.uid)),
            };
            let ended = admin::end_cooldowns(&pool, &actor, id, uid).await?;
            if ended.is_empty() {
                println!("no running cooldown matches {target}");
            } else {
                let ids: Vec<String> = ended.iter().map(|i| format!("#{i}")).collect();
                println!("ended {}", ids.join(", "));
            }
        }
        Cmd::Ranked(RankedCmd::Unfault { match_id, reason }) => {
            match admin::unfault_ranked_set(&pool, &actor, &match_id, &reason).await? {
                Some(uid) => println!("{match_id} no longer counts against {uid}"),
                None => println!("{match_id}: no such set with a fault"),
            }
        }
        Cmd::Ranked(RankedCmd::Void { match_id, reason, dry_run }) => {
            let v = admin::void_ranked_set(&pool, &actor, &match_id, &reason, dry_run).await?;
            println!(
                "{}{match_id} ({}) voided: {} rating change(s) deleted, {} of {} later ones re-rated, \
                 {} player(s) moved, {} rank(s) changed",
                if dry_run { "DRY RUN, rolled back: " } else { "" },
                v.previous_status,
                v.deleted,
                v.rerated,
                v.window - v.deleted,
                v.moved.len(),
                v.ranks.ranks_changed
            );
            for (uid, code, before, after) in v.moved.iter().take(15) {
                println!(
                    "  {:<12} {uid}  {before:.2} -> {after:.2} ({:+.2})",
                    code.as_deref().unwrap_or("-"),
                    after - before
                );
            }
            if v.moved.len() > 15 {
                println!("  ... {} more", v.moved.len() - 15);
            }
        }
        Cmd::Notify(NotifyCmd::Send { text, sound, to, yes }) => {
            let text = accounts::notices::clean(&text).map_err(anyhow::Error::msg)?;
            let sound_note = if sound { " (with the invite sound)" } else { "" };
            let to = match &to {
                Some(ident) => Some(admin::find(&pool, ident).await?),
                None => None,
            };
            let who = match &to {
                Some(u) => format!("only {} ({})", u.display_name, u.connect_code.as_deref().unwrap_or("-")),
                None => "every player".to_string(),
            };
            println!("{text}\n");
            anyhow::ensure!(yes, "not sent: this goes to {who}{sound_note}; add --yes to send it");
            let n = accounts::notices::send(&pool, &actor, &text, sound, to.map(|u| u.uid)).await?;
            println!("sent notification {} to {who}{sound_note}", n.id);
        }
        Cmd::Mods(cmd) => {
            let store = own_mods::Store { dir: cli.mods_dir, max_total: cli.mods_max_total_bytes };
            own_mods::run(&pool, &actor, &store, cmd).await?;
        }
        Cmd::Notify(NotifyCmd::List { limit }) => {
            type Row = (i64, chrono::DateTime<Utc>, String, String, bool, bool, bool, Option<String>);
            let rows: Vec<Row> = sqlx::query_as(
                "SELECT n.id, n.created_at, n.sent_by, n.text, n.sound, n.withdrawn_at IS NOT NULL, n.show_until > now(),
                        u.display_name || COALESCE(' (' || u.connect_code || ')', '')
                   FROM notices n LEFT JOIN users u ON u.uid = n.to_uid ORDER BY n.id DESC LIMIT $1",
            )
            .bind(limit.clamp(1, 1000))
            .fetch_all(&pool)
            .await?;
            for (id, at, by, text, sound, withdrawn, current, to) in &rows {
                let state = match (withdrawn, current) {
                    (true, _) => "  WITHDRAWN",
                    (false, true) => "  current",
                    (false, false) => "",
                };
                let sound = if *sound { "  [sound]" } else { "" };
                let to = to.as_ref().map(|to| format!("  to {to}")).unwrap_or_default();
                println!("#{id}  {}  {by}{to}{sound}{state}", at.format("%Y-%m-%d %H:%M UTC"));
                for line in text.lines() {
                    println!("  {line}");
                }
            }
            println!("{} notification(s)", rows.len());
        }
        Cmd::Notify(NotifyCmd::Withdraw { id }) => {
            let text = accounts::notices::withdraw(&pool, &actor, id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("no notification {id} to withdraw (see `notify list`)"))?;
            println!("withdrew notification {id}: {}", text.lines().next().unwrap_or(""));
        }
        Cmd::Ruleset(RulesetCmd::Delete { code, all_versions, yes }) => {
            anyhow::ensure!(yes, "this deletes ruleset {code} for good; add --yes to confirm");
            let c = admin::delete_ruleset(&pool, &actor, &code, all_versions).await?;
            for (code, version, name) in &c.changed {
                println!("deleted {code} ({name:?} v{version})");
            }
            print_other_versions(&c.others);
        }
        Cmd::Ruleset(RulesetCmd::Rename { code, name, all_versions }) => {
            let c = admin::rename_ruleset(&pool, &actor, &code, &name, all_versions).await?;
            for (code, version, from) in &c.changed {
                println!("{code} v{version} renamed from {from:?} to {name:?}");
            }
            print_other_versions(&c.others);
        }
        Cmd::ChatReports { limit } => {
            let reports = admin::unhandled_chat_reports(&pool, limit.clamp(1, 1000)).await?;
            if reports.is_empty() {
                println!("no unhandled chat reports");
            }
            for r in &reports {
                print_chat_report(r);
            }
        }
        Cmd::ChatReportDone { id } => {
            anyhow::ensure!(admin::chat_report_done(&pool, &actor, id).await?, "no unhandled chat report #{id}");
            println!("chat report #{id} handled");
        }
        Cmd::Mute { ident, reason } => {
            let u = find(&pool, &ident).await?;
            store::set_muted(&pool, u.uid, true).await?;
            store::audit(&pool, &actor, "user.mute", Some(&u.uid.to_string()), serde_json::json!({"reason": reason}))
                .await?;
            println!(
                "muted {} ({}){}",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-"),
                if u.chat_muted_at.is_some() { "; it already was" } else { "" }
            );
        }
        Cmd::Unmute { ident } => {
            let u = find(&pool, &ident).await?;
            store::set_muted(&pool, u.uid, false).await?;
            store::audit(&pool, &actor, "user.unmute", Some(&u.uid.to_string()), serde_json::json!({})).await?;
            println!(
                "unmuted {} ({}){}",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-"),
                if u.chat_muted_at.is_none() { "; it was not muted" } else { "" }
            );
        }
        Cmd::Filter(cmd) => filter::run(&pool, &actor, cmd).await?,
        Cmd::Icon(cmd) => badges::icon(&pool, &actor, cmd).await?,
        Cmd::Tournament(cmd) => tournament::tournament(&pool, &actor, cmd).await?,
        Cmd::Changelog(cmd) => changelog::run(&pool, &actor, cmd).await?,
        Cmd::Games(cmd) => admin::games::run(&pool, &actor, cmd).await?,
        Cmd::Badge(cmd) => badges::badge(&pool, &actor, cmd).await?,
        Cmd::MainIcon(cmd) => badges::main_icon(&pool, &actor, cmd).await?,
        Cmd::Stats { days, offset, mm_status_url, game } => {
            print_stats(&pool, days.clamp(1, 365), offset, &mm_status_url, &game).await?
        }
        Cmd::Speed(SpeedCmd::Summary { days, engine }) => {
            let days = days.clamp(1, 365);
            let engine = engine.as_deref().map(common::client_engine::name);
            let s = admin::speed_summary(&pool, days, engine.as_deref()).await?;
            if let Some(e) = &engine {
                println!("engine {e} only");
            }
            println!(
                "games, last {days} days: mode, engine, reported, slow (this PC's own), players with a slow one, desynced"
            );
            for g in &s.games {
                println!(
                    "  {:<10} {:<10} {:>7} {:>7} {:>7} {:>7}",
                    g.mode, g.engine, g.reported, g.slow, g.slow_players, g.desynced
                );
            }
            println!("games reported by two or more players: their engines, games, desynced, desync rate");
            for p in &s.pairs {
                let rate = 100.0 * p.desynced as f64 / p.games.max(1) as f64;
                println!("  {:<20} {:>7} {:>7} {:>6.2}%", p.engines, p.games, p.desynced, rate);
            }
            println!("waiting-room checks: platform, engine, backend, pass, slow, unsure, players");
            for c in &s.checks {
                println!(
                    "  {:<10} {:<10} {:<10} {:>7} {:>7} {:>7} {:>7}",
                    c.platform, c.engine, c.backend, c.pass, c.slow, c.unsure, c.players
                );
            }
            println!("the Ranked rule would lock {} player(s) now (log only; see `speed locked`)", s.locked);
        }
        Cmd::Speed(SpeedCmd::Locked { days, engine }) => {
            let engine = engine.as_deref().map(common::client_engine::name);
            let locked = admin::speed_locked(&pool, days.clamp(1, 365), engine.as_deref()).await?;
            if locked.is_empty() {
                println!("nobody");
            }
            for l in &locked {
                println!(
                    "{}  {} slow Ranked game(s) in a row, last {} at {:.1} fps ({:.0}% late), {} {} {}",
                    who(Some(l.uid), &l.connect_code, &l.display_name),
                    l.streak,
                    l.last.at.format("%Y-%m-%d %H:%M UTC"),
                    l.last.fps.unwrap_or(0.0),
                    100.0 * l.last.own_late.unwrap_or(0.0),
                    l.last.platform,
                    l.last.app_version,
                    common::client_engine::label(&l.last.engine, &l.last.engine_version)
                );
            }
        }
        Cmd::Speed(SpeedCmd::Show { ident, days }) => {
            let u = find(&pool, &ident).await?;
            let rows = admin::speed_events(&pool, u.uid, days.clamp(1, 365)).await?;
            for r in &rows {
                let when = r.at.format("%Y-%m-%d %H:%M UTC");
                if let Some(p) = r.perf() {
                    println!(
                        "{when}  game  {:<9} {:>6.2} fps, {:>3.0}% late (own), {:>3.0}% at the peer's speed{}{}  {}  {}",
                        r.mode,
                        p.fps,
                        100.0 * p.own_late,
                        100.0 * p.followed,
                        p.peer_fps.map(|f| format!(" ({f:.1} fps)")).unwrap_or_default(),
                        if p.slow_game() { "  SLOW" } else { "" },
                        r.match_id.as_deref().unwrap_or(""),
                        common::client_engine::label(&r.engine, &r.engine_version)
                    );
                    if let Some(d) = &p.delay {
                        println!(
                            "{:>22}delay {} {} (asked {}{}), ping {:.0} ms (jitter {:.1}, {:.0} at the pick), rollbacks {:.0}% \
                             {:.2} deep {:.1} ms, late after a rollback {:.0}%, hitches {:.0}%, waits {} ({:.0} ms), \
                             re-run frame {:.2} ms",
                            "",
                            d.delay,
                            d.delay_profile,
                            d.delay_asked,
                            if d.delay_fixed { ", a set number" } else { "" },
                            d.ping,
                            d.jitter,
                            d.rtt_start,
                            100.0 * d.rollbacks,
                            d.depth,
                            d.rollback_ms,
                            100.0 * d.late_after_rollback,
                            100.0 * d.hitches,
                            d.waits,
                            d.wait_ms,
                            d.resim_ms
                        );
                    }
                } else if let Some(c) = r.check() {
                    println!(
                        "{when}  check {:<9} {:?} {c:?}  {} {} {}",
                        r.mode,
                        r.windows.as_deref().unwrap_or(&[]),
                        r.backend.as_deref().unwrap_or(""),
                        r.platform,
                        common::client_engine::label(&r.engine, &r.engine_version)
                    );
                }
            }
            let events: Vec<_> = rows.iter().filter_map(admin::SpeedEventRow::event).collect();
            println!(
                "{} event(s); {} slow Ranked game(s) in a row: the rule would {}lock them (log only)",
                rows.len(),
                common::speed::slow_streak(&events),
                if common::speed::locked(&events) { "" } else { "not " }
            );
        }
        Cmd::Bug(BugCmd::List { all, limit }) => {
            let reports = admin::bug_reports(&pool, all, limit.clamp(1, 1000)).await?;
            if reports.is_empty() {
                println!("{}", if all { "no bug reports" } else { "no unresolved bug reports" });
            }
            for r in &reports {
                print_bug_report(r, &cli.bug_reports_dir, false);
            }
        }
        Cmd::Bug(BugCmd::Show { id }) => {
            print_bug_report(&admin::bug_report(&pool, id).await?, &cli.bug_reports_dir, true);
        }
        Cmd::Bug(BugCmd::Resolve { id, note }) => {
            anyhow::ensure!(
                admin::resolve_bug_report(&pool, &actor, id, &note).await?,
                "no unresolved bug report #{id}"
            );
            println!("bug report #{id} resolved");
        }
        Cmd::Bug(BugCmd::Reopen { id }) => {
            anyhow::ensure!(admin::reopen_bug_report(&pool, &actor, id).await?, "no resolved bug report #{id}");
            println!("bug report #{id} reopened");
        }
        Cmd::Bug(BugCmd::Delete { ids }) => {
            let deleted = admin::delete_bug_reports(&pool, &actor, &cli.bug_reports_dir, &ids).await?;
            let missing: Vec<_> = ids.iter().filter(|id| !deleted.contains(id)).collect();
            println!("deleted {} bug report(s) {deleted:?}", deleted.len());
            anyhow::ensure!(missing.is_empty(), "no bug report(s) {missing:?}");
        }
        Cmd::Bug(BugCmd::Clear { yes }) => {
            anyhow::ensure!(yes, "this deletes every resolved bug report and its logs for good; add --yes to confirm");
            let deleted = admin::delete_bug_reports(&pool, &actor, &cli.bug_reports_dir, &[]).await?;
            println!("deleted {} resolved bug report(s)", deleted.len());
        }
        Cmd::User(UserCmd::List) => {
            println!("{:<36} {:<10} {:<16} {:<30} {:<5} {:<6} muted", "uid", "code", "name", "email", "ver.", "banned");
            for u in store::list_users(&pool).await? {
                println!(
                    "{:<36} {:<10} {:<16} {:<30} {:<5} {:<6} {}",
                    u.uid,
                    u.connect_code.as_deref().unwrap_or("-"),
                    u.display_name,
                    u.email,
                    if u.email_verified() { "yes" } else { "no" },
                    if u.is_banned() { "yes" } else { "" },
                    if u.chat_muted_at.is_some() { "yes" } else { "" }
                );
            }
        }
        Cmd::User(UserCmd::Directory) => {
            let rows: Vec<(uuid::Uuid, String, String, Option<String>)> = sqlx::query_as(
                "SELECT u.uid, u.connect_code, u.display_name, COALESCE(l.username, NULLIF(p.discord, ''))
                   FROM users u LEFT JOIN profiles p ON p.uid = u.uid LEFT JOIN discord_links l ON l.uid = u.uid
                  WHERE u.connect_code IS NOT NULL AND (u.banned_until IS NULL OR u.banned_until <= now())
                  ORDER BY u.created_at",
            )
            .fetch_all(&pool)
            .await?;
            for (uid, code, name, discord) in rows {
                println!("{}", serde_json::json!({ "uid": uid, "code": code, "name": name, "discord": discord }));
            }
        }
        Cmd::User(UserCmd::Show { ident }) => {
            let u = find(&pool, &ident).await?;
            print_user(&u);
            let (pplus, mods) = admin::room_names(&pool, u.uid).await?;
            println!("room name:      {}", room_name(&pplus));
            println!("mods room name: {}", room_name(&mods));
            let socials = accounts::profile::socials_of(&pool, u.uid).await?;
            if socials.is_empty() {
                println!("socials:        none");
            }
            for (i, s) in socials.iter().enumerate() {
                let label = if i == 0 { "socials:" } else { "" };
                println!("{label:<15} {} {}", s.platform, s.display);
            }
        }
        Cmd::Room(RoomCmd::List { mm_status_url }) => print_rooms(&pool, &mm_status_url).await?,
        Cmd::Room(RoomCmd::Rename { target, name, mods, mm_status_url }) => {
            use common::rooms::RoomKind;
            let name = common::rooms::clean_room_name(name.as_deref().unwrap_or_default())
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let (u, kind, code) = match common::rooms::parse_room_code(&target) {
                Some(code) => {
                    let s = accounts::rooms::MmStatusSource::new(&mm_status_url).get().await?;
                    let pplus = s
                        .members
                        .iter()
                        .find(|m| m.host && !m.twos && m.code == code)
                        .map(|m| (&m.uid, RoomKind::Pplus));
                    let modded =
                        s.mod_members.iter().find(|m| m.host && m.code == code).map(|m| (&m.uid, RoomKind::Mods));
                    let (uid, kind) = pplus
                        .or(modded)
                        .ok_or_else(|| anyhow::anyhow!("no room {code} is open now (see `room list`)"))?;
                    (find(&pool, uid).await?, kind, Some(code))
                }
                None => (find(&pool, &target).await?, if mods { RoomKind::Mods } else { RoomKind::Pplus }, None),
            };
            let (pplus, modded) = admin::room_names(&pool, u.uid).await?;
            let from = if kind == RoomKind::Mods { modded } else { pplus };
            store::set_room_name(&pool, u.uid, kind, name.as_deref()).await?;
            let kind_text = if kind == RoomKind::Mods { "mods" } else { "pplus" };
            store::audit(
                &pool,
                &actor,
                "user.room_name",
                Some(&u.uid.to_string()),
                serde_json::json!({"kind": kind_text, "room": code, "from": from, "to": name}),
            )
            .await?;
            println!(
                "{} room{} of {} ({}) renamed from {} to {}{}",
                if kind == RoomKind::Mods { "Brawl Mods" } else { "P+" },
                code.as_ref().map(|c| format!(" {c}")).unwrap_or_else(|| "s".into()),
                u.connect_code.as_deref().unwrap_or("-"),
                u.display_name,
                room_name(&from),
                room_name(&name),
                if code.is_some() { " (the room shows it within a few seconds)" } else { "" }
            );
        }
        Cmd::User(UserCmd::ResetPassword { ident, send_email, public_base_url, mail: mail_cfg }) => {
            // The same mailer accounts would build from these settings (MAILER=file,
            // stdout, smtp or resend). Built first, so a bad setting fails before a
            // token is issued.
            let mailer = if send_email { Some(mail::from_config(&mail_cfg)?) } else { None };
            let kind = format!("{:?}", mail_cfg.mailer_kind()).to_lowercase();
            let r = admin::reset_password(
                &pool,
                &actor,
                &ident,
                &public_base_url,
                mailer.as_deref().map(|m| (m, kind.as_str())),
            )
            .await?;
            if send_email {
                println!("reset link for {} sent (mailer: {}; valid 24 h)", r.email, mail::describe(&mail_cfg));
            } else {
                println!("one-time reset link for {} (valid 24 h):\n{}", r.email, r.link);
            }
        }
        Cmd::User(UserCmd::Ban { ident, days, reason }) => {
            let u = find(&pool, &ident).await?;
            let until = days.map(|d| Utc::now() + Duration::days(d)).unwrap_or_else(store::permanent_ban);
            store::set_ban(&pool, u.uid, Some(until), reason.as_deref()).await?;
            store::audit(
                &pool,
                &actor,
                "user.ban",
                Some(&u.uid.to_string()),
                serde_json::json!({"until": until, "reason": reason}),
            )
            .await?;
            println!(
                "banned {} ({})",
                u.email,
                if days.is_some() {
                    format!("until {}", until.format("%Y-%m-%d %H:%M UTC"))
                } else {
                    "permanently".into()
                }
            );
        }
        Cmd::User(UserCmd::Unban { ident }) => {
            let u = find(&pool, &ident).await?;
            store::set_ban(&pool, u.uid, None, None).await?;
            store::audit(&pool, &actor, "user.unban", Some(&u.uid.to_string()), serde_json::json!({})).await?;
            println!("unbanned {}", u.email);
        }
        Cmd::User(UserCmd::VerifyEmail { ident }) => {
            let u = find(&pool, &ident).await?;
            sqlx::query("UPDATE users SET email_verified_at = COALESCE(email_verified_at, now()) WHERE uid = $1")
                .bind(u.uid)
                .execute(&pool)
                .await?;
            store::audit(&pool, &actor, "user.verify_email", Some(&u.uid.to_string()), serde_json::json!({})).await?;
            println!("marked {} verified", u.email);
        }
        Cmd::User(UserCmd::RotatePlayKey { ident }) => {
            let u = find(&pool, &ident).await?;
            store::rotate_play_key(&pool, u.uid).await?;
            store::audit(&pool, &actor, "user.rotate_play_key", Some(&u.uid.to_string()), serde_json::json!({}))
                .await?;
            println!("play key rotated for {}", u.email);
        }
        Cmd::User(UserCmd::Rename { ident, name }) => {
            let u = find(&pool, &ident).await?;
            common::codes::validate_display_name(&name).map_err(|e| anyhow::anyhow!("{name:?}: {e}"))?;
            store::rename(&pool, u.uid, &name).await?;
            store::audit(
                &pool,
                &actor,
                "user.rename",
                Some(&u.uid.to_string()),
                serde_json::json!({"from": u.display_name, "to": name}),
            )
            .await?;
            println!("{} renamed from {:?} to {name:?}", u.email, u.display_name);
        }
        Cmd::User(UserCmd::SetCode { ident, code }) => {
            let u = find(&pool, &ident).await?;
            let code = common::codes::parse_connect_code(&code).map_err(|e| anyhow::anyhow!("{e}"))?.to_string();
            store::admin_set_connect_code(&pool, u.uid, &code).await?;
            store::audit(
                &pool,
                &actor,
                "user.set_code",
                Some(&u.uid.to_string()),
                serde_json::json!({"from": u.connect_code, "to": code}),
            )
            .await?;
            println!("{} now has connect code {code}", u.email);
        }
        Cmd::User(UserCmd::LockName { ident, reason }) => {
            let u = find(&pool, &ident).await?;
            store::set_rename_locked(&pool, u.uid, true).await?;
            store::audit(
                &pool,
                &actor,
                "user.lock_name",
                Some(&u.uid.to_string()),
                serde_json::json!({"name": u.display_name, "reason": reason}),
            )
            .await?;
            println!(
                "{} ({}) can no longer change their name{}",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-"),
                if u.rename_locked_at.is_some() { "; it already was locked" } else { "" }
            );
        }
        Cmd::User(UserCmd::UnlockName { ident }) => {
            let u = find(&pool, &ident).await?;
            store::set_rename_locked(&pool, u.uid, false).await?;
            store::audit(&pool, &actor, "user.unlock_name", Some(&u.uid.to_string()), serde_json::json!({})).await?;
            println!(
                "{} ({}) can change their name again{}",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-"),
                if u.rename_locked_at.is_none() { "; it was not locked" } else { "" }
            );
        }
        Cmd::User(UserCmd::LockSocials { ident, reason }) => {
            let u = find(&pool, &ident).await?;
            store::set_socials_locked(&pool, u.uid, true).await?;
            store::audit(
                &pool,
                &actor,
                "user.lock_socials",
                Some(&u.uid.to_string()),
                serde_json::json!({"reason": reason}),
            )
            .await?;
            println!(
                "{} ({}) can no longer change their socials or connect Twitch{}",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-"),
                if u.socials_locked_at.is_some() { "; they already were locked" } else { "" }
            );
        }
        Cmd::User(UserCmd::UnlockSocials { ident }) => {
            let u = find(&pool, &ident).await?;
            store::set_socials_locked(&pool, u.uid, false).await?;
            store::audit(&pool, &actor, "user.unlock_socials", Some(&u.uid.to_string()), serde_json::json!({})).await?;
            println!(
                "{} ({}) can change their socials again{}",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-"),
                if u.socials_locked_at.is_none() { "; they were not locked" } else { "" }
            );
        }
        Cmd::User(UserCmd::ClearSocials { ident }) => {
            let u = find(&pool, &ident).await?;
            let mut tx = pool.begin().await?;
            let cleared = accounts::profile::clear_socials(&mut tx, u.uid).await?;
            sqlx::query("INSERT INTO audit_log (actor, action, target, detail) VALUES ($1, $2, $3, $4)")
                .bind(&actor)
                .bind("user.clear_socials")
                .bind(u.uid.to_string())
                .bind(sqlx::types::Json(accounts::admin::cleared_detail(&cleared)))
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            let who = format!("{} ({})", u.display_name, u.connect_code.as_deref().unwrap_or("-"));
            if cleared.is_empty() {
                println!("{who} had no socials");
            } else {
                println!("removed {who}'s socials:");
                for (platform, handle) in &cleared {
                    println!("  {platform:<13} {handle}");
                }
            }
            if u.socials_locked_at.is_none() {
                println!("they can set them again (lock-socials stops that)");
            }
        }
        Cmd::User(UserCmd::Role { ident, role }) => {
            let u = find(&pool, &ident).await?;
            sqlx::query("UPDATE users SET role = $2 WHERE uid = $1").bind(u.uid).bind(&role).execute(&pool).await?;
            store::audit(
                &pool,
                &actor,
                "user.role",
                Some(&u.uid.to_string()),
                serde_json::json!({"from": u.role, "to": role}),
            )
            .await?;
            println!(
                "{} ({}) is now {role}{}",
                u.display_name,
                u.connect_code.as_deref().unwrap_or("-"),
                if u.role == role { " (it already was)" } else { "" }
            );
        }
        Cmd::User(UserCmd::SlurScan { apply, concurrency, filter }) => {
            slur_scan(&pool, &actor, &filter, apply, concurrency.max(1)).await?;
        }
        Cmd::User(UserCmd::SlurLog { limit }) => {
            let rows = admin::slur_replacements(&pool, limit.clamp(1, 10_000)).await?;
            if rows.is_empty() {
                println!("no slur replacements");
            }
            for r in &rows {
                let what = match r.action.as_str() {
                    "user.signup_name" => "sign-up name",
                    "user.rename" => "name",
                    "user.set_code" => "code",
                    "user.room-name" => "room name",
                    "user.name-tag" => "in-game tag",
                    other => other,
                };
                println!(
                    "{} {:<18} {what:<12} {:?} -> {:?}   now {} {:?} ({})",
                    r.at.format("%Y-%m-%d %H:%M:%S"),
                    r.actor,
                    r.from_text.as_deref().unwrap_or("?"),
                    r.to_text.as_deref().unwrap_or("?"),
                    r.code.as_deref().unwrap_or("-"),
                    r.name.as_deref().unwrap_or("(deleted)"),
                    r.target.as_deref().unwrap_or("-"),
                );
            }
        }
        Cmd::User(UserCmd::Delete { ident, yes }) => {
            let u = find(&pool, &ident).await?;
            anyhow::ensure!(yes, "this deletes {} ({}) for good; add --yes to confirm", u.email, u.uid);
            anyhow::ensure!(store::delete_user(&pool, u.uid).await?, "{} was already gone", u.uid);
            store::audit(
                &pool,
                &actor,
                "user.delete",
                Some(&u.uid.to_string()),
                serde_json::json!({"email": u.email, "connect_code": u.connect_code}),
            )
            .await?;
            println!("deleted {} ({})", u.email, u.uid);
        }
    }
    Ok(())
}

/// `user slur-scan`: the slur filter over every account that is not banned or an admin's; the
/// flagged ones are listed, and with `apply` replaced (only if unchanged since the read).
async fn slur_scan(
    pool: &PgPool,
    actor: &str,
    cfg: &SlurFilterConfig,
    apply: bool,
    concurrency: usize,
) -> anyhow::Result<()> {
    use accounts::slur_filter::{SlurFilter, What};
    use std::sync::Arc;
    let filter = Arc::new(SlurFilter::new(cfg, pool.clone())?);
    if !filter.enabled() {
        eprintln!("no DEEPINFRA_API_KEY: only the word, regex and allow rules are used");
    }
    let users: Vec<UserRow> =
        store::list_users(pool).await?.into_iter().filter(|u| !u.is_banned() && !u.is_admin()).collect();
    let gate = Arc::new(tokio::sync::Semaphore::new(concurrency));
    let mut checks = tokio::task::JoinSet::new();
    for u in &users {
        let mut asks = vec![(What::DisplayName, u.display_name.clone())];
        if let Some((prefix, _)) = u.connect_code.as_deref().and_then(|c| c.split_once('#')) {
            asks.push((What::CodeStart, prefix.to_string()));
        }
        for (what, text) in asks {
            let (filter, gate, uid) = (filter.clone(), gate.clone(), u.uid);
            checks.spawn(async move {
                let _permit = gate.acquire_owned().await;
                let mut answer = filter.is_slur(what, &text).await;
                for _ in 0..2 {
                    if answer.is_ok() {
                        break;
                    }
                    tokio::time::sleep(StdDuration::from_secs(2)).await;
                    answer = filter.is_slur(what, &text).await;
                }
                (uid, what, text, answer)
            });
        }
    }
    let (mut flagged, mut failed) = (Vec::new(), 0);
    while let Some(done) = checks.join_next().await {
        match done? {
            (uid, what, text, Ok(true)) => flagged.push((uid, what, text)),
            (_, _, _, Ok(false)) => {}
            (uid, _, text, Err(e)) => {
                failed += 1;
                eprintln!("{uid} {text:?}: no answer ({e:#})");
            }
        }
    }
    flagged.sort_by_key(|(uid, what, _)| (*uid, *what == What::CodeStart));
    let by_uid: std::collections::HashMap<_, _> = users.iter().map(|u| (u.uid, u)).collect();
    for (uid, what, text) in &flagged {
        let u = by_uid[uid];
        let code = u.connect_code.as_deref().unwrap_or("-");
        let (kind, change) = match what {
            What::DisplayName => ("name", if apply { rename_slur(pool, actor, u).await? } else { None }),
            What::CodeStart => ("code", if apply { recode_slur(pool, actor, u).await? } else { None }),
            // Room names and social media usernames are checked when they are set
            // (`PUT /v1/me/room-name`, `PUT /v1/me/profile`), chat lines when they are sent
            // (`POST /v1/social/chat`); never asked here.
            What::RoomName | What::SocialHandle | What::ChatMessage | What::NameTag => continue,
        };
        match change {
            Some(to) => println!("{uid} {code:<10} {kind} {text:?} -> {to:?}"),
            None => println!("{uid} {code:<10} {kind} {text:?}{}", if apply { " (changed since; left)" } else { "" }),
        }
    }
    println!(
        "{} account(s) checked, {} flagged, {failed} without an answer{}",
        users.len(),
        flagged.len(),
        if apply || flagged.is_empty() { "" } else { "; --apply replaces them" }
    );
    Ok(())
}

async fn rename_slur(pool: &PgPool, actor: &str, u: &UserRow) -> anyhow::Result<Option<String>> {
    let to = accounts::slur_filter::kind_name();
    if !store::rename_if(pool, u.uid, &u.display_name, to).await? {
        return Ok(None);
    }
    accounts::slur_filter::audit_replacement(pool, actor, "user.rename", u.uid, &u.display_name, to).await?;
    Ok(Some(to.to_string()))
}

async fn recode_slur(pool: &PgPool, actor: &str, u: &UserRow) -> anyhow::Result<Option<String>> {
    let Some(from) = u.connect_code.as_deref() else { return Ok(None) };
    match store::reassign_connect_code(pool, u.uid, from, accounts::slur_filter::kind_prefix()).await {
        Ok(to) => {
            accounts::slur_filter::audit_replacement(pool, actor, "user.set_code", u.uid, from, &to).await?;
            Ok(Some(to))
        }
        Err(store::AssignCodeError::AlreadyAssigned) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn print_other_versions(others: &[(String, i32)]) {
    if !others.is_empty() {
        let list: Vec<String> = others.iter().map(|(c, v)| format!("{c} (v{v})")).collect();
        println!("left alone: {} (--all-versions includes them)", list.join(", "));
    }
}
