//! Cooldowns (`migrations/0050_cooldowns.sql`): a time an account may not search a mode, only
//! Ranked so far. The server's own rules write them (a Ranked set cancelled for its desyncs against
//! a second opponent in a day, [`crate::ranked::DESYNC_OPPONENTS`]), and so does
//! `pp-admin cooldown add` (Sarah's board, card 1012, 2026-11-29). mm reads them at a Ranked search
//! (`db::MmUser::ranked_cooldown_until`), beside the match quality's own cooldown, which is still
//! worked out from `mm_matches.fault` (0027).
//!
//! Durations are written and shown the way people say them: `12h`, `24h`, `5h30m`, `60s`, `2d`.

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

/// What a cooldown keeps the account out of (`cooldowns.scope`).
pub const SCOPE_RANKED: &str = "ranked";

/// `cooldowns.reason`: the server's desync rule ([`crate::ranked::DESYNC_OPPONENTS`]). The
/// launcher asks for a bug report while its notice is pending.
pub const REASON_DESYNC: &str = "desync";
/// `cooldowns.reason`: `pp-admin cooldown add`.
pub const REASON_ADMIN: &str = "admin";
/// [`crate::db::MmUser::ranked_cooldown_reason`] of the match quality's own cooldown (3 sets
/// ended on the player's own end in a day, `mm_matches.fault`), which has no `cooldowns` row.
pub const REASON_FAULTS: &str = "faults";

/// The longest cooldown `parse_duration` takes (ten years): anything longer is a typo.
const MAX: Duration = Duration::days(3650);

/// Reads a duration such as `12h`, `24h`, `5h30m`, `60s`, `2d`, `1d12h`: whole numbers each
/// followed by its unit (d, h, m, s), largest first, each unit once. Spaces are ignored.
pub fn parse_duration(text: &str) -> Result<Duration, String> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    let bad = || format!("'{text}' is not a duration: write it like 12h, 5h30m, 60s or 2d");
    if text.is_empty() {
        return Err(bad());
    }
    let mut total = Duration::zero();
    let mut number = String::new();
    let mut last_unit = usize::MAX;
    for c in text.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        const UNITS: [(char, i64); 4] = [('d', 86_400), ('h', 3_600), ('m', 60), ('s', 1)];
        let Some(unit) = UNITS.iter().position(|(u, _)| *u == c) else { return Err(bad()) };
        // Largest first, each once: "30m5h" or "1h1h" is more likely a typo than meant.
        if number.is_empty() || (last_unit != usize::MAX && unit <= last_unit) {
            return Err(bad());
        }
        let n: i64 = number.parse().map_err(|_| bad())?;
        total += Duration::seconds(n.checked_mul(UNITS[unit].1).ok_or_else(bad)?.min(MAX.num_seconds() + 1));
        number.clear();
        last_unit = unit;
    }
    if !number.is_empty() || total <= Duration::zero() {
        return Err(bad());
    }
    if total > MAX {
        return Err(format!("'{text}' is longer than {}", format_duration(MAX)));
    }
    Ok(total)
}

/// A duration as [`parse_duration`] reads it, to the second: `12h`, `5h30m`, `1d2h`, `45s`.
/// Nothing (or less than a second) is `0s`.
pub fn format_duration(d: Duration) -> String {
    let mut secs = d.num_seconds().max(0);
    if secs == 0 {
        return "0s".into();
    }
    let mut out = String::new();
    for (unit, size) in [('d', 86_400), ('h', 3_600), ('m', 60), ('s', 1)] {
        if secs >= size {
            out += &format!("{}{unit}", secs / size);
            secs %= size;
        }
    }
    out
}

/// What is left of a cooldown in words, for players: past an hour, whole hours rounded up
/// ("12 hours", "2 hours"); else whole minutes rounded up ("60 minutes", "1 minute").
pub fn left_in_words(left: Duration) -> String {
    let secs = left.num_seconds().max(1);
    let (n, unit) = if secs > 3_600 { ((secs + 3_599) / 3_600, "hour") } else { ((secs + 59) / 60, "minute") };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// A `cooldowns` row, with the account's connect code and name.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Cooldown {
    pub id: i64,
    pub uid: Uuid,
    pub connect_code: Option<String>,
    pub display_name: String,
    pub scope: String,
    pub reason: String,
    pub note: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub created_by: String,
    pub notice_pending: bool,
}

const SELECT: &str = "SELECT c.id, c.uid, u.connect_code, u.display_name, c.scope, c.reason, c.note, c.starts_at,
        c.ends_at, c.created_by, c.notice_pending
   FROM cooldowns c JOIN users u ON u.uid = c.uid";

