use crate::AppState;
use crate::access::PatientScopeQuery;
use crate::dates::{iso_utc, vietnam_date_short, vietnam_datetime_short};
use crate::error::ApiError;
use crate::input::non_empty;
use crate::permissions::{MUTABLE_FORMS_ROLES, ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::Serialize;
use serde_json::Value;
use time::PrimitiveDateTime;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormsPatientOption {
    pub id: String,
    pub patient_code: Option<String>,
    pub name: String,
    pub phone: String,
    pub clinic_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormTemplateSummary {
    pub id: String,
    #[serde(rename = "type")]
    pub template_type: String,
    pub code: String,
    pub name: String,
    pub version: String,
    pub body: Option<String>,
    pub requires_signature: bool,
    pub active: bool,
    pub created_at: String,
    pub created_at_iso: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientFormSummary {
    pub id: String,
    pub form_no: String,
    pub patient_id: String,
    pub patient_name: String,
    pub clinic_id: Option<String>,
    pub template_id: String,
    pub template_code: String,
    pub template_name: String,
    pub template_type: String,
    pub template_version: String,
    pub template_body: Option<String>,
    pub requires_signature: bool,
    pub requested_by_name: Option<String>,
    pub status: String,
    pub response_text: Option<String>,
    pub signature_url: Option<String>,
    pub attachments: Vec<String>,
    pub sent_at: Option<String>,
    pub sent_at_iso: Option<String>,
    pub completed_at: Option<String>,
    pub completed_at_iso: Option<String>,
    pub expires_at: Option<String>,
    pub expires_at_iso: Option<String>,
    pub created_at: String,
    pub created_at_iso: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormsWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patients: Vec<FormsPatientOption>,
    pub templates: Vec<FormTemplateSummary>,
    pub patient_forms: Vec<PatientFormSummary>,
}

pub async fn forms_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PatientScopeQuery>,
) -> Result<Json<FormsWorkspace>, ApiError> {
    auth.require_view(ViewKey::Forms)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let patient_id = non_empty(query.patient_id.as_deref());
    let db = state.pool.get().await?;

    let patient_rows = db
        .query(
            r#"SELECT p."id", p."fullName", p."phone", p."clinicId", p."patientCode"
               FROM "Patient" p
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
                 AND ($3::text IS NULL OR p."id" = $3)
               ORDER BY p."fullName" ASC"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    let patients: Vec<FormsPatientOption> = patient_rows
        .into_iter()
        .map(|row| FormsPatientOption {
            id: row.get(0),
            patient_code: row.get(4),
            name: row.get(1),
            phone: row.get(2),
            clinic_id: row.get(3),
        })
        .collect();

    let template_rows = db
        .query(
            r#"SELECT
                ft."id",
                ft."type"::text,
                ft."code",
                ft."name",
                ft."version",
                ft."body",
                ft."requiresSignature",
                ft."active",
                ft."createdAt"
               FROM "FormTemplate" ft
               WHERE ft."organizationId" = $1
                 AND (ft."clinicId" IS NULL OR ft."clinicId" = ANY($2))
               ORDER BY ft."type" ASC, ft."code" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let templates: Vec<FormTemplateSummary> = template_rows
        .into_iter()
        .map(|row| {
            let created_at = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            FormTemplateSummary {
                id: row.get(0),
                template_type: row.get(1),
                code: row.get(2),
                name: row.get(3),
                version: row.get(4),
                body: row.get(5),
                requires_signature: row.get(6),
                active: row.get(7),
                created_at: vietnam_datetime_short(created_at),
                created_at_iso: iso_utc(created_at),
            }
        })
        .collect();

    let form_rows = db
        .query(
            r#"SELECT
                pf."id",
                pf."formNo",
                pf."patientId",
                p."fullName",
                pf."clinicId",
                pf."templateId",
                ft."code",
                ft."name",
                ft."type"::text,
                ft."version",
                ft."body",
                ft."requiresSignature",
                u."fullName",
                pf."status"::text,
                pf."responses",
                pf."signatureUrl",
                COALESCE(pf."attachments", ARRAY[]::text[]),
                pf."sentAt",
                pf."completedAt",
                pf."expiresAt",
                pf."createdAt"
               FROM "PatientForm" pf
               JOIN "Patient" p ON p."id" = pf."patientId"
               JOIN "FormTemplate" ft ON ft."id" = pf."templateId"
               LEFT JOIN "User" u ON u."id" = pf."requestedById"
               WHERE pf."organizationId" = $1
                 AND ($3::text IS NULL OR pf."patientId" = $3)
                 AND (pf."clinicId" = ANY($2) OR pf."clinicId" IS NULL)
               ORDER BY pf."createdAt" DESC
               LIMIT 120"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    let patient_forms: Vec<PatientFormSummary> = form_rows
        .into_iter()
        .map(|row| {
            let responses: Option<Value> = row.get(14);
            let sent_at = row
                .get::<_, Option<PrimitiveDateTime>>(17)
                .map(PrimitiveDateTime::assume_utc);
            let completed_at = row
                .get::<_, Option<PrimitiveDateTime>>(18)
                .map(PrimitiveDateTime::assume_utc);
            let expires_at = row
                .get::<_, Option<PrimitiveDateTime>>(19)
                .map(PrimitiveDateTime::assume_utc);
            let created_at = row.get::<_, PrimitiveDateTime>(20).assume_utc();

            PatientFormSummary {
                id: row.get(0),
                form_no: row.get(1),
                patient_id: row.get(2),
                patient_name: row.get(3),
                clinic_id: row.get(4),
                template_id: row.get(5),
                template_code: row.get(6),
                template_name: row.get(7),
                template_type: row.get(8),
                template_version: row.get(9),
                template_body: row.get(10),
                requires_signature: row.get(11),
                requested_by_name: row.get(12),
                status: row.get(13),
                response_text: extract_response_text(responses.as_ref()),
                signature_url: row.get(15),
                attachments: row.get(16),
                sent_at: sent_at.map(vietnam_datetime_short),
                sent_at_iso: sent_at.map(iso_utc),
                completed_at: completed_at.map(vietnam_datetime_short),
                completed_at_iso: completed_at.map(iso_utc),
                expires_at: expires_at.map(vietnam_date_short),
                expires_at_iso: expires_at.map(iso_utc),
                created_at: vietnam_datetime_short(created_at),
                created_at_iso: iso_utc(created_at),
            }
        })
        .collect();

    let can_mutate = has_any_role(auth.session.role_context(), MUTABLE_FORMS_ROLES);

    Ok(Json(FormsWorkspace {
        source: "database",
        can_mutate,
        message: None,
        patients,
        templates,
        patient_forms,
    }))
}

fn extract_response_text(value: Option<&Value>) -> Option<String> {
    let val = value?;
    match val {
        Value::Null => None,
        Value::Bool(false) => None,
        Value::Number(n) if n.as_f64() == Some(0.0) => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(s.clone()),
        Value::Object(map) => {
            if let Some(Value::String(notes)) = map.get("notes") {
                let trimmed = notes.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_owned());
                }
            }
            serde_json::to_string(val).ok()
        }
        _ => serde_json::to_string(val).ok(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::files::workspace::PatientFilesWorkspace;
    use serde_json::json;

    #[test]
    fn extract_response_text_matches_ts_semantics() {
        assert_eq!(extract_response_text(None), None);
        assert_eq!(extract_response_text(Some(&Value::Null)), None);
        assert_eq!(extract_response_text(Some(&json!(""))), None);
        assert_eq!(extract_response_text(Some(&json!(false))), None);
        assert_eq!(extract_response_text(Some(&json!(0))), None);

        assert_eq!(
            extract_response_text(Some(&json!("Signed in clinic"))),
            Some("Signed in clinic".to_owned())
        );
        assert_eq!(
            extract_response_text(Some(&json!({ "notes": "  Allergic to penicillin  " }))),
            Some("Allergic to penicillin".to_owned())
        );
        assert_eq!(
            extract_response_text(Some(&json!({ "notes": "   ", "agreed": true }))),
            Some("{\"agreed\":true,\"notes\":\"   \"}".to_owned())
        );
        assert_eq!(
            extract_response_text(Some(&json!(["a", "b"]))),
            Some("[\"a\",\"b\"]".to_owned())
        );
    }

    #[test]
    fn forms_and_files_workspaces_serialize_exact_camel_case_fields() {
        let tpl = FormTemplateSummary {
            id: "tpl_1".to_owned(),
            template_type: "CONSENT".to_owned(),
            code: "CONSENT-TX".to_owned(),
            name: "Consent".to_owned(),
            version: "1.0".to_owned(),
            body: Some("Body".to_owned()),
            requires_signature: true,
            active: true,
            created_at: "08:05 5/1/26".to_owned(),
            created_at_iso: "2026-01-05T01:05:00.000Z".to_owned(),
        };
        let tv = serde_json::to_value(&tpl).unwrap();
        assert_eq!(tv["type"], "CONSENT");
        assert!(tv.get("templateType").is_none());
        assert_eq!(tv["requiresSignature"], true);
        assert_eq!(tv["createdAtIso"], "2026-01-05T01:05:00.000Z");

        let forms_ws = FormsWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            patients: Vec::new(),
            templates: vec![tpl],
            patient_forms: Vec::new(),
        };
        let fv = serde_json::to_value(&forms_ws).unwrap();
        assert_eq!(fv["source"], "database");
        assert_eq!(fv["canMutate"], true);
        assert!(fv["message"].is_null());
        assert!(fv["patientForms"].is_array());

        let files_ws = PatientFilesWorkspace {
            source: "database",
            can_mutate: false,
            message: None,
            files: Vec::new(),
        };
        let pfv = serde_json::to_value(&files_ws).unwrap();
        assert_eq!(pfv["canMutate"], false);
        assert!(pfv["files"].is_array());
    }
}
