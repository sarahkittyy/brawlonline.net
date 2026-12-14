//! Node's `fs.Stats` numbers, as the main module's files compare and store them. Not a file of the
//! TypeScript.
// TODO(port): use ppo_common::... once it has Node's stat times (see PORT_NOTES.md, "Needs from others").

use std::fs::Metadata;
use std::time::{SystemTime, UNIX_EPOCH};

/// A time as libuv hands it to Node: whole seconds and the nanoseconds past them (on Windows a
/// multiple of 100, the file time's own step).
fn time_spec(time: SystemTime) -> (f64, f64) {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => (since.as_secs() as f64, since.subsec_nanos() as f64),
        // Before 1970: seconds toward minus infinity, nanoseconds forward from them.
        Err(before) => {
            let before = before.duration();
            if before.subsec_nanos() == 0 {
                (-(before.as_secs() as f64), 0.0)
            } else {
                (-(before.as_secs() as f64) - 1.0, (1_000_000_000 - before.subsec_nanos()) as f64)
            }
        }
    }
}

/// `msFromTimeSpec(sec, nsec)` of Node's lib/internal/fs/utils.js: the double `stats.mtimeMs` is.
pub fn ms_from_time(time: SystemTime) -> f64 {
    let (sec, nsec) = time_spec(time);
    sec * 1000.0 + nsec / 1_000_000.0
}

/// `stats.mtimeMs`.
pub fn mtime_ms(metadata: &Metadata) -> f64 {
    metadata.modified().map(ms_from_time).unwrap_or(0.0)
}

/// `stats.mtime.getTime()`: `new Date(mtimeMs + 0.5)`, whose time value is cut to whole milliseconds
/// (Node's `dateFromMs`).
pub fn mtime_date_ms(metadata: &Metadata) -> f64 {
    (mtime_ms(metadata) + 0.5).trunc()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_time_is_nodes_double() {
        // 2026-12-13T10:00:00.1234567Z as a Windows file time has it.
        let time = UNIX_EPOCH + Duration::new(1_797_156_000, 123_456_700);
        assert_eq!(ms_from_time(time), 1_797_156_000.0 * 1000.0 + 123_456_700.0 / 1e6);
        assert_eq!(ms_from_time(UNIX_EPOCH), 0.0);
        assert_eq!(ms_from_time(UNIX_EPOCH - Duration::new(1, 250_000_000)), -2.0 * 1000.0 + 750.0);
    }
}
