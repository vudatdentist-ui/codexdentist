use super::access::{PharmacyMutationResponse, require_pharmacy_mutation};
use super::allergies;
use super::medications::display_medication_name;
use crate::AppState;
use crate::dates::vietnam_year;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleNumber, MAX_DESCRIPTION_LEN, MAX_NAME_LEN, MAX_NOTE_LEN, optional_non_negative_int,
    optional_text, required_text,
};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionItemInput {
    pub medication_id: Option<String>,
    pub drug_name: Option<String>,
    pub strength: Option<String>,
    pub sig: Option<String>,
    pub dose: Option<String>,
    pub route: Option<String>,
    pub frequency: Option<String>,
    pub quantity: Option<String>,
    pub refills: Option<FlexibleNumber>,
    pub duration_days: Option<FlexibleNumber>,
    #[serde(alias = "itemInstructions")]
    pub instructions: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePrescriptionRequest {
    pub patient_id: String,
    pub template_id: Option<String>,
    pub intent: Option<String>,
    pub diagnosis: Option<String>,
    pub notes: Option<String>,
    /// Why a medicine is given although the patient's alerts speak against it.
    pub allergy_override_reason: Option<String>,
    #[serde(default)]
    pub items: Vec<PrescriptionItemInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionIdRequest {
    pub prescription_id: String,
    pub reason: Option<String>,
}

const ALLERGY_CONFLICT: &str =
    "A medicine conflicts with the patient's medical alerts. Give a reason to prescribe it.";

/// 3. `createPrescriptionAction`
pub async fn create_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePrescriptionRequest>,
) -> ApiResult<(StatusCode, Json<PharmacyMutationResponse>)> {
    require_pharmacy_mutation(&auth)?;

    let patient_id = required_text(&payload.patient_id, 128, "patientId is required.")?;
    let template_id = optional_text(
        payload.template_id.as_deref(),
        128,
        "templateId is too long.",
    )?;
    let intent = optional_text(payload.intent.as_deref(), 32, "intent is too long.")?;
    let diagnosis_input = optional_text(
        payload.diagnosis.as_deref(),
        MAX_DESCRIPTION_LEN,
        "diagnosis is too long.",
    )?;
    let notes_input = optional_text(payload.notes.as_deref(), MAX_NOTE_LEN, "notes is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    // Strict patient/clinic IDOR check.
    let patient_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", COALESCE("medicalAlerts", ARRAY[]::text[])
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&patient_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let found_patient_id: String = patient_row.get(0);
    let patient_clinic_id: String = patient_row.get(1);

    let (tpl_diagnosis, tpl_instructions) = if let Some(ref tid) = template_id {
        if let Some(trow) = tx
            .query_opt(
                r#"SELECT "diagnosis", "instructions"
                   FROM "PrescriptionTemplate"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true
                     AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
                &[tid, org_id, &auth.accessible_clinic_ids],
            )
            .await?
        {
            (
                trow.get::<_, Option<String>>(0),
                trow.get::<_, Option<String>>(1),
            )
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let resolved_items = resolve_prescription_items(&tx, org_id, payload.items).await?;
    validate_prescription_items(&resolved_items)?;

    let alerts: Vec<String> = patient_row.get(2);
    let drugs: Vec<String> = resolved_items
        .iter()
        .map(|item| item.full_name.clone())
        .collect();
    let allergy_conflicts = allergies::conflicts(&alerts, &drugs)?;
    let override_reason = optional_text(
        payload.allergy_override_reason.as_deref(),
        MAX_DESCRIPTION_LEN,
        "allergyOverrideReason is too long.",
    )?;
    if !allergy_conflicts.is_empty() && override_reason.is_none() {
        return Err(ApiError::Conflict(ALLERGY_CONFLICT));
    }

    let prescription_no = next_global_prescription_no(&tx, vietnam_year(now)).await?;
    let should_sign_now = intent.as_deref() == Some("sign");
    let status = if should_sign_now { "SIGNED" } else { "DRAFT" };
    let signed_at_p = if should_sign_now { Some(now_p) } else { None };
    let diagnosis = diagnosis_input.or(tpl_diagnosis);
    let notes = notes_input.or(tpl_instructions);
    let prescription_id = generate_id("rx_")?;

    tx.execute(
        r#"INSERT INTO "Prescription"
            ("id", "organizationId", "clinicId", "patientId", "prescriberId",
             "prescriptionNo", "status", "diagnosis", "notes", "signedAt",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7::text::"PrescriptionStatus", $8, $9, $10,
             $11, $11
           )"#,
        &[
            &prescription_id,
            org_id,
            &patient_clinic_id,
            &found_patient_id,
            &auth.session.user_id,
            &prescription_no,
            &status,
            &diagnosis,
            &notes,
            &signed_at_p,
            &now_p,
        ],
    )
    .await?;

    for item in resolved_items {
        let item_id = generate_id("rxi_")?;
        tx.execute(
            r#"INSERT INTO "PrescriptionItem"
                ("id", "prescriptionId", "medicationId", "drugName", "strength",
                 "sig", "quantity", "refills", "durationDays", "instructions")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
            &[
                &item_id,
                &prescription_id,
                &item.medication_id,
                &item.drug_name,
                &item.strength,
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
            action: "prescription.created",
            entity_type: "Prescription",
            entity_id: Some(&prescription_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "prescriptionNo": prescription_no,
                "patientId": found_patient_id,
                "allergyConflicts": allergy_conflicts,
                "allergyOverrideReason": override_reason,
            })),
        },
    )
    .await?;

    if should_sign_now {
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id,
                action: "prescription.signed",
                entity_type: "Prescription",
                entity_id: Some(&prescription_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "prescriptionNo": prescription_no,
                })),
            },
        )
        .await?;
    }

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(PharmacyMutationResponse {
            ok: true,
            id: prescription_id,
            code: None,
            prescription_no: Some(prescription_no),
            status: Some(status.to_owned()),
        }),
    ))
}

