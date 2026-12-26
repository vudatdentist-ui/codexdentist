//! Money. Amounts are whole cents everywhere they are added, split or compared; the
//! columns are `DECIMAL(12,2)`.

use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_DECIMAL, decimal_text};
use serde::Deserialize;
use serde_json::Value;

pub const MAX_MONEY_CENTS: i64 = 999_999_999_999; // 9,999,999,999.99

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum MoneyInput {
    Int(i64),
    Float(f64),
    Text(String),
}

pub fn parse_money_cents(input: &MoneyInput) -> ApiResult<i64> {
    match input {
        MoneyInput::Int(val) => {
            if *val < 0 {
                return Err(ApiError::BadRequest("Amount must not be negative."));
            }
            let cents = val
                .checked_mul(100)
                .ok_or(ApiError::BadRequest("Amount is out of range."))?;
            if cents > MAX_MONEY_CENTS {
                return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
            }
            Ok(cents)
        }
        MoneyInput::Float(val) => {
            if !val.is_finite() || *val < 0.0 {
                return Err(ApiError::BadRequest("Amount is invalid."));
            }
            let scaled = val * 100.0;
            let rounded = scaled.round();
            if (scaled - rounded).abs() > 1e-4 {
                return Err(ApiError::BadRequest(
                    "Amount must have at most two decimal places.",
                ));
            }
            if rounded > MAX_MONEY_CENTS as f64 {
                return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
            }
            Ok(rounded as i64)
        }
        MoneyInput::Text(raw) => parse_money_text_cents(raw),
    }
}

pub fn parse_money_text_cents(raw: &str) -> ApiResult<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest("Amount is required."));
    }
    let compact: String = trimmed
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    let stripped = compact
        .strip_suffix("vnd")
        .or_else(|| compact.strip_suffix('₫'))
        .or_else(|| compact.strip_suffix('đ'))
        .unwrap_or(&compact);

    if stripped.is_empty() || stripped.starts_with('-') {
        return Err(ApiError::BadRequest("Amount is invalid."));
    }

    // Check Vietnamese shorthand suffixes (k, nghin, ngan, ngàn, m, tr, trieu, triệu, ty, tỷ)
    let suffixes: &[(&str, i64)] = &[
        ("nghin", 1_000),
        ("ngan", 1_000),
        ("ngàn", 1_000),
        ("trieu", 1_000_000),
        ("triệu", 1_000_000),
        ("tr", 1_000_000),
        ("ty", 1_000_000_000),
        ("tỷ", 1_000_000_000),
        ("k", 1_000),
        ("m", 1_000_000),
    ];
    for &(suffix, multiplier) in suffixes {
        if let Some(prefix) = stripped.strip_suffix(suffix)
            && !prefix.is_empty()
        {
            let normalized = prefix.replace(',', ".");
            let val: f64 = normalized
                .parse()
                .map_err(|_| ApiError::BadRequest("Amount is invalid."))?;
            if !val.is_finite() || val < 0.0 {
                return Err(ApiError::BadRequest("Amount is invalid."));
            }
            let whole_vnd = (val * multiplier as f64).round();
            if whole_vnd > (MAX_MONEY_CENTS / 100) as f64 {
                return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
            }
            return Ok(whole_vnd as i64 * 100);
        }
    }

    // Grouped thousands like "2.000.000" or "2,000,000"
    if is_grouped_thousands(stripped, '.') || is_grouped_thousands(stripped, ',') {
        let digits: String = stripped.chars().filter(|ch| ch.is_ascii_digit()).collect();
        let whole: i64 = digits
            .parse()
            .map_err(|_| ApiError::BadRequest("Amount is out of range."))?;
        let cents = whole
            .checked_mul(100)
            .ok_or(ApiError::BadRequest("Amount is out of range."))?;
        if cents > MAX_MONEY_CENTS {
            return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
        }
        return Ok(cents);
    }

    // Strict decimal string: digits with optional ".dd"
    parse_strict_cents_str(stripped)
        .filter(|c| (0..=MAX_MONEY_CENTS).contains(c))
        .ok_or(ApiError::BadRequest("Amount is invalid."))
}

