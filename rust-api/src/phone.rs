//! One way of writing a phone number, so that the same number is always recognised.

/// The stored number as digits, for comparing with [`normalize`]; `$phone` is a column.
pub const STORED_PHONE: &str = r#"CASE WHEN "phone" ~ '[[:alpha:]]' THEN "phone"
    ELSE regexp_replace(regexp_replace("phone", '[^0-9+]', '', 'g'), '^\+84', '0') END"#;

/// Removes the spaces and dots people type and writes +84 as 0. A name after the number tells
/// family members on one phone apart: "0901 234 567 con Nam" becomes "0901234567 (con Nam)".
pub fn normalize(raw: &str) -> String {
    let raw = raw.trim();
    let split = raw.find(char::is_alphabetic).unwrap_or(raw.len());
    let (number, note) = raw.split_at(split);
    if number
        .chars()
        .any(|ch| !(ch.is_ascii_digit() || ch.is_whitespace() || "+.-()/".contains(ch)))
    {
        return raw.to_owned();
    }
    let digits: String = number
        .chars()
        .filter(|ch| ch.is_ascii_digit() || *ch == '+')
        .collect();
    if digits.is_empty() {
        return raw.to_owned();
    }
    let digits = digits
        .strip_prefix("+84")
        .map_or(digits.clone(), |rest| format!("0{rest}"));
    let note = note.trim().trim_end_matches(')').trim_end();
    if note.is_empty() {
        digits
    } else {
        format!("{digits} ({note})")
    }
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn the_same_number_is_written_one_way() {
        for typed in [
            "0901 234 567",
            "0901.234.567",
            "+84 901-234-567",
            " 0901234567 ",
        ] {
            assert_eq!(normalize(typed), "0901234567");
        }
        assert_eq!(normalize("+1 (415) 555-0100"), "+14155550100");
    }

    #[test]
    fn family_members_share_a_number() {
        assert_eq!(normalize("0901 234 567 con Nam"), "0901234567 (con Nam)");
        assert_eq!(normalize("0901234567 (con Nam)"), "0901234567 (con Nam)");
        assert_eq!(normalize("qa-1"), "qa-1");
        assert_eq!(normalize("không có"), "không có");
    }
}
