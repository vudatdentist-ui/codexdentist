use super::clinics::find_scoped_clinic;
use super::responses::ActionMutationResponse;
use super::staff_access::{ScopedUser, assert_can_manage_staff_target, find_scoped_user};
use crate::AppState;
use crate::dates::optional_day;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, map_unique_violation, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, MAX_NAME_LEN, MAX_PHONE_LEN, optional_text, required_text};
use crate::money::{FlexibleDecimal, parse_optional_decimal};
use crate::permissions::{ActionKey, AppRole, ViewKey, can_use_all_clinics, effective_roles};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::uploads::{StoredFile, Submission, ensure_uploads_allowed, storage_root};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

const MAX_AVATAR_BYTES: usize = 5 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStaffProfileRequest {
    pub user_id: String,
    pub full_name: String,
    pub phone: Option<String>,
    pub employee_code: Option<String>,
    pub title: Option<String>,
    pub department: Option<String>,
    pub contract_type: Option<String>,
    pub clinic_id: Option<String>,
    pub hire_date: Option<String>,
    pub date_of_birth: Option<String>,
    pub gender: Option<String>,
    pub base_salary: Option<FlexibleDecimal>,
}

pub async fn update_staff_profile(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    submission: Submission<UpdateStaffProfileRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;
    let Submission {
        data: payload,
        mut files,
    } = submission;
    if files.len() > 1 {
        return Err(ApiError::BadRequest("Choose one profile photo."));
    }
    let avatar = files.pop();
    if let Some(ref file) = avatar {
        file.require_image(MAX_AVATAR_BYTES)?;
    }

    let user_id = required_text(&payload.user_id, MAX_ID_LEN, "userId is required.")?;
    let full_name = required_text(&payload.full_name, MAX_NAME_LEN, "fullName is required.")?;
    let phone = optional_text(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let employee_code_in = optional_text(
        payload.employee_code.as_deref(),
        64,
        "employeeCode is too long.",
    )?;
    let title = optional_text(payload.title.as_deref(), MAX_NAME_LEN, "title is too long.")?;
    let department = optional_text(
        payload.department.as_deref(),
        MAX_NAME_LEN,
        "department is too long.",
    )?;
    let contract_type = optional_text(
        payload.contract_type.as_deref(),
        64,
        "contractType is too long.",
    )?
    .unwrap_or_else(|| "FULL_TIME".to_owned());
    let clinic_id = optional_text(
        payload.clinic_id.as_deref(),
        MAX_ID_LEN,
        "clinicId is too long.",
    )?;
    let gender = optional_text(payload.gender.as_deref(), 32, "gender is too long.")?;
    let hire_date = optional_day(payload.hire_date.as_deref(), "Invalid calendar date.")?;
    let date_of_birth = optional_day(payload.date_of_birth.as_deref(), "Invalid calendar date.")?;
    let base_salary = parse_optional_decimal(payload.base_salary.as_ref())?;

    let is_super_admin = auth.is_platform_operator(&state.config);
    let manages_all_clinics = can_use_all_clinics(auth.session.role_context());

    if let Some(ref cid) = clinic_id
        && !manages_all_clinics
        && !auth.accessible_clinic_ids.contains(cid)
    {
        return Err(ApiError::Forbidden);
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    if let Some(ref cid) = clinic_id {
        let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, cid, true).await?;
        if scoped.is_none() {
            return Err(ApiError::BadRequest(
                "Selected clinic is inactive or unavailable.",
            ));
        }
    }

    let user_row = if manages_all_clinics {
        tx.query_opt(
            r#"SELECT u."id", sp."employeeCode", round(sp."baseSalary" * 100)::bigint
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."id" = $1 AND u."organizationId" = $2"#,
            &[&user_id, org_id],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT u."id", sp."employeeCode", round(sp."baseSalary" * 100)::bigint
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND EXISTS (
                   SELECT 1 FROM "UserClinic" uc
                   WHERE uc."userId" = u."id" AND uc."clinicId" = ANY($3)
                 )"#,
            &[&user_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
    }
    .ok_or(ApiError::NotFound)?;

    if user_id != auth.session.user_id {
        let target = find_scoped_user(&tx, &auth, &user_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        assert_can_edit_staff_profile(&auth, is_super_admin, &target)?;
    } else if !effective_roles(auth.session.role_context()).contains(&AppRole::Owner) {
        // The form always submits the salary, so compare instead of refusing it.
        let current: Option<i64> = user_row.get(2);
        let submitted = base_salary
            .as_deref()
            .and_then(|value| value.parse::<f64>().ok())
            .map(|value| (value * 100.0).round() as i64);
        if current.unwrap_or(0) != submitted.unwrap_or(0) {
            return Err(ApiError::Forbidden);
        }
    }

    let existing_code: Option<String> = user_row.get(1);
    let employee_code = employee_code_in
        .or(existing_code)
        .unwrap_or_else(|| default_employee_code(&user_id));

    tx.execute(
        r#"UPDATE "User"
           SET "fullName" = $1, "phone" = $2, "updatedAt" = $3
           WHERE "id" = $4 AND "organizationId" = $5"#,
        &[&full_name, &phone, &now_p, &user_id, org_id],
    )
    .await?;

    let new_profile_id = generate_id("sp_")?;
    let hire_p = hire_date.map(to_utc_primitive);
    let dob_p = date_of_birth.map(to_utc_primitive);

    tx.execute(
        r#"INSERT INTO "StaffProfile"
            ("id", "organizationId", "userId", "clinicId", "employeeCode",
             "title", "department", "contractType", "baseSalary",
             "hireDate", "dateOfBirth", "gender", "active", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, $8, $9::text::numeric,
             $10, $11, $12, true, $13, $13
           )
           ON CONFLICT ("userId")
           DO UPDATE SET
             "clinicId" = EXCLUDED."clinicId",
             "employeeCode" = EXCLUDED."employeeCode",
             "title" = EXCLUDED."title",
             "department" = EXCLUDED."department",
             "contractType" = EXCLUDED."contractType",
             "baseSalary" = EXCLUDED."baseSalary",
             "hireDate" = EXCLUDED."hireDate",
             "dateOfBirth" = EXCLUDED."dateOfBirth",
             "gender" = EXCLUDED."gender",
             "updatedAt" = EXCLUDED."updatedAt""#,
        &[
            &new_profile_id,
            org_id,
            &user_id,
            &clinic_id,
            &employee_code,
            &title,
            &department,
            &contract_type,
            &base_salary,
            &hire_p,
            &dob_p,
            &gender,
            &now_p,
        ],
    )
    .await
    .map_err(|err| {
        map_unique_violation(
            err,
            "Employee code is already used by another staff member.",
        )
    })?;

    let mut stored = match avatar {
        Some(file) => {
            ensure_uploads_allowed(&tx, &auth).await?;
            let root = storage_root(&state)?;
            let stored = StoredFile::write(&root, "staff-profile", org_id, &user_id, file).await?;
            tx.execute(
                r#"UPDATE "StaffProfile"
                   SET "avatarFileName" = $1, "avatarMimeType" = $2, "avatarSizeBytes" = $3,
                       "avatarStorageProvider" = 'local', "avatarStorageKey" = $4,
                       "avatarThumbnailMimeType" = NULL, "avatarThumbnailStorageKey" = NULL
                   WHERE "userId" = $5 AND "organizationId" = $6"#,
                &[
                    &stored.file_name,
                    &stored.mime_type,
                    &stored.size_bytes,
                    &stored.storage_key,
                    &user_id,
                    org_id,
                ],
            )
            .await?;
            Some(stored)
        }
        None => None,
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "staff.profile_updated",
            entity_type: "User",
            entity_id: Some(&user_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "employeeCode": employee_code,
                "avatarUploaded": stored.is_some(),
            })),
        },
    )
    .await?;

    if let Some(ref mut file) = stored {
        file.keep();
    }
    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(user_id)),
    ))
}

/// Profiles carry salary. Peers cannot edit each other, except that Owners may
/// maintain one another's profiles.
fn assert_can_edit_staff_profile(
    auth: &AuthContext,
    is_super_admin: bool,
    target: &ScopedUser,
) -> ApiResult<()> {
    if effective_roles(auth.session.role_context()).contains(&AppRole::Owner) {
        return Ok(());
    }
    assert_can_manage_staff_target(auth, is_super_admin, target)
}

pub(super) fn default_employee_code(user_id: &str) -> String {
    let alnum: String = user_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let suffix_start = alnum.len().saturating_sub(6);
    format!("NV-{}", alnum[suffix_start..].to_uppercase())
}
