use super::access::{PharmacyMutationResponse, require_pharmacy_mutation};
use super::medications::display_medication_name;
use crate::AppState;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleNumber, MAX_CODE_LEN, MAX_DESCRIPTION_LEN, MAX_NAME_LEN, MAX_NOTE_LEN,
    optional_non_negative_int, optional_text, required_text,
};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionTemplateItemInput {
    pub medication_id: Option<String>,
    pub drug_name: Option<String>,
    pub sig: Option<String>,
    pub quantity: Option<String>,
    pub refills: Option<FlexibleNumber>,
    pub duration_days: Option<FlexibleNumber>,
    pub instructions: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePrescriptionTemplateRequest {
    pub code: String,
    pub name: String,
    pub diagnosis: Option<String>,
    pub instructions: Option<String>,
    #[serde(default)]
    pub items: Vec<PrescriptionTemplateItemInput>,
}

/// 2. `createPrescriptionTemplateAction`
pub async fn create_prescription_template(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePrescriptionTemplateRequest>,
) -> ApiResult<(StatusCode, Json<PharmacyMutationResponse>)> {
    require_pharmacy_mutation(&auth)?;

    let code =
        required_text(&payload.code, MAX_CODE_LEN, "Template code is required.")?.to_uppercase();
    let name = required_text(&payload.name, MAX_NAME_LEN, "Template name is required.")?;
    let diagnosis = optional_text(
        payload.diagnosis.as_deref(),
        MAX_DESCRIPTION_LEN,
        "diagnosis is too long.",
    )?;
    let instructions = optional_text(
        payload.instructions.as_deref(),
        MAX_NOTE_LEN,
        "instructions is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let resolved_items = resolve_template_items(&tx, org_id, payload.items).await?;
    if resolved_items.is_empty() {
        return Err(ApiError::BadRequest(
            "Prescription template requires at least one valid medication item.",
        ));
    }

    let new_tpl_id = generate_id("rxtpl_")?;
    let tpl_row = tx
        .query_one(
            r#"INSERT INTO "PrescriptionTemplate"
                ("id", "organizationId", "createdById", "code", "name",
                 "diagnosis", "instructions", "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, $7, true, $8, $8)
               ON CONFLICT ("organizationId", "code") DO UPDATE
                 SET "name" = EXCLUDED."name",
                     "diagnosis" = EXCLUDED."diagnosis",
                     "instructions" = EXCLUDED."instructions",
                     "active" = true,
                     "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_tpl_id,
                org_id,
                &actor_id,
                &code,
                &name,
                &diagnosis,
                &instructions,
                &now_p,
            ],
        )
        .await?;
    let template_id: String = tpl_row.get(0);

    tx.execute(
        r#"DELETE FROM "PrescriptionTemplateItem" WHERE "templateId" = $1"#,
        &[&template_id],
    )
    .await?;

    for item in resolved_items {
        let item_id = generate_id("rxtpli_")?;
        tx.execute(
            r#"INSERT INTO "PrescriptionTemplateItem"
                ("id", "templateId", "medicationId", "drugName", "sig",
                 "quantity", "refills", "durationDays", "instructions")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
            &[
                &item_id,
                &template_id,
                &item.medication_id,
                &item.drug_name,
                &item.sig,
                &item.quantity,
                &item.refills,
                &item.duration_days,
                &item.instructions,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription_template.upserted",
            entity_type: "PrescriptionTemplate",
            entity_id: Some(&template_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": code })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(PharmacyMutationResponse {
            ok: true,
            id: template_id,
            code: Some(code),
            prescription_no: None,
            status: None,
        }),
    ))
}

struct ResolvedTemplateItem {
    medication_id: Option<String>,
    drug_name: String,
    sig: String,
    quantity: Option<String>,
    refills: i32,
    duration_days: Option<i32>,
    instructions: Option<String>,
}

struct MedCatalogRef {
    id: String,
    generic_name: String,
    brand_name: Option<String>,
    strength: Option<String>,
}

async fn resolve_template_items(
    tx: &Transaction<'_>,
    org_id: &str,
    raw_items: Vec<PrescriptionTemplateItemInput>,
) -> ApiResult<Vec<ResolvedTemplateItem>> {
    let mut resolved = Vec::new();
    let mut cached_meds: Option<Vec<MedCatalogRef>> = None;

    for raw in raw_items {
        let sig = raw.sig.as_deref().map(str::trim).unwrap_or("");
        if sig.is_empty() {
            continue;
        }
        if sig.chars().count() > MAX_DESCRIPTION_LEN {
            return Err(ApiError::BadRequest("Medication sig is too long."));
        }

        let mut med_id = optional_text(
            raw.medication_id.as_deref(),
            128,
            "medicationId is too long.",
        )?;
        let manual_drug_name = optional_text(
            raw.drug_name.as_deref(),
            MAX_NAME_LEN,
            "drugName is too long.",
        )?;

        let mut matched_med: Option<MedCatalogRef> = None;
        if let Some(ref mid) = med_id
            && let Some(mrow) = tx
                .query_opt(
                    r#"SELECT "id", "genericName", "brandName", "strength"
                       FROM "MedicationCatalogItem"
                       WHERE "id" = $1
                         AND "organizationId" = $2
                         AND "active" = true"#,
                    &[mid, &org_id],
                )
                .await?
        {
            matched_med = Some(MedCatalogRef {
                id: mrow.get(0),
                generic_name: mrow.get(1),
                brand_name: mrow.get(2),
                strength: mrow.get(3),
            });
        }

        if matched_med.is_none()
            && let Some(ref manual_name) = manual_drug_name
        {
            if cached_meds.is_none() {
                let rows = tx
                    .query(
                        r#"SELECT "id", "genericName", "brandName", "strength"
                           FROM "MedicationCatalogItem"
                           WHERE "organizationId" = $1
                             AND "active" = true"#,
                        &[&org_id],
                    )
                    .await?;
                let list: Vec<MedCatalogRef> = rows
                    .into_iter()
                    .map(|r| MedCatalogRef {
                        id: r.get(0),
                        generic_name: r.get(1),
                        brand_name: r.get(2),
                        strength: r.get(3),
                    })
                    .collect();
                cached_meds = Some(list);
            }

            if let Some(found) = cached_meds.as_deref().and_then(|candidates| {
                candidates.iter().find(|c| {
                    display_medication_name(
                        &c.generic_name,
                        c.brand_name.as_deref(),
                        c.strength.as_deref(),
                    ) == *manual_name
                })
            }) {
                med_id = Some(found.id.clone());
                matched_med = Some(MedCatalogRef {
                    id: found.id.clone(),
                    generic_name: found.generic_name.clone(),
                    brand_name: found.brand_name.clone(),
                    strength: found.strength.clone(),
                });
            } else {
                med_id = None;
            }
        }

        let drug_name = manual_drug_name.or_else(|| {
            matched_med.as_ref().map(|m| {
                display_medication_name(
                    &m.generic_name,
                    m.brand_name.as_deref(),
                    m.strength.as_deref(),
                )
            })
        });
        let Some(drug_name) = drug_name.filter(|s| !s.is_empty()) else {
            continue;
        };

        let quantity = optional_text(raw.quantity.as_deref(), 120, "quantity is too long.")?;
        let refills = optional_non_negative_int(raw.refills.as_ref()).unwrap_or(0);
        let duration_days = optional_non_negative_int(raw.duration_days.as_ref());
        let instructions = optional_text(
            raw.instructions.as_deref(),
            MAX_DESCRIPTION_LEN,
            "instructions is too long.",
        )?;

        resolved.push(ResolvedTemplateItem {
            medication_id: med_id,
            drug_name,
            sig: sig.to_owned(),
            quantity,
            refills,
            duration_days,
            instructions,
        });
    }

    Ok(resolved)
}