/// Alerts may have been added after the draft was written; those have no reason yet.
async fn has_unanswered_allergy(
    tx: &Transaction<'_>,
    org_id: &str,
    prescription_id: &str,
) -> ApiResult<bool> {
    let row = tx
        .query_one(
            r#"SELECT COALESCE(p."medicalAlerts", ARRAY[]::text[]),
                      ARRAY(
                          SELECT concat_ws(' ', i."drugName", NULLIF(m."genericName", ''), NULLIF(m."brandName", ''))
                          FROM "PrescriptionItem" i
                          LEFT JOIN "MedicationCatalogItem" m ON m."id" = i."medicationId"
                          WHERE i."prescriptionId" = r."id"
                      ),
                      (SELECT "metadata"->'allergyConflicts' FROM "AuditLog"
                       WHERE "organizationId" = $2
                         AND "entityType" = 'Prescription'
                         AND "entityId" = r."id"
                         AND "action" = 'prescription.created'
                       LIMIT 1)
               FROM "Prescription" r
               JOIN "Patient" p ON p."id" = r."patientId"
               WHERE r."id" = $1"#,
            &[&prescription_id, &org_id],
        )
        .await?;
    let answered: Vec<String> = row
        .get::<_, Option<serde_json::Value>>(2)
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    let found = allergies::conflicts(&row.get::<_, Vec<String>>(0), &row.get::<_, Vec<String>>(1))?;
    Ok(found.iter().any(|conflict| !answered.contains(conflict)))
}

/// 4. `signPrescriptionAction`
pub async fn sign_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PrescriptionIdRequest>,
) -> ApiResult<Json<PharmacyMutationResponse>> {
    require_pharmacy_mutation(&auth)?;

    let prescription_id =
        required_text(&payload.prescription_id, 128, "prescriptionId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("prescription", &prescription_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "prescriptionNo", "status"::text
               FROM "Prescription"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&prescription_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let prescription_no: String = row.get(1);
    let status: String = row.get(2);

    if status != "DRAFT" {
        return Err(ApiError::Conflict(
            "Only draft prescriptions can be signed.",
        ));
    }
    if has_unanswered_allergy(&tx, org_id, &found_id).await? {
        return Err(ApiError::Conflict(ALLERGY_CONFLICT));
    }

    tx.execute(
        r#"UPDATE "Prescription"
           SET "status" = 'SIGNED'::"PrescriptionStatus",
               "signedAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &found_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription.signed",
            entity_type: "Prescription",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "prescriptionNo": prescription_no })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PharmacyMutationResponse {
        ok: true,
        id: found_id,
        code: None,
        prescription_no: Some(prescription_no),
        status: Some("SIGNED".to_owned()),
    }))
}

