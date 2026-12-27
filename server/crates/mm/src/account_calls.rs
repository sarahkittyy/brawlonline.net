//! Passes a real Wii's `account-call`s on to the accounts service (`common::account_call`).

use std::time::Duration;

use common::account_call::{Call, NO_ANSWER};
use serde_json::Value;
use uuid::Uuid;

use crate::engine::ConnId;

/// A console sends a call without an answer again, so this only has to outlast a slow settle.
const TIMEOUT: Duration = Duration::from_secs(10);

/// One call, for the server loop to make.
#[derive(Clone, PartialEq)]
pub struct Job {
    pub conn: ConnId,
    pub id: u32,
    pub call: Call,
    pub uid: Uuid,
    /// `result`: the set asked about.
    pub match_id: String,
    /// `rank`: the build of the game whose rank it is (empty: P+).
    pub game: String,
    /// The reports: the whole request, play key and all.
    pub body: Value,
}

/// Without the body, which has the play key.
impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Job({} {:?} #{} {} {})", self.conn, self.call, self.id, self.uid, self.match_id)
    }
}

/// Its answer, for the engine.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub conn: ConnId,
    pub id: u32,
    pub code: u16,
    pub body: Value,
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder().user_agent("brawl-online-mm").timeout(TIMEOUT).build().unwrap_or_default()
}

pub async fn run(http: reqwest::Client, accounts: String, job: Job) -> Answer {
    let (conn, id) = (job.conn, job.id);
    let (code, body) = match ask(&http, accounts.trim_end_matches('/'), &job).await {
        Ok(answer) => answer,
        Err(e) => {
            tracing::warn!(?job, "account call failed: {e}");
            (NO_ANSWER, Value::Null)
        }
    };
    Answer { conn, id, code, body }
}

async fn ask(http: &reqwest::Client, accounts: &str, job: &Job) -> reqwest::Result<(u16, Value)> {
    let uid = job.uid.to_string();
    let request = match job.call {
        Call::ReportGame => http.post(format!("{accounts}/v1/ranked/report-game")).json(&job.body),
        Call::ReportLeave => http.post(format!("{accounts}/v1/ranked/report-leave")).json(&job.body),
        Call::Result => http
            .get(format!("{accounts}/v1/ranked/result"))
            .query(&[("matchId", job.match_id.as_str()), ("uid", uid.as_str())]),
        Call::Rank if job.game.is_empty() => http.get(format!("{accounts}/user/{uid}")),
        Call::Rank => http.get(format!("{accounts}/user/{uid}")).query(&[("game", job.game.as_str())]),
    };
    let answer = request.send().await?;
    let code = answer.status().as_u16();
    let mut body: Value = serde_json::from_slice(&answer.bytes().await?).unwrap_or_default();
    // The rest of the profile is nothing a console needs, and it reads its answers in little memory.
    if job.call == Call::Rank && code == 200 {
        body = body["rank"].take();
    }
    Ok((code, body))
}
