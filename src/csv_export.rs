use std::borrow::Cow;

pub fn safe(s: &str) -> bool {
    !s.trim_start().starts_with(['=', '+', '-', '@']) && !s.contains(['\r', '\n', '\t', '\0'])
}

pub fn cell(s: &str) -> Cow<'_, [u8]> {
    if safe(s) {
        Cow::Borrowed(s.as_bytes())
    } else {
        Cow::Owned(format!("'{s}").into_bytes())
    }
}

#[test]
fn protects_spreadsheet_cells() {
    for s in ["=1", " @value", "+1", "-1", "\t=1", "\r2", "\n3"] {
        assert_eq!(cell(s).as_ref(), format!("'{s}").as_bytes());
    }
    assert_eq!(cell("123.45").as_ref(), b"123.45");
}
