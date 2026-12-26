use crate::error::{ApiError, ApiResult};
use crate::input::FlexibleNumber;
use crate::permissions::{MUTABLE_SERVICE_ROLES, ViewKey, has_any_role};
use crate::session::AuthContext;
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceMutationResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retired: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<bool>,
}

fn can_write_services(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), MUTABLE_SERVICE_ROLES)
}

pub(super) fn require_service_write(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Services)?;
    if !can_write_services(auth) {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

pub(super) fn parse_optional_positive_int(input: Option<&FlexibleNumber>) -> Option<i32> {
    match input? {
        FlexibleNumber::Number(n) if n.is_finite() && *n > 0.0 => {
            let trunc = n.trunc();
            if trunc > f64::from(i32::MAX) {
                return None;
            }
            #[allow(clippy::cast_possible_truncation)]
            Some(trunc as i32)
        }
        FlexibleNumber::String(s) => {
            let digits: String = s.chars().filter(char::is_ascii_digit).collect();
            if digits.is_empty() {
                return None;
            }
            let parsed = digits.parse::<i32>().ok()?;
            (parsed > 0).then_some(parsed)
        }
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn mutation_response_serializes_exact_camel_case_fields() {
        let resp = ServiceMutationResponse {
            ok: true,
            id: "svc_123".to_owned(),
            code: Some("IMP-01".to_owned()),
            status: Some("RETIRED".to_owned()),
            retired: Some(true),
            deleted: Some(false),
        };
        let value = serde_json::to_value(&resp).unwrap();
        assert_eq!(value["ok"], true);
        assert_eq!(value["id"], "svc_123");
        assert_eq!(value["code"], "IMP-01");
        assert_eq!(value["status"], "RETIRED");
        assert_eq!(value["retired"], true);
        assert_eq!(value["deleted"], false);
    }
}