fn is_grouped_thousands(text: &str, sep: char) -> bool {
    let parts: Vec<&str> = text.split(sep).collect();
    if parts.len() < 2 {
        return false;
    }
    let Some(first) = parts.first() else {
        return false;
    };
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    parts[1..]
        .iter()
        .all(|p| p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()))
}

pub fn parse_strict_cents_str(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (negative, rest) = if let Some(r) = trimmed.strip_prefix('-') {
        (true, r)
    } else {
        (false, trimmed)
    };
    let (whole_str, frac_str) = match rest.split_once('.') {
        Some((w, f)) => (w, f),
        None => (rest, ""),
    };
    if whole_str.is_empty()
        || !whole_str.bytes().all(|b| b.is_ascii_digit())
        || !frac_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    if frac_str.len() > 2 && frac_str[2..].bytes().any(|b| b != b'0') {
        return None;
    }

    let whole: i128 = whole_str.parse().ok()?;
    let frac_bytes = frac_str.as_bytes();
    let d1 = i128::from(frac_bytes.first().map_or(0, |b| b - b'0'));
    let d2 = i128::from(frac_bytes.get(1).map_or(0, |b| b - b'0'));
    let magnitude = whole.checked_mul(100)?.checked_add(d1 * 10 + d2)?;
    let signed = if negative { -magnitude } else { magnitude };
    i64::try_from(signed).ok()
}

pub fn json_value_to_cents(value: &Value) -> Option<i64> {
    match value {
        Value::Number(num) => parse_strict_cents_str(&num.to_string()),
        Value::String(text) => parse_strict_cents_str(text),
        _ => None,
    }
}

pub fn cents_to_f64(cents: i64) -> f64 {
    cents as f64 / 100.0
}

/// Commission on what a receipt brought in: a rate in hundredths of a percent plus a fixed fee.
/// Rounds to nearest whole VND (multiples of 100 cents), returning 0 when `base_cents <= 0`.
pub fn receipt_commission_cents(base_cents: i64, rate_bp: i64, fixed_cents: i64) -> i64 {
    if base_cents <= 0 {
        return 0;
    }
    let scaled = i128::from(base_cents) * i128::from(rate_bp) + i128::from(fixed_cents) * 10_000;
    if scaled <= 0 {
        return 0;
    }
    let rounded_vnd = (scaled + 500_000) / 1_000_000;
    i64::try_from(rounded_vnd * 100).unwrap_or(MAX_MONEY_CENTS)
}

/// `1500`, `1500.5` or `1500.05`, the way spreadsheets read numbers.
pub fn cents_text(cents: i64) -> String {
    let negative = cents < 0;
    let abs = cents.unsigned_abs();
    let whole = abs / 100;
    let frac = abs % 100;
    let sign = if negative { "-" } else { "" };
    if frac == 0 {
        format!("{sign}{whole}")
    } else if frac.is_multiple_of(10) {
        format!("{sign}{whole}.{}", frac / 10)
    } else {
        format!("{sign}{whole}.{frac:02}")
    }
}

