//! JavaScript's `Date` as V8 has it, where a replay's results depend on it: `Date.parse` (a replay's
//! `startTime` is kept only when it parses, and V8 parses far more than ISO dates), `toISOString`,
//! and local time (a replay's date from its file name, a kept spectated game's name). Not a file of
//! the TypeScript.
//!
//! `Date.parse` is V8's src/date/dateparser-inl.h and dateparser.cc: the ES5 date-time format first,
//! then its legacy parser over the same tokens. Local time is the IANA rules of the system's zone,
//! as V8 has them from ICU (`TZ` in the environment first, as Node and ICU read it).
//!
//! TODO(port): this belongs in ppo-common (js dates) for the other crates.

use chrono::offset::LocalResult;
use chrono::{Duration, NaiveDate, Offset, TimeZone};
use chrono_tz::Tz;

pub(crate) const MS_PER_DAY: f64 = 86_400_000.0;
/// The largest time a Date holds (TimeClip).
const MAX_TIME_MS: f64 = 8.64e15;

/// The zone local times are in: `TZ` when it names one, else the system's, else UTC.
pub fn local_zone() -> Tz {
    if let Ok(name) = std::env::var("TZ") {
        if let Ok(tz) = name.trim_start_matches(':').parse::<Tz>() {
            return tz;
        }
    }
    iana_time_zone::get_timezone().ok().and_then(|name| name.parse::<Tz>().ok()).unwrap_or(Tz::UTC)
}

// ---------------------------------------------------------------------------------------------
// Days and times (ECMA-262 MakeDay, MakeTime, MakeDate, TimeClip)
// ---------------------------------------------------------------------------------------------

/// V8's MakeDay: `month` from 0, months and days past their ends carry over.
pub(crate) fn make_day(year: f64, month: f64, date: f64) -> f64 {
    if !((-1_000_000.0..=1_000_000.0).contains(&year) && (-10_000_000.0..=10_000_000.0).contains(&month) && date.is_finite()) {
        return f64::NAN;
    }
    let mut y = year as i64;
    let mut m = month as i64;
    y += m / 12;
    m %= 12;
    if m < 0 {
        m += 12;
        y -= 1;
    }
    const YEAR_DELTA: i64 = 399_999;
    const BASE_DAY: i64 =
        365 * (1970 + YEAR_DELTA) + (1970 + YEAR_DELTA) / 4 - (1970 + YEAR_DELTA) / 100 + (1970 + YEAR_DELTA) / 400;
    let y1 = y + YEAR_DELTA;
    let mut day_from_year = 365 * y1 + y1 / 4 - y1 / 100 + y1 / 400 - BASE_DAY;
    let leap = !((y % 4 != 0) || (y % 100 == 0 && y % 400 != 0));
    const DAY_FROM_MONTH: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    day_from_year += DAY_FROM_MONTH[m as usize] + if leap && m >= 2 { 1 } else { 0 };
    (day_from_year - 1) as f64 + date.trunc()
}

pub(crate) fn make_time(hour: f64, minute: f64, second: f64, ms: f64) -> f64 {
    hour * 3_600_000.0 + minute * 60_000.0 + second * 1000.0 + ms
}

pub(crate) fn time_clip(time: f64) -> f64 {
    if !time.is_finite() || time.abs() > MAX_TIME_MS {
        f64::NAN
    } else {
        time.trunc() + 0.0
    }
}

/// The civil date of a day number (days since 1970-01-01): (year, month from 1, day).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

/// The fields of a time read as if it were UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fields {
    pub year: i64,
    /// From 0, as `getMonth()`.
    pub month: u32,
    pub date: u32,
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
    pub milliseconds: u32,
}

fn fields_of(ms: f64) -> Fields {
    let days = (ms / MS_PER_DAY).floor();
    let in_day = (ms - days * MS_PER_DAY) as i64;
    let (year, month, date) = civil_from_days(days as i64);
    Fields {
        year,
        month: month - 1,
        date,
        hours: (in_day / 3_600_000) as u32,
        minutes: (in_day / 60_000 % 60) as u32,
        seconds: (in_day / 1000 % 60) as u32,
        milliseconds: (in_day % 1000) as u32,
    }
}

