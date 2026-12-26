//! What the launcher tells a player whose disk is full (bug reports #68 and #91: a full C: drive
//! showed "Error invoking remote method 'downloadDolphin': Error: ENOSPC: no space left on device,
//! write", or the set-up toast's "close all Dolphin instances"). The launcher words the message
//! (ppo-dolphin-install's disk_space); the page shows it as it is when it starts with the prefix
//! (launcher/src/common/disk_space.ts).

use crate::js;

/// How every disk-full message starts: the renderer shows such a message instead of its own.
pub const DISK_SPACE_MESSAGE_PREFIX: &str = "Not enough disk space";

pub fn format_bytes(n: f64) -> String {
    if n >= 1e9 {
        format!("{} GB", js::to_fixed(n / 1e9, 1))
    } else if n >= 1e6 {
        // Math.max(1, Math.round(n / 1e6))
        format!("{} MB", js::number_to_string(js::math_round(n / 1e6).max(1.0)))
    } else {
        format!("{} KB", js::number_to_string((n / 1e3).ceil()))
    }
}

/// Whether an error's message (maybe behind the "Error invoking remote method" prefix) is a disk-full
/// message.
pub fn is_disk_space_error(message: &str) -> bool {
    message.contains(DISK_SPACE_MESSAGE_PREFIX)
}

/// What [`disk_space_message`] is told.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiskSpace<'a> {
    pub what: &'a str,
    pub place: &'a str,
    pub need_bytes: Option<f64>,
    pub free_bytes: Option<f64>,
}

/// The message for `what` (e.g. "Dolphin") that needs `need_bytes` free on `place` (a drive like
/// "C:", or "the disk of <folder>" where drives have no letter), which has `free_bytes`. `need_bytes`
/// `None`: the disk filled up while writing. `None` `free_bytes`: unknown.
pub fn disk_space_message(space: DiskSpace<'_>) -> String {
    let DiskSpace { what, place, need_bytes, free_bytes } = space;
    let free = free_bytes.map(|free| format!("{} free", format_bytes(free)));
    let detail = match need_bytes {
        None => format!("the disk is full{}", free.map(|free| format!(" ({free})")).unwrap_or_default()),
        Some(need) => format!("{} needed{}", format_bytes(need), free.map(|free| format!(", {free}")).unwrap_or_default()),
    };
    format!("{DISK_SPACE_MESSAGE_PREFIX} on {place} for {what}: {detail}. Free up space on {place} and restart the launcher, or move your Brawl Online folder to another drive in Settings > Folders.")
}

/// An error's message without the "Error invoking remote method '…': Error: " prefix an endpoint's error may carry
/// (`/^Error invoking remote method '[^']*': (\w*Error: )?/`).
pub fn without_ipc_prefix(message: &str) -> &str {
    let Some(rest) = message.strip_prefix("Error invoking remote method '") else {
        return message;
    };
    let Some(rest) = rest.find('\'').and_then(|quote| rest[quote + 1..].strip_prefix(": ")) else {
        return message;
    };
    // `\w*Error: `: a run of word characters that ends in "Error", then ": ".
    let word = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
    if rest[..word].ends_with("Error") {
        if let Some(after) = rest[word..].strip_prefix(": ") {
            return after;
        }
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// Disk-full messages.
    #[test]
    fn name_the_drive_what_needs_the_room_the_sizes_and_what_to_do() {
        assert_eq!(
            disk_space_message(DiskSpace { what: "Dolphin", place: "C:", need_bytes: Some(4.2e9), free_bytes: Some(1.25e9) }),
            "Not enough disk space on C: for Dolphin: 4.2 GB needed, 1.3 GB free. Free up space on C: and restart the launcher, or move your Brawl Online folder to another drive in Settings > Folders."
        );
        assert_eq!(
            disk_space_message(DiskSpace { what: "Dolphin's set-up", place: "C:", need_bytes: None, free_bytes: Some(12e6) }),
            "Not enough disk space on C: for Dolphin's set-up: the disk is full (12 MB free). Free up space on C: and restart the launcher, or move your Brawl Online folder to another drive in Settings > Folders."
        );
        assert_eq!(
            disk_space_message(DiskSpace { what: "the game", place: "D:", need_bytes: None, free_bytes: None }),
            "Not enough disk space on D: for the game: the disk is full. Free up space on D: and restart the launcher, or move your Brawl Online folder to another drive in Settings > Folders."
        );
    }

    #[test]
    fn are_recognised_through_ipc_and_the_ipc_prefix_comes_off() {
        let ipc = "Error invoking remote method 'downloadDolphin': DiskSpaceError: Not enough disk space on C: for Dolphin: 1 GB needed";
        assert!(is_disk_space_error(ipc));
        assert!(!is_disk_space_error("Error invoking remote method 'downloadDolphin': Error: EPERM"));
        assert!(!is_disk_space_error(""));
        assert_eq!(without_ipc_prefix(ipc), "Not enough disk space on C: for Dolphin: 1 GB needed");
        assert_eq!(without_ipc_prefix("Error invoking remote method 'x': Error: No netplay Dolphin found"), "No netplay Dolphin found");
        assert_eq!(without_ipc_prefix("Dolphin is already open"), "Dolphin is already open");
        assert_eq!(format_bytes(2114556060.0), "2.1 GB");
    }

    fn number(v: &Value) -> Option<f64> {
        match v {
            Value::Null => None,
            Value::String(s) => Some(match s.as_str() {
                "NaN" => f64::NAN,
                "Infinity" => f64::INFINITY,
                "-Infinity" => f64::NEG_INFINITY,
                other => panic!("{other}"),
            }),
            other => Some(other.as_f64().unwrap()),
        }
    }

    /// tests/golden/disk_space.json.
    #[test]
    fn golden_disk_space() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/disk_space.json")).unwrap();
        let sizes = golden["formatBytes"].as_array().unwrap();
        for case in sizes {
            crate::assert_json_eq!(json!(format_bytes(number(&case["n"]).unwrap())), case["out"], "{case}");
        }
        let messages = golden["diskSpaceMessage"].as_array().unwrap();
        for case in messages {
            let space = DiskSpace {
                what: case["what"].as_str().unwrap(),
                place: case["place"].as_str().unwrap(),
                need_bytes: number(&case["needBytes"]),
                free_bytes: number(&case["freeBytes"]),
            };
            let message = disk_space_message(space);
            crate::assert_json_eq!(json!(message), case["out"], "{case}");
            assert!(is_disk_space_error(&message));
        }
        let texts = golden["messages"].as_array().unwrap();
        for case in texts {
            let message = case["message"].as_str().unwrap();
            crate::assert_json_eq!(json!(is_disk_space_error(message)), case["isDiskSpaceError"], "{case}");
            crate::assert_json_eq!(json!(without_ipc_prefix(message)), case["withoutIpcPrefix"], "{case}");
        }
        crate::assert_json_eq!(json!(DISK_SPACE_MESSAGE_PREFIX), golden["constants"][0]["DISK_SPACE_MESSAGE_PREFIX"]);
        assert!(sizes.len() >= 250 && messages.len() >= 60 && texts.len() >= 60, "{} {} {}", sizes.len(), messages.len(), texts.len());
    }
}
