//! (launcher/src/replays/database_replay_provider/infer_start_time.ts)
//!
//! A game's start time: the replay's own, else the time in the file's name
//! (`Game_20261012T211400.brep`, local time), else when the file was made.

use chrono_tz::Tz;

use ppo_common::js_date::{self, make_day, make_time, time_clip, MS_PER_DAY};

/// `toISOString()` of a date that is not one: "RangeError: Invalid time value". A start time that
/// is no date, a name with a time that does not exist (`20261301T000000`), a file time that is no
/// date: the original throws at each, before it looks at the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidTimeValue;

impl InvalidTimeValue {
    pub const NAME: &'static str = "RangeError";
    pub const MESSAGE: &'static str = "Invalid time value";
}

impl std::fmt::Display for InvalidTimeValue {
    /// `String(err)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", Self::NAME, Self::MESSAGE)
    }
}

impl std::error::Error for InvalidTimeValue {}

/// `infer_start_time_in` in the system's time zone, now.
pub fn infer_start_time(
    game_start_at: Option<&str>,
    file_name: &str,
    file_birth_time: Option<&str>,
) -> Result<Option<String>, InvalidTimeValue> {
    infer_start_time_in(game_start_at, file_name, file_birth_time, &js_date::local_zone(), ppo_common::js::date_now())
}

/// `now` is `new Date()`, the date date-fns starts from: every field of it is replaced.
pub fn infer_start_time_in(
    game_start_at: Option<&str>,
    file_name: &str,
    file_birth_time: Option<&str>,
    tz: &Tz,
    now: f64,
) -> Result<Option<String>, InvalidTimeValue> {
    if let Some(start_at) = convert_to_date_and_time(game_start_at, tz) {
        return to_iso_string(start_at).map(Some);
    }

    if let Some(start_at) = infer_date_from_filename(file_name, tz, now) {
        return to_iso_string(start_at).map(Some);
    }

    match convert_to_date_and_time(file_birth_time, tz) {
        Some(start_at) => to_iso_string(start_at).map(Some),
        None => Ok(None),
    }
}

fn to_iso_string(ms: f64) -> Result<String, InvalidTimeValue> {
    js_date::to_iso_string(ms).ok_or(InvalidTimeValue)
}

/// `new Date(dateTimeString)`: its time, NaN for a text that is no date.
fn convert_to_date_and_time(date_time_string: Option<&str>, tz: &Tz) -> Option<f64> {
    date_time_string.map(|text| js_date::date_parse(text, tz))
}

/// The first `\d{8}T\d{6}` of the name, read as date-fns' `parse(text, "yyyyMMdd'T'HHmmss", new Date())`.
fn infer_date_from_filename(file_name: &str, tz: &Tz, now: f64) -> Option<f64> {
    let bytes = file_name.as_bytes();
    let is_stamp = |at: usize| {
        bytes.len() >= at + 15
            && bytes[at..at + 8].iter().all(u8::is_ascii_digit)
            && bytes[at + 8] == b'T'
            && bytes[at + 9..at + 15].iter().all(u8::is_ascii_digit)
    };
    let at = (0..bytes.len()).find(|at| is_stamp(*at))?;
    let number = |from: usize, to: usize| -> f64 {
        bytes[at + from..at + to].iter().fold(0.0, |n, digit| n * 10.0 + (digit - b'0') as f64)
    };
    Some(parse_stamp(
        [number(0, 4), number(4, 6), number(6, 8), number(9, 11), number(11, 13), number(13, 15)],
        tz,
        now,
    ))
}

/// A `Date`'s local setters, as far as date-fns' parsers call them.
struct LocalDate<'a> {
    ms: f64,
    tz: &'a Tz,
}