/// `new Date(ms).toISOString()`, or `None` where it throws (RangeError: Invalid time value).
pub fn to_iso_string(ms: f64) -> Option<String> {
    let ms = time_clip(ms);
    if ms.is_nan() {
        return None;
    }
    let f = fields_of(ms);
    let year = if (0..=9999).contains(&f.year) {
        format!("{:04}", f.year)
    } else {
        format!("{}{:06}", if f.year < 0 { '-' } else { '+' }, f.year.abs())
    };
    Some(format!(
        "{year}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        f.month + 1,
        f.date,
        f.hours,
        f.minutes,
        f.seconds,
        f.milliseconds
    ))
}

// ---------------------------------------------------------------------------------------------
// Local time
// ---------------------------------------------------------------------------------------------

fn naive_of(ms: f64) -> Option<chrono::NaiveDateTime> {
    let f = fields_of(ms);
    NaiveDate::from_ymd_opt(i32::try_from(f.year).ok()?, f.month + 1, f.date)?.and_hms_milli_opt(
        f.hours,
        f.minutes,
        f.seconds,
        f.milliseconds,
    )
}

/// A time with the same clock rules as `ms` in a year the zone data covers (chrono-tz lists each
/// zone's changes for 1800 to 2099; ICU, which V8 asks, carries a zone's last rules on for ever).
/// From 2100 on: the same time of year in a year up to 2099 with the same calendar (the same weekday
/// on 1 January, leap or not), the latest there is. Before 1800: a time in 1700, where every zone is
/// on its first offset. (A zone whose listed changes stop late in the century, as Morocco's do in
/// 2087, can get a year with a change the last rules no longer have.)
fn covered_time(ms: f64) -> f64 {
    let year = fields_of(ms).year;
    if (1800..2100).contains(&year) {
        return ms;
    }
    if year < 1800 {
        return make_day(1700.0, 0.0, 1.0) * MS_PER_DAY;
    }
    let is_leap = |y: i64| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let first_day = |y: i64| make_day(y as f64, 0.0, 1.0);
    let weekday = |y: i64| (first_day(y) as i64).rem_euclid(7);
    let same = (2072..2100).rev().find(|&y| is_leap(y) == is_leap(year) && weekday(y) == weekday(year)).unwrap_or(2099);
    ms - (first_day(year) - first_day(same)) * MS_PER_DAY
}

/// The zone's offset from UTC (ms) at a UTC time.
fn offset_at_utc(utc_ms: f64, tz: &Tz) -> f64 {
    match naive_of(covered_time(utc_ms)) {
        Some(naive) => tz.offset_from_utc_datetime(&naive).fix().local_minus_utc() as f64 * 1000.0,
        None => 0.0,
    }
}

/// V8's DateCache::ToUTC: the UTC time of a local time. A local time that comes twice (clocks set
/// back) is its first, and one that never comes (clocks set forward) is read with the offset from
/// before the change, as ICU's "former" does both.
pub fn local_to_utc(local_ms: f64, tz: &Tz) -> f64 {
    let Some(naive) = naive_of(covered_time(local_ms)) else {
        return local_ms;
    };
    let offset_of = |result: LocalResult<chrono::DateTime<Tz>>| match result {
        LocalResult::Single(t) => Some(t.offset().fix().local_minus_utc()),
        LocalResult::Ambiguous(first, _) => Some(first.offset().fix().local_minus_utc()),
        LocalResult::None => None,
    };
    let mut offset = offset_of(tz.from_local_datetime(&naive));
    if offset.is_none() {
        // In a gap: the offset of the last local time before it.
        for step in 1..=96 {
            let before = naive - Duration::minutes(30 * step);
            let found = match tz.from_local_datetime(&before) {
                LocalResult::Single(t) => Some(t.offset().fix().local_minus_utc()),
                LocalResult::Ambiguous(_, last) => Some(last.offset().fix().local_minus_utc()),
                LocalResult::None => None,
            };
            if found.is_some() {
                offset = found;
                break;
            }
        }
    }
    local_ms - offset.unwrap_or(0) as f64 * 1000.0
}

