/*!
 * Pure-standard-library date, time, and validation utilities.
 *
 * WHY THIS EXISTS:
 * Constraint C3 forbids unnecessary dependencies. Implementing Gregorian civil-date
 * conversion and input validation directly with `std::time` avoids pulling external
 * date crates while remaining deterministic and easy to audit.
 */

use std::time::{SystemTime, UNIX_EPOCH};

/**
 * Represents a calendar date and wall-clock time in UTC.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcDateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/**
 * Returns the number of whole seconds elapsed since 1970-01-01T00:00:00Z.
 *
 * WHY: Falling back to 0 prevents a panic if a misconfigured system clock is set
 * before the Unix epoch.
 */
pub fn current_unix_seconds() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_secs(),
        Err(_) => 0,
    }
}

/**
 * Returns the current UTC date and time derived from the system clock.
 */
pub fn current_utc_datetime() -> UtcDateTime {
    utc_from_unix_seconds(current_unix_seconds())
}

/**
 * Converts a Unix timestamp (seconds since 1970-01-01 UTC) into a Gregorian UTC date.
 *
 * WHY: Uses Howard Hinnant's public-domain `civil_from_days` integer algorithm,
 * which runs in O(1) constant time with zero loops and handles leap years accurately.
 */
pub fn utc_from_unix_seconds(unix_secs: u64) -> UtcDateTime {
    let days_since_epoch: i64 = (unix_secs / 86_400) as i64;
    let seconds_of_day: u64 = unix_secs % 86_400;

    let z: i64 = days_since_epoch + 719_468;
    let era: i64 = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era: u64 = (z - era * 146_097) as u64;
    let year_of_era: u64 =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let raw_year: i64 = (year_of_era as i64) + era * 400;
    let day_of_year: u64 = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month: u64 = (5 * day_of_year + 2) / 153;
    let day: u32 = (day_of_year - (153 * march_month + 2) / 5 + 1) as u32;
    let month: u32 = if march_month < 10 {
        (march_month + 3) as u32
    } else {
        (march_month - 9) as u32
    };
    let year: i32 = (raw_year + if month <= 2 { 1 } else { 0 }) as i32;

    UtcDateTime {
        year,
        month,
        day,
        hour: (seconds_of_day / 3_600) as u32,
        minute: ((seconds_of_day % 3_600) / 60) as u32,
        second: (seconds_of_day % 60) as u32,
    }
}

/**
 * Converts a Gregorian calendar date into signed days since 1970-01-01.
 *
 * WHY: Inverse of `utc_from_unix_seconds` (Howard Hinnant's `days_from_civil`),
 * used to compute reminder trigger times without external libraries.
 */
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let adjusted_year: i64 = (year as i64) - if month <= 2 { 1 } else { 0 };
    let era: i64 = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era: u64 = (adjusted_year - era * 400) as u64;
    let month_index: u64 = if month > 2 {
        (month - 3) as u64
    } else {
        (month + 9) as u64
    };
    let day_of_year: u64 = (153 * month_index + 2) / 5 + (day as u64) - 1;
    let day_of_era: u64 = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + (day_of_era as i64) - 719_468
}

/**
 * Formats a UTC date-time as ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`) for audit logs.
 */
pub fn format_iso_utc(dt: &UtcDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
    )
}

/**
 * Formats a UTC date-time as RFC 5545 iCalendar `DTSTAMP` (`YYYYMMDDTHHMMSSZ`).
 */
pub fn format_ics_utc_stamp(dt: &UtcDateTime) -> String {
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
    )
}

/**
 * Formats a UTC date-time into a filesystem-safe timestamp (`YYYYMMDD_HHMMSS`)
 * for backup and email draft filenames.
 */
pub fn format_filename_stamp(dt: &UtcDateTime) -> String {
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
    )
}

/**
 * Formats a UTC date-time according to RFC 5322 section 3.3 (`Date:` header for `.eml`).
 */
pub fn format_rfc5322_utc(dt: &UtcDateTime) -> String {
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    /* 1970-01-01 was a Thursday (index 4). Euclidean remainder handles dates before 1970 safely. */
    let days = days_from_civil(dt.year, dt.month, dt.day);
    let weekday_idx = (days + 4).rem_euclid(7) as usize;
    let month_idx = (dt.month.saturating_sub(1) as usize).min(11);

    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} +0000",
        WEEKDAYS[weekday_idx], dt.day, MONTHS[month_idx], dt.year, dt.hour, dt.minute, dt.second
    )
}

/**
 * Checks whether a Gregorian year is a leap year.
 */
fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/**
 * Parses and validates a date string in strict `YYYY-MM-DD` format.
 */
