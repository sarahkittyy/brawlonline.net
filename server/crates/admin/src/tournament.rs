//! `admin tournament`: who sees tournaments and who creates them (docs/design/tournaments.md 12.1,
//! `accounts::tournaments::access`), and the ones on other sites the Tournaments page promotes (12.3,
//! `accounts::tournaments::promos`). Changes take effect on accounts' next request: no restart.

use accounts::tournaments::access::{self, Access, List};
use accounts::tournaments::promos::{self, Promo};
use chrono::NaiveDate;
use clap::{Subcommand, ValueEnum};
use serde_json::json;
use sqlx::PgPool;

use accounts::store;

#[derive(Subcommand)]
pub enum TournamentCmd {
    /// Both switches, the testers and the promoted tournaments.
    Status,
    /// The players who see tournaments while they are hidden (`who-sees testers`). Admin accounts
    /// always see them.
    #[command(subcommand)]
    Testers(ListCmd),
    /// The players who create tournaments while only admin accounts do otherwise ("TOs"). They see
    /// them as testers do, without being on that list too.
    #[command(subcommand, alias = "tos")]
    Organizers(ListCmd),
    /// Who sees tournaments (the launcher's Tournaments page, every tournament): `testers` (and
    /// admin accounts; to anyone else there are none) or `everyone`. Without a value: which it is.
    WhoSees { who: Option<Sees> },
    /// Who creates tournaments: `admins` (admin accounts and the organizers) or `everyone` who sees them. Anyone who
    /// sees them can still be made a tournament's staff or owner. Without a value: which it is.
    WhoCreates { who: Option<Creates> },
    /// Tournaments on other sites (start.gg, parry.gg, their own) shown under Featured on the
    /// launcher's Tournaments page, each with a link and a date.
    #[command(subcommand, alias = "promos")]
    Promo(PromoCmd),
}

#[derive(Subcommand)]
pub enum PromoCmd {
    /// Promote a tournament. It shows until its last day is over. The same link again changes its
    /// name and date.
    Add {
        /// Its name, as players read it.
        name: String,
        /// Its page, from https:// on: it opens in the player's browser.
        url: String,
        /// The day it is held, or starts: YYYY-MM-DD.
        date: NaiveDate,
        /// Its last day, when it is longer than one: YYYY-MM-DD.
        #[arg(long)]
        until: Option<NaiveDate>,
    },
    /// Stop promoting tournaments (their numbers in `list`; several at once).
    Remove {
        #[arg(required = true)]
        ids: Vec<i32>,
    },
    /// The promoted tournaments, the soonest first, the ones that are over too.
    List,
}

#[derive(Subcommand)]
pub enum ListCmd {
    /// Put players on the list (IDENT: a uid, email or connect code; several at once).
    Add {
        #[arg(required = true)]
        idents: Vec<String>,
    },
    /// Take players off the list.
    Remove {
        #[arg(required = true)]
        idents: Vec<String>,
    },
    /// Who is on it, the first added first.
    List,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Sees {
    Testers,
    Everyone,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Creates {
    Admins,
    Everyone,
}

fn sees_text(a: Access) -> &'static str {
    if a.testers_only {
        "testers and admin accounts (hidden from everyone else)"
    } else {
        "everyone"
    }
}

fn creates_text(a: Access) -> &'static str {
    if a.admins_create {
        "admin accounts and the organizers"
    } else {
        "everyone who sees them"
    }
}

async fn print_list(pool: &PgPool, list: List) -> anyhow::Result<()> {
    let on = access::on(pool, list).await?;
    if on.is_empty() {
        println!("no {0} (pp-admin tournament {0} add <player>)", list.name());
    }
    for t in &on {
        println!(
            "{:<12} {:<24} {}  added {} by {}",
            t.connect_code.as_deref().unwrap_or("-"),
            t.display_name,
            t.uid,
            t.added_at.format("%Y-%m-%d %H:%M UTC"),
            t.added_by
        );
    }
    Ok(())
}

