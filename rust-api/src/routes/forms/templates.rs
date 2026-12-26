use crate::AppState;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use crate::permissions::{MUTABLE_FORMS_ROLES, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;

const ALLOWED_FORM_TYPES: &[&str] = &[
    "CONSENT",
    "INTAKE",
    "MEDICAL_HISTORY",
    "POST_OP",
    "FINANCIAL_POLICY",
    "CUSTOM",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFormTemplateRequest {
    #[serde(rename = "type")]
    pub template_type: String,
    pub code: String,
    pub name: String,
    pub version: Option<String>,
    pub body: Option<String>,
    #[serde(default)]
    pub requires_signature: bool,
    pub schema: Option<Value>,
    pub clinic_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormTemplateResponse {
    pub ok: bool,
    pub template_id: String,
    pub code: String,
    pub version: String,
}

/// POST /api/v1/forms/templates
pub async fn create_form_template(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateFormTemplateRequest>,
) -> ApiResult<Json<FormTemplateResponse>> {
    auth.require_view(ViewKey::Forms)?;
    if !can_mutate_forms(&auth) {
        return Err(ApiError::Forbidden);
    }

    let template_type = payload.template_type.trim().to_uppercase();
    let code = payload.code.trim().to_uppercase();
    let name = payload.name.trim().to_owned();
    let version = non_empty(payload.version.as_deref())
        .map(str::to_owned)
        .unwrap_or_else(|| "1.0".to_owned());
    let body = non_empty(payload.body.as_deref()).map(str::to_owned);
    let clinic_id = non_empty(payload.clinic_id.as_deref()).map(str::to_owned);

    if !ALLOWED_FORM_TYPES.contains(&template_type.as_str())
        || code.is_empty()
        || code.len() > 64
        || name.is_empty()
        || name.len() > 200
        || version.len() > 32
    {
        return Err(ApiError::BadRequest(
            "Valid form template type, code, and name are required.",
        ));
    }

    if let Some(ref cid) = clinic_id
        && !auth
            .accessible_clinic_ids
            .iter()
            .any(|allowed| allowed == cid)
    {
        return Err(ApiError::Forbidden);
    }

    let schema = payload.schema.unwrap_or_else(|| {
        json!({
            "fields": [
                {
                    "id": "notes",
                    "label": "Responses",
                    "type": "textarea",
                    "required": true,
                }
            ]
        })
    });

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    if let Some(ref cid) = clinic_id {
        let valid_clinic = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Clinic"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[cid, &auth.session.organization_id],
            )
            .await?;
        if valid_clinic.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let new_id = generate_id("ftpl_")?;
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let row = tx
        .query_one(
            r#"INSERT INTO "FormTemplate"
                ("id", "organizationId", "clinicId", "createdById", "type", "code", "name",
                 "version", "schema", "body", "requiresSignature", "active", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5::text::"FormTemplateType", $6, $7,
                 $8, $9, $10, $11, true, $12, $12
               )
               ON CONFLICT ("organizationId", "code", "version") DO UPDATE SET
                 "type" = EXCLUDED."type",
                 "name" = EXCLUDED."name",
                 "body" = EXCLUDED."body",
                 "requiresSignature" = EXCLUDED."requiresSignature",
                 "active" = true,
                 "schema" = EXCLUDED."schema",
                 "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_id,
                &auth.session.organization_id,
                &clinic_id,
                &actor_id,
                &template_type,
                &code,
                &name,
                &version,
                &schema,
                &body,
                &payload.requires_signature,
                &now_p,
            ],
        )
        .await?;

    let template_id: String = row.get(0);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "form_template.upserted",
            entity_type: "FormTemplate",
            entity_id: Some(&template_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "version": version,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(FormTemplateResponse {
        ok: true,
        template_id,
        code,
        version,
    }))
}

pub(super) fn can_mutate_forms(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), MUTABLE_FORMS_ROLES)
}