/// `new Date(year, month, date, hours, minutes)`'s time: local, `month` from 0, a year from 0 to 99
/// is 1900 + year.
pub fn local_date(year: f64, month: f64, date: f64, hours: f64, minutes: f64, tz: &Tz) -> f64 {
    let year = if year.is_finite() && (0.0..=99.0).contains(&year.trunc()) { 1900.0 + year.trunc() } else { year };
    let local = make_day(year, month, date) * MS_PER_DAY + make_time(hours, minutes, 0.0, 0.0);
    if !local.is_finite() || local.abs() > MAX_TIME_MS + 31.0 * MS_PER_DAY {
        return f64::NAN;
    }
    time_clip(local_to_utc(local, tz))
}

/// `getFullYear()`, `getMonth()`, `getDate()`, `getHours()`, `getMinutes()`... of a time, or `None`
/// for an invalid date (NaN).
pub fn local_fields(ms: f64, tz: &Tz) -> Option<Fields> {
    let ms = time_clip(ms);
    if ms.is_nan() {
        return None;
    }
    Some(fields_of(ms + offset_at_utc(ms, tz)))
}

// ---------------------------------------------------------------------------------------------
// Date.parse
// ---------------------------------------------------------------------------------------------

const NONE: i32 = i32::MAX;
const MAX_SIGNIFICANT_DIGITS: i32 = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keyword {
    Invalid,
    MonthName,
    AmPm,
    TimeZoneName,
    TimeSeparator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Invalid,
    Unknown,
    WhiteSpace,
    Number { value: i32, length: i32 },
    Symbol(u8),
    EndOfInput,
    Keyword { kind: Keyword, value: i32, length: i32 },
}

impl Token {
    fn is_number(self) -> bool {
        matches!(self, Token::Number { .. })
    }
    fn number(self) -> i32 {
        match self {
            Token::Number { value, .. } => value,
            _ => 0,
        }
    }
    fn length(self) -> i32 {
        match self {
            Token::Number { length, .. } | Token::Keyword { length, .. } => length,
            _ => 0,
        }
    }
    fn is_fixed_number(self, digits: i32) -> bool {
        matches!(self, Token::Number { length, .. } if length == digits)
    }
    fn is_symbol(self, symbol: u8) -> bool {
        self == Token::Symbol(symbol)
    }
    fn is_ascii_sign(self) -> bool {
        self.is_symbol(b'+') || self.is_symbol(b'-')
    }
    fn ascii_sign(self) -> i32 {
        match self {
            Token::Symbol(c) => 44 - c as i32,
            _ => 0,
        }
    }
    fn is_keyword_type(self, wanted: Keyword) -> bool {
        matches!(self, Token::Keyword { kind, .. } if kind == wanted)
    }
    fn is_keyword_z(self) -> bool {
        matches!(self, Token::Keyword { kind: Keyword::TimeZoneName, length: 1, .. })
    }
    fn is_end(self) -> bool {
        self == Token::EndOfInput
    }
}

const KEYWORDS: &[(&[u8; 3], Keyword, i32)] = &[
    (b"jan", Keyword::MonthName, 1),
    (b"feb", Keyword::MonthName, 2),
    (b"mar", Keyword::MonthName, 3),
    (b"apr", Keyword::MonthName, 4),
    (b"may", Keyword::MonthName, 5),
    (b"jun", Keyword::MonthName, 6),
    (b"jul", Keyword::MonthName, 7),
    (b"aug", Keyword::MonthName, 8),
    (b"sep", Keyword::MonthName, 9),
    (b"oct", Keyword::MonthName, 10),
    (b"nov", Keyword::MonthName, 11),
    (b"dec", Keyword::MonthName, 12),
    (b"am\0", Keyword::AmPm, 0),
    (b"pm\0", Keyword::AmPm, 12),
    (b"ut\0", Keyword::TimeZoneName, 0),
    (b"utc", Keyword::TimeZoneName, 0),
    (b"z\0\0", Keyword::TimeZoneName, 0),
    (b"gmt", Keyword::TimeZoneName, 0),
    (b"cdt", Keyword::TimeZoneName, -5),
    (b"cst", Keyword::TimeZoneName, -6),
    (b"edt", Keyword::TimeZoneName, -4),
    (b"est", Keyword::TimeZoneName, -5),
    (b"mdt", Keyword::TimeZoneName, -6),
    (b"mst", Keyword::TimeZoneName, -7),
    (b"pdt", Keyword::TimeZoneName, -7),
    (b"pst", Keyword::TimeZoneName, -8),
    (b"t\0\0", Keyword::TimeSeparator, 0),
];