/// Cooldowns still running at `now` (with `ended`, also those that ran out in the last 30 days),
/// of one account or everyone's, the latest end first.
pub async fn list(
    pool: &sqlx::PgPool,
    uid: Option<Uuid>,
    ended: bool,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<Cooldown>> {
    let sql = format!(
        "{SELECT} WHERE ($1::uuid IS NULL OR c.uid = $1) AND c.ends_at > $2 - make_interval(days => $3)
          ORDER BY c.ends_at DESC, c.id DESC"
    );
    sqlx::query_as(&sql).bind(uid).bind(now).bind(if ended { 30 } else { 0 }).fetch_all(pool).await
}

/// One cooldown by its id.
pub async fn get(pool: &sqlx::PgPool, id: i64) -> sqlx::Result<Option<Cooldown>> {
    sqlx::query_as(&format!("{SELECT} WHERE c.id = $1")).bind(id).fetch_optional(pool).await
}

/// Starts a cooldown of `length` from `now`. Returns its id.
#[allow(clippy::too_many_arguments)]
pub async fn add<'e, E: sqlx::PgExecutor<'e>>(
    db: E,
    uid: Uuid,
    scope: &str,
    reason: &str,
    note: &str,
    now: DateTime<Utc>,
    length: Duration,
    created_by: &str,
    notice: bool,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO cooldowns (uid, scope, reason, note, starts_at, ends_at, created_by, notice_pending)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(uid)
    .bind(scope)
    .bind(reason)
    .bind(note)
    .bind(now)
    .bind(now + length)
    .bind(created_by)
    .bind(notice)
    .fetch_one(db)
    .await
}

/// The cooldown whose popup the account's launcher still has to show: the newest running one with
/// its notice pending.
pub async fn pending_notice(pool: &sqlx::PgPool, uid: Uuid, now: DateTime<Utc>) -> sqlx::Result<Option<Cooldown>> {
    let sql = format!("{SELECT} WHERE c.uid = $1 AND c.notice_pending AND c.ends_at > $2 ORDER BY c.id DESC LIMIT 1");
    sqlx::query_as(&sql).bind(uid).bind(now).fetch_optional(pool).await
}

/// The account sent its bug report or closed the popup: every pending notice of its cooldowns is
/// done. Returns how many were.
pub async fn dismiss_notices(pool: &sqlx::PgPool, uid: Uuid) -> sqlx::Result<u64> {
    Ok(sqlx::query("UPDATE cooldowns SET notice_pending = false WHERE uid = $1 AND notice_pending")
        .bind(uid)
        .execute(pool)
        .await?
        .rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_as_people_write_them() {
        let h = Duration::hours;
        assert_eq!(parse_duration("12h"), Ok(h(12)));
        assert_eq!(parse_duration("24h"), Ok(h(24)));
        assert_eq!(parse_duration("5h30m"), Ok(h(5) + Duration::minutes(30)));
        assert_eq!(parse_duration("60s"), Ok(Duration::seconds(60)));
        assert_eq!(parse_duration("2d"), Ok(Duration::days(2)));
        assert_eq!(parse_duration(" 1d 12H "), Ok(h(36)));
        for bad in ["", "12", "h", "5x", "30m5h", "1h1h", "0h", "-5h", "1.5h", "99999999999999999999h"] {
            assert!(parse_duration(bad).is_err(), "{bad}");
        }
        assert!(parse_duration("3651d").is_err());
    }

    #[test]
    fn durations_print_as_they_are_read() {
        for text in ["12h", "5h30m", "60s", "2d", "1d12h", "1h0m1s"] {
            let d = parse_duration(text).unwrap();
            assert_eq!(parse_duration(&format_duration(d)), Ok(d), "{text}");
        }
        assert_eq!(format_duration(Duration::seconds(60)), "1m");
        assert_eq!(format_duration(Duration::hours(36)), "1d12h");
        assert_eq!(format_duration(Duration::seconds(3_601)), "1h1s");
        assert_eq!(format_duration(Duration::seconds(-5)), "0s");
    }

    #[test]
    fn what_is_left_reads_in_hours_then_minutes() {
        assert_eq!(left_in_words(Duration::hours(12)), "12 hours");
        assert_eq!(left_in_words(Duration::hours(11) + Duration::minutes(1)), "12 hours");
        assert_eq!(left_in_words(Duration::minutes(61)), "2 hours");
        assert_eq!(left_in_words(Duration::hours(1)), "60 minutes");
        assert_eq!(left_in_words(Duration::minutes(30)), "30 minutes");
        assert_eq!(left_in_words(Duration::seconds(61)), "2 minutes");
        assert_eq!(left_in_words(Duration::seconds(1)), "1 minute");
    }
}
