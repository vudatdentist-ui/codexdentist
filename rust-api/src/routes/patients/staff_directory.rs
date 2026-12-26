use crate::AppState;
use crate::error::ApiError;
use crate::permissions::ViewKey;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffDirectoryRoleAssignment {
    pub role: String,
    pub clinic_id: Option<String>,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffDirectoryItem {
    pub id: String,
    pub full_name: String,
    pub active: bool,
    pub role_assignments: Vec<StaffDirectoryRoleAssignment>,
}

pub async fn staff_directory(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<StaffDirectoryItem>>, ApiError> {
    auth.require_view(ViewKey::Journey)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let db = state.pool.get().await?;

    let user_rows = db
        .query(
            r#"SELECT u."id", u."fullName", u."active"
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."active" = true
                 AND EXISTS (
                     SELECT 1
                     FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = ANY($2)
                 )
               ORDER BY u."fullName" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    if user_rows.is_empty() {
        return Ok(Json(Vec::new()));
    }

    let user_ids: Vec<String> = user_rows.iter().map(|row| row.get(0)).collect();

    let assignment_rows = db
        .query(
            r#"SELECT ura."userId", ura."role"::text, ura."clinicId", ura."active"
               FROM "UserRoleAssignment" ura
               WHERE ura."userId" = ANY($1)
                 AND ura."organizationId" = $2
                 AND ura."active" = true
                 AND (ura."clinicId" IS NULL OR ura."clinicId" = ANY($3))
               ORDER BY ura."createdAt" ASC"#,
            &[&user_ids, org_id, clinic_ids],
        )
        .await?;

    let mut assignments_by_user: HashMap<String, Vec<StaffDirectoryRoleAssignment>> =
        HashMap::new();
    for row in assignment_rows {
        let uid: String = row.get(0);
        let assignment = StaffDirectoryRoleAssignment {
            role: row.get(1),
            clinic_id: row.get(2),
            active: row.get(3),
        };
        assignments_by_user.entry(uid).or_default().push(assignment);
    }

    let items: Vec<StaffDirectoryItem> = user_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let role_assignments = assignments_by_user.remove(&id).unwrap_or_default();
            StaffDirectoryItem {
                id,
                full_name: row.get(1),
                active: row.get(2),
                role_assignments,
            }
        })
        .collect();

    Ok(Json(items))
}
