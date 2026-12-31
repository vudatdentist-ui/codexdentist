//! Dates as clinics read them: stored in UTC, entered and shown in Vietnam time.

use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use time::format_description::well_known::Rfc3339;
use time::macros::{offset, time};
use time::{Date, Month, OffsetDateTime, Time, UtcOffset};

pub const VIETNAM: UtcOffset = offset!(+7);

/// The format browsers produce and expect, always with milliseconds.
pub fn iso_utc(dt: OffsetDateTime) -> String {
    let utc = dt.to_offset(UtcOffset::UTC);
    format!(
        "{}T{:02}:{:02}:{:02}.{:03}Z",
        date_key(utc.date()),
        utc.hour(),
        utc.minute(),
        utc.second(),
        utc.millisecond()
    )
}

/// `2026-01-05`
pub fn date_key(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

/// The value of a date input. Dates are stored as midnight in Vietnam, which is still
/// the day before in UTC.
pub fn vietnam_date_key(dt: OffsetDateTime) -> String {
    date_key(dt.to_offset(VIETNAM).date())
}

/// `08:05`
pub fn vietnam_time(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(VIETNAM);
    format!("{:02}:{:02}", local.hour(), local.minute())
}

/// `5/1/26`
pub fn vietnam_date_short(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(VIETNAM);
    format!(
        "{}/{}/{:02}",
        local.day(),
        u8::from(local.month()),
        local.year().rem_euclid(100)
    )
}

/// `08:05 5/1/26`
pub fn vietnam_datetime_short(dt: OffsetDateTime) -> String {
    format!("{} {}", vietnam_time(dt), vietnam_date_short(dt))
}

/// `05/01/2026`
pub fn vietnam_date(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(VIETNAM);
    format!(
        "{:02}/{:02}/{:04}",
        local.day(),
        u8::from(local.month()),
        local.year()
    )
}

/// `08:05 05/01/2026`
pub fn vietnam_datetime(dt: OffsetDateTime) -> String {
    format!("{} {}", vietnam_time(dt), vietnam_date(dt))
}

/// `5 Jan 2026, 08:05`
pub fn vietnam_datetime_english(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(VIETNAM);
    format!(
        "{} {} {:04}, {}",
        local.day(),
        english_month(local.month()),
        local.year(),
        vietnam_time(dt)
    )
}

/// Short month names as British English writes them.
pub fn english_month(month: Month) -> &'static str {
    match month {
        Month::January => "Jan",
        Month::February => "Feb",
        Month::March => "Mar",
        Month::April => "Apr",
        Month::May => "May",
        Month::June => "Jun",
        Month::July => "Jul",
        Month::August => "Aug",
        Month::September => "Sept",
        Month::October => "Oct",
        Month::November => "Nov",
        Month::December => "Dec",
    }
}

/// Reads `2026-01-05`, and nothing else.
pub fn parse_date(raw: &str) -> Option<Date> {
    let bytes = raw.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        });
    if !shaped {
        return None;
    }
    let month = Month::try_from(raw[5..7].parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(raw[..4].parse().ok()?, month, raw[8..].parse().ok()?).ok()
}

/// A day that may be left out, as the moment it starts.
pub fn optional_day(raw: Option<&str>, invalid: &'static str) -> ApiResult<Option<OffsetDateTime>> {
    non_empty(raw)
        .map(|day| {
            parse_date(day)
                .map(start_of_day)
                .ok_or(ApiError::BadRequest(invalid))
        })
        .transpose()
}

/// The end of a day, or `fallback` when none was chosen.
pub fn end_of_day_or(
    raw: Option<&str>,
    fallback: OffsetDateTime,
    invalid: &'static str,
) -> ApiResult<OffsetDateTime> {
    non_empty(raw).map_or(Ok(fallback), |day| {
        parse_date(day)
            .map(end_of_day)
            .ok_or(ApiError::BadRequest(invalid))
    })
}

/// A full timestamp, or a day as the moment it starts.
pub fn optional_timestamp(
    raw: Option<&str>,
    invalid: &'static str,
) -> ApiResult<Option<OffsetDateTime>> {
    match non_empty(raw).map(|text| OffsetDateTime::parse(text, &Rfc3339)) {
        Some(Ok(moment)) => Ok(Some(moment)),
        _ => optional_day(raw, invalid),
    }
}