async fn edit_list(pool: &PgPool, actor: &str, list: List, cmd: ListCmd) -> anyhow::Result<()> {
    let (idents, on) = match cmd {
        ListCmd::List => return print_list(pool, list).await,
        ListCmd::Add { idents } => (idents, true),
        ListCmd::Remove { idents } => (idents, false),
    };
    for ident in idents {
        let u = admin::find(pool, &ident).await?;
        let who = format!("{} ({})", u.display_name, u.connect_code.as_deref().unwrap_or("-"));
        let changed = match on {
            true => access::put(pool, list, u.uid, actor).await?,
            false => access::take(pool, list, u.uid).await?,
        };
        if changed {
            access::audit(pool, actor, list, u.uid, on).await?;
        }
        let now = match (on, changed) {
            (true, true) => "is now on",
            (true, false) => "was already on",
            (false, true) => "is no longer on",
            (false, false) => "was not on",
        };
        println!("{who} {now} the list of {}", list.name());
    }
    Ok(())
}

fn promo_line(p: &Promo) -> String {
    let until = if p.ends_on == p.starts_on { String::new() } else { format!(" to {}", p.ends_on) };
    let over = if p.shown { "" } else { "  (over, not shown)" };
    format!("{:>4}  {}{until}  {}  {}{over}", p.id, p.starts_on, p.name, p.url)
}

async fn list_promos(pool: &PgPool) -> anyhow::Result<()> {
    let promos = promos::all(pool).await?;
    if promos.is_empty() {
        println!("none promoted (pp-admin tournament promo add \"<name>\" <link> <YYYY-MM-DD>)");
    }
    for p in &promos {
        println!("{}", promo_line(p));
    }
    Ok(())
}

pub async fn tournament(pool: &PgPool, actor: &str, cmd: TournamentCmd) -> anyhow::Result<()> {
    match cmd {
        TournamentCmd::Status => {
            let a = access::get(pool).await?;
            println!("seen by:    {}", sees_text(a));
            println!("created by: {}", creates_text(a));
            for list in [List::Testers, List::Organizers] {
                println!("{}:", list.name());
                print_list(pool, list).await?;
            }
            println!("promoted:");
            list_promos(pool).await?;
        }
        TournamentCmd::Promo(PromoCmd::List) => list_promos(pool).await?,
        TournamentCmd::Promo(PromoCmd::Add { name, url, date, until }) => {
            let until = until.unwrap_or(date);
            let (name, url) = promos::check(&name, &url, date, until).map_err(anyhow::Error::msg)?;
            let (promo, new) = promos::put(pool, &name, &url, date, until, actor).await?;
            let detail = json!({"name": name, "url": url, "startsOn": date, "endsOn": until});
            store::audit(pool, actor, "tournament.promo_add", Some(&promo.id.to_string()), detail).await?;
            println!("{}", if new { "promoted:" } else { "changed:" });
            println!("{}", promo_line(&promo));
        }
        TournamentCmd::Promo(PromoCmd::Remove { ids }) => {
            for id in ids {
                match promos::remove(pool, id).await? {
                    Some(p) => {
                        let detail = json!({"name": p.name, "url": p.url});
                        store::audit(pool, actor, "tournament.promo_remove", Some(&id.to_string()), detail).await?;
                        println!("no longer promoted: {}", p.name);
                    }
                    None => println!("no promoted tournament has the number {id}"),
                }
            }
        }
        TournamentCmd::Testers(cmd) => edit_list(pool, actor, List::Testers, cmd).await?,
        TournamentCmd::Organizers(cmd) => edit_list(pool, actor, List::Organizers, cmd).await?,
        TournamentCmd::WhoSees { who: None } => println!("seen by: {}", sees_text(access::get(pool).await?)),
        TournamentCmd::WhoSees { who: Some(who) } => {
            let testers_only = matches!(who, Sees::Testers);
            let a = access::set(pool, Some(testers_only), None, actor).await?;
            store::audit(pool, actor, "tournament.who_sees", None, json!({"testersOnly": testers_only})).await?;
            println!("seen by: {}", sees_text(a));
        }
        TournamentCmd::WhoCreates { who: None } => println!("created by: {}", creates_text(access::get(pool).await?)),
        TournamentCmd::WhoCreates { who: Some(who) } => {
            let admins_create = matches!(who, Creates::Admins);
            let a = access::set(pool, None, Some(admins_create), actor).await?;
            store::audit(pool, actor, "tournament.who_creates", None, json!({"adminsCreate": admins_create})).await?;
            println!("created by: {}", creates_text(a));
        }
    }
    Ok(())
}
