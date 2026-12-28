use crate::error::{ApiError, ApiResult};
use crate::input::{FlexibleNumber, MAX_DECIMAL, MAX_ID_LEN, round_2};

pub(super) const MAX_WORKDAYS: i32 = 31;

pub(super) fn normalize_scope_clinic_id(value: Option<&str>) -> ApiResult<Option<String>> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        return Ok(None);
    }
    if trimmed.len() > MAX_ID_LEN {
        return Err(ApiError::BadRequest("clinicId is too long."));
    }
    Ok(Some(trimmed.to_owned()))
}

pub(super) fn parse_optional_positive_i32(value: Option<&FlexibleNumber>) -> Option<i32> {
    match value? {
        FlexibleNumber::Number(number) => positive_i32(*number),
        FlexibleNumber::String(raw) => parse_positive_i32_str(raw),
    }
}

pub(super) fn parse_positive_i32_str(raw: &str) -> Option<i32> {
    positive_i32(raw.trim().parse().ok()?)
}

/// Whole days, at least one for anything above zero.
fn positive_i32(number: f64) -> Option<i32> {
    if !number.is_finite() || number <= 0.0 {
        return None;
    }
    let floored = number.floor().min(f64::from(i32::MAX));
    #[allow(clippy::cast_possible_truncation)]
    Some((floored as i32).max(1))
}

/// Out of range reads as the nearest end; empty text means "not given".
pub(super) fn parse_optional_percentage(value: Option<&FlexibleNumber>) -> Option<f64> {
    match value? {
        FlexibleNumber::Number(number) => Some(clamp_percentage(*number)),
        FlexibleNumber::String(raw) => parse_percentage_str(raw),
    }
}

fn clamp_percentage(number: f64) -> f64 {
    if !number.is_finite() || number < 0.0 {
        return 0.0;
    }
    round_2(number.min(100.0))
}

pub(super) fn parse_percentage_str(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.replace(',', ".").parse().ok().map(clamp_percentage)
}

pub(super) fn parse_optional_money(value: Option<&FlexibleNumber>) -> ApiResult<Option<f64>> {
    match value {
        None => Ok(None),
        Some(FlexibleNumber::Number(number)) if number.is_finite() && *number <= MAX_DECIMAL => {
            Ok(Some(round_2(*number)))
        }
        Some(FlexibleNumber::Number(_)) => Err(ApiError::BadRequest("Invalid monetary amount.")),
        Some(FlexibleNumber::String(raw)) => parse_money_str(raw),
    }
}

pub(super) fn parse_money_str(raw: &str) -> ApiResult<Option<f64>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let compact: String = trimmed
        .chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '₫')
        .collect();
    let normalized = if compact.contains('.') && compact.contains(',') {
        compact.replace(',', "")
    } else if compact.contains(',') && !compact.contains('.') {
        let parts: Vec<&str> = compact.split(',').collect();
        if parts.len() == 2 && parts[1].len() <= 2 {
            compact.replace(',', ".")
        } else {
            compact.replace(',', "")
        }
    } else if compact.matches('.').count() > 1
        || compact
            .split_once('.')
            .is_some_and(|(_, tail)| tail.len() == 3)
    {
        // "500.000" is how five hundred thousand is written here.
        compact.replace('.', "")
    } else {
        compact
    };

    let parsed = normalized
        .parse::<f64>()
        .map_err(|_| ApiError::BadRequest("Invalid numeric value."))?;
    if !parsed.is_finite() || parsed > MAX_DECIMAL {
        return Err(ApiError::BadRequest("Numeric value out of range."));
    }
    Ok(Some(round_2(parsed)))
}