/// 5. `markPrescriptionPrintedAction`
pub async fn mark_prescription_printed(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PrescriptionIdRequest>,
) -> ApiResult<Json<PharmacyMutationResponse>> {
    require_pharmacy_mutation(&auth)?;

    let prescription_id =
        required_text(&payload.prescription_id, 128, "prescriptionId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("prescription", &prescription_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "prescriptionNo", "status"::text
               FROM "Prescription"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&prescription_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let prescription_no: String = row.get(1);
    let status: String = row.get(2);

    if status != "SIGNED" {
        return Err(ApiError::Conflict(
            "Prescription must be signed before marking printed.",
        ));
    }

    tx.execute(
        r#"UPDATE "Prescription"
           SET "printedAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &found_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription.printed",
            entity_type: "Prescription",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "prescriptionNo": prescription_no })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PharmacyMutationResponse {
        ok: true,
        id: found_id,
        code: None,
        prescription_no: Some(prescription_no),
        status: Some(status),
    }))
}

/// Optional status transition: dispense a signed prescription (`SIGNED` -> `DISPENSED`).
pub async fn dispense_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PrescriptionIdRequest>,
) -> ApiResult<Json<PharmacyMutationResponse>> {
    require_pharmacy_mutation(&auth)?;

    let prescription_id =
        required_text(&payload.prescription_id, 128, "prescriptionId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("prescription", &prescription_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "prescriptionNo", "status"::text
               FROM "Prescription"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&prescription_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let prescription_no: String = row.get(1);
    let status: String = row.get(2);

    if status != "SIGNED" {
        return Err(ApiError::Conflict(
            "Only signed prescriptions can be dispensed.",
        ));
    }

    tx.execute(
        r#"UPDATE "Prescription"
           SET "status" = 'DISPENSED'::"PrescriptionStatus",
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &found_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription.dispensed",
            entity_type: "Prescription",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "prescriptionNo": prescription_no })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PharmacyMutationResponse {
        ok: true,
        id: found_id,
        code: None,
        prescription_no: Some(prescription_no),
        status: Some("DISPENSED".to_owned()),
    }))
}

/// Optional status transition: void/cancel a prescription (`DRAFT` | `SIGNED` -> `CANCELLED`).
pub async fn cancel_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PrescriptionIdRequest>,
) -> ApiResult<Json<PharmacyMutationResponse>> {
    require_pharmacy_mutation(&auth)?;

    let prescription_id =
        required_text(&payload.prescription_id, 128, "prescriptionId is required.")?;
    let reason = optional_text(
        payload.reason.as_deref(),
        MAX_DESCRIPTION_LEN,
        "reason is too long.",
    )?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("prescription", &prescription_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "prescriptionNo", "status"::text
               FROM "Prescription"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&prescription_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let prescription_no: String = row.get(1);
    let status: String = row.get(2);

    if matches!(status.as_str(), "DISPENSED" | "CANCELLED") {
        return Err(ApiError::Conflict(
            "Dispensed or already cancelled prescriptions cannot be voided.",
        ));
    }

    tx.execute(
        r#"UPDATE "Prescription"
           SET "status" = 'CANCELLED'::"PrescriptionStatus",
               "cancelledAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &found_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription.cancelled",
            entity_type: "Prescription",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "prescriptionNo": prescription_no,
                "previousStatus": status,
                "reason": reason,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PharmacyMutationResponse {
        ok: true,
        id: found_id,
        code: None,
        prescription_no: Some(prescription_no),
        status: Some("CANCELLED".to_owned()),
    }))
}

