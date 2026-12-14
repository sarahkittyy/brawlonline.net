//! The `uid` the page sends with `spectate_list` and `spectate_watch`, kept as the value it is: the
//! TypeScript passes it on unchecked (typed `string`, but whatever the page sent), to the session
//! store, to `===` with the players' uids, and into the chat file as `you`. Not a file of the
//! TypeScript. What JavaScript does with a value of another kind is `ppo_social::payload`'s.

use ppo_social::payload;
use serde_json::Value;

/// A uid as the page sent it; `None` is `undefined` (no `uid` in the payload).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Uid(pub Option<Value>);

impl Uid {
    /// `const { uid } = payload` of a payload that is not `null` or `undefined`.
    pub fn of(payload: &Value, key: &str) -> Uid {
        Uid(payload.get(key).cloned())
    }

    /// `String(uid)`: what the session store looks the account up by (`sessions[uid]`) and writes
    /// in its warning (`${uid}`). A Date's text (its local time and zone) is not made: "" (never an
    /// account's).
    pub fn key(&self) -> String {
        match &self.0 {
            None => "undefined".into(),
            Some(v) => payload::string_of(v).unwrap_or_default(),
        }
    }

    /// `!!uid`
    pub fn truthy(&self) -> bool {
        self.0.as_ref().is_some_and(payload::truthy)
    }

    /// `uid === v`, `v` being a value of the server's (`None`: `undefined`).
    pub fn is(&self, v: Option<&Value>) -> bool {
        match (&self.0, v) {
            (None, None) => true,
            (Some(a), Some(b)) => payload::strict_equals(a, b),
            (None, Some(v)) | (Some(v), None) => payload::tag_is_undefined(v),
        }
    }

    /// `a === b` of two uids the page sent (each call's payload is a clone of its own, so two
    /// objects are never the same).
    pub fn same(&self, other: &Uid) -> bool {
        self.is(other.0.as_ref())
    }

    /// The text, when it is one.
    pub fn as_str(&self) -> Option<&str> {
        self.0.as_ref().and_then(Value::as_str)
    }

    /// What `JSON.stringify` writes of it as a property's value (`None`: left out). A BigInt, which
    /// JSON.stringify throws for, is kept as the bridge's tagged value.
    pub fn json(&self) -> Option<Value> {
        let v = self.0.as_ref()?;
        payload::to_json(v).unwrap_or_else(|_| Some(v.clone()))
    }
}

impl From<&str> for Uid {
    fn from(uid: &str) -> Uid {
        Uid(Some(Value::String(uid.to_owned())))
    }
}

impl From<&String> for Uid {
    fn from(uid: &String) -> Uid {
        Uid::from(uid.as_str())
    }
}

impl From<&Uid> for Uid {
    fn from(uid: &Uid) -> Uid {
        uid.clone()
    }
}
