//! What forms send: text to trim and bound, switches and numbers that may arrive as text.

use crate::error::{ApiError, ApiResult};
use serde::Deserialize;

/// The most characters each kind of field keeps.
pub const MAX_ARTICLE_LEN: usize = 10_000;
pub const MAX_CODE_LEN: usize = 64;
pub const MAX_DESCRIPTION_LEN: usize = 1000;
pub const MAX_EMAIL_LEN: usize = 254;
pub const MAX_ID_LEN: usize = 128;
pub const MAX_NAME_LEN: usize = 200;
pub const MAX_NOTE_LEN: usize = 2000;
pub const MAX_PHONE_LEN: usize = 64;
pub const MAX_TEXT_LEN: usize = 500;
pub const MAX_TITLE_LEN: usize = 300;
pub const MAX_URL_LEN: usize = 2000;

/// Trimmed text that must be there. Lengths count characters, not bytes, so
/// Vietnamese names get the same room as any other.
pub fn required_text(raw: &str, max_chars: usize, missing: &'static str) -> ApiResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(missing));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest("Input field exceeds maximum length."));
    }
    Ok(trimmed.to_owned())
}

pub fn optional_text(
    raw: Option<&str>,
    max_chars: usize,
    too_long: &'static str,
) -> ApiResult<Option<String>> {
    match non_empty(raw) {
        Some(value) if value.chars().count() > max_chars => Err(ApiError::BadRequest(too_long)),
        value => Ok(value.map(str::to_owned)),
    }
}

/// Trimmed, or nothing when only spaces were sent.
pub fn non_empty(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|value| !value.is_empty())
}

/// The plain Latin letter under a Vietnamese one, in lower case; any other character as is.
pub fn fold_vietnamese_char(ch: char) -> char {
    match ch {
        'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ'
        | 'ẫ' | 'ậ' | 'À' | 'Á' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'Â'
        | 'Ầ' | 'Ấ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
        'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' | 'È' | 'É' | 'Ẻ' | 'Ẽ'
        | 'Ẹ' | 'Ê' | 'Ề' | 'Ế' | 'Ể' | 'Ễ' | 'Ệ' => 'e',
        'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'Ì' | 'Í' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
        'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở'
        | 'ỡ' | 'ợ' | 'Ò' | 'Ó' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ồ' | 'Ố' | 'Ổ' | 'Ỗ' | 'Ộ' | 'Ơ'
        | 'Ờ' | 'Ớ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
        'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' | 'Ù' | 'Ú' | 'Ủ' | 'Ũ'
        | 'Ụ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ử' | 'Ữ' | 'Ự' => 'u',
        'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ỳ' | 'Ý' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'y',
        'đ' | 'Đ' => 'd',
        other => other,
    }
}
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleBool {
    Bool(bool),
    String(String),
}

impl FlexibleBool {
    pub fn as_bool(&self) -> bool {
        match self {
            Self::Bool(value) => *value,
            Self::String(raw) => is_on(raw),
        }
    }
}

/// A checkbox that was not ticked is not sent at all.
pub fn is_ticked(value: Option<&FlexibleBool>) -> bool {
    value.is_some_and(FlexibleBool::as_bool)
}

pub fn is_on(raw: &str) -> bool {
    matches!(
        raw.trim().to_lowercase().as_str(),
        "on" | "true" | "1" | "yes" | "y"
    )
}

/// Every whole number up to 2^53 is exact as `f64`, far above any quantity or price.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleNumber {
    Number(f64),
    String(String),
}

/// The largest value `DECIMAL(12,2)` keeps.
pub const MAX_DECIMAL: f64 = 9_999_999_999.99;

pub fn round_2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Text for a `DECIMAL(12,2)` column.
pub fn decimal_text(value: f64) -> String {
    format!("{:.2}", round_2(value))
}

