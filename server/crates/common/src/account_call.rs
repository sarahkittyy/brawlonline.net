//! `account-call`: what a real Wii has to tell or ask the accounts service, on its online connection to mm
//! (docs/rooms-protocol.md, "Accounts calls"). Its game has no HTTPS, so mm passes these few calls on
//! (`mm::account_calls`) as the account the connection signed in as: a client names neither a uid nor a key.

use serde_json::{Map, Value};
use uuid::Uuid;

/// Client → mm: `{"type":"account-call","id":7,"call":"report-game","body":{...}}`.
pub const ACCOUNT_CALL: &str = "account-call";
/// mm → client: `{"type":"account-call-resp","id":7,"code":200,"body":{...}}`.
pub const ACCOUNT_CALL_RESP: &str = "account-call-resp";
/// The code of a call accounts did not answer: the client sends it again later.
pub const NO_ANSWER: u16 = 503;
/// ... and of one refused for how many came.
pub const TOO_MANY: u16 = 429;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    /// `POST /v1/ranked/report-game`.
    ReportGame,
    /// `POST /v1/ranked/report-leave`.
    ReportLeave,
    /// `GET /v1/ranked/result` (`matchId`) for the player themselves.
    Result,
    /// The `rank` of `GET /user/{uid}`, the player's own.
    Rank,
}

impl Call {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "report-game" => Call::ReportGame,
            "report-leave" => Call::ReportLeave,
            "result" => Call::Result,
            "rank" => Call::Rank,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AccountCall {
    /// The client's own number, given back with the answer.
    pub id: u32,
    pub call: Call,
    pub body: Map<String, Value>,
}

impl AccountCall {
    /// The error names what is wrong, for the log.
    pub fn parse(v: &Value) -> Result<Self, String> {
        let id = v.get("id").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).ok_or("no id")?;
        let call = v.get("call").and_then(Value::as_str).and_then(Call::parse).ok_or("unknown call")?;
        let body = match v.get("body") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(m)) => m.clone(),
            Some(_) => return Err("body is no object".into()),
        };
        Ok(AccountCall { id, call, body })
    }

    /// The match the call is about.
    pub fn match_id(&self) -> &str {
        self.body.get("matchId").and_then(Value::as_str).unwrap_or_default()
    }

    /// A report as accounts takes it: the client's fields, but who reports, with what key and from which engine as mm
    /// knows them.
    pub fn report_body(&self, uid: Uuid, play_key: &str, engine: &str, engine_version: &str) -> Value {
        let mut body = self.body.clone();
        for (key, value) in
            [("uid", uid.to_string().as_str()), ("playKey", play_key), ("engine", engine), ("engineVersion", engine_version)]
        {
            body.insert(key.into(), value.into());
        }
        Value::Object(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_call_is_read_and_reports_for_nobody_else() {
        let c = AccountCall::parse(&json!({"type": ACCOUNT_CALL, "id": 7, "call": "report-game",
            "body": {"matchId": "m", "gameIndex": 1, "uid": "somebody-else", "playKey": "x", "engine": "dolphin"}}))
        .unwrap();
        assert_eq!((c.id, c.call, c.match_id()), (7, Call::ReportGame, "m"));
        assert_eq!(
            c.report_body(Uuid::nil(), "key", "wii-native", "1"),
            json!({"matchId": "m", "gameIndex": 1, "uid": Uuid::nil(), "playKey": "key", "engine": "wii-native",
                "engineVersion": "1"})
        );
        assert_eq!(AccountCall::parse(&json!({"id": 1, "call": "rank"})).unwrap().match_id(), "");
        for bad in [
            json!({"call": "rank"}),
            json!({"id": -1, "call": "rank"}),
            json!({"id": 1, "call": "delete"}),
            json!({"id": 1, "call": "rank", "body": []}),
        ] {
            assert!(AccountCall::parse(&bad).is_err(), "{bad}");
        }
    }
}
