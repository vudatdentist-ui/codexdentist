use super::passwords::{hash_password_async, random_hex};
use super::provisioning::{
    WorkspaceCreationInput, WorkspaceProvisionError, create_organization_workspace_tx,
    issue_provisioned_session_response,
};
use super::rate_limit::consume_persistent_rate_limit;
use crate::AppState;
use crate::db::{generate_id, to_utc_primitive};
use crate::error::{ApiError, ApiResult};
use crate::security::extract_client_ip;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use time::macros::time;
use time::{Date, Duration, Month, OffsetDateTime};
use tokio_postgres::Transaction;
use zeroize::Zeroizing;

pub async fn start_demo_action(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if !demo_workspace_enabled() {
        return Err(ApiError::Forbidden);
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let ip_key = client_ip.as_deref().unwrap_or("direct");

    let mut db = state.pool.get().await?;
    consume_persistent_rate_limit(&db, "demo-workspace", ip_key, 3, 86_400).await?;

    let now_dt = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now_dt);

    let active_row = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "Organization"
               WHERE "isDemo" = true
                 AND "demoExpiresAt" > $1"#,
            &[&now_p],
        )
        .await?;
    let active_count: i64 = active_row.get(0);
    if active_count >= i64::from(demo_workspace_limit()) {
        return Err(ApiError::ServiceUnavailable);
    }

    let token = random_hex(6)?;
    let slug = format!("demo-{token}");
    let owner_email = format!("owner+{token}@demo.codexdentist.local");
    let raw_password = Zeroizing::new(random_base64url(24)?);
    let password_hash = hash_password_async(raw_password).await?;
    let expires_at = now_dt + Duration::hours(i64::from(demo_workspace_ttl_hours()));

    let tx = db.transaction().await?;
    let res = create_organization_workspace_tx(
        &tx,
        WorkspaceCreationInput {
            org_name: "Phòng khám Demo Codexdentist",
            slug: &slug,
            owner_email: &owner_email,
            owner_full_name: "Chủ phòng khám Demo",
            password_hash: &password_hash,
            clinic_name: "Codexdentist Demo",
            city: "TP. Hồ Chí Minh",
            address: "Dữ liệu giả lập, không phải địa chỉ thật",
            is_demo: true,
            demo_expires_at: Some(expires_at),
            trial_ends_at: None,
            seed_demo_data: true,
            require_empty_database: false,
            ip_address: client_ip.as_deref(),
        },
    )
    .await;

    let workspace = match res {
        Ok(ws) => {
            tx.commit().await?;
            ws
        }
        Err(WorkspaceProvisionError::Api(err)) => return Err(err),
        Err(_) => return Err(ApiError::ServiceUnavailable),
    };

    issue_provisioned_session_response(&state, &mut db, &headers, client_ip.as_deref(), workspace)
        .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn seed_demo_workspace_data_tx(
    tx: &Transaction<'_>,
    org_id: &str,
    clinic_id: &str,
    chair1_id: &str,
    chair2_id: &str,
    password_hash: &str,
    suffix: &str,
    now_dt: OffsetDateTime,
) -> Result<(), WorkspaceProvisionError> {
    let now_p = to_utc_primitive(now_dt);
    let dentist_id = generate_id("usr_")?;
    let front_desk_id = generate_id("usr_")?;
    let dentist_email = format!("dentist+{suffix}@demo.codexdentist.local");
    let front_desk_email = format!("frontdesk+{suffix}@demo.codexdentist.local");

    tx.execute(
        r#"INSERT INTO "User" (
               "id", "organizationId", "email", "fullName", "passwordHash",
               "role", "active", "operationalStatus", "mustChangePassword",
               "createdAt", "updatedAt"
           )
           VALUES
               ($1, $3, $4, 'BS. Nguyễn Minh Anh', $6, 'DENTIST'::"UserRole", true, 'READY', false, $7, $7),
               ($2, $3, $5, 'Trần Thu Hà', $6, 'FRONT_DESK'::"UserRole", true, 'READY', false, $7, $7)"#,
        &[
            &dentist_id,
            &front_desk_id,
            &org_id,
            &dentist_email,
            &front_desk_email,
            &password_hash,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "UserClinic" ("userId", "clinicId")
           VALUES ($1, $3), ($2, $3)"#,
        &[&dentist_id, &front_desk_id, &clinic_id],
    )
    .await?;

    let ura1 = generate_id("ura_")?;
    let ura2 = generate_id("ura_")?;
    tx.execute(
        r#"INSERT INTO "UserRoleAssignment" (
               "id", "organizationId", "userId", "clinicId", "scopeKey",
               "role", "active", "createdAt", "updatedAt"
           )
           VALUES
               ($1, $3, $4, $6, $6, 'DENTIST'::"UserRole", true, $7, $7),
               ($2, $3, $5, $6, $6, 'FRONT_DESK'::"UserRole", true, $7, $7)"#,
        &[
            &ura1,
            &ura2,
            &org_id,
            &dentist_id,
            &front_desk_id,
            &clinic_id,
            &now_p,
        ],
    )
    .await?;

    let sp1 = generate_id("stf_")?;
    let sp2 = generate_id("stf_")?;
    let short_suffix: String = suffix.chars().take(6).collect();
    let code_bs = format!("BS-{short_suffix}");
    let code_lt = format!("LT-{short_suffix}");
    tx.execute(
        r#"INSERT INTO "StaffProfile" (
               "id", "organizationId", "userId", "clinicId", "employeeCode",
               "title", "department", "contractType", "active", "createdAt", "updatedAt"
           )
           VALUES
               ($1, $3, $4, $6, $7, 'Bác sĩ', 'Lâm sàng', 'FULL_TIME', true, $9, $9),
               ($2, $3, $5, $6, $8, 'Lễ tân', 'Vận hành', 'FULL_TIME', true, $9, $9)"#,
        &[
            &sp1,
            &sp2,
            &org_id,
            &dentist_id,
            &front_desk_id,
            &clinic_id,
            &code_bs,
            &code_lt,
            &now_p,
        ],
    )
    .await?;

    let p1 = generate_id("pat_")?;
    let p2 = generate_id("pat_")?;
    let p3 = generate_id("pat_")?;
    let dob1 = Date::from_calendar_date(1989, Month::April, 12)
        .ok()
        .map(|d| d.with_time(time!(00:00:00)));
    let dob2 = Date::from_calendar_date(1996, Month::September, 28)
        .ok()
        .map(|d| d.with_time(time!(00:00:00)));
    let dob3 = Date::from_calendar_date(2014, Month::February, 8)
        .ok()
        .map(|d| d.with_time(time!(00:00:00)));
    let alerts1: Vec<String> = vec!["Dị ứng Penicillin".to_owned()];
    let alerts_empty: Vec<String> = Vec::new();

    tx.execute(
        r#"INSERT INTO "Patient" (
               "id", "organizationId", "clinicId", "fullName", "dateOfBirth", "phone",
               "gender", "visitReason", "leadSource", "guardianName", "medicalAlerts",
               "createdAt", "updatedAt"
           )
           VALUES
               ($1, $4, $5, 'Nguyễn Hoàng Nam', $6, '0901000001', 'Nam', 'Khám tổng quát và cạo vôi', 'FACEBOOK', NULL, $9, $11, $11),
               ($2, $4, $5, 'Lê Bảo Ngọc', $7, '0901000002', 'Nữ', 'Tư vấn chỉnh nha', 'REFERRAL', NULL, $10, $11, $11),
               ($3, $4, $5, 'Phạm Gia Huy', $8, '0901000003', 'Nam', 'Khám răng trẻ em', 'WALK_IN', 'Phạm Quốc Tuấn', $10, $11, $11)"#,
        &[
            &p1,
            &p2,
            &p3,
            &org_id,
            &clinic_id,
            &dob1,
            &dob2,
            &dob3,
            &alerts1,
            &alerts_empty,
            &now_p,
        ],
    )
    .await?;

    let a1 = generate_id("apt_")?;
    let a2 = generate_id("apt_")?;
    let a3 = generate_id("apt_")?;
    let a1_start = to_utc_primitive(now_dt + Duration::hours(1));
    let a1_end = to_utc_primitive(now_dt + Duration::hours(2));
    let a2_start = to_utc_primitive(now_dt - Duration::minutes(30));
    let a2_end = to_utc_primitive(now_dt + Duration::minutes(30));
    let a3_start = to_utc_primitive(now_dt + Duration::hours(25));
    let a3_end = to_utc_primitive(now_dt + Duration::hours(25) + Duration::minutes(45));

    tx.execute(
        r#"INSERT INTO "Appointment" (
               "id", "clinicId", "patientId", "providerId", "chairId",
               "status", "startsAt", "endsAt", "reason", "source",
               "createdAt", "updatedAt"
           )
           VALUES
               ($1, $4, $5, $8, $9, 'CONFIRMED'::"AppointmentStatus", $11, $12, 'Khám tổng quát', 'demo', $17, $17),
               ($2, $4, $6, $8, $10, 'ARRIVED'::"AppointmentStatus", $13, $14, 'Tư vấn chỉnh nha', 'demo', $17, $17),
               ($3, $4, $7, $8, $9, 'REQUESTED'::"AppointmentStatus", $15, $16, 'Khám răng trẻ em', 'demo', $17, $17)"#,
        &[
            &a1, &a2, &a3, &clinic_id, &p1, &p2, &p3, &dentist_id, &chair1_id, &chair2_id,
            &a1_start, &a1_end, &a2_start, &a2_end, &a3_start, &a3_end, &now_p,
        ],
    )
    .await?;

    let note_id = generate_id("not_")?;
    tx.execute(
        r#"INSERT INTO "ClinicalNote" (
               "id", "patientId", "authorId", "subjective", "objective",
               "assessment", "plan", "lockedAt", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3,
               'Ê buốt nhẹ khi uống lạnh.',
               'Cao răng mức độ trung bình, nướu viêm nhẹ.',
               'Viêm nướu do mảng bám.',
               'Cạo vôi, đánh bóng và hướng dẫn vệ sinh răng miệng.',
               $4, $4, $4
           )"#,
        &[&note_id, &p1, &dentist_id, &now_p],
    )
    .await?;

    Ok(())
}

