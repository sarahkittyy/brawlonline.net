//! common/types.ts: values several modules and the page share.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IsoValidity {
    Valid,
    Unknown,
    Invalid,
    Unvalidated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NatType {
    Unknown,
    Normal,
    Symmetric,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Presence {
    Unknown,
    Absent,
    Present,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortMapping {
    pub upnp: Presence,
    pub natpmp: Presence,
}

impl IsoValidity {
    /// The enum's value in TypeScript ("VALID", ...).
    pub fn as_str(self) -> &'static str {
        match self {
            IsoValidity::Valid => "VALID",
            IsoValidity::Unknown => "UNKNOWN",
            IsoValidity::Invalid => "INVALID",
            IsoValidity::Unvalidated => "UNVALIDATED",
        }
    }
}

impl NatType {
    pub fn as_str(self) -> &'static str {
        match self {
            NatType::Unknown => "UNKNOWN",
            NatType::Normal => "NORMAL",
            NatType::Symmetric => "SYMMETRIC",
            NatType::Failed => "FAILED",
        }
    }
}

impl Presence {
    pub fn as_str(self) -> &'static str {
        match self {
            Presence::Unknown => "UNKNOWN",
            Presence::Absent => "ABSENT",
            Presence::Present => "PRESENT",
            Presence::Failed => "FAILED",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_enums_are_their_typescript_strings() {
        assert_eq!(serde_json::to_string(&IsoValidity::Unvalidated).unwrap(), "\"UNVALIDATED\"");
        assert_eq!(serde_json::to_string(&NatType::Symmetric).unwrap(), "\"SYMMETRIC\"");
        assert_eq!(
            serde_json::to_string(&PortMapping { upnp: Presence::Present, natpmp: Presence::Absent }).unwrap(),
            r#"{"upnp":"PRESENT","natpmp":"ABSENT"}"#
        );
        assert_eq!(serde_json::from_str::<IsoValidity>("\"VALID\"").unwrap(), IsoValidity::Valid);
        for v in [IsoValidity::Valid, IsoValidity::Unknown, IsoValidity::Invalid, IsoValidity::Unvalidated] {
            assert_eq!(serde_json::to_string(&v).unwrap(), format!("\"{}\"", v.as_str()));
        }
        for v in [NatType::Unknown, NatType::Normal, NatType::Symmetric, NatType::Failed] {
            assert_eq!(serde_json::to_string(&v).unwrap(), format!("\"{}\"", v.as_str()));
        }
        for v in [Presence::Unknown, Presence::Absent, Presence::Present, Presence::Failed] {
            assert_eq!(serde_json::to_string(&v).unwrap(), format!("\"{}\"", v.as_str()));
        }
    }
}