async fn next_global_prescription_no(tx: &Transaction<'_>, year: i32) -> ApiResult<String> {
    let lock_key = format!("RX:{year}");
    lock_resources_ordered(tx, &[("global_document_sequence", &lock_key)]).await?;

    let prefix = format!("RX-{year}-");
    let existing = tx
        .query_opt(
            r#"SELECT "currentValue"
               FROM "GlobalDocumentSequence"
               WHERE "type" = 'RX' AND "year" = $1"#,
            &[&year],
        )
        .await?;

    let mut seed: i32 = 0;
    if existing.is_none() {
        let like_pattern = format!("{prefix}%");
        let existing_rows = tx
            .query(
                r#"SELECT "prescriptionNo"
                   FROM "Prescription"
                   WHERE "prescriptionNo" LIKE $1"#,
                &[&like_pattern],
            )
            .await?;
        for row in existing_rows {
            let num: String = row.get(0);
            if let Some(suffix) = num.strip_prefix(&prefix)
                && !suffix.is_empty()
                && suffix.bytes().all(|b| b.is_ascii_digit())
                && let Ok(parsed) = suffix.parse::<i32>()
            {
                seed = seed.max(parsed);
            }
        }
    }

    let initial_next = seed.saturating_add(1);
    let row = tx
        .query_one(
            r#"INSERT INTO "GlobalDocumentSequence" ("type", "year", "currentValue")
               VALUES ('RX', $1, $2)
               ON CONFLICT ("type", "year") DO UPDATE
                 SET "currentValue" = "GlobalDocumentSequence"."currentValue" + 1
               RETURNING "currentValue""#,
            &[&year, &initial_next],
        )
        .await?;
    let current_value: i32 = row.get(0);
    Ok(format!("{prefix}{current_value:06}"))
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedPrescriptionItem {
    full_name: String,
    pub medication_id: Option<String>,
    pub drug_name: String,
    pub strength: Option<String>,
    pub sig: String,
    pub quantity: Option<String>,
    pub refills: i32,
    pub duration_days: Option<i32>,
    pub instructions: Option<String>,
}

async fn resolve_prescription_items(
    tx: &Transaction<'_>,
    org_id: &str,
    raw_items: Vec<PrescriptionItemInput>,
) -> ApiResult<Vec<ResolvedPrescriptionItem>> {
    let mut items = Vec::new();

    for raw in raw_items {
        let medication_id = optional_text(
            raw.medication_id.as_deref(),
            128,
            "medicationId is too long.",
        )?;
        let manual_drug_name = optional_text(
            raw.drug_name.as_deref(),
            MAX_NAME_LEN,
            "drugName is too long.",
        )?;
        let manual_sig =
            optional_text(raw.sig.as_deref(), MAX_DESCRIPTION_LEN, "sig is too long.")?;
        let dose = optional_text(raw.dose.as_deref(), 120, "dose is too long.")?;
        let route = optional_text(raw.route.as_deref(), 120, "route is too long.")?;
        let frequency = optional_text(raw.frequency.as_deref(), 120, "frequency is too long.")?;
        let quantity = optional_text(raw.quantity.as_deref(), 120, "quantity is too long.")?;
        let instructions = optional_text(
            raw.instructions.as_deref(),
            MAX_DESCRIPTION_LEN,
            "instructions is too long.",
        )?;
        let duration_days = optional_non_negative_int(raw.duration_days.as_ref());
        let refills = optional_non_negative_int(raw.refills.as_ref()).unwrap_or(0);

        let has_any_input = medication_id.is_some()
            || manual_drug_name.is_some()
            || manual_sig.is_some()
            || dose.is_some()
            || route.is_some()
            || frequency.is_some()
            || quantity.is_some()
            || instructions.is_some();

        if !has_any_input {
            continue;
        }

        let medication = if let Some(ref mid) = medication_id {
            tx.query_opt(
                r#"SELECT "id", "genericName", "brandName", "strength", "defaultSig"
                   FROM "MedicationCatalogItem"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[mid, &org_id],
            )
            .await?
        } else {
            None
        };

        // Reject cross-org or nonexistent medicationId when explicitly provided.
        if medication_id.is_some() && medication.is_none() {
            return Err(ApiError::NotFound);
        }

        let med_strength = medication
            .as_ref()
            .and_then(|r| r.get::<_, Option<String>>(3));
        let med_default_sig = medication
            .as_ref()
            .and_then(|r| r.get::<_, Option<String>>(4));

        let drug_name = manual_drug_name.or_else(|| {
            medication.as_ref().map(|r| {
                let g: String = r.get(1);
                let b: Option<String> = r.get(2);
                let s: Option<String> = r.get(3);
                display_medication_name(&g, b.as_deref(), s.as_deref())
            })
        });

        let sig = manual_sig
            .or_else(|| {
                compose_prescription_sig(
                    dose.as_deref(),
                    route.as_deref(),
                    frequency.as_deref(),
                    duration_days,
                )
            })
            .or(med_default_sig);

        let Some(drug_name) = drug_name.filter(|s| !s.is_empty()) else {
            return Err(ApiError::BadRequest(
                "Each prescription item must have a valid drugName.",
            ));
        };
        let Some(sig) = sig.filter(|s| !s.is_empty()) else {
            return Err(ApiError::BadRequest(
                "Each prescription item must have valid directions (sig).",
            ));
        };

        let strength = med_strength.or(optional_text(
            raw.strength.as_deref(),
            120,
            "strength is too long.",
        )?);

        // The name on paper may be a brand; the substance is what a patient reacts to.
        let mut full_name = drug_name.clone();
        if let Some(found) = &medication {
            for part in [Some(found.get::<_, String>(1)), found.get(2)]
                .into_iter()
                .flatten()
                .filter(|part| !part.is_empty())
            {
                full_name = format!("{full_name} {part}");
            }
        }

        items.push(ResolvedPrescriptionItem {
            full_name,
            medication_id,
            drug_name,
            strength,
            sig,
            quantity,
            refills,
            duration_days,
            instructions,
        });
    }

    Ok(items)
}

pub(crate) fn validate_prescription_items(items: &[ResolvedPrescriptionItem]) -> ApiResult<()> {
    if items.is_empty() {
        return Err(ApiError::BadRequest(
            "Prescription must include at least one medication item.",
        ));
    }

    let mut seen: HashSet<String> = HashSet::new();
    for item in items {
        if item.drug_name.trim().is_empty() || item.sig.trim().is_empty() {
            return Err(ApiError::BadRequest(
                "Each prescription item requires both drugName and sig.",
            ));
        }
        let key = item
            .medication_id
            .as_deref()
            .unwrap_or(&item.drug_name)
            .trim()
            .to_lowercase();
        if !key.is_empty() && !seen.insert(key) {
            return Err(ApiError::Conflict(
                "Duplicate medication items are not allowed in the same prescription.",
            ));
        }
    }

    Ok(())
}

pub fn compose_prescription_sig(
    dose: Option<&str>,
    route: Option<&str>,
    frequency: Option<&str>,
    duration_days: Option<i32>,
) -> Option<String> {
    let parts: Vec<&str> = [route, dose, frequency]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let joined = parts.join(" - ");
    let valid_days = duration_days.filter(|&d| d > 0);

    match (joined.is_empty(), valid_days) {
        (true, None) => None,
        (false, Some(days)) => Some(format!("{joined}. Dùng trong {days} ngày.")),
        (true, Some(days)) => Some(format!("Dùng trong {days} ngày.")),
        (false, None) => Some(joined),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn prescription_validation_rejects_empty_missing_and_duplicates() {
        assert!(matches!(
            validate_prescription_items(&[]),
            Err(ApiError::BadRequest(_))
        ));

        let item = ResolvedPrescriptionItem {
            full_name: String::new(),
            medication_id: Some("med_1".to_owned()),
            drug_name: "Paracetamol 500mg".to_owned(),
            strength: Some("500mg".to_owned()),
            sig: "Uống 1 viên mỗi 6 giờ".to_owned(),
            quantity: Some("12 viên".to_owned()),
            refills: 0,
            duration_days: Some(3),
            instructions: None,
        };
        assert!(validate_prescription_items(std::slice::from_ref(&item)).is_ok());

        // Duplicate medicationId rejected with Conflict
        assert!(matches!(
            validate_prescription_items(&[item.clone(), item]),
            Err(ApiError::Conflict(_))
        ));

        // Duplicate manual drugName (case-insensitive) rejected with Conflict
        let manual_a = ResolvedPrescriptionItem {
            full_name: String::new(),
            medication_id: None,
            drug_name: "Amoxicillin 500mg".to_owned(),
            strength: Some("500mg".to_owned()),
            sig: "Uống 1 viên mỗi 8 giờ".to_owned(),
            quantity: None,
            refills: 0,
            duration_days: None,
            instructions: None,
        };
        let manual_b = ResolvedPrescriptionItem {
            full_name: String::new(),
            drug_name: "  amoxicillin 500mg  ".to_owned(),
            ..manual_a.clone()
        };
        assert!(matches!(
            validate_prescription_items(&[manual_a, manual_b]),
            Err(ApiError::Conflict(_))
        ));
    }
}
