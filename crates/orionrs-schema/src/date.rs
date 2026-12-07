//! JS dates: `new Date(number)`, `new Date(string)` for the ISO formats, `String(date)` and
//! `toISOString()`, in UTC like a Node process with `TZ=UTC`.

use bson::DateTime;

use crate::js::trim;

/// The largest time value a JS `Date` holds (±100,000,000 days).
const MAX_TIME: f64 = 8.64e15;
const DAY_MS: i64 = 86_400_000;

/// `new Date(number)`, or `None` for an invalid date.
#[expect(clippy::cast_possible_truncation, reason = "the time value is checked to fit")]
pub(crate) fn from_number(value: f64) -> Option<DateTime> {
    (value.is_finite() && value.abs() <= MAX_TIME).then(|| DateTime::from_millis(value.trunc() as i64))
}

/// `new Date(string)` for the ISO formats (`2020-01-01`, `2020-01-01T10:00:00.000Z`, with an
/// offset or a space instead of `T`). Times without an offset are UTC, as in a Node process with
/// `TZ=UTC`. `None` for anything else, which JS may parse with its legacy formats.
pub(crate) fn parse(value: &str) -> Option<DateTime> {
    let mut parser = Parser(trim(value).as_bytes());
    let year = parser.year()?;
    let (mut month, mut day) = (1, 1);
    if parser.eat(b'-') {
        month = parser.digits(2)?;
        if parser.eat(b'-') {
            day = parser.digits(2)?;
        }
    }
    // Like V8, days up to 31 roll over into the next month (`2020-02-30` is March 1st).
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut time = 0;
    let mut offset = 0;
    if parser.eat(b'T') || parser.eat(b't') || parser.eat(b' ') {
        let hours = parser.digits(2)?;
        parser.expect(b':')?;
        let minutes = parser.digits(2)?;
        let seconds = if parser.eat(b':') { parser.digits(2)? } else { 0 };
        let millis = if parser.eat(b'.') { parser.fraction()? } else { 0 };
        let end_of_day = hours == 24 && minutes == 0 && seconds == 0 && millis == 0;
        if (hours > 23 && !end_of_day) || minutes > 59 || seconds > 59 {
            return None;
        }
        time = ((hours * 60 + minutes) * 60 + seconds) * 1000 + millis;
        offset = parser.offset()?;
    }
    if !parser.0.is_empty() {
        return None;
    }
    let millis = (days_from_civil(year, month, 1) + day - 1) * DAY_MS + time - offset;
    #[expect(clippy::cast_precision_loss, reason = "compared against the JS range")]
    let in_range = (millis as f64).abs() <= MAX_TIME;
    in_range.then(|| DateTime::from_millis(millis))
}

struct Parser<'a>(&'a [u8]);

impl Parser<'_> {
    fn eat(&mut self, byte: u8) -> bool {
        let found = self.0.first() == Some(&byte);
        if found {
            self.0 = &self.0[1..];
        }
        found
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        self.eat(byte).then_some(())
    }

    fn digits(&mut self, count: usize) -> Option<i64> {
        let digits = self.0.get(..count)?;
        if !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.0 = &self.0[count..];
        Some(digits.iter().fold(0, |total, digit| total * 10 + i64::from(digit - b'0')))
    }

    /// `2020` or `+002020` / `-000001` (`-000000` is invalid).
    fn year(&mut self) -> Option<i64> {
        if self.eat(b'+') {
            return self.digits(6);
        }
        if self.eat(b'-') {
            return self.digits(6).filter(|year| *year != 0).map(|year| -year);
        }
        self.digits(4)
    }

    /// Milliseconds from one or more digits; digits after the third are ignored.
    fn fraction(&mut self) -> Option<i64> {
        let length = self.0.iter().take_while(|byte| byte.is_ascii_digit()).count();
        if length == 0 {
            return None;
        }
        let millis = self.0[..length.min(3)].iter().fold(0, |total, digit| total * 10 + i64::from(digit - b'0'));
        self.0 = &self.0[length..];
        Some(millis * [100, 10, 1][length.min(3) - 1])
    }

    /// `Z`, `+03:00`, `-0300` or nothing (UTC), in milliseconds.
    fn offset(&mut self) -> Option<i64> {
        if self.eat(b'Z') || self.eat(b'z') || self.0.is_empty() {
            return Some(0);
        }
        let sign = if self.eat(b'+') { 1 } else if self.eat(b'-') { -1 } else { return None };
        let hours = self.digits(2)?;
        self.eat(b':');
        let minutes = self.digits(2)?;
        (hours <= 23 && minutes <= 59).then_some(sign * (hours * 60 + minutes) * 60_000)
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// `(year, month, day)` of a day since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

struct Parts {
    year: i64,
    month: i64,
    day: i64,
    weekday: i64,
    hours: i64,
    minutes: i64,
    seconds: i64,
    millis: i64,
}

fn parts(millis: i64) -> Parts {
    let days = millis.div_euclid(DAY_MS);
    let time = millis.rem_euclid(DAY_MS);
    let (year, month, day) = civil_from_days(days);
    Parts { year, month, day, weekday: (days + 4).rem_euclid(7), hours: time / 3_600_000, minutes: time / 60_000 % 60, seconds: time / 1000 % 60, millis: time % 1000 }
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `String(date)` in UTC: `Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)`.
pub(crate) fn to_string(millis: i64) -> String {
    let Parts { year, month, day, weekday, hours, minutes, seconds, .. } = parts(millis);
    let year = if year < 0 { format!("-{:04}", -year) } else { format!("{year:04}") };
    let weekday = WEEKDAYS[usize::try_from(weekday).unwrap_or(0)];
    let month = MONTHS[usize::try_from(month - 1).unwrap_or(0)];
    format!("{weekday} {month} {day:02} {year} {hours:02}:{minutes:02}:{seconds:02} GMT+0000 (Coordinated Universal Time)")
}

/// `date.toISOString()`: `2020-01-01T00:00:00.000Z`, with `+YYYYYY` / `-YYYYYY` years outside
/// 0–9999.
pub(crate) fn to_iso(millis: i64) -> String {
    let Parts { year, month, day, hours, minutes, seconds, millis, .. } = parts(millis);
    let year = match year {
        0..=9999 => format!("{year:04}"),
        year if year < 0 => format!("-{:06}", -year),
        year => format!("+{year:06}"),
    };
    format!("{year}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}.{millis:03}Z")
}
