use crate::dates::{VIETNAM, vietnam_date_key};
use crate::error::{ApiError, ApiResult};
use time::macros::time;
use time::{Date, Month, OffsetDateTime, UtcOffset};

pub fn normalize_accounting_period_month(raw: Option<&str>, now: OffsetDateTime) -> String {
    if let Some(candidate) = raw.map(str::trim)
        && is_valid_period_month(candidate)
    {
        return candidate.to_owned();
    }
    let date_str = vietnam_date_key(now);
    date_str[..7].to_owned()
}

pub fn is_valid_period_month(value: &str) -> bool {
    if value.len() != 7 || !value.is_ascii() {
        return false;
    }
    let bytes = value.as_bytes();
    if bytes[4] != b'-' {
        return false;
    }
    let Ok(year) = value[..4].parse::<i32>() else {
        return false;
    };
    let Ok(month) = value[5..].parse::<u8>() else {
        return false;
    };
    (2020..=2100).contains(&year) && (1..=12).contains(&month)
}

pub fn month_bounds_utc(period_month: &str) -> ApiResult<(OffsetDateTime, OffsetDateTime)> {
    if !is_valid_period_month(period_month) {
        return Err(ApiError::BadRequest("Invalid period month."));
    }
    let year: i32 = period_month[..4]
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid period year."))?;
    let month_num: u8 = period_month[5..]
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid period month."))?;
    let month =
        Month::try_from(month_num).map_err(|_| ApiError::BadRequest("Invalid period month."))?;
    let start_date = Date::from_calendar_date(year, month, 1)
        .map_err(|_| ApiError::BadRequest("Invalid period month."))?;
    let (next_year, next_month_num) = if month_num == 12 {
        (year + 1, 1)
    } else {
        (year, month_num + 1)
    };
    let next_month = Month::try_from(next_month_num)
        .map_err(|_| ApiError::BadRequest("Invalid period month."))?;
    let end_date = Date::from_calendar_date(next_year, next_month, 1)
        .map_err(|_| ApiError::BadRequest("Invalid period month."))?;

    let vn = VIETNAM;
    let start = start_date
        .with_time(time!(00:00:00))
        .assume_offset(vn)
        .to_offset(UtcOffset::UTC);
    let end = end_date
        .with_time(time!(00:00:00))
        .assume_offset(vn)
        .to_offset(UtcOffset::UTC);
    Ok((start, end))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn period_month_parsing_and_vietnam_month_bounds() {
        let now = datetime!(2026-06-15 10:00:00 UTC);
        assert_eq!(
            normalize_accounting_period_month(Some("2026-03"), now),
            "2026-03"
        );
        assert_eq!(
            normalize_accounting_period_month(Some("2026-13"), now),
            "2026-06"
        );
        assert_eq!(
            normalize_accounting_period_month(Some("1999-01"), now),
            "2026-06"
        );
        assert_eq!(normalize_accounting_period_month(None, now), "2026-06");

        let (start, end) = month_bounds_utc("2026-12").unwrap();
        assert_eq!(start, datetime!(2026-11-30 17:00:00 UTC));
        assert_eq!(end, datetime!(2026-12-31 17:00:00 UTC));
    }
}
