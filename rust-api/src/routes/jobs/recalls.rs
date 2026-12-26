use super::access::{parse_optional_json, verify_job_secret};
use crate::AppState;
use crate::error::ApiResult;
use crate::routes::crm::recall_tasks::{RecallRequest, create_recall_tasks};
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallsJobRequest {
    pub organization_id: Option<String>,
    pub clinic_ids: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallOrgResult {
    pub organization_id: String,
    pub clinic_ids: Vec<String>,
    pub created_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallsJobResponse {
    pub processed_organizations: usize,
    pub created_count: usize,
    pub results: Vec<RecallOrgResult>,
}

/// POST /api/v1/jobs/recalls
pub async fn run_recalls_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<RecallsJobResponse>> {
    verify_job_secret(&headers)?;

    let req = parse_optional_json::<RecallsJobRequest>(&body)?;
    let org_filter = req
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let requested_clinic_set: Option<HashSet<String>> = req.clinic_ids.map(|ids| {
        ids.into_iter()
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .collect()
    });

    let mut db = state.pool.get().await?;
    let org_rows = db
        .query(
            r#"SELECT "id"
               FROM "Organization"
               WHERE ($1::text IS NULL OR "id" = $1)
               ORDER BY "createdAt" ASC"#,
            &[&org_filter],
        )
        .await?;

    let mut results = Vec::with_capacity(org_rows.len());
    let mut total_created = 0usize;

    for org_row in org_rows {
        let org_id: String = org_row.get(0);
        let clinic_rows = db
            .query(
                r#"SELECT "id" FROM "Clinic" WHERE "organizationId" = $1 ORDER BY "id" ASC"#,
                &[&org_id],
            )
            .await?;

        let clinic_ids: Vec<String> = clinic_rows
            .into_iter()
            .map(|r| r.get::<_, String>(0))
            .filter(|cid| {
                requested_clinic_set
                    .as_ref()
                    .is_none_or(|allowed| allowed.contains(cid))
            })
            .collect();

        let tx = db.transaction().await?;
        let created_count = create_recall_tasks(
            &tx,
            RecallRequest {
                organization_id: &org_id,
                clinic_ids: &clinic_ids,
                actor_id: None,
                ip_address: None,
            },
        )
        .await?;
        tx.commit().await?;
        total_created += created_count;
        results.push(RecallOrgResult {
            organization_id: org_id,
            clinic_ids,
            created_count,
        });
    }

    Ok(Json(RecallsJobResponse {
        processed_organizations: results.len(),
        created_count: total_created,
        results,
    }))
}
