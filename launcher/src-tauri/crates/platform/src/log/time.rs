//! A moment as the log writes it: the fields of JavaScript's `Date` in local time.

/// `getFullYear()`, `getMonth() + 1`, `getDate()`, `getHours()`, `getMinutes()`, `getSeconds()`, `getMilliseconds()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub millisecond: u32,
}

/// `Date.now()`.
pub fn now_millis() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(since) => since.as_millis() as i64,
        Err(before) => -(before.duration().as_millis() as i64),
    }
}

/// The local date and time of `millis` (milliseconds since 1970 UTC), in the system's time zone.
pub fn local_time(millis: i64) -> LocalTime {
    let millisecond = millis.rem_euclid(1000) as u32;
    let seconds = millis.div_euclid(1000);
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        // 100 ns steps since 1601.
        let ticks = (seconds + 11_644_473_600) as u64 * 10_000_000;
        let file_time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        // SAFETY: the structures are plain data, each call fills the one it is given.
        unsafe {
            let mut utc: SYSTEMTIME = std::mem::zeroed();
            let mut local: SYSTEMTIME = std::mem::zeroed();
            if FileTimeToSystemTime(&file_time, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0 {
                return LocalTime {
                    year: i32::from(local.wYear),
                    month: u32::from(local.wMonth),
                    day: u32::from(local.wDay),
                    hour: u32::from(local.wHour),
                    minute: u32::from(local.wMinute),
                    second: u32::from(local.wSecond),
                    millisecond,
                };
            }
        }
        utc_time(seconds, millisecond)
    }
    #[cfg(unix)]
    {
        // SAFETY: localtime_r fills the structure it is given.
        unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            let time = seconds as libc::time_t;
            if !libc::localtime_r(&time, &mut tm).is_null() {
                return LocalTime {
                    year: tm.tm_year + 1900,
                    month: (tm.tm_mon + 1) as u32,
                    day: tm.tm_mday as u32,
                    hour: tm.tm_hour as u32,
                    minute: tm.tm_min as u32,
                    second: tm.tm_sec as u32,
                    millisecond,
                };
            }
        }
        utc_time(seconds, millisecond)
    }
}

/// The date and time in UTC.
pub fn utc_time(seconds: i64, millisecond: u32) -> LocalTime {
    let days = seconds.div_euclid(86400);
    let of_day = seconds.rem_euclid(86400) as u32;
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    LocalTime { year, month, day, hour: of_day / 3600, minute: of_day % 3600 / 60, second: of_day % 60, millisecond }
}

/// `new Date(millis).toISOString()`; `None` for a time JavaScript calls an invalid date.
pub fn to_iso_string(millis: f64) -> Option<String> {
    if !millis.is_finite() || millis.abs() > 8.64e15 {
        return None;
    }
    let millis = millis.trunc() as i64;
    let t = utc_time(millis.div_euclid(1000), millis.rem_euclid(1000) as u32);
    let year = if (0..=9999).contains(&t.year) {
        format!("{:04}", t.year)
    } else {
        format!("{}{:06}", if t.year < 0 { '-' } else { '+' }, t.year.abs())
    };
    Some(format!("{year}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", t.month, t.day, t.hour, t.minute, t.second, t.millisecond))
}

/// `Date.parse(text)` for the text `toISOString` writes (`2026-12-13T10:04:05.678Z`, and its
/// six-digit years with a sign): the only form the page's logger sends. `None` for any other text.
pub fn parse_iso_string(text: &str) -> Option<i64> {
    let (sign, year, rest) = match text.as_bytes().first()? {
        b'+' => (1, text.get(1..7)?, text.get(7..)?),
        b'-' => (-1, text.get(1..7)?, text.get(7..)?),
        _ => (1, text.get(0..4)?, text.get(4..)?),
    };
    let bytes = rest.as_bytes();
    let shape = b"-00-00T00:00:00.000Z";
    if bytes.len() != shape.len() {
        return None;
    }
    for (byte, shape) in bytes.iter().zip(shape) {
        let fits = if *shape == b'0' { byte.is_ascii_digit() } else { byte == shape };
        if !fits {
            return None;
        }
    }
    if !year.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = |from: usize, to: usize| rest[from..to].parse::<i64>().ok();
    let year = sign * year.parse::<i64>().ok()?;
    let (month, day, hour, minute, second, ms) = (number(1, 3)?, number(4, 6)?, number(7, 9)?, number(10, 12)?, number(13, 15)?, number(16, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    if hour == 24 && (minute, second, ms) != (0, 0, 0) {
        return None;
    }
    // A civil date to days since 1970 (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let millis = ((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + ms;
    (millis.abs() <= 8_640_000_000_000_000).then_some(millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_dates_as_javascript_does() {
        assert_eq!(to_iso_string(0.0).unwrap(), "1970-01-01T00:00:00.000Z");
        assert_eq!(to_iso_string(1_797_156_245_678.0).unwrap(), "2026-12-13T10:04:05.678Z");
        assert_eq!(to_iso_string(-1.0).unwrap(), "1969-12-31T23:59:59.999Z");
        assert_eq!(to_iso_string(951_782_400_000.0).unwrap(), "2000-02-29T00:00:00.000Z");
        assert_eq!(to_iso_string(253_402_300_800_000.0).unwrap(), "+010000-01-01T00:00:00.000Z");
        assert_eq!(to_iso_string(f64::NAN), None);
    }

    #[test]
    fn reads_the_dates_javascript_writes() {
        for millis in [0i64, 1_797_156_245_678, -1, 951_782_400_000, 253_402_300_800_000, -62_198_755_200_000, 1_709_251_199_999] {
            let text = to_iso_string(millis as f64).unwrap();
            assert_eq!(parse_iso_string(&text), Some(millis), "{text}");
        }
        assert_eq!(parse_iso_string("2026-12-13T09:04:07.234Z"), Some(1_797_152_647_234));
        assert_eq!(parse_iso_string("2026-13-13T09:04:07.234Z"), None);
        assert_eq!(parse_iso_string("2026-12-13 09:04:07.234Z"), None);
        assert_eq!(parse_iso_string("yesterday"), None);
        assert_eq!(parse_iso_string(""), None);
    }

    #[test]
    fn local_time_is_within_a_day_of_utc() {
        let millis = 1_797_156_245_678;
        let local = local_time(millis);
        assert_eq!(local.millisecond, 678);
        assert_eq!(local.second, 5);
        assert_eq!(local.year, 2026);
        assert_eq!(local.month, 12);
        assert!((12..=14).contains(&local.day));
    }
}