fn demo_workspace_enabled() -> bool {
    demo_workspace_enabled_from(|k| std::env::var(k).ok())
}

fn demo_workspace_enabled_from<F: Fn(&str) -> Option<String>>(lookup: F) -> bool {
    lookup("DEMO_WORKSPACE_ENABLED").as_deref().map(str::trim) == Some("true")
}

fn demo_workspace_ttl_hours() -> u32 {
    demo_workspace_ttl_hours_from(|k| std::env::var(k).ok())
}

fn demo_workspace_ttl_hours_from<F: Fn(&str) -> Option<String>>(lookup: F) -> u32 {
    lookup("DEMO_WORKSPACE_TTL_HOURS")
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map(|n| n.clamp(1, 72) as u32)
        .unwrap_or(24)
}

fn demo_workspace_limit() -> u32 {
    demo_workspace_limit_from(|k| std::env::var(k).ok())
}

fn demo_workspace_limit_from<F: Fn(&str) -> Option<String>>(lookup: F) -> u32 {
    lookup("DEMO_WORKSPACE_LIMIT")
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map(|n| n.clamp(1, 250) as u32)
        .unwrap_or(30)
}

fn random_base64url(num_bytes: usize) -> ApiResult<String> {
    let mut bytes = vec![0u8; num_bytes];
    getrandom::fill(&mut bytes).map_err(|err| ApiError::from_internal("random_base64url", err))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::onboarding::first_run::deployment_mode_from;
    use crate::routes::onboarding::trial::trial_signup_enabled_from;
    use std::collections::HashMap;

    #[test]
    fn env_gating_helpers_match_ts_defaults_and_bounds() {
        let map_lookup = |pairs: &[(&str, &str)]| {
            let map: HashMap<String, String> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            move |k: &str| map.get(k).cloned()
        };

        assert_eq!(deployment_mode_from(map_lookup(&[])), "hosted");
        assert_eq!(
            deployment_mode_from(map_lookup(&[("DEPLOYMENT_MODE", "self-hosted")])),
            "self-hosted"
        );
        assert!(trial_signup_enabled_from(map_lookup(&[])));
        assert!(!trial_signup_enabled_from(map_lookup(&[(
            "DEPLOYMENT_MODE",
            "self-hosted"
        )])));
        assert!(trial_signup_enabled_from(map_lookup(&[
            ("DEPLOYMENT_MODE", "self-hosted"),
            ("TRIAL_SIGNUP_ENABLED", "true"),
        ])));
        assert!(!demo_workspace_enabled_from(map_lookup(&[])));
        assert!(demo_workspace_enabled_from(map_lookup(&[(
            "DEMO_WORKSPACE_ENABLED",
            "true"
        )])));
        assert_eq!(demo_workspace_ttl_hours_from(map_lookup(&[])), 24);
        assert_eq!(
            demo_workspace_ttl_hours_from(map_lookup(&[("DEMO_WORKSPACE_TTL_HOURS", "999")])),
            72
        );
        assert_eq!(
            demo_workspace_limit_from(map_lookup(&[("DEMO_WORKSPACE_LIMIT", "0")])),
            1
        );
    }
}
