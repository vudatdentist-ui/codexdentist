use crate::AppState;
use crate::dates::{vietnam_date, vietnam_date_key, vietnam_datetime_english};
use crate::db::to_utc_primitive;
use crate::error::ApiResult;
use crate::money::cents_to_f64;
use crate::permissions::{AppRole, ViewKey, can_use_all_clinics, has_any_role};
use crate::routes::jobs::notifications::notification_delivery_mode;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

const MUTABLE_SETTINGS_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChairOption {
    pub id: String,
    pub clinic_id: String,
    pub name: String,
    pub specialty: Option<String>,
    pub active: bool,
    pub operational_status: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsClinicOption {
    pub id: String,
    pub organization_id: String,
    pub organization_name: String,
    pub chain_id: Option<String>,
    pub chain_name: Option<String>,
    pub name: String,
    pub city: String,
    pub address: String,
    pub phone: Option<String>,
    pub active: bool,
    pub chairs: Vec<SettingsChairOption>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChainOption {
    pub id: String,
    pub owner_id: Option<String>,
    pub owner_name: Option<String>,
    pub owner_email: Option<String>,
    pub name: String,
    pub legal_name: Option<String>,
    pub brand_name: Option<String>,
    pub tax_code: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub website: Option<String>,
    pub specialty: String,
    pub active: bool,
    pub clinic_count: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsOrganizationOption {
    pub id: String,
    pub name: String,
    pub slug: Option<String>,
    pub primary_domain: Option<String>,
    pub owner_count: i64,
    pub clinic_count: i64,
    pub user_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffRoleAssignmentSummary {
    pub id: String,
    pub role: AppRole,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub scope: &'static str,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffMemberSummary {
    pub id: String,
    pub full_name: String,
    pub email: String,
    pub phone: Option<String>,
    pub role: AppRole,
    pub role_assignments: Vec<StaffRoleAssignmentSummary>,
    pub active: bool,
    pub staff_profile_id: Option<String>,
    pub employee_code: Option<String>,
    pub title: Option<String>,
    pub department: Option<String>,
    pub contract_type: Option<String>,
    pub base_salary: Option<String>,
    pub hire_date: Option<String>,
    pub hire_date_iso: Option<String>,
    pub date_of_birth: Option<String>,
    pub date_of_birth_iso: Option<String>,
    pub gender: Option<String>,
    pub primary_clinic_id: Option<String>,
    pub avatar_url: Option<String>,
    pub can_create_password_setup: bool,
    pub must_change_password: bool,
    pub password_changed_at: Option<String>,
    pub has_pending_password_setup: bool,
    pub clinics: Vec<SettingsClinicOption>,
    pub last_login_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedClinicSummary {
    pub clinic_id: String,
    pub organization_id: String,
    pub organization_name: String,
    pub name: String,
    pub city: String,
    pub patient_count: i64,
    pub appointment_count: i64,
    pub invoice_count: i64,
    pub receipt_count: i64,
    pub staff_count: i64,
    pub latest_activity_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogSummary {
    pub id: String,
    pub actor: String,
    pub action: String,
    pub entity_type: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettingsSummary {
    pub delivery_mode: String,
    pub resend_from_email: Option<String>,
    pub recent_failed: i64,
    pub recent_sent: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCommissionPolicySummary {
    pub id: String,
    pub source: String,
    pub name: String,
    pub owner_label: Option<String>,
    pub rate_percent: f64,
    pub fixed_amount: f64,
    pub monthly_budget: Option<f64>,
    pub trigger: String,
    pub active: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCommissionAccrualSummary {
    pub id: String,
    pub clinic_id: String,
    pub clinic_name: String,
    pub patient_id: String,
    pub patient_name: String,
    pub receipt_no: String,
    pub source: String,
    pub base_amount: f64,
    pub commission_amount: f64,
    pub status: String,
    pub earned_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCommissionWorkspaceSummary {
    pub policies: Vec<SourceCommissionPolicySummary>,
    pub accruals: Vec<SourceCommissionAccrualSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub can_manage_systems: bool,
    pub message: Option<String>,
    pub chains: Vec<SettingsChainOption>,
    pub organizations: Vec<SettingsOrganizationOption>,
    pub clinics: Vec<SettingsClinicOption>,
    pub staff: Vec<StaffMemberSummary>,
    pub archived_clinics: Vec<ArchivedClinicSummary>,
    pub audit_logs: Vec<AuditLogSummary>,
    pub notification_settings: NotificationSettingsSummary,
    pub source_commission: SourceCommissionWorkspaceSummary,
}

pub async fn settings_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<SettingsWorkspace>> {
    auth.require_view(ViewKey::Settings)?;

    let can_manage_systems = auth.is_platform_operator(&state.config);
    let manages_all_clinics = can_use_all_clinics(auth.session.role_context());
    let org_id = &auth.session.organization_id;
    let db = state.pool.get().await?;

    let settings_clinic_ids: Vec<String> = if manages_all_clinics {
        db.query(
            r#"SELECT "id" FROM "Clinic" WHERE "organizationId" = $1"#,
            &[org_id],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect()
    } else {
        auth.accessible_clinic_ids.clone()
    };
    let scope = Scope {
        db: &db,
        auth: &auth,
        org_id,
        settings_clinic_ids: &settings_clinic_ids,
        can_manage_systems,
        manages_all_clinics,
    };
    let organizations = load_organizations(&scope).await?;
    let chains = load_chains(&scope).await?;
    let clinics = load_clinics(&scope).await?;
    let staff = load_staff(&scope).await?;
    let archived_clinics = load_archived_clinics(&scope, &clinics).await?;
    let audit_logs = load_audit_logs(&scope).await?;
    let (recent_sent, recent_failed) = count_recent_notifications(&scope).await?;

    let notification_settings = NotificationSettingsSummary {
        delivery_mode: notification_delivery_mode(state.config.is_production)
            .unwrap_or_else(|_| "disabled".to_owned()),
        resend_from_email: notification_from_email(),
        recent_failed,
        recent_sent,
    };
    let policies = load_source_commission_policies(&scope).await?;
    let accruals = load_source_commission_accruals(&scope).await?;

    let can_mutate = has_any_role(auth.session.role_context(), MUTABLE_SETTINGS_ROLES);
    let message = if staff.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(SettingsWorkspace {
        source: "database",
        can_mutate,
        can_manage_systems,
        message,
        chains,
        organizations,
        clinics,
        staff,
        archived_clinics,
        audit_logs,
        notification_settings,
        source_commission: SourceCommissionWorkspaceSummary { policies, accruals },
    }))
}

async fn load_staff(scope: &Scope<'_>) -> ApiResult<Vec<StaffMemberSummary>> {
    let Scope {
        db,
        auth,
        org_id,
        settings_clinic_ids,
        manages_all_clinics,
        ..
    } = *scope;
    let user_rows = if manages_all_clinics {
        db.query(
            r#"SELECT u."id", u."fullName", u."email", u."phone", u."role"::text, u."active",
                      u."mustChangePassword", u."passwordChangedAt", u."lastLoginAt",
                      sp."id", sp."employeeCode", sp."title", sp."department",
                      sp."contractType", sp."baseSalary"::text, sp."hireDate",
                      sp."dateOfBirth", sp."gender", sp."clinicId",
                      sp."avatarStorageKey", sp."avatarThumbnailStorageKey"
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."organizationId" = $1
               ORDER BY u."fullName" ASC"#,
            &[org_id],
        )
        .await?
    } else {
        db.query(
            r#"SELECT u."id", u."fullName", u."email", u."phone", u."role"::text, u."active",
                      u."mustChangePassword", u."passwordChangedAt", u."lastLoginAt",
                      sp."id", sp."employeeCode", sp."title", sp."department",
                      sp."contractType", sp."baseSalary"::text, sp."hireDate",
                      sp."dateOfBirth", sp."gender", sp."clinicId",
                      sp."avatarStorageKey", sp."avatarThumbnailStorageKey"
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."organizationId" = $1
                 AND EXISTS (
                   SELECT 1 FROM "UserClinic" uc
                   WHERE uc."userId" = u."id" AND uc."clinicId" = ANY($2)
                 )
               ORDER BY u."fullName" ASC"#,
            &[org_id, &settings_clinic_ids],
        )
        .await?
    };

    let staff_user_ids: Vec<String> = user_rows.iter().map(|r| r.get(0)).collect();
    let mut assignments_by_user = load_role_assignments(scope, &staff_user_ids).await?;
    let mut clinics_by_user = load_staff_clinics(scope, &staff_user_ids).await?;
    let pending_reset_users = load_pending_resets(scope, &staff_user_ids).await?;

    Ok(user_rows
        .into_iter()
        .map(|r| {
            let uid: String = r.get(0);
            let role_raw: String = r.get(4);
            let role = AppRole::from_db_str(&role_raw).unwrap_or(AppRole::FrontDesk);
            let pwd_changed: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(7)
                .map(PrimitiveDateTime::assume_utc);
            let last_login: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(8)
                .map(PrimitiveDateTime::assume_utc);
            let hire_date: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(15)
                .map(PrimitiveDateTime::assume_utc);
            let dob: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(16)
                .map(PrimitiveDateTime::assume_utc);
            let sp_clinic_id: Option<String> = r.get(18);
            let avatar_key: Option<String> = r.get(19);
            let thumb_key: Option<String> = r.get(20);
            let avatar_url = if thumb_key.is_some() || avatar_key.is_some() {
                Some(format!("/staff-avatars/{uid}?variant=thumbnail"))
            } else {
                None
            };
            let user_clinics = clinics_by_user.remove(&uid).unwrap_or_default();
            let primary_clinic_id =
                sp_clinic_id.or_else(|| user_clinics.first().map(|c| c.id.clone()));
            let role_assignments = assignments_by_user.remove(&uid).unwrap_or_default();
            let has_pending_password_setup = pending_reset_users.contains(&uid);
            let can_create_password_setup = uid != auth.session.user_id;

            StaffMemberSummary {
                id: uid,
                full_name: r.get(1),
                email: r.get(2),
                phone: r.get(3),
                role,
                role_assignments,
                active: r.get(5),
                staff_profile_id: r.get(9),
                employee_code: r.get(10),
                title: r.get(11),
                department: r.get(12),
                contract_type: r.get(13),
                base_salary: r.get(14),
                hire_date: hire_date.map(vietnam_date),
                hire_date_iso: hire_date.map(vietnam_date_key),
                date_of_birth: dob.map(vietnam_date),
                date_of_birth_iso: dob.map(vietnam_date_key),
                gender: r.get(17),
                primary_clinic_id,
                avatar_url,
                can_create_password_setup,
                must_change_password: r.get(6),
                password_changed_at: pwd_changed.map(vietnam_datetime_english),
                has_pending_password_setup,
                clinics: user_clinics,
                last_login_at: last_login.map(vietnam_datetime_english),
            }
        })
        .collect())
}

/// What the reader may see: their clinics, every clinic of the organization, or every organization.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    auth: &'a AuthContext,
    org_id: &'a String,
    settings_clinic_ids: &'a Vec<String>,
    can_manage_systems: bool,
    manages_all_clinics: bool,
}

async fn load_organizations(scope: &Scope<'_>) -> ApiResult<Vec<SettingsOrganizationOption>> {
    let Scope {
        db,
        org_id,
        can_manage_systems,
        ..
    } = *scope;
    let org_rows = if can_manage_systems {
        db.query(
            r#"SELECT o."id", o."name", o."slug", o."primaryDomain", o."createdAt",
                      (SELECT COUNT(*) FROM "Clinic" c WHERE c."organizationId" = o."id"),
                      (SELECT COUNT(*) FROM "User" u WHERE u."organizationId" = o."id"),
                      (SELECT COUNT(*) FROM "User" u
                       WHERE u."organizationId" = o."id"
                         AND u."active" = true
                         AND (u."role" = 'OWNER'::"UserRole"
                              OR EXISTS (
                                SELECT 1 FROM "UserRoleAssignment" ura
                                WHERE ura."userId" = u."id"
                                  AND ura."active" = true
                                  AND ura."role" = 'OWNER'::"UserRole"
                              )))
               FROM "Organization" o
               ORDER BY o."createdAt" DESC"#,
            &[],
        )
        .await?
    } else {
        db.query(
            r#"SELECT o."id", o."name", o."slug", o."primaryDomain", o."createdAt",
                      (SELECT COUNT(*) FROM "Clinic" c WHERE c."organizationId" = o."id"),
                      (SELECT COUNT(*) FROM "User" u WHERE u."organizationId" = o."id"),
                      (SELECT COUNT(*) FROM "User" u
                       WHERE u."organizationId" = o."id"
                         AND u."active" = true
                         AND (u."role" = 'OWNER'::"UserRole"
                              OR EXISTS (
                                SELECT 1 FROM "UserRoleAssignment" ura
                                WHERE ura."userId" = u."id"
                                  AND ura."active" = true
                                  AND ura."role" = 'OWNER'::"UserRole"
                              )))
               FROM "Organization" o
               WHERE o."id" = $1
               ORDER BY o."createdAt" DESC"#,
            &[org_id],
        )
        .await?
    };

    Ok(org_rows
        .into_iter()
        .map(|r| {
            let created = r.get::<_, PrimitiveDateTime>(4).assume_utc();
            SettingsOrganizationOption {
                id: r.get(0),
                name: r.get(1),
                slug: r.get(2),
                primary_domain: r.get(3),
                clinic_count: r.get(5),
                user_count: r.get(6),
                owner_count: r.get(7),
                created_at: vietnam_datetime_english(created),
            }
        })
        .collect())
}

async fn load_chains(scope: &Scope<'_>) -> ApiResult<Vec<SettingsChainOption>> {
    let Scope {
        db,
        org_id,
        settings_clinic_ids,
        manages_all_clinics,
        ..
    } = *scope;
    let chain_rows = if manages_all_clinics {
        db.query(
            r#"SELECT ch."id", ch."ownerId", u."fullName", u."email", ch."name",
                      ch."legalName", ch."brandName", ch."taxCode", ch."phone",
                      ch."email", ch."website", ch."specialty", ch."active",
                      (SELECT COUNT(*) FROM "Clinic" c WHERE c."chainId" = ch."id")
               FROM "Chain" ch
               LEFT JOIN "User" u ON u."id" = ch."ownerId"
               WHERE ch."organizationId" = $1
               ORDER BY ch."name" ASC"#,
            &[org_id],
        )
        .await?
    } else {
        db.query(
            r#"SELECT ch."id", ch."ownerId", u."fullName", u."email", ch."name",
                      ch."legalName", ch."brandName", ch."taxCode", ch."phone",
                      ch."email", ch."website", ch."specialty", ch."active",
                      (SELECT COUNT(*) FROM "Clinic" c WHERE c."chainId" = ch."id")
               FROM "Chain" ch
               LEFT JOIN "User" u ON u."id" = ch."ownerId"
               WHERE ch."organizationId" = $1
                 AND EXISTS (
                   SELECT 1 FROM "Clinic" c2
                   WHERE c2."chainId" = ch."id" AND c2."id" = ANY($2)
                 )
               ORDER BY ch."name" ASC"#,
            &[org_id, &settings_clinic_ids],
        )
        .await?
    };

    Ok(chain_rows
        .into_iter()
        .map(|r| SettingsChainOption {
            id: r.get(0),
            owner_id: r.get(1),
            owner_name: r.get(2),
            owner_email: r.get(3),
            name: r.get(4),
            legal_name: r.get(5),
            brand_name: r.get(6),
            tax_code: r.get(7),
            phone: r.get(8),
            email: r.get(9),
            website: r.get(10),
            specialty: r.get(11),
            active: r.get(12),
            clinic_count: r.get(13),
        })
        .collect())
}

async fn load_clinics(scope: &Scope<'_>) -> ApiResult<Vec<SettingsClinicOption>> {
    let Scope {
        db,
        org_id,
        settings_clinic_ids,
        can_manage_systems,
        ..
    } = *scope;
    let clinic_rows = if can_manage_systems {
        db.query(
            r#"SELECT c."id", c."organizationId", o."name", c."chainId", ch."name",
                      c."name", c."city", c."address", c."phone", c."active"
               FROM "Clinic" c
               JOIN "Organization" o ON o."id" = c."organizationId"
               LEFT JOIN "Chain" ch ON ch."id" = c."chainId"
               ORDER BY c."name" ASC"#,
            &[],
        )
        .await?
    } else {
        db.query(
            r#"SELECT c."id", c."organizationId", o."name", c."chainId", ch."name",
                      c."name", c."city", c."address", c."phone", c."active"
               FROM "Clinic" c
               JOIN "Organization" o ON o."id" = c."organizationId"
               LEFT JOIN "Chain" ch ON ch."id" = c."chainId"
               WHERE c."organizationId" = $1
                 AND c."id" = ANY($2)
               ORDER BY c."name" ASC"#,
            &[org_id, &settings_clinic_ids],
        )
        .await?
    };

    let visible_clinic_ids: Vec<String> = clinic_rows.iter().map(|r| r.get(0)).collect();
    let mut chairs_by_clinic: HashMap<String, Vec<SettingsChairOption>> = HashMap::new();
    if !visible_clinic_ids.is_empty() {
        let chair_rows = db
            .query(
                r#"SELECT "id", "clinicId", "name", "specialty", "active", "operationalStatus"
                   FROM "Chair"
                   WHERE "clinicId" = ANY($1)
                   ORDER BY "name" ASC"#,
                &[&visible_clinic_ids],
            )
            .await?;
        for r in chair_rows {
            let cid: String = r.get(1);
            let op_raw: String = r.get(5);
            let op_status = if op_raw == "BUSY" { "BUSY" } else { "READY" };
            chairs_by_clinic
                .entry(cid.clone())
                .or_default()
                .push(SettingsChairOption {
                    id: r.get(0),
                    clinic_id: cid,
                    name: r.get(2),
                    specialty: r.get(3),
                    active: r.get(4),
                    operational_status: op_status,
                });
        }
    }

    Ok(clinic_rows
        .into_iter()
        .map(|r| {
            let id: String = r.get(0);
            let chairs = chairs_by_clinic.remove(&id).unwrap_or_default();
            SettingsClinicOption {
                id,
                organization_id: r.get(1),
                organization_name: r.get(2),
                chain_id: r.get(3),
                chain_name: r.get(4),
                name: r.get(5),
                city: r.get(6),
                address: r.get(7),
                phone: r.get(8),
                active: r.get(9),
                chairs,
            }
        })
        .collect())
}

async fn load_role_assignments(
    scope: &Scope<'_>,
    staff_user_ids: &[String],
) -> ApiResult<HashMap<String, Vec<StaffRoleAssignmentSummary>>> {
    let Scope { db, org_id, .. } = *scope;
    let mut assignments_by_user: HashMap<String, Vec<StaffRoleAssignmentSummary>> = HashMap::new();
    if staff_user_ids.is_empty() {
        return Ok(assignments_by_user);
    }
    let ra_rows = db
        .query(
            r#"SELECT ura."id", ura."userId", ura."role"::text, ura."clinicId",
                      c."name", ura."active"
               FROM "UserRoleAssignment" ura
               LEFT JOIN "Clinic" c ON c."id" = ura."clinicId"
               WHERE ura."userId" = ANY($1)
                 AND ura."organizationId" = $2
               ORDER BY ura."role" ASC, ura."scopeKey" ASC"#,
            &[&staff_user_ids, org_id],
        )
        .await?;
    for r in ra_rows {
        let uid: String = r.get(1);
        let role_str: String = r.get(2);
        if let Some(role) = AppRole::from_db_str(&role_str) {
            let clinic_id: Option<String> = r.get(3);
            let scope = if clinic_id.is_some() {
                "CLINIC"
            } else {
                "GLOBAL"
            };
            assignments_by_user
                .entry(uid)
                .or_default()
                .push(StaffRoleAssignmentSummary {
                    id: r.get(0),
                    role,
                    clinic_id,
                    clinic_name: r.get(4),
                    scope,
                    active: r.get(5),
                });
        }
    }

    Ok(assignments_by_user)
}

async fn load_staff_clinics(
    scope: &Scope<'_>,
    staff_user_ids: &[String],
) -> ApiResult<HashMap<String, Vec<SettingsClinicOption>>> {
    let db = scope.db;
    let mut clinics_by_user: HashMap<String, Vec<SettingsClinicOption>> = HashMap::new();
    if staff_user_ids.is_empty() {
        return Ok(clinics_by_user);
    }

    let uc_rows = db
        .query(
            r#"SELECT uc."userId", c."id", c."organizationId", o."name", c."chainId",
                      ch."name", c."name", c."city", c."address", c."phone", c."active"
               FROM "UserClinic" uc
               JOIN "Clinic" c ON c."id" = uc."clinicId"
               JOIN "Organization" o ON o."id" = c."organizationId"
               LEFT JOIN "Chain" ch ON ch."id" = c."chainId"
               WHERE uc."userId" = ANY($1)
               ORDER BY c."name" ASC"#,
            &[&staff_user_ids],
        )
        .await?;
    for r in uc_rows {
        let uid: String = r.get(0);
        clinics_by_user
            .entry(uid)
            .or_default()
            .push(SettingsClinicOption {
                id: r.get(1),
                organization_id: r.get(2),
                organization_name: r.get(3),
                chain_id: r.get(4),
                chain_name: r.get(5),
                name: r.get(6),
                city: r.get(7),
                address: r.get(8),
                phone: r.get(9),
                active: r.get(10),
                chairs: Vec::new(),
            });
    }

    Ok(clinics_by_user)
}

async fn load_pending_resets(
    scope: &Scope<'_>,
    staff_user_ids: &[String],
) -> ApiResult<HashSet<String>> {
    let db = scope.db;
    let mut pending_reset_users: HashSet<String> = HashSet::new();
    if staff_user_ids.is_empty() {
        return Ok(pending_reset_users);
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let reset_rows = db
        .query(
            r#"SELECT DISTINCT "userId"
               FROM "PasswordResetToken"
               WHERE "userId" = ANY($1)
                 AND "usedAt" IS NULL
                 AND "expiresAt" > $2"#,
            &[&staff_user_ids, &now_p],
        )
        .await?;
    for r in reset_rows {
        pending_reset_users.insert(r.get(0));
    }

    Ok(pending_reset_users)
}

async fn load_archived_clinics(
    scope: &Scope<'_>,
    clinics: &[SettingsClinicOption],
) -> ApiResult<Vec<ArchivedClinicSummary>> {
    let db = scope.db;
    let mut archived_clinics = Vec::new();
    for clinic in clinics.iter().filter(|c| !c.active) {
        let row = db
            .query_one(
                r#"SELECT
                    (SELECT COUNT(*) FROM "Patient"
                     WHERE "clinicId" = $1 AND "organizationId" = $2),
                    (SELECT COUNT(*) FROM "Appointment" WHERE "clinicId" = $1),
                    (SELECT COUNT(*) FROM "Invoice" WHERE "clinicId" = $1),
                    (SELECT COUNT(*) FROM "Receipt"
                     WHERE "clinicId" = $1 AND "organizationId" = $2),
                    (SELECT COUNT(*) FROM "User" u
                     WHERE u."organizationId" = $2
                       AND EXISTS (
                         SELECT 1 FROM "UserClinic" uc
                         WHERE uc."userId" = u."id" AND uc."clinicId" = $1
                       )),
                    GREATEST(
                      (SELECT MAX("updatedAt") FROM "Appointment" WHERE "clinicId" = $1),
                      (SELECT MAX("updatedAt") FROM "Invoice" WHERE "clinicId" = $1),
                      (SELECT MAX("updatedAt") FROM "Receipt"
                       WHERE "clinicId" = $1 AND "organizationId" = $2)
                    )"#,
                &[&clinic.id, &clinic.organization_id],
            )
            .await?;
        let latest_dt: Option<OffsetDateTime> = row
            .get::<_, Option<PrimitiveDateTime>>(5)
            .map(PrimitiveDateTime::assume_utc);
        archived_clinics.push(ArchivedClinicSummary {
            clinic_id: clinic.id.clone(),
            organization_id: clinic.organization_id.clone(),
            organization_name: clinic.organization_name.clone(),
            name: clinic.name.clone(),
            city: clinic.city.clone(),
            patient_count: row.get(0),
            appointment_count: row.get(1),
            invoice_count: row.get(2),
            receipt_count: row.get(3),
            staff_count: row.get(4),
            latest_activity_at: latest_dt.map(vietnam_datetime_english),
        });
    }

    Ok(archived_clinics)
}

async fn load_audit_logs(scope: &Scope<'_>) -> ApiResult<Vec<AuditLogSummary>> {
    let Scope { db, org_id, .. } = *scope;
    let audit_rows = db
        .query(
            r#"SELECT a."id", u."fullName", a."action", a."entityType", a."createdAt"
               FROM "AuditLog" a
               LEFT JOIN "User" u ON u."id" = a."actorId"
               WHERE a."organizationId" = $1
               ORDER BY a."createdAt" DESC
               LIMIT 8"#,
            &[org_id],
        )
        .await?;
    Ok(audit_rows
        .into_iter()
        .map(|r| {
            let actor: Option<String> = r.get(1);
            let created = r.get::<_, PrimitiveDateTime>(4).assume_utc();
            AuditLogSummary {
                id: r.get(0),
                actor: actor.unwrap_or_else(|| "System".to_owned()),
                action: r.get(2),
                entity_type: r.get(3),
                created_at: vietnam_datetime_english(created),
            }
        })
        .collect())
}

/// Sent and failed over the last 7 days.
async fn count_recent_notifications(scope: &Scope<'_>) -> ApiResult<(i64, i64)> {
    let Scope { db, org_id, .. } = *scope;
    let seven_days_ago = to_utc_primitive(OffsetDateTime::now_utc() - Duration::days(7));
    let notif_rows = db
        .query(
            r#"SELECT "status"::text, COUNT(*)
               FROM "Notification"
               WHERE "organizationId" = $1
                 AND "createdAt" >= $2
               GROUP BY "status""#,
            &[org_id, &seven_days_ago],
        )
        .await?;
    let mut recent_sent = 0i64;
    let mut recent_failed = 0i64;
    for r in notif_rows {
        let status: String = r.get(0);
        let cnt: i64 = r.get(1);
        if status == "SENT" {
            recent_sent = cnt;
        } else if status == "FAILED" {
            recent_failed = cnt;
        }
    }

    Ok((recent_sent, recent_failed))
}

async fn load_source_commission_policies(
    scope: &Scope<'_>,
) -> ApiResult<Vec<SourceCommissionPolicySummary>> {
    let Scope { db, org_id, .. } = *scope;
    let policy_rows = db
        .query(
            r#"SELECT "id", "source", "name", "ownerLabel",
                      round("ratePercent" * 100)::bigint,
                      round("fixedAmount" * 100)::bigint,
                      round("monthlyBudget" * 100)::bigint,
                      "trigger", "active", "notes"
               FROM "SourceCommissionPolicy"
               WHERE "organizationId" = $1
               ORDER BY "active" DESC, "source" ASC"#,
            &[org_id],
        )
        .await?;
    Ok(policy_rows
        .into_iter()
        .map(|r| SourceCommissionPolicySummary {
            id: r.get(0),
            source: r.get(1),
            name: r.get(2),
            owner_label: r.get(3),
            rate_percent: cents_to_f64(r.get::<_, i64>(4)),
            fixed_amount: cents_to_f64(r.get::<_, i64>(5)),
            monthly_budget: r.get::<_, Option<i64>>(6).map(cents_to_f64),
            trigger: r.get(7),
            active: r.get(8),
            notes: r.get(9),
        })
        .collect())
}

async fn load_source_commission_accruals(
    scope: &Scope<'_>,
) -> ApiResult<Vec<SourceCommissionAccrualSummary>> {
    let Scope {
        db, auth, org_id, ..
    } = *scope;
    let accrual_rows = db
        .query(
            r#"SELECT a."id", a."clinicId", c."name", a."patientId", p."fullName",
                      r."receiptNo", a."source",
                      round(a."baseAmount" * 100)::bigint,
                      round(a."commissionAmount" * 100)::bigint,
                      a."status", a."earnedAt"
               FROM "SourceCommissionAccrual" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               JOIN "Patient" p ON p."id" = a."patientId"
               JOIN "Receipt" r ON r."id" = a."receiptId"
               WHERE a."organizationId" = $1
                 AND a."clinicId" = ANY($2)
               ORDER BY a."earnedAt" DESC
               LIMIT 60"#,
            &[org_id, &auth.accessible_clinic_ids],
        )
        .await?;
    Ok(accrual_rows
        .into_iter()
        .map(|r| {
            let earned = r.get::<_, PrimitiveDateTime>(10).assume_utc();
            SourceCommissionAccrualSummary {
                id: r.get(0),
                clinic_id: r.get(1),
                clinic_name: r.get(2),
                patient_id: r.get(3),
                patient_name: r.get(4),
                receipt_no: r.get(5),
                source: r.get(6),
                base_amount: cents_to_f64(r.get::<_, i64>(7)),
                commission_amount: cents_to_f64(r.get::<_, i64>(8)),
                status: r.get(9),
                earned_at: vietnam_date(earned),
            }
        })
        .collect())
}

fn notification_from_email() -> Option<String> {
    for key in ["RESEND_FROM_EMAIL", "MAIL_FROM", "SMTP_FROM"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}
