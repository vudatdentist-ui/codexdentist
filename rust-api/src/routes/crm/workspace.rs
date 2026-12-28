use super::leads::MUTABLE_CRM_ROLES;
use crate::AppState;
use crate::dates::{iso_utc, vietnam_datetime};
use crate::error::ApiResult;
use crate::input::{MAX_ID_LEN, optional_text};
use crate::permissions::{ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmWorkspaceQuery {
    pub patient_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmPatientOption {
    pub id: String,
    pub patient_code: Option<String>,
    pub name: String,
    pub phone: Option<String>,
    pub clinic_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmLeadSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub patient_id: Option<String>,
    pub owner_name: Option<String>,
    pub status: String,
    pub source: Option<String>,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub campaign_name: Option<String>,
    pub next_follow_up_at: Option<String>,
    pub next_follow_up_at_iso: Option<String>,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmActivitySummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub patient_id: Option<String>,
    pub lead_id: Option<String>,
    pub actor_name: Option<String>,
    pub r#type: String,
    pub channel: Option<String>,
    pub subject: String,
    pub body: Option<String>,
    pub due_at: Option<String>,
    pub due_at_iso: Option<String>,
    pub completed_at: Option<String>,
    pub completed_at_iso: Option<String>,
    pub created_at: String,
    pub created_at_iso: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patients: Vec<CrmPatientOption>,
    pub leads: Vec<CrmLeadSummary>,
    pub activities: Vec<CrmActivitySummary>,
}

pub async fn crm_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<CrmWorkspaceQuery>,
) -> ApiResult<Json<CrmWorkspace>> {
    auth.require_view(ViewKey::Crm)?;

    let patient_filter = optional_text(
        query.patient_id.as_deref(),
        MAX_ID_LEN,
        "patientId is too long.",
    )?;
    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let db = state.pool.get().await?;

    let patient_rows = if let Some(ref pid) = patient_filter {
        db.query(
            r#"SELECT "id", "fullName", "phone", "clinicId", "patientCode"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "id" = $3
               ORDER BY "fullName" ASC"#,
            &[org_id, clinic_ids, pid],
        )
        .await?
    } else {
        db.query(
            r#"SELECT "id", "fullName", "phone", "clinicId", "patientCode"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
               ORDER BY "fullName" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?
    };

    let patients: Vec<CrmPatientOption> = patient_rows
        .into_iter()
        .map(|r| CrmPatientOption {
            id: r.get(0),
            patient_code: r.get(4),
            name: r.get(1),
            phone: Some(r.get::<_, String>(2)),
            clinic_id: r.get(3),
        })
        .collect();

    let lead_rows = if let Some(ref pid) = patient_filter {
        db.query(
            r#"SELECT l."id", l."clinicId", l."patientId", u."fullName", l."status"::text,
                      l."source", l."name", l."phone", l."email", l."campaignName",
                      l."nextFollowUpAt", l."note", l."createdAt"
               FROM "CrmLead" l
               LEFT JOIN "User" u ON u."id" = l."ownerId"
               WHERE l."organizationId" = $1
                 AND (l."clinicId" IS NULL OR l."clinicId" = ANY($2))
                 AND l."patientId" = $3
               ORDER BY l."updatedAt" DESC
               LIMIT 120"#,
            &[org_id, clinic_ids, pid],
        )
        .await?
    } else {
        db.query(
            r#"SELECT l."id", l."clinicId", l."patientId", u."fullName", l."status"::text,
                      l."source", l."name", l."phone", l."email", l."campaignName",
                      l."nextFollowUpAt", l."note", l."createdAt"
               FROM "CrmLead" l
               LEFT JOIN "User" u ON u."id" = l."ownerId"
               WHERE l."organizationId" = $1
                 AND (l."clinicId" IS NULL OR l."clinicId" = ANY($2))
               ORDER BY l."updatedAt" DESC
               LIMIT 120"#,
            &[org_id, clinic_ids],
        )
        .await?
    };

    let leads: Vec<CrmLeadSummary> = lead_rows
        .into_iter()
        .map(|r| {
            let next_follow_up: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(10)
                .map(PrimitiveDateTime::assume_utc);
            let created = r.get::<_, PrimitiveDateTime>(12).assume_utc();
            CrmLeadSummary {
                id: r.get(0),
                clinic_id: r.get(1),
                patient_id: r.get(2),
                owner_name: r.get(3),
                status: r.get(4),
                source: r.get(5),
                name: r.get(6),
                phone: r.get(7),
                email: r.get(8),
                campaign_name: r.get(9),
                next_follow_up_at: next_follow_up.map(vietnam_datetime),
                next_follow_up_at_iso: next_follow_up.map(iso_utc),
                note: r.get(11),
                created_at: vietnam_datetime(created),
            }
        })
        .collect();

    let activity_rows = if let Some(ref pid) = patient_filter {
        db.query(
            r#"SELECT a."id", a."clinicId", a."patientId", a."leadId", u."fullName",
                      a."type"::text, a."channel"::text, a."subject", a."body",
                      a."dueAt", a."completedAt", a."createdAt"
               FROM "CrmActivity" a
               LEFT JOIN "User" u ON u."id" = a."actorId"
               WHERE a."organizationId" = $1
                 AND (a."clinicId" IS NULL OR a."clinicId" = ANY($2))
                 AND a."patientId" = $3
               ORDER BY a."createdAt" DESC
               LIMIT 150"#,
            &[org_id, clinic_ids, pid],
        )
        .await?
    } else {
        db.query(
            r#"SELECT a."id", a."clinicId", a."patientId", a."leadId", u."fullName",
                      a."type"::text, a."channel"::text, a."subject", a."body",
                      a."dueAt", a."completedAt", a."createdAt"
               FROM "CrmActivity" a
               LEFT JOIN "User" u ON u."id" = a."actorId"
               WHERE a."organizationId" = $1
                 AND (a."clinicId" IS NULL OR a."clinicId" = ANY($2))
               ORDER BY a."createdAt" DESC
               LIMIT 150"#,
            &[org_id, clinic_ids],
        )
        .await?
    };

    let activities: Vec<CrmActivitySummary> = activity_rows
        .into_iter()
        .map(|r| {
            let due_at: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(9)
                .map(PrimitiveDateTime::assume_utc);
            let completed_at: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(10)
                .map(PrimitiveDateTime::assume_utc);
            let created = r.get::<_, PrimitiveDateTime>(11).assume_utc();
            CrmActivitySummary {
                id: r.get(0),
                clinic_id: r.get(1),
                patient_id: r.get(2),
                lead_id: r.get(3),
                actor_name: r.get(4),
                r#type: r.get(5),
                channel: r.get(6),
                subject: r.get(7),
                body: r.get(8),
                due_at: due_at.map(vietnam_datetime),
                due_at_iso: due_at.map(iso_utc),
                completed_at: completed_at.map(vietnam_datetime),
                completed_at_iso: completed_at.map(iso_utc),
                created_at: vietnam_datetime(created),
                created_at_iso: iso_utc(created),
            }
        })
        .collect();

    Ok(Json(CrmWorkspace {
        source: "database",
        can_mutate: has_any_role(auth.session.role_context(), MUTABLE_CRM_ROLES),
        message: None,
        patients,
        leads,
        activities,
    }))
}