fn is_white_space_or_line_terminator(c: u16) -> bool {
    is_white_space(c) || matches!(c, 0x0a | 0x0d | 0x2028 | 0x2029)
}

/// V8's IsWhiteSpace: the line and paragraph separators are not in it, so the tokenizer, which asks
/// this of a character from 'A' up, reads them as letters of a word.
fn is_white_space(c: u16) -> bool {
    matches!(c, 0x09 | 0x0b | 0x0c | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000 | 0xfeff)
}

/// V8's InputReader and DateStringTokenizer: the string's UTF-16 units, one token ahead. A NUL ends
/// the input, as V8's reader takes it.
struct Scanner {
    units: Vec<u16>,
    index: usize,
    ch: u16,
    next: Token,
}

impl Scanner {
    fn new(text: &str) -> Self {
        let mut scanner = Scanner { units: text.encode_utf16().collect(), index: 0, ch: 0, next: Token::Invalid };
        scanner.advance();
        scanner.next = scanner.scan();
        scanner
    }

    fn advance(&mut self) {
        self.ch = self.units.get(self.index).copied().unwrap_or(0);
        self.index += 1;
    }

    fn position(&self) -> i32 {
        self.index as i32
    }

    fn is_ascii_digit(&self) -> bool {
        (b'0' as u16..=b'9' as u16).contains(&self.ch)
    }

    fn is_word_char(&self) -> bool {
        self.ch >= b'A' as u16 && !is_white_space(self.ch)
    }

    fn skip(&mut self, c: u8) -> bool {
        if self.ch == c as u16 {
            self.advance();
            true
        } else {
            false
        }
    }

    fn scan(&mut self) -> Token {
        let pre = self.position();
        if self.ch == 0 {
            return Token::EndOfInput;
        }
        if self.is_ascii_digit() {
            // ReadUnsignedNumeral: leading zeros skipped, nine digits kept.
            let mut n: i32 = 0;
            let mut i = 0;
            while self.ch == b'0' as u16 {
                self.advance();
            }
            while self.is_ascii_digit() {
                if i < MAX_SIGNIFICANT_DIGITS {
                    n = n * 10 + (self.ch as i32 - b'0' as i32);
                }
                i += 1;
                self.advance();
            }
            return Token::Number { value: n, length: self.position() - pre };
        }
        for symbol in [b':', b'-', b'+', b'.', b')'] {
            if self.skip(symbol) {
                return Token::Symbol(symbol);
            }
        }
        if self.is_word_char() {
            let mut prefix = [0u32; 3];
            let mut length = 0;
            while self.is_word_char() {
                if length < 3 {
                    prefix[length] = self.ch as u32 | 0x20;
                }
                length += 1;
                self.advance();
            }
            for (word, kind, value) in KEYWORDS {
                let same = (0..3).all(|j| prefix[j] == word[j] as u32);
                if same && (length <= 3 || *kind == Keyword::MonthName) {
                    return Token::Keyword { kind: *kind, value: *value, length: length as i32 };
                }
            }
            return Token::Keyword { kind: Keyword::Invalid, value: 0, length: length as i32 };
        }
        if is_white_space_or_line_terminator(self.ch) {
            self.advance();
            return Token::WhiteSpace;
        }
        if self.ch == b'(' as u16 {
            // SkipParentheses: to the matching ')' or the end.
            let mut balance = 0;
            loop {
                if self.ch == b')' as u16 {
                    balance -= 1;
                } else if self.ch == b'(' as u16 {
                    balance += 1;
                }
                self.advance();
                if !(balance > 0 && self.ch != 0) {
                    break;
                }
            }
            return Token::Unknown;
        }
        self.advance();
        Token::Unknown
    }

    fn next(&mut self) -> Token {
        let current = self.next;
        self.next = self.scan();
        current
    }

    fn peek(&self) -> Token {
        self.next
    }

    fn skip_symbol(&mut self, symbol: u8) -> bool {
        if self.next.is_symbol(symbol) {
            self.next = self.scan();
            true
        } else {
            false
        }
    }
}