pub fn parse_valid_date(input: &str) -> Option<(i32, u32, u32)> {
    let bytes = input.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }

    let year: i32 = input[0..4].parse().ok()?;
    let month: u32 = input[5..7].parse().ok()?;
    let day: u32 = input[8..10].parse().ok()?;

    if !(1970..=2100).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }

    let max_day: u32 = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    };

    if day >= 1 && day <= max_day {
        Some((year, month, day))
    } else {
        None
    }
}

/**
 * Returns true if `input` is a valid `YYYY-MM-DD` date.
 */
pub fn is_valid_date(input: &str) -> bool {
    parse_valid_date(input).is_some()
}

/**
 * Parses and validates a 24-hour time string in strict `HH:MM` format.
 */
pub fn parse_valid_time(input: &str) -> Option<(u32, u32)> {
    let bytes = input.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return None;
    }

    let hour: u32 = input[0..2].parse().ok()?;
    let minute: u32 = input[3..5].parse().ok()?;

    if hour <= 23 && minute <= 59 {
        Some((hour, minute))
    } else {
        None
    }
}

/**
 * Returns true if `input` is a valid `HH:MM` time.
 */
pub fn is_valid_time(input: &str) -> bool {
    parse_valid_time(input).is_some()
}

/**
 * Validates a timezone identifier such as `Europe/Paris`, `Europe/Brussels`, `UTC`, or `+01:00`.
 *
 * WHY: Rejects blank values and control characters that could break RFC 5545 `TZID` parameters.
 */
pub fn is_valid_timezone(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return false;
    }

    let bytes = trimmed.as_bytes();
    let mut index: usize = 0;
    let mut all_valid = true;

    while index < bytes.len() && all_valid {
        let ch = bytes[index];
        let allowed = ch.is_ascii_alphanumeric()
            || ch == b'/'
            || ch == b'_'
            || ch == b'-'
            || ch == b'+'
            || ch == b':';
        if !allowed {
            all_valid = false;
        }
        index += 1;
    }

    all_valid
}

/**
 * Converts `YYYY-MM-DD` and `HH:MM` into RFC 5545 local format `YYYYMMDDTHHMMSS`.
 */
pub fn to_ics_local_datetime(date: &str, time: &str) -> String {
    let clean_date = date.replace('-', "");
    let clean_time = time.replace(':', "");
    format!("{}T{}00", clean_date, clean_time)
}

/**
 * Parses an RFC 5545 datetime (`YYYYMMDDTHHMMSS` or `YYYYMMDDTHHMMSSZ`) back into
 * `("YYYY-MM-DD", "HH:MM")`.
 */
pub fn parse_ics_local_datetime(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim().trim_end_matches('Z');
    let bytes = trimmed.as_bytes();
    if bytes.len() != 15 || bytes[8] != b'T' {
        return None;
    }

    let date = format!("{}-{}-{}", &trimmed[0..4], &trimmed[4..6], &trimmed[6..8]);
    let time = format!("{}:{}", &trimmed[9..11], &trimmed[11..13]);

    if is_valid_date(&date) && is_valid_time(&time) {
        Some((date, time))
    } else {
        None
    }
}

/**
 * Parses a numeric UTC offset like `+01:00` or `-05:00` into signed seconds.
 * Returns `Some(0)` for `UTC` or `Z`, and `None` for named IANA zones (e.g. `Europe/Paris`)
 * since `std` does not bundle an IANA daylight-saving database.
 */
pub fn parse_utc_offset_seconds(timezone: &str) -> Option<i64> {
    let tz = timezone.trim();
    if tz.eq_ignore_ascii_case("UTC") || tz == "Z" {
        return Some(0);
    }

    let bytes = tz.as_bytes();
    if bytes.len() == 6 && (bytes[0] == b'+' || bytes[0] == b'-') && bytes[3] == b':' {
        let sign: i64 = if bytes[0] == b'+' { 1 } else { -1 };
        let hours: i64 = tz[1..3].parse().ok()?;
        let minutes: i64 = tz[4..6].parse().ok()?;
        if hours <= 14 && minutes <= 59 {
            return Some(sign * (hours * 3_600 + minutes * 60));
        }
    }

    None
}

/**
 * Converts a date, time, and timezone into a Unix timestamp (seconds) for reminder comparison.
 *
 * WHY: Uses exact offset subtraction for `UTC` and `+/-HH:MM`; for named zones without an
 * embedded tzdata database, assumes the timestamp matches the container's UTC clock and
 * documents this clearly to the user.
 */
pub fn to_unix_seconds_for_reminder(date: &str, time: &str, timezone: &str) -> Option<i64> {
    let (year, month, day) = parse_valid_date(date)?;
    let (hour, minute) = parse_valid_time(time)?;
    let days = days_from_civil(year, month, day);
    let wall_seconds = days * 86_400 + (hour as i64) * 3_600 + (minute as i64) * 60;
    let offset = parse_utc_offset_seconds(timezone).unwrap_or(0);
    Some(wall_seconds - offset)
}
