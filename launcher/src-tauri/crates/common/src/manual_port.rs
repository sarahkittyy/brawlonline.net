//! "Manual Port Forward" (Settings > App Settings > Advanced): a UDP port the player forwarded on their router to this
//! PC. Off by default.
//!
//! Dolphin.ini `[Online] ForceNetplayPort` and `NetplayPort`. The game uses the port only when the matchmaking server's
//! packet gets through to it (core/src/Online/PortCheck.cpp), and plays as with the setting off when it does not;
//! Settings shows the launcher's own check of it (ppo-main's port_check.rs).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Lower ports are the system's (server/crates/common/src/port_check.rs refuses them).
pub const MANUAL_PORT_MIN: u16 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualPortSettings {
    pub enabled: bool,
    pub port: u16,
}

/// The first of the ports the game picks from by itself (41000-50999).
pub const DEFAULT_MANUAL_PORT: ManualPortSettings = ManualPortSettings { enabled: false, port: 41000 };

/// A stored value, whatever it is: a port no game can use is the default's.
pub fn normalize_manual_port(s: &Value) -> ManualPortSettings {
    let port = s.get("port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok());
    ManualPortSettings {
        enabled: s.get("enabled").and_then(Value::as_bool).unwrap_or(DEFAULT_MANUAL_PORT.enabled),
        port: port.filter(|p| *p >= MANUAL_PORT_MIN).unwrap_or(DEFAULT_MANUAL_PORT.port),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_stored_value_of_any_kind_is_a_setting() {
        let at = |enabled, port| ManualPortSettings { enabled, port };
        assert_eq!(normalize_manual_port(&json!({ "enabled": true, "port": 2626 })), at(true, 2626));
        for port in [json!(80), json!(65536), json!(-1), json!("2626"), json!(null)] {
            assert_eq!(normalize_manual_port(&json!({ "enabled": true, "port": port })), at(true, 41000));
        }
        for s in [json!(null), json!("x"), json!({}), json!([])] {
            assert_eq!(normalize_manual_port(&s), DEFAULT_MANUAL_PORT);
        }
    }
}
