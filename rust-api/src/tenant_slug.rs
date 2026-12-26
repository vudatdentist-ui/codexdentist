//! Clinic addresses: `<slug>.<domain>`.

use crate::input::fold_vietnamese_char;

const RESERVED_TENANT_SLUGS: &[&str] = &[
    "admin",
    "api",
    "app",
    "assets",
    "billing",
    "demo",
    "docs",
    "mail",
    "odontogram",
    "status",
    "static",
    "support",
    "www",
];
pub fn is_valid_tenant_slug(value: &str) -> bool {
    let slug = value.trim().to_lowercase();
    let len = slug.len();
    if !(3..=40).contains(&len)
        || slug.contains("--")
        || RESERVED_TENANT_SLUGS.contains(&slug.as_str())
    {
        return false;
    }
    let bytes = slug.as_bytes();
    let starts_alnum = bytes.first().is_some_and(u8::is_ascii_alphanumeric);
    let ends_alnum = bytes.last().is_some_and(u8::is_ascii_alphanumeric);
    starts_alnum
        && ends_alnum
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}
pub fn slugify(value: &str) -> String {
    let mut raw = String::with_capacity(value.len());
    let mut prev_dash = true;
    for ch in value.chars() {
        let mapped = fold_vietnamese_char(ch);
        if mapped.is_ascii_alphanumeric() {
            raw.push(mapped.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            raw.push('-');
            prev_dash = true;
        }
    }
    let trimmed = raw.trim_matches('-');
    trimmed
        .chars()
        .take(40)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn vietnamese_slugify_and_tenant_slug_validation_match_ts() {
        assert_eq!(
            slugify("Nha Khoa Sài Gòn Đệ Nhất"),
            "nha-khoa-sai-gon-de-nhat"
        );
        assert_eq!(slugify("  Phòng Khám 123!! "), "phong-kham-123");
        assert!(is_valid_tenant_slug("nha-khoa-sai-gon"));
        assert!(!is_valid_tenant_slug("ab"));
        assert!(!is_valid_tenant_slug("admin"));
        assert!(!is_valid_tenant_slug("demo"));
        assert!(!is_valid_tenant_slug("bad--slug"));
        assert!(!is_valid_tenant_slug("-leading"));
        assert!(!is_valid_tenant_slug("trailing-"));
    }
}