fn between(x: i32, low: i32, high: i32) -> bool {
    x >= low && x <= high
}
fn is_month(x: i32) -> bool {
    between(x, 1, 12)
}
fn is_day(x: i32) -> bool {
    between(x, 1, 31)
}
fn is_hour(x: i32) -> bool {
    between(x, 0, 23)
}
fn is_minute(x: i32) -> bool {
    between(x, 0, 59)
}
fn is_second(x: i32) -> bool {
    between(x, 0, 59)
}

struct DayComposer {
    comp: [i32; 3],
    index: usize,
    named_month: i32,
    is_iso_date: bool,
}

impl DayComposer {
    fn is_empty(&self) -> bool {
        self.index == 0
    }
    fn add(&mut self, n: i32) -> bool {
        if self.index < 3 {
            self.comp[self.index] = n;
            self.index += 1;
            true
        } else {
            false
        }
    }
    /// (year, month from 0, day)
    fn write(&mut self) -> Option<(i32, i32, i32)> {
        if self.index < 1 {
            return None;
        }
        // Day and month default to 1.
        while self.index < 3 {
            self.comp[self.index] = 1;
            self.index += 1;
        }
        let mut year = 0; // (=> 2000, for KJS compatibility)
        let month;
        let day;
        if self.named_month == NONE {
            if self.is_iso_date || (self.index == 3 && !is_day(self.comp[0])) {
                // YMD
                year = self.comp[0];
                month = self.comp[1];
                day = self.comp[2];
            } else {
                // MD(Y)
                month = self.comp[0];
                day = self.comp[1];
                if self.index == 3 {
                    year = self.comp[2];
                }
            }
        } else {
            month = self.named_month;
            if self.index == 1 {
                // MD or DM
                day = self.comp[0];
            } else if !is_day(self.comp[0]) {
                // YMD, MYD, or YDM
                year = self.comp[0];
                day = self.comp[1];
            } else {
                // DMY, MDY, or DYM
                day = self.comp[0];
                year = self.comp[1];
            }
        }
        if !self.is_iso_date {
            if between(year, 0, 49) {
                year += 2000;
            } else if between(year, 50, 99) {
                year += 1900;
            }
        }
        // (Smi::IsValid(year): 31 bits with pointer compression, Electron's.)
        if !(-(1 << 30)..(1 << 30)).contains(&year) || !is_month(month) || !is_day(day) {
            return None;
        }
        Some((year, month - 1, day))
    }
}

struct TimeComposer {
    comp: [i32; 4],
    index: usize,
    hour_offset: i32,
}

impl TimeComposer {
    fn is_empty(&self) -> bool {
        self.index == 0
    }
    fn is_expecting(&self, n: i32) -> bool {
        (self.index == 1 && is_minute(n)) || (self.index == 2 && is_second(n)) || (self.index == 3 && between(n, 0, 999))
    }
    fn add(&mut self, n: i32) -> bool {
        if self.index < 4 {
            self.comp[self.index] = n;
            self.index += 1;
            true
        } else {
            false
        }
    }
    fn add_final(&mut self, n: i32) -> bool {
        if !self.add(n) {
            return false;
        }
        while self.index < 4 {
            self.add(0);
        }
        true
    }
    /// (hour, minute, second, millisecond)
    fn write(&mut self) -> Option<[i32; 4]> {
        while self.index < 4 {
            self.comp[self.index] = 0;
            self.index += 1;
        }
        if self.hour_offset != NONE {
            if !between(self.comp[0], 0, 12) {
                return None;
            }
            self.comp[0] %= 12;
            self.comp[0] += self.hour_offset;
        }
        let [hour, minute, second, ms] = self.comp;
        if (!is_hour(hour) || !is_minute(minute) || !is_second(second) || !between(ms, 0, 999))
            // A 24th hour is allowed if minutes, seconds, and milliseconds are 0.
            && (hour != 24 || minute != 0 || second != 0 || ms != 0)
        {
            return None;
        }
        Some(self.comp)
    }
}

struct TimeZoneComposer {
    sign: i32,
    hour: i32,
    minute: i32,
}

