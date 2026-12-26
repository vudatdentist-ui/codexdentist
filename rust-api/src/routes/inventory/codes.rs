use crate::db::generate_id;
use crate::error::ApiResult;
use crate::input::fold_vietnamese_char;
use tokio_postgres::Transaction;

pub(super) async fn unique_supplier_code(
    tx: &Transaction<'_>,
    org_id: &str,
    code_base: &str,
) -> ApiResult<String> {
    for index in 0..100usize {
        let suffix = if index == 0 {
            String::new()
        } else {
            format!("-{}", index + 1)
        };
        let prefix_max = 18usize.saturating_sub(suffix.len());
        let prefix: String = code_base.chars().take(prefix_max).collect();
        let candidate = format!("{prefix}{suffix}");
        let exists = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "InventorySupplier"
                   WHERE "organizationId" = $1 AND "code" = $2"#,
                &[&org_id, &candidate],
            )
            .await?
            .is_some();
        if !exists {
            return Ok(candidate);
        }
    }
    let tail = generate_id("")?;
    let short_tail: String = tail.chars().take(6).collect();
    let prefix: String = code_base.chars().take(10).collect();
    Ok(format!("{prefix}-{short_tail}"))
}

pub fn supplier_code_base(value: &str) -> String {
    let code = normalized_code(value, 18);
    if code.is_empty() {
        "NCC".to_owned()
    } else {
        code
    }
}

pub fn normalized_code(value: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut prev_dash = true;

    for ch in value.chars().map(fold_vietnamese_char) {
        // Accents typed as separate marks belong to the letter before them.
        if ('\u{0300}'..='\u{036F}').contains(&ch) {
            continue;
        }
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }

    let trimmed = out.trim_matches('-');
    let truncated: String = trimmed.chars().take(max_len).collect();
    truncated.trim_end_matches('-').to_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::input::parse_number;

    #[test]
    fn vietnamese_code_normalization_and_money_parsing() {
        assert_eq!(normalized_code("Vật tư tiêu hao", 32), "VAT-TU-TIEU-HAO");
        assert_eq!(
            supplier_code_base("Công ty Dược phẩm Sài Gòn"),
            "CONG-TY-DUOC-PHAM"
        );
        assert_eq!(supplier_code_base("   "), "NCC");

        assert_eq!(parse_number("500k"), Some(500_000.0));
        assert_eq!(parse_number("1.500.000"), Some(1_500_000.0));
        assert_eq!(parse_number("12.5"), Some(12.5));
    }
}
