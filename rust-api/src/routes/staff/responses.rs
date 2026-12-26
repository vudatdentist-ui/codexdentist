use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffActionResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_line_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gross_amount: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deduction_amount: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net_amount: Option<f64>,
}

impl StaffActionResponse {
    pub(super) fn simple(id: String, status: Option<String>) -> Self {
        Self {
            ok: true,
            id,
            status,
            imported_count: None,
            released_line_count: None,
            gross_amount: None,
            deduction_amount: None,
            net_amount: None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn response_serializes_camel_case() {
        let resp = StaffActionResponse {
            ok: true,
            id: "pr_1".to_owned(),
            status: Some("DRAFT".to_owned()),
            imported_count: None,
            released_line_count: Some(3),
            gross_amount: Some(15_000_000.0),
            deduction_amount: Some(1_500_000.0),
            net_amount: Some(13_500_000.0),
        };
        let val = serde_json::to_value(&resp).unwrap();
        assert_eq!(val["ok"], true);
        assert_eq!(val["id"], "pr_1");
        assert_eq!(val["status"], "DRAFT");
        assert_eq!(val["releasedLineCount"], 3);
        assert_eq!(val["grossAmount"], 15_000_000.0);
        assert_eq!(val["deductionAmount"], 1_500_000.0);
        assert_eq!(val["netAmount"], 13_500_000.0);
        assert!(val.get("importedCount").is_none());
    }
}