impl TimeZoneComposer {
    fn set(&mut self, offset_in_hours: i32) {
        self.sign = if offset_in_hours < 0 { -1 } else { 1 };
        self.hour = offset_in_hours * self.sign;
        self.minute = 0;
    }
    fn set_sign(&mut self, sign: i32) {
        self.sign = if sign < 0 { -1 } else { 1 };
    }
    fn is_expecting(&self, n: i32) -> bool {
        self.hour != NONE && self.minute == NONE && is_minute(n)
    }
    fn is_utc(&self) -> bool {
        self.hour == 0 && self.minute == 0
    }
    fn is_empty(&self) -> bool {
        self.hour == NONE
    }
    /// The offset in seconds, NaN for none (local time); `None`: refused.
    fn write(&mut self) -> Option<f64> {
        if self.sign == NONE {
            return Some(f64::NAN);
        }
        if self.hour == NONE {
            self.hour = 0;
        }
        if self.minute == NONE {
            self.minute = 0;
        }
        let total = (self.hour as u32).wrapping_mul(3600).wrapping_add((self.minute as u32).wrapping_mul(60));
        if total > (1 << 30) - 1 {
            return None;
        }
        let total = total as i32;
        Some(if self.sign < 0 { -total } else { total } as f64)
    }
}

fn read_milliseconds(token: Token) -> i32 {
    // The first three digits of the fraction; the rest is cut.
    let mut number = token.number();
    let mut length = token.length();
    if length < 3 {
        if length == 1 {
            number *= 100;
        } else if length == 2 {
            number *= 10;
        }
    } else if length > 3 {
        if length > MAX_SIGNIFICANT_DIGITS {
            length = MAX_SIGNIFICANT_DIGITS;
        }
        let mut factor = 1;
        loop {
            factor *= 10;
            length -= 1;
            if length <= 3 {
                break;
            }
        }
        number /= factor;
    }
    number
}

/// ParseES5DateTime: `EndOfInput` when the whole string was an ES5 date-time, `Invalid` when it
/// began as one and broke its rules, else the first token for the legacy parser.
fn parse_es5_date_time(scanner: &mut Scanner, day: &mut DayComposer, time: &mut TimeComposer, tz: &mut TimeZoneComposer) -> Token {
    // The date: [-+]yyyyyy[-MM[-DD]]
    if scanner.peek().is_ascii_sign() {
        let sign_token = scanner.next();
        if !scanner.peek().is_fixed_number(6) {
            return sign_token;
        }
        let sign = sign_token.ascii_sign();
        let year = scanner.next().number();
        if sign < 0 && year == 0 {
            return sign_token;
        }
        day.add(sign * year);
    } else if scanner.peek().is_fixed_number(4) {
        let year = scanner.next().number();
        day.add(year);
    } else {
        return scanner.next();
    }
    if scanner.skip_symbol(b'-') {
        if !scanner.peek().is_fixed_number(2) || !is_month(scanner.peek().number()) {
            return scanner.next();
        }
        let month = scanner.next().number();
        day.add(month);
        if scanner.skip_symbol(b'-') {
            if !scanner.peek().is_fixed_number(2) || !is_day(scanner.peek().number()) {
                return scanner.next();
            }
            let date = scanner.next().number();
            day.add(date);
        }
    }
    // The optional time.
    if !scanner.peek().is_keyword_type(Keyword::TimeSeparator) {
        if !scanner.peek().is_end() {
            return scanner.next();
        }
    } else {
        scanner.next();
        if !scanner.peek().is_fixed_number(2) || !between(scanner.peek().number(), 0, 24) {
            return Token::Invalid;
        }
        // 24:00[:00[.000]] is allowed, no other time starting with 24.
        let hour_is_24 = scanner.peek().number() == 24;
        let hour = scanner.next().number();
        time.add(hour);
        if !scanner.skip_symbol(b':') {
            return Token::Invalid;
        }
        if !scanner.peek().is_fixed_number(2) || !is_minute(scanner.peek().number()) || (hour_is_24 && scanner.peek().number() > 0) {
            return Token::Invalid;
        }
        let minute = scanner.next().number();
        time.add(minute);
        if scanner.skip_symbol(b':') {
            if !scanner.peek().is_fixed_number(2) || !is_second(scanner.peek().number()) || (hour_is_24 && scanner.peek().number() > 0) {
                return Token::Invalid;
            }
            let second = scanner.next().number();
            time.add(second);
            if scanner.skip_symbol(b'.') {
                if !scanner.peek().is_number() || (hour_is_24 && scanner.peek().number() > 0) {
                    return Token::Invalid;
                }
                // More or fewer than three digits are allowed.
                let fraction = scanner.next();
                time.add(read_milliseconds(fraction));
            }
        }
        // The optional zone: 'Z' | [-+]hh:mm
        if scanner.peek().is_keyword_z() {
            scanner.next();
            tz.set(0);
        } else if scanner.peek().is_symbol(b'+') || scanner.peek().is_symbol(b'-') {
            let sign = scanner.next();
            tz.set_sign(if sign.is_symbol(b'+') { 1 } else { -1 });
            if scanner.peek().is_fixed_number(4) {
                // hhmm
                let hour_minute = scanner.next().number();
                let hour = hour_minute / 100;
                let minute = hour_minute % 100;
                if !is_hour(hour) || !is_minute(minute) {
                    return Token::Invalid;
                }
                tz.hour = hour;
                tz.minute = minute;
            } else {
                // hh:mm
                if !scanner.peek().is_fixed_number(2) || !is_hour(scanner.peek().number()) {
                    return Token::Invalid;
                }
                tz.hour = scanner.next().number();
                if !scanner.skip_symbol(b':') {
                    return Token::Invalid;
                }
                if !scanner.peek().is_fixed_number(2) || !is_minute(scanner.peek().number()) {
                    return Token::Invalid;
                }
                tz.minute = scanner.next().number();
            }
        }
        if !scanner.peek().is_end() {
            return Token::Invalid;
        }
    }
    // An ES5 date-time: without a zone, a date alone is UTC and a date with a time is local.
    if tz.is_empty() && time.is_empty() {
        tz.set(0);
    }
    day.is_iso_date = true;
    Token::EndOfInput
}

