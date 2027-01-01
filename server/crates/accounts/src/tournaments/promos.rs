//! Promoted tournaments (docs/design/tournaments.md 12.3): ones held somewhere else (start.gg,
//! parry.gg, a site of their own), shown under Featured in the Tournaments list as a name, a link
//! that opens in the browser and a date. Kept with `pp-admin tournament promo` and read on each
//! request, so a change needs no restart. Hidden with the rest while tournaments are
//! (`super::access::gate`).

use chrono::NaiveDate;
use serde_json::{json, Value};
use sqlx::PgPool;

/// Longest name, in characters: a tournament's own.
const MAX_NAME: usize = 64;
const MAX_URL: usize = 500;

/// Shown until its last day is over everywhere (the last time zone is 12 hours behind UTC): the
/// date has no time zone, so nobody loses it on the day itself.
const SHOWN: &str = "ends_on >= ((now() AT TIME ZONE 'utc') - interval '12 hours')::date";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Promo {
    pub id: i32,
    pub name: String,
    pub url: String,
    pub starts_on: NaiveDate,
    /// The last day: `starts_on` for a tournament of one day.
    pub ends_on: NaiveDate,
    pub added_by: String,
    /// Whether players see it: not after its last day.
    pub shown: bool,
}

/// What is wrong with a promotion, or its name and link as they are kept.
pub fn check(name: &str, url: &str, starts_on: NaiveDate, ends_on: NaiveDate) -> Result<(String, String), String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(format!("a name is 1 to {MAX_NAME} characters"));
    }
    let url = crate::launcher::tournaments_url(url)
        .filter(|url| url.len() <= MAX_URL)
        .ok_or("a link is a web address, from https:// on")?;
    if ends_on < starts_on {
        return Err(format!("it ends ({ends_on}) before it starts ({starts_on})"));
    }
    Ok((name.to_string(), url))
}

/// Adds one, or changes the one with the same link; true when it is new. As [`check`] gave them.
pub async fn put(
    pool: &PgPool,
    name: &str,
    url: &str,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
    by: &str,
) -> sqlx::Result<(Promo, bool)> {
    let mut tx = pool.begin().await?;
    let known: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM tournament_promos WHERE url = $1)")
        .bind(url)
        .fetch_one(&mut *tx)
        .await?;
    let promo = sqlx::query_as(&format!(
        "INSERT INTO tournament_promos (name, url, starts_on, ends_on, added_by) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (url) DO UPDATE SET name = $1, starts_on = $3, ends_on = $4
         RETURNING id, name, url, starts_on, ends_on, added_by, {SHOWN} AS shown"
    ))
    .bind(name)
    .bind(url)
    .bind(starts_on)
    .bind(ends_on)
    .bind(by)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((promo, !known))
}

/// Takes one off; None when there is none with that id.
pub async fn remove(pool: &PgPool, id: i32) -> sqlx::Result<Option<Promo>> {
    sqlx::query_as(&format!(
        "DELETE FROM tournament_promos WHERE id = $1
         RETURNING id, name, url, starts_on, ends_on, added_by, {SHOWN} AS shown"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// All of them, the soonest first, the ones that are over too.
pub async fn all(pool: &PgPool) -> sqlx::Result<Vec<Promo>> {
    sqlx::query_as(&format!(
        "SELECT id, name, url, starts_on, ends_on, added_by, {SHOWN} AS shown
         FROM tournament_promos ORDER BY starts_on, id"
    ))
    .fetch_all(pool)
    .await
}

/// The list's `promoted`: the ones players see, the soonest first.
pub async fn shown(pool: &PgPool) -> sqlx::Result<Vec<Value>> {
    let promos = all(pool).await?;
    Ok(promos
        .into_iter()
        .filter(|p| p.shown)
        .map(|p| json!({"id": p.id, "name": p.name, "url": p.url, "startsOn": p.starts_on, "endsOn": p.ends_on}))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_promotion_is_a_name_a_web_link_and_days_in_order() {
        let day = |d| NaiveDate::from_ymd_opt(2027, 1, d).unwrap();
        assert_eq!(
            check("  Catfight 4 ", " https://start.gg/catfight ", day(9), day(10)),
            Ok(("Catfight 4".into(), "https://start.gg/catfight".into()))
        );
        assert!(check(" ", "https://start.gg/catfight", day(9), day(9)).is_err());
        assert!(check(&"x".repeat(65), "https://start.gg/catfight", day(9), day(9)).is_err());
        assert!(check("Catfight 4", "start.gg/catfight", day(9), day(9)).is_err());
        assert!(check("Catfight 4", "file:///C:/Windows/notepad.exe", day(9), day(9)).is_err());
        assert!(check("Catfight 4", "https://start.gg/catfight", day(10), day(9)).is_err());
    }
}
