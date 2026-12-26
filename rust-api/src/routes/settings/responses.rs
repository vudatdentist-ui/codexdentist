use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionMutationResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patient_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_count: Option<usize>,
}

impl ActionMutationResponse {
    pub(crate) fn id_only(id: String) -> Self {
        Self {
            ok: true,
            id,
            status: None,
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::crm::workspace::CrmWorkspace;

    #[test]
    fn workspaces_and_action_responses_serialize_camel_case() {
        let resp = ActionMutationResponse {
            ok: true,
            id: "org_123".to_owned(),
            status: Some("CONVERTED".to_owned()),
            active: Some(true),
            domain: Some("acme.codexdentist.com".to_owned()),
            setup_email: Some("owner@acme.vn".to_owned()),
            patient_id: Some("pat_1".to_owned()),
            created_count: Some(4),
        };
        let val = serde_json::to_value(&resp).unwrap();
        assert_eq!(val["ok"], true);
        assert_eq!(val["setupEmail"], "owner@acme.vn");
        assert_eq!(val["patientId"], "pat_1");
        assert_eq!(val["createdCount"], 4);

        let crm = CrmWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            patients: vec![],
            leads: vec![],
            activities: vec![],
        };
        let crm_val = serde_json::to_value(&crm).unwrap();
        assert_eq!(crm_val["source"], "database");
        assert_eq!(crm_val["canMutate"], true);
    }
}
