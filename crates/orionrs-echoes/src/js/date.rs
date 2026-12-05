//! `Date.prototype.toISOString` and its inverse, for `new Date("…")`.

const MS_PER_DAY: i64 = 86_400_000;

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `new Date(ms).toISOString()`.
pub fn to_iso_string(ms: i64) -> String {
    let (year, month, day) = civil_from_days(ms.div_euclid(MS_PER_DAY));
    let time = ms.rem_euclid(MS_PER_DAY);
    let year = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:06}", -year)
    } else {
        format!("+{year:06}")
    };
    format!(
        "{year}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        time / 3_600_000,
        time / 60_000 % 60,
        time / 1000 % 60,
        time % 1000
    )
}

fn number(value: &str) -> Option<i64> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

/// Parses `toISOString` output (`2026-01-02T03:04:05.006Z`, `+275760-…`, `-000001-…`).
pub fn parse_iso_string(value: &str) -> Option<i64> {
    let (sign, rest) = match value.as_bytes().first()? {
        b'+' => (1, &value[1..]),
        b'-' => (-1, &value[1..]),
        _ => (1, value),
    };
    let rest = rest.strip_suffix('Z')?;
    let (date, time) = rest.split_once('T')?;
    let mut date_parts = date.splitn(3, '-');
    let year = sign * number(date_parts.next()?)?;
    // The range of a JS Date; larger years would overflow the milliseconds.
    if year.abs() > 275_760 {
        return None;
    }
    let month = number(date_parts.next()?)?;
    let day = number(date_parts.next()?)?;
    let (clock, millis) = time.split_once('.').unwrap_or((time, "0"));
    let mut clock_parts = clock.splitn(3, ':');
    let hours = number(clock_parts.next()?)?;
    let minutes = number(clock_parts.next()?)?;
    let seconds = number(clock_parts.next().unwrap_or("0"))?;
    if millis.is_empty() || !millis.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let millis = number(&format!("{millis:0<3}")[..3])?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hours > 24 || minutes > 59 || seconds > 59 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let millis = days * MS_PER_DAY + hours * 3_600_000 + minutes * 60_000 + seconds * 1000 + millis;
    // A JS Date holds at most ±8.64e15 ms; beyond that Node reads it as an invalid date.
    (millis.abs() <= 8_640_000_000_000_000).then_some(millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_dates_outside_the_js_range() {
        assert_eq!(parse_iso_string("+275760-09-13T00:00:00.000Z"), Some(8_640_000_000_000_000));
        assert_eq!(parse_iso_string("+275760-09-13T00:00:00.001Z"), None);
        assert_eq!(parse_iso_string("-271821-04-20T00:00:00.000Z"), Some(-8_640_000_000_000_000));
        assert_eq!(parse_iso_string("-271821-04-19T23:59:59.999Z"), None);
        assert_eq!(parse_iso_string("-271822-12-31T00:00:00.000Z"), None);
    }

    #[test]
    fn formats_like_to_iso_string() {
        assert_eq!(to_iso_string(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(to_iso_string(1_785_844_800_000), "2026-08-04T12:00:00.000Z");
        assert_eq!(to_iso_string(-1), "1969-12-31T23:59:59.999Z");
        assert_eq!(to_iso_string(8_640_000_000_000_000), "+275760-09-13T00:00:00.000Z");
        assert_eq!(to_iso_string(-62_198_755_200_000), "-000001-01-01T00:00:00.000Z");
    }

    #[test]
    fn parses_its_output() {
        for ms in [0, -1, 1_785_844_800_123, 951_782_400_000, 8_640_000_000_000_000, -62_198_755_200_000] {
            assert_eq!(parse_iso_string(&to_iso_string(ms)), Some(ms), "{ms}");
        }
        assert_eq!(parse_iso_string("nope"), None);
        assert_eq!(parse_iso_string("2026-01-02T03:04:05.ñZ"), None);
        assert_eq!(parse_iso_string("2026-01-02T03:04:05.1ññZ"), None);
    }
}
