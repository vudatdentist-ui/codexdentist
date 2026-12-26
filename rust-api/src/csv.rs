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