/// `1.500.000 ₫` for amounts already in whole dong.
pub fn format_vnd(amount: f64) -> String {
    let rounded = amount.round() as i64;
    let negative = rounded < 0;
    let digits = rounded.unsigned_abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    let formatted: String = grouped.chars().rev().collect();
    if negative {
        format!("-{formatted}\u{00a0}₫")
    } else {
        format!("{formatted}\u{00a0}₫")
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleDecimal {
    Int(i64),
    Float(f64),
    String(String),
}

pub fn parse_optional_decimal(value: Option<&FlexibleDecimal>) -> ApiResult<Option<String>> {
    match value {
        None => Ok(None),
        Some(FlexibleDecimal::Int(n)) => {
            if *n < 0 || (*n as f64) > MAX_DECIMAL {
                return Err(ApiError::BadRequest("Invalid decimal value."));
            }
            Ok(Some(n.to_string()))
        }
        Some(FlexibleDecimal::Float(n)) => {
            if !n.is_finite() || *n < 0.0 || *n > MAX_DECIMAL {
                return Err(ApiError::BadRequest("Invalid decimal value."));
            }
            Ok(Some(decimal_text(*n)))
        }
        Some(FlexibleDecimal::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let normalized = normalize_decimal_str(trimmed)
                .ok_or(ApiError::BadRequest("Invalid decimal value."))?;
            let parsed = normalized
                .parse::<f64>()
                .map_err(|_| ApiError::BadRequest("Invalid decimal value."))?;
            if !parsed.is_finite() || parsed < 0.0 || parsed > MAX_DECIMAL {
                return Err(ApiError::BadRequest("Decimal value out of range."));
            }
            Ok(Some(normalized))
        }
    }
}

fn normalize_decimal_str(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let sep_count = text.chars().filter(|c| *c == '.' || *c == ',').count();
    if text
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
    {
        if sep_count == 0 {
            return Some(text.to_owned());
        }
        if sep_count == 1
            && let Some((int_part, frac_part)) = text.split_once(['.', ','])
            && !int_part.is_empty()
            && !frac_part.is_empty()
        {
            if frac_part.len() <= 2 {
                return Some(format!("{int_part}.{frac_part}"));
            }
            if frac_part.len() == 3 && int_part.len() <= 3 {
                return Some(format!("{int_part}{frac_part}"));
            }
        }
        // Grouped thousands e.g. 1.000.000 or 1,000,000
        let groups: Vec<&str> = text.split(['.', ',']).collect();
        if groups.len() >= 2
            && !groups[0].is_empty()
            && groups[0].len() <= 3
            && groups[1..].iter().all(|g| g.len() == 3)
        {
            return Some(groups.concat());
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::money::MoneyInput;

    #[test]
    fn money_cent_parsing_is_exact_and_rejects_sub_cent_or_negative() {
        assert_eq!(
            parse_money_cents(&MoneyInput::Int(1_500_000)).unwrap(),
            150_000_000
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Float(123.45)).unwrap(),
            12_345
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("2.000.000".to_owned())).unwrap(),
            200_000_000
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("1.5tr".to_owned())).unwrap(),
            150_000_000
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("500k".to_owned())).unwrap(),
            50_000_000
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("99.50".to_owned())).unwrap(),
            9_950
        );

        assert!(parse_money_cents(&MoneyInput::Int(-100)).is_err());
        assert!(parse_money_cents(&MoneyInput::Float(1.005)).is_err());
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("1.005".to_owned())).unwrap(),
            100_500
        );
        assert!(parse_money_cents(&MoneyInput::Text("1.0005".to_owned())).is_err());
        assert!(parse_money_cents(&MoneyInput::Text("-50".to_owned())).is_err());
    }

    #[test]
    fn receipt_commission_cents_matches_ts_rounding() {
        assert_eq!(receipt_commission_cents(0, 1000, 5_000_000), 0);
        assert_eq!(
            receipt_commission_cents(100_000_000, 550, 5_000_000),
            10_500_000
        );
        assert_eq!(
            receipt_commission_cents(100_000_000, 500, 5_000_000),
            10_000_000
        );
        // 3,465,000 at 17.83% is 617,809.5: floating point made it 617,809.
        assert_eq!(receipt_commission_cents(346_500_000, 1783, 0), 61_781_000);
        assert_eq!(receipt_commission_cents(33_300, 1000, 0), 3_300);
        assert_eq!(receipt_commission_cents(33_500, 1000, 0), 3_400);
    }

    #[test]
    fn formats_cents_csv_without_trailing_zeroes() {
        assert_eq!(cents_text(150_000_000), "1500000");
        assert_eq!(cents_text(1_500_050), "15000.5");
        assert_eq!(cents_text(1_500_005), "15000.05");
        assert_eq!(cents_text(-25_000), "-250");
        assert_eq!(cents_text(-1), "-0.01");
    }
}
