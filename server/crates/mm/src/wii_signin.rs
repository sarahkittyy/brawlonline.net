//! A real Wii's sign-in from inside the game (docs/wii.md, "Signing in"): the game has no HTTPS, so it asks for its
//! code on the connection it plays with. One task per connection makes the code, waits for its approval on the website
//! and hands the engine what to answer; the engine seals the account to the key the game sent.

use std::sync::mpsc as std_mpsc;
use std::time::Duration;

use common::db::{self, MmUser};
use common::wii_signin::{self as codes, Polled, CODE_TTL};
use sqlx::PgPool;
use tokio::sync::oneshot;
use tokio::time::timeout;

use crate::engine::ConnId;
use crate::messages as msg;

/// How often a waiting game's code is looked at.
const POLL: Duration = Duration::from_secs(2);
/// The codes one screen goes through by itself: half an hour, as in the app.
const CODES: usize = 3;
const DB_TIMEOUT: Duration = Duration::from_secs(5);

/// What happened to a game's sign-in, for the engine.
#[derive(Debug, Clone)]
pub enum Step {
    /// Show these digits (the first ones, or new ones: the last ran out).
    Code(String),
    Approved(Box<MmUser>),
    Failed(&'static str),
}

/// Runs until the account is there, it failed, or `gone` is dropped (the game's connection is over).
pub async fn run(pool: PgPool, conn: ConnId, steps: std_mpsc::Sender<(ConnId, Step)>, mut gone: oneshot::Receiver<()>) {
    let mut shown: Option<String> = None;
    let last = tokio::select! {
        r = wait(&pool, conn, &steps, &mut shown) => Some(r.unwrap_or_else(|e| {
            tracing::error!(conn, "a Wii's sign-in failed: {e}");
            Step::Failed(msg::UNAVAILABLE)
        })),
        _ = &mut gone => None,
    };
    // A screen that is closed takes its code with it: the website then says that no Wii shows it.
    if let (None, Some(secret)) = (&last, &shown) {
        let _ = timeout(DB_TIMEOUT, codes::end(&pool, secret)).await;
    }
    if let Some(step) = last {
        let _ = steps.send((conn, step));
    }
}

async fn wait(
    pool: &PgPool,
    conn: ConnId,
    steps: &std_mpsc::Sender<(ConnId, Step)>,
    shown: &mut Option<String>,
) -> anyhow::Result<Step> {
    for _ in 0..CODES {
        let Some((code, secret)) = timeout(DB_TIMEOUT, codes::start(pool)).await?? else {
            tracing::warn!("too many Wii sign-in codes at once");
            return Ok(Step::Failed(msg::UNAVAILABLE));
        };
        *shown = Some(secret.clone());
        steps.send((conn, Step::Code(code)))?;
        // One look past its end, so that a code entered in its last second still counts.
        for _ in 0..=CODE_TTL.as_secs() / POLL.as_secs() {
            tokio::time::sleep(POLL).await;
            match timeout(DB_TIMEOUT, codes::poll(pool, &secret)).await?? {
                Polled::Waiting => {}
                Polled::Gone => break,
                Polled::Approved(uid) => {
                    return Ok(match timeout(DB_TIMEOUT, db::fetch_mm_user(pool, uid)).await?? {
                        Some(user) => Step::Approved(Box::new(user)),
                        None => Step::Failed(msg::ACCOUNT_NOT_FOUND),
                    });
                }
            }
        }
    }
    Ok(Step::Failed(msg::CODE_RAN_OUT))
}