/// `Date.parse(text)` with local times in `tz`: milliseconds since 1970, NaN when it does not parse.
pub fn date_parse(text: &str, tz: &Tz) -> f64 {
    let mut scanner = Scanner::new(text);
    let mut day = DayComposer { comp: [0; 3], index: 0, named_month: NONE, is_iso_date: false };
    let mut time = TimeComposer { comp: [0; 4], index: 0, hour_offset: NONE };
    let mut zone = TimeZoneComposer { sign: NONE, hour: NONE, minute: NONE };

    let next_unhandled = parse_es5_date_time(&mut scanner, &mut day, &mut time, &mut zone);
    if next_unhandled == Token::Invalid {
        return f64::NAN;
    }
    let mut has_read_number = !day.is_empty();
    // Anything left goes to the legacy parser.
    let mut token = next_unhandled;
    while !token.is_end() {
        if token.is_number() {
            has_read_number = true;
            let n = token.number();
            if scanner.skip_symbol(b':') {
                if scanner.skip_symbol(b':') {
                    // n + "::"
                    if !time.is_empty() {
                        return f64::NAN;
                    }
                    time.add(n);
                    time.add(0);
                } else {
                    // n + ":"
                    if !time.add(n) {
                        return f64::NAN;
                    }
                    if scanner.peek().is_symbol(b'.') {
                        scanner.next();
                    }
                }
            } else if scanner.skip_symbol(b'.') && time.is_expecting(n) {
                time.add(n);
                if !scanner.peek().is_number() {
                    return f64::NAN;
                }
                let ms = read_milliseconds(scanner.next());
                if ms < 0 {
                    return f64::NAN;
                }
                time.add_final(ms);
            } else if zone.is_expecting(n) {
                zone.minute = n;
            } else if time.is_expecting(n) {
                time.add_final(n);
                // The end, white space, "Z", "+" or "-" must follow a finished time.
                let peek = scanner.peek();
                if !peek.is_end() && peek != Token::WhiteSpace && !peek.is_keyword_z() && !peek.is_ascii_sign() {
                    return f64::NAN;
                }
            } else {
                if !day.add(n) {
                    return f64::NAN;
                }
                scanner.skip_symbol(b'-');
            }
        } else if let Token::Keyword { kind, value, .. } = token {
            // A word: a keyword or unknown.
            if kind == Keyword::AmPm && !time.is_empty() {
                time.hour_offset = value;
            } else if kind == Keyword::MonthName {
                day.named_month = value;
                scanner.skip_symbol(b'-');
            } else if kind == Keyword::TimeZoneName && has_read_number {
                zone.set(value);
            } else {
                // Garbage words are illegal if a number has been read.
                if has_read_number {
                    return f64::NAN;
                }
                // The first number has to be separated from garbage words by white space or other
                // punctuation.
                if scanner.peek().is_number() {
                    return f64::NAN;
                }
            }
        } else if token.is_ascii_sign() && (zone.is_utc() || !time.is_empty()) {
            // A UTC offset (only after UTC or a time).
            zone.set_sign(token.ascii_sign());
            // The number may be missing.
            let mut n = 0;
            let mut length = 0;
            if scanner.peek().is_number() {
                let number = scanner.next();
                length = number.length();
                n = number.number();
            }
            has_read_number = true;
            if scanner.peek().is_symbol(b':') {
                zone.hour = n;
                zone.minute = NONE;
            } else if length == 2 || length == 1 {
                // GMT-8
                zone.hour = n;
                zone.minute = 0;
            } else if length == 4 || length == 3 {
                // hhmm
                zone.hour = n / 100;
                zone.minute = n % 100;
            } else {
                // (No GMT-12345.)
                return f64::NAN;
            }
        } else if (token.is_ascii_sign() || token.is_symbol(b')')) && has_read_number {
            // An extra sign or ')' is illegal if a number has been read.
            return f64::NAN;
        }
        token = scanner.next();
    }

    let Some((year, month, date)) = day.write() else {
        return f64::NAN;
    };
    let Some([hour, minute, second, ms]) = time.write() else {
        return f64::NAN;
    };
    let Some(utc_offset) = zone.write() else {
        return f64::NAN;
    };
    let day = make_day(year as f64, month as f64, date as f64);
    let time = make_time(hour as f64, minute as f64, second as f64, ms as f64);
    let mut value = day * MS_PER_DAY + time;
    if utc_offset.is_nan() {
        if value >= -(MAX_TIME_MS + 31.0 * MS_PER_DAY) && value <= MAX_TIME_MS + 31.0 * MS_PER_DAY {
            value = local_to_utc(value, tz);
        } else {
            return f64::NAN;
        }
    } else {
        value -= utc_offset * 1000.0;
    }
    time_clip(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iso_dates() {
        let utc = Tz::UTC;
        assert_eq!(date_parse("2026-10-12T18:03:12.345Z", &utc), 1_791_828_192_345.0);
        assert_eq!(date_parse("1970-01-01", &utc), 0.0);
        assert_eq!(date_parse("2026-10-12T18:03:12+02:00", &utc), 1_791_820_992_000.0);
        assert!(date_parse("2026-13-01", &utc).is_nan());
        assert!(date_parse("", &utc).is_nan());
        assert!(date_parse("ranked", &utc).is_nan());
        let new_york: Tz = "America/New_York".parse().unwrap();
        // A date alone is UTC; a date with a time and no zone is local.
        assert_eq!(date_parse("2026-10-12", &new_york), 1_791_763_200_000.0);
        assert_eq!(date_parse("2026-10-12T00:00", &new_york), 1_791_763_200_000.0 + 4.0 * 3_600_000.0);
    }

    #[test]
    fn writes_iso_strings_and_local_fields() {
        assert_eq!(to_iso_string(1_791_828_192_345.0).as_deref(), Some("2026-10-12T18:03:12.345Z"));
        assert_eq!(to_iso_string(0.0).as_deref(), Some("1970-01-01T00:00:00.000Z"));
        assert_eq!(to_iso_string(-1.0).as_deref(), Some("1969-12-31T23:59:59.999Z"));
        assert_eq!(to_iso_string(f64::NAN), None);
        assert_eq!(to_iso_string(253_402_300_800_000.0).as_deref(), Some("+010000-01-01T00:00:00.000Z"));
        let new_york: Tz = "America/New_York".parse().unwrap();
        let at = local_date(2026.0, 9.0, 24.0, 15.0, 30.0, &new_york);
        assert_eq!(to_iso_string(at).as_deref(), Some("2026-10-24T19:30:00.000Z"));
        let f = local_fields(at, &new_york).unwrap();
        assert_eq!([f.year, f.month as i64, f.date as i64, f.hours as i64, f.minutes as i64], [2026, 9, 24, 15, 30]);
    }
}