/// Reads an amount or a quantity as people write it: `1.500.000`, `12,5`, `2tr`, `150k`.
pub fn parse_number(raw: &str) -> Option<f64> {
    let compact: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let cleaned = compact
        .strip_suffix("vnd")
        .or_else(|| compact.strip_suffix('₫'))
        .or_else(|| compact.strip_suffix('đ'))
        .unwrap_or(&compact);
    if cleaned.is_empty() {
        return None;
    }

    let suffixes: &[(&str, f64)] = &[
        ("nghin", 1_000.0),
        ("ngan", 1_000.0),
        ("ngàn", 1_000.0),
        ("trieu", 1_000_000.0),
        ("triệu", 1_000_000.0),
        ("tr", 1_000_000.0),
        ("ty", 1_000_000_000.0),
        ("tỷ", 1_000_000_000.0),
        ("k", 1_000.0),
        ("m", 1_000_000.0),
    ];

    for &(suffix, mult) in suffixes {
        if let Some(num_part) = cleaned.strip_suffix(suffix)
            && !num_part.is_empty()
            && let Ok(val) = num_part.replace(',', ".").parse::<f64>()
            && val.is_finite()
        {
            return Some((val * mult).round());
        }
    }

    // Standard decimal or grouped integer (e.g. "1.500.000", "1,500,000", "12.5")
    if is_thousand_grouped(cleaned, '.') || is_thousand_grouped(cleaned, ',') {
        let stripped: String = cleaned.chars().filter(|&c| c != '.' && c != ',').collect();
        return stripped.parse::<f64>().ok().filter(|v| v.is_finite());
    }

    cleaned
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn is_thousand_grouped(s: &str, sep: char) -> bool {
    if !s.contains(sep) {
        return false;
    }
    let parts: Vec<&str> = s.split(sep).collect();
    if parts.len() < 2 {
        return false;
    }
    let Some((first, rest)) = parts.split_first() else {
        return false;
    };
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    rest.iter()
        .all(|p| p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()))
}

pub fn number_value(input: &FlexibleNumber) -> Option<f64> {
    match input {
        FlexibleNumber::Number(value) => value.is_finite().then_some(*value),
        FlexibleNumber::String(raw) => parse_number(raw),
    }
}

pub fn positive_decimal(input: &FlexibleNumber, invalid: &'static str) -> ApiResult<f64> {
    match number_value(input) {
        Some(value) if value > 0.0 && value <= MAX_DECIMAL => Ok(round_2(value)),
        _ => Err(ApiError::BadRequest(invalid)),
    }
}

pub fn non_negative_decimal(input: &FlexibleNumber, invalid: &'static str) -> ApiResult<f64> {
    match number_value(input) {
        Some(value) if (0.0..=MAX_DECIMAL).contains(&value) => Ok(round_2(value)),
        _ => Err(ApiError::BadRequest(invalid)),
    }
}

pub fn is_safe_relative_path(value: &str) -> bool {
    value.starts_with('/')
        && !value.starts_with("//")
        && !value.contains('\r')
        && !value.contains('\n')
}

pub fn validate_optional_safe_url(raw: Option<String>) -> ApiResult<Option<String>> {
    let Some(url) = raw else {
        return Ok(None);
    };
    if is_safe_relative_path(&url) || url.starts_with("https://") || url.starts_with("http://") {
        Ok(Some(url))
    } else {
        Err(ApiError::BadRequest(
            "URL must use http, https, or a relative path.",
        ))
    }
}

pub fn optional_number(
    input: Option<&FlexibleNumber>,
    invalid: &'static str,
) -> ApiResult<Option<f64>> {
    let number = match input {
        None => return Ok(None),
        Some(FlexibleNumber::String(raw)) if raw.trim().is_empty() => return Ok(None),
        Some(FlexibleNumber::Number(number)) => Some(*number),
        Some(FlexibleNumber::String(raw)) => raw.trim().parse().ok(),
    };
    match number {
        Some(value) if value.is_finite() => Ok(Some(value)),
        _ => Err(ApiError::BadRequest(invalid)),
    }
}

