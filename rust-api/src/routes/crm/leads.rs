use crate::AppState;
use crate::dates::optional_day;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    MAX_EMAIL_LEN, MAX_ID_LEN, MAX_NAME_LEN, MAX_NOTE_LEN, MAX_PHONE_LEN, MAX_TEXT_LEN,
    optional_text, required_text,
};
use crate::permissions::{AppRole, ViewKey, can_use_all_clinics, has_any_role};
use crate::routes::settings::responses::ActionMutationResponse;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

pub(super) const MUTABLE_CRM_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

const LEAD_STATUSES: &[&str] = &[
    "NEW",
    "CONTACTED",
    "CONSULT_BOOKED",
    "VISITED",
    "CONVERTED",
    "LOST",
    "RECALL",
];

const PATIENT_LEAD_SOURCES: &[&str] = &[
    "WALK_IN",
    "FACEBOOK_ADS",
    "GOOGLE_ADS",
    "TIKTOK",
    "SOCIAL",
    "TELESALE",
    "WEBSITE",
    "ZALO",
    "PATIENT_REFERRAL",
    "STAFF_REFERRAL",
    "PARTNER",
    "OTHER",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCrmLeadRequest {
    pub name: String,
    pub clinic_id: Option<String>,
    pub patient_id: Option<String>,
    pub source: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub campaign_name: Option<String>,
    pub next_follow_up_at: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCrmLeadStatusRequest {
    pub lead_id: String,
    pub status: String,
    pub lost_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertCrmLeadToPatientRequest {
    pub lead_id: String,
}

pub(super) struct ScopedCrmLead {
    pub(super) id: String,
    pub(super) clinic_id: Option<String>,
    pub(super) patient_id: Option<String>,
    pub(super) name: String,
    pub(super) phone: Option<String>,
    pub(super) email: Option<String>,
    pub(super) source: Option<String>,
    pub(super) next_follow_up_at: Option<PrimitiveDateTime>,
}

pub async fn create_crm_lead(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateCrmLeadRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let name = required_text(&payload.name, MAX_NAME_LEN, "Lead name is required.")?;
    let resolved_clinic = normalize_crm_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let patient_id = optional_text(
        payload.patient_id.as_deref(),
        MAX_ID_LEN,
        "patientId is too long.",
    )?;
    let next_follow_up_at = optional_day(
        payload.next_follow_up_at.as_deref(),
        "Invalid calendar date.",
    )?;
    let source_in = optional_text(payload.source.as_deref(), 64, "source is too long.")?;
    let phone_in = optional_text(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let email_in = optional_text(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "email is too long.",
    )?;
    let campaign_name = optional_text(
        payload.campaign_name.as_deref(),
        MAX_NAME_LEN,
        "campaignName is too long.",
    )?;
    let note = optional_text(payload.note.as_deref(), MAX_NOTE_LEN, "note is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let (lead_clinic_id, linked_patient_id, final_name, final_phone, final_email, final_source) =
        if let Some(ref pid) = patient_id {
            let prow = tx
                .query_opt(
                    r#"SELECT "id", "clinicId", "fullName", "phone", "email", "leadSource"
                       FROM "Patient"
                       WHERE "id" = $1
                         AND "organizationId" = $2
                         AND "clinicId" = ANY($3)"#,
                    &[pid, org_id, &auth.accessible_clinic_ids],
                )
                .await?
                .ok_or(ApiError::NotFound)?;
            let p_id: String = prow.get(0);
            let p_cid: String = prow.get(1);
            let p_name: String = prow.get(2);
            let p_phone: String = prow.get(3);
            let p_email: Option<String> = prow.get(4);
            let p_source: String = prow.get(5);
            (
                Some(p_cid),
                Some(p_id),
                p_name,
                Some(p_phone),
                p_email.or(email_in),
                source_in.or(Some(p_source)),
            )
        } else {
            (resolved_clinic, None, name, phone_in, email_in, source_in)
        };

    let lead_id = generate_id("lead_")?;
    let follow_up_p = next_follow_up_at.map(to_utc_primitive);

    tx.execute(
        r#"INSERT INTO "CrmLead"
            ("id", "organizationId", "clinicId", "patientId", "ownerId", "status",
             "source", "name", "phone", "email", "campaignName", "nextFollowUpAt",
             "note", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, 'NEW'::"LeadStatus",
             $6, $7, $8, $9, $10, $11,
             $12, $13, $13
           )"#,
        &[
            &lead_id,
            org_id,
            &lead_clinic_id,
            &linked_patient_id,
            &actor_id,
            &final_source,
            &final_name,
            &final_phone,
            &final_email,
            &campaign_name,
            &follow_up_p,
            &note,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "crm_lead.created",
            entity_type: "CrmLead",
            entity_id: Some(&lead_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": lead_clinic_id,
                "patientId": linked_patient_id,
                "source": final_source,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: lead_id,
            status: Some("NEW".to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: linked_patient_id,
            created_count: None,
        }),
    ))
}

pub async fn update_crm_lead_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateCrmLeadStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let lead_id = required_text(&payload.lead_id, MAX_ID_LEN, "leadId is required.")?;
    let status = LEAD_STATUSES
        .iter()
        .copied()
        .find(|s| *s == payload.status.trim())
        .ok_or(ApiError::BadRequest("Invalid lead status."))?;
    let lost_reason = if status == "LOST" {
        optional_text(
            payload.lost_reason.as_deref(),
            MAX_TEXT_LEN,
            "lostReason is too long.",
        )?
    } else {
        None
    };

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let converted_at: Option<PrimitiveDateTime> = if status == "CONVERTED" {
        Some(now_p)
    } else {
        None
    };

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let lead = find_scoped_crm_lead(&tx, &auth, &lead_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    tx.execute(
        r#"UPDATE "CrmLead"
           SET "status" = $1::text::"LeadStatus",
               "convertedAt" = $2,
               "lostReason" = $3,
               "updatedAt" = $4
           WHERE "id" = $5 AND "organizationId" = $6"#,
        &[
            &status,
            &converted_at,
            &lost_reason,
            &now_p,
            &lead.id,
            org_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "crm_lead.status_updated",
            entity_type: "CrmLead",
            entity_id: Some(&lead.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "status": status })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: lead.id,
            status: Some(status.to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

pub async fn convert_crm_lead_to_patient(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ConvertCrmLeadToPatientRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let lead_id = required_text(&payload.lead_id, MAX_ID_LEN, "leadId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("crm_lead", &lead_id)]).await?;

    let lead = find_scoped_crm_lead(&tx, &auth, &lead_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    if let Some(existing_pid) = lead.patient_id {
        tx.execute(
            r#"UPDATE "CrmLead"
               SET "status" = 'CONVERTED'::"LeadStatus",
                   "convertedAt" = $1,
                   "updatedAt" = $1
               WHERE "id" = $2 AND "organizationId" = $3"#,
            &[&now_p, &lead.id, org_id],
        )
        .await?;

        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id,
                action: "crm_lead.converted",
                entity_type: "CrmLead",
                entity_id: Some(&lead.id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "patientId": existing_pid,
                    "linkedExistingPatient": true,
                })),
            },
        )
        .await?;

        tx.commit().await?;

        return Ok((
            StatusCode::OK,
            Json(ActionMutationResponse {
                ok: true,
                id: lead.id,
                status: Some("CONVERTED".to_owned()),
                active: None,
                domain: None,
                setup_email: None,
                patient_id: Some(existing_pid),
                created_count: None,
            }),
        ));
    }

    let phone = lead
        .phone
        .filter(|p| !p.trim().is_empty())
        .ok_or(ApiError::BadRequest(
            "Lead phone number is required to convert to a patient.",
        ))?;

    let clinic_id = lead
        .clinic_id
        .or_else(|| auth.session.active_clinic_id.clone())
        .or_else(|| auth.accessible_clinic_ids.first().cloned())
        .ok_or(ApiError::Forbidden)?;

    if !auth.accessible_clinic_ids.contains(&clinic_id) {
        return Err(ApiError::Forbidden);
    }

    let active_clinic = tx
        .query_opt(
            r#"SELECT "id"
               FROM "Clinic"
               WHERE "id" = $1 AND "organizationId" = $2 AND "active" = true"#,
            &[&clinic_id, org_id],
        )
        .await?
        .is_some();
    if !active_clinic {
        return Err(ApiError::NotFound);
    }

    let existing_patient = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "organizationId" = $1 AND "phone" = $2"#,
            &[org_id, &phone],
        )
        .await?;

    let (patient_id, reused_existing) = if let Some(prow) = existing_patient {
        let p_id: String = prow.get(0);
        let p_cid: String = prow.get(1);
        if !auth.accessible_clinic_ids.contains(&p_cid) {
            return Err(ApiError::Forbidden);
        }
        (p_id, true)
    } else {
        let new_pid = generate_id("pat_")?;
        let lead_source = crm_lead_source_to_patient_source(lead.source.as_deref());
        let empty_alerts: Vec<String> = Vec::new();
        tx.execute(
            r#"INSERT INTO "Patient"
                ("id", "organizationId", "clinicId", "fullName", "phone", "email",
                 "leadSource", "medicalAlerts", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)"#,
            &[
                &new_pid,
                org_id,
                &clinic_id,
                &lead.name,
                &phone,
                &lead.email,
                &lead_source,
                &empty_alerts,
                &now_p,
            ],
        )
        .await?;
        (new_pid, false)
    };

    tx.execute(
        r#"UPDATE "CrmLead"
           SET "patientId" = $1,
               "clinicId" = $2,
               "status" = 'CONVERTED'::"LeadStatus",
               "convertedAt" = $3,
               "updatedAt" = $3
           WHERE "id" = $4 AND "organizationId" = $5"#,
        &[&patient_id, &clinic_id, &now_p, &lead.id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "crm_lead.converted",
            entity_type: "CrmLead",
            entity_id: Some(&lead.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "reusedExistingPatient": reused_existing,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: lead.id,
            status: Some("CONVERTED".to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: Some(patient_id),
            created_count: None,
        }),
    ))
}

pub(super) fn require_crm_write(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Crm)?;
    if has_any_role(auth.session.role_context(), MUTABLE_CRM_ROLES) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

pub(super) async fn find_scoped_crm_lead(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    lead_id: &str,
) -> ApiResult<Option<ScopedCrmLead>> {
    let row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "patientId", "name", "phone", "email",
                      "source", "nextFollowUpAt"
               FROM "CrmLead"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[
                &lead_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    Ok(row.map(|r| ScopedCrmLead {
        id: r.get(0),
        clinic_id: r.get(1),
        patient_id: r.get(2),
        name: r.get(3),
        phone: r.get(4),
        email: r.get(5),
        source: r.get(6),
        next_follow_up_at: r.get(7),
    }))
}

fn normalize_crm_clinic_id(raw: Option<&str>, auth: &AuthContext) -> ApiResult<Option<String>> {
    let candidate = raw.map(str::trim).unwrap_or("");
    if candidate.is_empty() || candidate.eq_ignore_ascii_case("all") {
        if can_use_all_clinics(auth.session.role_context()) {
            return Ok(None);
        }
        return Ok(auth
            .session
            .active_clinic_id
            .clone()
            .or_else(|| auth.accessible_clinic_ids.first().cloned()));
    }
    if candidate.len() > MAX_ID_LEN {
        return Err(ApiError::BadRequest("clinicId is too long."));
    }
    if !auth.accessible_clinic_ids.iter().any(|id| id == candidate) {
        return Err(ApiError::Forbidden);
    }
    Ok(Some(candidate.to_owned()))
}

fn crm_lead_source_to_patient_source(source: Option<&str>) -> &'static str {
    let raw = source.unwrap_or("").trim().to_uppercase();
    let mut normalized = String::with_capacity(raw.len());
    let mut prev_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            normalized.push(ch);
            prev_underscore = false;
        } else if !prev_underscore && !normalized.is_empty() {
            normalized.push('_');
            prev_underscore = true;
        }
    }
    let cleaned = normalized.trim_end_matches('_');
    PATIENT_LEAD_SOURCES
        .iter()
        .copied()
        .find(|candidate| *candidate == cleaned)
        .unwrap_or("OTHER")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::permissions::RoleAssignment;
    use crate::routes::settings::source_commission::receipt_commission;
    use crate::routes::settings::staff_accounts::is_org_scoped_role;
    use crate::session::{AppSession, AppSessionClinic};

    fn make_auth(role: AppRole, email: &str, clinics: &[&str]) -> AuthContext {
        let session = AppSession {
            session_id: "sess_1".to_owned(),
            user_id: "usr_actor".to_owned(),
            email: email.to_owned(),
            full_name: "Actor User".to_owned(),
            role,
            roles: vec![role],
            role_assignments: vec![RoleAssignment {
                role,
                organization_id: "org_1".to_owned(),
                clinic_id: if is_org_scoped_role(role) {
                    None
                } else {
                    clinics.first().map(|s| (*s).to_owned())
                },
            }],
            organization_id: "org_1".to_owned(),
            organization_name: "Test Dental".to_owned(),
            organization_slug: Some("testdental".to_owned()),
            organization_domain: Some("testdental.codexdentist.com".to_owned()),
            is_demo: false,
            workspace_expires_at: None,
            clinic_ids: clinics.iter().map(|s| (*s).to_owned()).collect(),
            clinics: clinics
                .iter()
                .map(|id| AppSessionClinic {
                    id: (*id).to_owned(),
                    name: (*id).to_owned(),
                    city: "HCMC".to_owned(),
                })
                .collect(),
            active_clinic_id: clinics.first().map(|s| (*s).to_owned()),
            expires_at: 2_000_000_000_000,
        };
        AuthContext {
            effective_roles: vec![role],
            accessible_clinic_ids: clinics.iter().map(|s| (*s).to_owned()).collect(),
            session,
        }
    }

    #[test]
    fn crm_rbac_and_lead_source_mapping() {
        let billing = make_auth(AppRole::Billing, "bill@clinic.vn", &["c1"]);
        let front_desk = make_auth(AppRole::FrontDesk, "fd@clinic.vn", &["c1"]);
        let patient = make_auth(AppRole::Patient, "p@clinic.vn", &["c1"]);

        // Billing works in the patient record but neither reads nor changes CRM
        assert_eq!(billing.require_view(ViewKey::Crm), Err(ApiError::Forbidden));
        assert_eq!(require_crm_write(&billing), Err(ApiError::Forbidden));

        // FrontDesk can read and mutate CRM
        assert!(front_desk.require_view(ViewKey::Crm).is_ok());
        assert!(require_crm_write(&front_desk).is_ok());

        // Patient denied both
        assert_eq!(patient.require_view(ViewKey::Crm), Err(ApiError::Forbidden));

        assert_eq!(
            crm_lead_source_to_patient_source(Some("facebook ads")),
            "FACEBOOK_ADS"
        );
        assert_eq!(crm_lead_source_to_patient_source(Some("unknown")), "OTHER");
        assert_eq!(receipt_commission(1_000_000.0, 5.0, 50_000.0), 100_000.0);
        assert_eq!(receipt_commission(0.0, 5.0, 50_000.0), 0.0);
    }
}