/// `08:05`
pub fn parse_clock_time(raw: &str) -> Option<Time> {
    let (hour, minute) = raw.split_once(':')?;
    let two_digits = |part: &str| {
        (part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    Time::from_hms(two_digits(hour)?, two_digits(minute)?, 0).ok()
}

/// The first moment of a day in Vietnam.
pub fn start_of_day(date: Date) -> OffsetDateTime {
    date.with_time(time!(00:00:00)).assume_offset(VIETNAM)
}

/// 23:59 on a day in Vietnam, the moment due dates and leave end.
pub fn end_of_day(date: Date) -> OffsetDateTime {
    date.with_time(time!(23:59:00)).assume_offset(VIETNAM)
}

pub fn start_of_today(now: OffsetDateTime) -> OffsetDateTime {
    start_of_day(now.to_offset(VIETNAM).date())
}

/// The calendar year in Vietnam: a document made in the first hours of January belongs to the new year.
pub fn vietnam_year(now: OffsetDateTime) -> i32 {
    now.to_offset(VIETNAM).year()
}

/// Whole years on the calendar in Vietnam, where birthdays are entered.
pub fn age_in_years(born: OffsetDateTime, now: OffsetDateTime) -> u32 {
    let born = born.to_offset(VIETNAM);
    let now = now.to_offset(VIETNAM);
    let had_birthday = (u8::from(now.month()), now.day()) >= (u8::from(born.month()), born.day());
    let years = now.year() - born.year() - i32::from(!had_birthday);
    u32::try_from(years).unwrap_or(0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::money::format_vnd;
    use time::macros::{date, datetime};

    #[test]
    fn one_moment_reads_the_same_everywhere() {
        let dt = datetime!(2026-09-04 18:05:09.120 UTC);
        assert_eq!(iso_utc(dt), "2026-09-04T18:05:09.120Z");
        assert_eq!(iso_utc(dt.to_offset(VIETNAM)), "2026-09-04T18:05:09.120Z");
        assert_eq!(vietnam_date_key(dt), "2026-09-05");
        assert_eq!(vietnam_time(dt), "01:05");
        assert_eq!(vietnam_date_short(dt), "5/9/26");
        assert_eq!(vietnam_datetime_short(dt), "01:05 5/9/26");
        assert_eq!(vietnam_date(dt), "05/09/2026");
        assert_eq!(vietnam_datetime(dt), "01:05 05/09/2026");
        assert_eq!(vietnam_datetime_english(dt), "5 Sept 2026, 01:05");
    }

    #[test]
    fn only_real_calendar_days_are_read() {
        assert_eq!(parse_date("2028-02-29"), Some(date!(2028 - 02 - 29)));
        for raw in [
            "2026-02-29",
            "2026-13-01",
            "2026-1-05",
            "2026-+1-05",
            "26-01-05",
            "2026/01/05",
            "2026-01-05T00:00",
            "",
            "không",
        ] {
            assert_eq!(parse_date(raw), None, "{raw}");
        }
        let day = date!(2026 - 01 - 05);
        assert_eq!(start_of_day(day), datetime!(2026-01-04 17:00 UTC));
        assert_eq!(end_of_day(day), datetime!(2026-01-05 16:59 UTC));
        assert_eq!(
            start_of_today(datetime!(2026-01-04 17:00 UTC)),
            start_of_day(day)
        );
        assert_eq!(
            start_of_today(datetime!(2026-01-04 16:59 UTC)),
            datetime!(2026-01-03 17:00 UTC)
        );
    }

    #[test]
    fn moments_may_be_left_out_but_not_misread() {
        let day = Some(start_of_day(date!(2026 - 01 - 05)));
        assert_eq!(optional_day(Some(" 2026-01-05 "), "bad").unwrap(), day);
        assert_eq!(optional_day(Some("  "), "bad").unwrap(), None);
        assert!(optional_day(Some("05/01/2026"), "bad").is_err());
        assert_eq!(optional_timestamp(Some("2026-01-05"), "bad").unwrap(), day);
        assert_eq!(
            optional_timestamp(Some("2026-01-04T17:00:00.000Z"), "bad").unwrap(),
            day
        );
        assert!(optional_timestamp(Some("soon"), "bad").is_err());
        let now = datetime!(2026-01-01 00:00 UTC);
        assert_eq!(end_of_day_or(None, now, "bad").unwrap(), now);
        assert_eq!(
            end_of_day_or(Some("2026-01-05"), now, "bad").unwrap(),
            datetime!(2026-01-05 16:59 UTC)
        );
        assert!(end_of_day_or(Some("2026-02-30"), now, "bad").is_err());
        assert_eq!(parse_clock_time("08:05"), Some(time!(08:05)));
        for raw in ["8:05", "24:00", "08:60", "08:05:00", "+8:05", ""] {
            assert_eq!(parse_clock_time(raw), None, "{raw}");
        }
    }

    #[test]
    fn a_birthday_counts_from_midnight_in_vietnam() {
        let born = start_of_day(date!(1990 - 05 - 10));
        assert_eq!(age_in_years(born, datetime!(2026-05-09 16:59 UTC)), 35);
        assert_eq!(age_in_years(born, datetime!(2026-05-09 17:00 UTC)), 36);
        assert_eq!(age_in_years(born, datetime!(1980-01-01 00:00 UTC)), 0);
    }

    #[test]
    fn the_new_year_starts_at_midnight_in_vietnam() {
        assert_eq!(vietnam_year(datetime!(2026-12-31 16:59 UTC)), 2026);
        assert_eq!(vietnam_year(datetime!(2026-12-31 17:00 UTC)), 2027);
    }

    #[test]
    fn dates_are_vietnam_dates_and_moments_are_utc() {
        let dt = datetime!(2026-01-05 01:05:00 UTC);
        assert_eq!(vietnam_date_short(dt), "5/1/26");
        assert_eq!(vietnam_datetime_short(dt), "08:05 5/1/26");
        assert_eq!(vietnam_date_key(dt), "2026-01-05");
        assert_eq!(iso_utc(dt), "2026-01-05T01:05:00.000Z");

        // Midnight on 1 January in Vietnam: a date input must show that day, not the UTC one.
        let boundary = datetime!(2026-12-31 17:00:00 UTC);
        assert_eq!(vietnam_date_short(boundary), "1/1/27");
        assert_eq!(vietnam_datetime_short(boundary), "00:00 1/1/27");
        assert_eq!(vietnam_date_key(boundary), "2027-01-01");
        assert_eq!(iso_utc(boundary), "2026-12-31T17:00:00.000Z");
    }

    #[test]
    fn formats_vietnam_dates_matching_node_intl() {
        let dt = datetime!(2026-04-05 02:07:00 UTC);
        assert_eq!(vietnam_date_key(dt), "2026-04-05");
        assert_eq!(vietnam_datetime_english(dt), "5 Apr 2026, 09:07");
        assert_eq!(iso_utc(dt), "2026-04-05T02:07:00.000Z");

        let sept = datetime!(2026-09-05 02:07:00 UTC);
        assert_eq!(vietnam_datetime_english(sept), "5 Sept 2026, 09:07");
    }

    #[test]
    fn formats_vietnam_short_dates_and_vnd_matching_node() {
        let dt = datetime!(2026-04-05 02:07:00 UTC);
        assert_eq!(vietnam_date_short(dt), "5/4/26");
        assert_eq!(vietnam_datetime_short(dt), "09:07 5/4/26");
        assert_eq!(format_vnd(12_345_678.0), "12.345.678\u{00a0}₫");
    }

    #[test]
    fn date_and_time_formatters_match_node_intl() {
        let jan = datetime!(2026-01-05 01:05:00 UTC);
        assert_eq!(vietnam_date_key(jan), "2026-01-05");
        assert_eq!(vietnam_datetime_english(jan), "5 Jan 2026, 08:05");
        assert_eq!(vietnam_datetime_short(jan), "08:05 5/1/26");
        assert_eq!(iso_utc(jan), "2026-01-05T01:05:00.000Z");

        let sept = datetime!(2026-09-15 14:30:00 UTC);
        assert_eq!(vietnam_datetime_english(sept), "15 Sept 2026, 21:30");
        assert_eq!(vietnam_datetime_short(sept), "21:30 15/9/26");

        let year_2005 = datetime!(2005-03-04 00:05:00 UTC);
        assert_eq!(vietnam_datetime_short(year_2005), "07:05 4/3/05");

        let rollover = datetime!(2026-12-31 17:00:00 UTC);
        assert_eq!(vietnam_date_key(rollover), "2027-01-01");
        assert_eq!(vietnam_datetime_english(rollover), "1 Jan 2027, 00:00");
        assert_eq!(vietnam_datetime_short(rollover), "00:00 1/1/27");
    }
}