/// Optional text cut to what the field keeps.
pub fn shortened_text(value: Option<&str>, max_chars: usize) -> Option<String> {
    let trimmed = value?.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(max_chars).collect())
}

pub fn shortened_required_text(value: &str, max_chars: usize) -> Option<String> {
    let normalized: String = value.trim().chars().take(max_chars).collect();
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

/// A request that only moves a record to another state.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusChange {
    pub status: String,
}

pub fn optional_non_negative_decimal(
    input: Option<&FlexibleNumber>,
    msg: &'static str,
) -> ApiResult<Option<f64>> {
    match input {
        None => Ok(None),
        Some(FlexibleNumber::String(s)) if s.trim().is_empty() => Ok(None),
        Some(other) => Ok(Some(non_negative_decimal(other, msg)?)),
    }
}

pub fn optional_non_negative_int(input: Option<&FlexibleNumber>) -> Option<i32> {
    let val = match input? {
        FlexibleNumber::Number(n) if n.is_finite() && *n >= 0.0 => n.trunc(),
        FlexibleNumber::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            let parsed = trimmed.parse::<i32>().ok()?;
            return (parsed >= 0).then_some(parsed);
        }
        _ => return None,
    };
    if val > f64::from(i32::MAX) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(val as i32)
}

/// A form sends one value as text and several as a list.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum StringOrList {
    List(Vec<String>),
    Text(String),
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn text_is_trimmed_and_bounded_by_characters() {
        // 20 characters, 28 bytes.
        let name = "  Nguyễn Thị Ánh Tuyết ";
        assert_eq!(required_text(name, 20, "missing").unwrap(), name.trim());
        assert!(required_text(name, 19, "missing").is_err());
        assert!(required_text("   ", 20, "missing").is_err());
        assert_eq!(optional_text(Some("  "), 5, "long").unwrap(), None);
        assert_eq!(optional_text(None, 5, "long").unwrap(), None);
        assert_eq!(
            optional_text(Some(" răng "), 4, "long").unwrap().as_deref(),
            Some("răng")
        );
        assert!(optional_text(Some("răng sứ"), 4, "long").is_err());
    }

    #[test]
    fn switches_and_numbers_may_arrive_as_text() {
        let read = |json: &str| serde_json::from_str::<FlexibleBool>(json).unwrap();
        assert!(
            ["true", "\"on\"", "\" 1 \"", "\"YES\""]
                .iter()
                .all(|raw| read(raw).as_bool())
        );
        assert!(
            ["false", "\"\"", "\"off\"", "\"0\""]
                .iter()
                .all(|raw| !read(raw).as_bool())
        );
        assert!(!is_ticked(None));

        let number = |json: &str| number_value(&serde_json::from_str(json).unwrap());
        for (raw, expected) in [
            ("1500000", 1_500_000.0),
            ("12.5", 12.5),
            ("\"1.500.000\"", 1_500_000.0),
            ("\"1,500,000 ₫\"", 1_500_000.0),
            ("\"12,5\"", 12.5),
            ("\"2tr\"", 2_000_000.0),
            ("\"150k\"", 150_000.0),
        ] {
            assert_eq!(number(raw), Some(expected), "{raw}");
        }
        assert_eq!(number("\"\""), None);
        assert_eq!(number("\"abc\""), None);
        assert_eq!(decimal_text(1.005 * 100.0), "100.50");

        let decimal = |value: f64| positive_decimal(&FlexibleNumber::Number(value), "bad").ok();
        assert_eq!(decimal(0.126), Some(0.13));
        assert_eq!(decimal(0.0), None);
        assert_eq!(decimal(MAX_DECIMAL + 1.0), None);
        let zero = FlexibleNumber::Number(0.0);
        assert_eq!(non_negative_decimal(&zero, "bad").ok(), Some(0.0));
    }
}
