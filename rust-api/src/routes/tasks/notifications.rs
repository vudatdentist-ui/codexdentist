use super::work_items::normalize_priority;
use crate::AppState;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleBool, MAX_ARTICLE_LEN, MAX_ID_LEN, MAX_TITLE_LEN, MAX_URL_LEN, is_safe_relative_path,
    optional_text, required_text,
};
use crate::notification_delivery::CREDENTIAL_TEMPLATE_KEYS;
use crate::permissions::{
    MANAGER_ROLES, MUTABLE_TASK_ROLES, ViewKey, can_use_all_clinics, has_any_role,
};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use time::OffsetDateTime;

const STAFF_ROLE_STRINGS: &[&str] = &[
    "OWNER",
    "AREA_MANAGER",
    "CLINIC_MANAGER",
    "DENTIST",
    "HYGIENIST",
    "FRONT_DESK",
    "BILLING",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInAppNotificationRequest {
    pub subject: String,
    pub body: String,
    pub action_url: Option<String>,
    pub priority: Option<String>,
    #[serde(default)]
    pub target_user_ids: Vec<String>,
    #[serde(default)]
    pub target_roles: Vec<String>,
    #[serde(default)]
    pub target_clinic_ids: Vec<String>,
    #[serde(default)]
    pub target_chain_ids: Vec<String>,
    pub target_system: Option<FlexibleBool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInAppNotificationResponse {
    pub ok: bool,
    pub recipient_count: usize,
    pub priority: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryFailedNotificationRequest {
    pub notification_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryFailedNotificationResponse {
    pub ok: bool,
    pub notification_id: String,
    pub status: &'static str,
}

pub async fn create_in_app_notification(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInAppNotificationRequest>,
) -> ApiResult<(StatusCode, Json<CreateInAppNotificationResponse>)> {
    auth.require_view(ViewKey::Dashboard)?;
    let role_ctx = auth.session.role_context();
    if !has_any_role(role_ctx, MANAGER_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let subject = required_text(
        &payload.subject,
        MAX_TITLE_LEN,
        "Notification subject is required.",
    )?;
    let body = required_text(
        &payload.body,
        MAX_ARTICLE_LEN,
        "Notification body is required.",
    )?;
    let raw_action_url = optional_text(
        payload.action_url.as_deref(),
        MAX_URL_LEN,
        "Input field exceeds maximum length.",
    )?;
    let safe_action_url = raw_action_url.filter(|u| is_safe_relative_path(u));
    let priority = normalize_priority(payload.priority.as_deref());

    let target_user_ids = dedup_non_empty(&payload.target_user_ids, MAX_ID_LEN);
    let target_roles: Vec<String> = dedup_non_empty(&payload.target_roles, 32)
        .into_iter()
        .filter(|r| STAFF_ROLE_STRINGS.contains(&r.as_str()))
        .collect();
    let target_clinic_ids = dedup_non_empty(&payload.target_clinic_ids, MAX_ID_LEN);
    let target_chain_ids = dedup_non_empty(&payload.target_chain_ids, MAX_ID_LEN);
    let send_to_system = payload
        .target_system
        .as_ref()
        .is_some_and(FlexibleBool::as_bool);

    if target_user_ids.is_empty()
        && target_roles.is_empty()
        && target_clinic_ids.is_empty()
        && target_chain_ids.is_empty()
        && !send_to_system
    {
        return Err(ApiError::BadRequest(
            "At least one notification target must be specified.",
        ));
    }

    let org_id = &auth.session.organization_id;
    let can_target_all = can_use_all_clinics(role_ctx);
    let allowed_clinic_set: HashSet<&str> = auth
        .accessible_clinic_ids
        .iter()
        .map(String::as_str)
        .collect();
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let chain_clinic_ids: Vec<String> = if !target_chain_ids.is_empty() {
        let rows = if can_target_all {
            tx.query(
                r#"SELECT "id"
                   FROM "Clinic"
                   WHERE "organizationId" = $1
                     AND "active" = true
                     AND "chainId" = ANY($2)"#,
                &[org_id, &target_chain_ids],
            )
            .await?
        } else {
            tx.query(
                r#"SELECT "id"
                   FROM "Clinic"
                   WHERE "organizationId" = $1
                     AND "active" = true
                     AND "chainId" = ANY($2)
                     AND "id" = ANY($3)"#,
                &[org_id, &target_chain_ids, &auth.accessible_clinic_ids],
            )
            .await?
        };
        rows.into_iter().map(|r| r.get(0)).collect()
    } else {
        Vec::new()
    };

    let mut clinic_targets: Vec<String> = target_clinic_ids
        .iter()
        .filter(|id| allowed_clinic_set.contains(id.as_str()))
        .cloned()
        .collect();
    for cid in chain_clinic_ids {
        if !clinic_targets.contains(&cid) {
            clinic_targets.push(cid);
        }
    }

    let candidate_rows = tx
        .query(
            r#"SELECT u."id", u."email"
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."active" = true
                 AND u."role" <> 'PATIENT'::"UserRole"
                 AND (
                     $2 = true
                     OR (cardinality($3::text[]) > 0 AND u."id" = ANY($3))
                     OR (cardinality($4::text[]) > 0 AND u."role"::text = ANY($4))
                     OR (
                         cardinality($5::text[]) > 0
                         AND EXISTS (
                             SELECT 1
                             FROM "UserClinic" uc
                             WHERE uc."userId" = u."id"
                               AND uc."clinicId" = ANY($5)
                         )
                     )
                 )
               ORDER BY u."fullName" ASC"#,
            &[
                org_id,
                &send_to_system,
                &target_user_ids,
                &target_roles,
                &clinic_targets,
            ],
        )
        .await?;

    let candidate_ids: Vec<String> = candidate_rows.iter().map(|r| r.get(0)).collect();
    let mut clinics_by_user: HashMap<String, Vec<String>> = HashMap::new();
    if !candidate_ids.is_empty() {
        let uc_rows = tx
            .query(
                r#"SELECT "userId", "clinicId"
                   FROM "UserClinic"
                   WHERE "userId" = ANY($1)
                   ORDER BY "clinicId" ASC"#,
                &[&candidate_ids],
            )
            .await?;
        for row in uc_rows {
            clinics_by_user
                .entry(row.get(0))
                .or_default()
                .push(row.get(1));
        }
    }

    let mut recipients: Vec<(String, String, Option<String>)> = Vec::new();
    for row in candidate_rows {
        let uid: String = row.get(0);
        let email: String = row.get(1);
        let user_clinics = clinics_by_user.get(&uid).map(Vec::as_slice).unwrap_or(&[]);

        let eligible = can_target_all
            || user_clinics.is_empty()
            || user_clinics
                .iter()
                .any(|cid| allowed_clinic_set.contains(cid.as_str()));
        if !eligible {
            continue;
        }

        let primary_clinic_id = if can_target_all {
            user_clinics.first().cloned()
        } else {
            user_clinics
                .iter()
                .find(|cid| allowed_clinic_set.contains(cid.as_str()))
                .cloned()
        };
        recipients.push((uid, email, primary_clinic_id));
    }

    if recipients.is_empty() {
        return Err(ApiError::BadRequest(
            "No eligible recipients matched the selected targets.",
        ));
    }

    let targets_meta = json!({
        "system": send_to_system,
        "chainIds": target_chain_ids,
        "clinicIds": target_clinic_ids,
        "roles": target_roles,
        "userIds": target_user_ids,
    });
    let metadata = json!({
        "actionUrl": safe_action_url,
        "createdById": auth.session.user_id,
        "createdByName": auth.session.full_name,
        "priority": priority,
        "targets": targets_meta,
        "type": "IN_APP_ANNOUNCEMENT",
    });

    for (uid, email, primary_clinic_id) in &recipients {
        let notif_id = generate_id("ntf_")?;
        tx.execute(
            r#"INSERT INTO "Notification" (
                   "id", "organizationId", "clinicId", "userId", "channel", "status",
                   "recipient", "subject", "body", "sentAt", "metadata", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, 'IN_APP'::"NotificationChannel", 'SENT'::"NotificationStatus",
                   $5, $6, $7, $8, $9, $8, $8
               )"#,
            &[
                &notif_id,
                org_id,
                primary_clinic_id,
                uid,
                email,
                &subject,
                &body,
                &now,
                &metadata,
            ],
        )
        .await?;
    }

    let recipient_count = recipients.len();
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "notification.in_app_broadcast",
            entity_type: "Notification",
            entity_id: None,
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "priority": priority,
                "recipientCount": recipient_count,
                "subject": subject,
                "targets": targets_meta,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateInAppNotificationResponse {
            ok: true,
            recipient_count,
            priority,
        }),
    ))
}

pub async fn retry_failed_notification(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RetryFailedNotificationRequest>,
) -> ApiResult<Json<RetryFailedNotificationResponse>> {
    auth.require_view(ViewKey::Dashboard)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_TASK_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let notification_id = required_text(
        &payload.notification_id,
        MAX_ID_LEN,
        "Notification ID is required.",
    )?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let updated = tx
        .execute(
            r#"UPDATE "Notification"
               SET "status" = 'SCHEDULED'::"NotificationStatus",
                   "scheduledAt" = $1,
                   "sentAt" = NULL,
                   "failedReason" = NULL,
                   "updatedAt" = $1
               WHERE "id" = $2
                 AND "organizationId" = $3
                 AND "status" = 'FAILED'::"NotificationStatus"
                 AND ("templateKey" IS NULL OR "templateKey" <> ALL($5))
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($4))"#,
            &[
                &now,
                &notification_id,
                org_id,
                clinic_ids,
                // Credential links are never stored, so they need a fresh request.
                &CREDENTIAL_TEMPLATE_KEYS,
            ],
        )
        .await?;

    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "notification.retry_scheduled",
            entity_type: "Notification",
            entity_id: Some(&notification_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(RetryFailedNotificationResponse {
        ok: true,
        notification_id,
        status: "SCHEDULED",
    }))
}

fn dedup_non_empty(values: &[String], max_chars: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.chars().count() > max_chars {
            continue;
        }
        if seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    }
    out
}
