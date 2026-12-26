//! Files for spreadsheets. A cell that could run as a formula is quoted.

pub fn csv_cell(value: &str) -> String {
    let needs_formula_guard = value.starts_with(['=', '+', '-', '@', '\t', '\r', '\n'])
        || value.trim_start().starts_with(['=', '+', '-', '@']);
    let safe_text = if needs_formula_guard {
        format!("'{value}")
    } else {
        value.to_owned()
    };

    if safe_text.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", safe_text.replace('"', "\"\""))
    } else {
        safe_text
    }
}

/// The part of an id or name that is safe inside a file name.
pub fn filename_part(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
        .collect()
}

pub fn csv_row(cells: &[String]) -> String {
    cells
        .iter()
        .map(|cell| csv_cell(cell))
        .collect::<Vec<_>>()
        .join(",")
}

pub fn csv_number(val: f64) -> String {
    if !val.is_finite() || val == 0.0 {
        return "0".to_owned();
    }
    val.to_string()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn csv_cell_neutralizes_formula_injection_and_quotes_special_chars() {
        assert_eq!(csv_cell("=SUM(A1:A10)"), "'=SUM(A1:A10)");
        assert_eq!(csv_cell("+cmd|' /C calc'!A0"), "'+cmd|' /C calc'!A0");
        assert_eq!(csv_cell("-2+3"), "'-2+3");
        assert_eq!(csv_cell("@SUM(1+1)"), "'@SUM(1+1)");
        assert_eq!(csv_cell("\t=1+1"), "'\t=1+1");
        assert_eq!(csv_cell("  =1+1"), "'  =1+1");
        assert_eq!(csv_cell("\r=1+1"), "\"'\r=1+1\"");
        assert_eq!(csv_cell("Nguyen, \"Anh\""), "\"Nguyen, \"\"Anh\"\"\"");
        assert_eq!(csv_cell("INV-2026-002401"), "INV-2026-002401");
        assert_eq!(csv_cell("1500000"), "1500000");
    }

    #[test]
    fn csv_cell_leaves_plain_text_and_neutralizes_exported_report_cells() {
        assert_eq!(csv_cell("plain"), "plain");
        assert_eq!(csv_cell("=CMD|' /C calc'!A0"), "'=CMD|' /C calc'!A0");
        assert_eq!(csv_cell("+1+2"), "'+1+2");
        assert_eq!(csv_cell("-2+3"), "'-2+3");
        assert_eq!(csv_cell("@SUM(A1:A2)"), "'@SUM(A1:A2)");
        assert_eq!(csv_cell("\t=1"), "'\t=1");
        assert_eq!(csv_cell("\r=1"), "\"'\r=1\"");
        assert_eq!(csv_cell("hello, \"world\""), "\"hello, \"\"world\"\"\"");
        assert_eq!(csv_cell("=1,2"), "\"'=1,2\"");
    }
}