impl LocalDate<'_> {
    fn fields(&self) -> js_date::Fields {
        js_date::local_fields(self.ms, self.tz).expect("a valid date")
    }

    fn set(&mut self, day: f64, time: f64) {
        self.ms = time_clip(js_date::local_to_utc(day * MS_PER_DAY + time, self.tz));
    }

    fn time_in_day(&self) -> f64 {
        let f = self.fields();
        make_time(f.hours as f64, f.minutes as f64, f.seconds as f64, f.milliseconds as f64)
    }

    fn set_full_year(&mut self, year: f64, month: f64, date: f64) {
        let time = self.time_in_day();
        self.set(make_day(year, month, date), time);
    }

    fn set_month(&mut self, month: f64, date: f64) {
        let (f, time) = (self.fields(), self.time_in_day());
        self.set(make_day(f.year as f64, month, date), time);
    }

    fn set_date(&mut self, date: f64) {
        let (f, time) = (self.fields(), self.time_in_day());
        self.set(make_day(f.year as f64, f.month as f64, date), time);
    }

    fn set_hours(&mut self, hours: f64, minutes: f64, seconds: f64, ms: f64) {
        let f = self.fields();
        self.set(make_day(f.year as f64, f.month as f64, f.date as f64), make_time(hours, minutes, seconds, ms));
    }

    fn set_minutes(&mut self, minutes: f64, seconds: f64, ms: f64) {
        let f = self.fields();
        self.set_hours(f.hours as f64, minutes, seconds, ms);
    }

    fn set_seconds(&mut self, seconds: f64, ms: f64) {
        let f = self.fields();
        self.set_hours(f.hours as f64, f.minutes as f64, seconds, ms);
    }
}

const DAYS_IN_MONTH: [f64; 12] = [31.0, 28.0, 31.0, 30.0, 31.0, 30.0, 31.0, 31.0, 30.0, 31.0, 30.0, 31.0];
const DAYS_IN_MONTH_LEAP_YEAR: [f64; 12] = [31.0, 29.0, 31.0, 30.0, 31.0, 30.0, 31.0, 31.0, 30.0, 31.0, 30.0, 31.0];

/// date-fns 4.1.0 `parse` for the tokens `yyyy MM dd HH mm ss`: each field is checked and set in
/// turn on a local date (the year first, the seconds last), each setter through the system's time
/// zone; a field out of its range is an Invalid Date (NaN).
fn parse_stamp([year, month, day, hours, minutes, seconds]: [f64; 6], tz: &Tz, now: f64) -> f64 {
    let mut date = LocalDate { ms: now, tz };
    if js_date::local_fields(now, tz).is_none() {
        return f64::NAN;
    }
    // YearParser
    if !(year > 0.0) {
        return f64::NAN;
    }
    date.set_full_year(year, 0.0, 1.0);
    date.set_hours(0.0, 0.0, 0.0, 0.0);
    // MonthParser (the value is the month from 0)
    let month = month - 1.0;
    if !(0.0..=11.0).contains(&month) {
        return f64::NAN;
    }
    date.set_month(month, 1.0);
    date.set_hours(0.0, 0.0, 0.0, 0.0);
    // DateParser
    let f = date.fields();
    let is_leap_year = f.year % 400 == 0 || (f.year % 4 == 0 && f.year % 100 != 0);
    let days = if is_leap_year { DAYS_IN_MONTH_LEAP_YEAR } else { DAYS_IN_MONTH }[f.month as usize];
    if !(day >= 1.0 && day <= days) {
        return f64::NAN;
    }
    date.set_date(day);
    date.set_hours(0.0, 0.0, 0.0, 0.0);
    // Hour0to23Parser
    if !(0.0..=23.0).contains(&hours) {
        return f64::NAN;
    }
    date.set_hours(hours, 0.0, 0.0, 0.0);
    // MinuteParser
    if !(0.0..=59.0).contains(&minutes) {
        return f64::NAN;
    }
    date.set_minutes(minutes, 0.0, 0.0);
    // SecondParser
    if !(0.0..=59.0).contains(&seconds) {
        return f64::NAN;
    }
    date.set_seconds(seconds, 0.0);
    date.ms
}
