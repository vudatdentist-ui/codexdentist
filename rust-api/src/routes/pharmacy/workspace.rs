use super::access::can_mutate_pharmacy;
use crate::AppState;
use crate::access::PatientScopeQuery;
use crate::dates::{iso_utc, vietnam_datetime_short};
use crate::error::ApiResult;
use crate::permissions::ViewKey;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use time::PrimitiveDateTime;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PharmacyPatientOption {
    pub id: String,
    pub patient_code: Option<String>,
    pub name: String,
    pub phone: Option<String>,
    pub clinic_id: String,
    pub medical_alerts: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MedicationCatalogSummary {
    pub id: String,
    pub code: String,
    pub generic_name: String,
    pub brand_name: Option<String>,
    pub strength: Option<String>,
    pub form: Option<String>,
    pub default_sig: Option<String>,
    pub default_dose: Option<String>,
    pub route: Option<String>,
    pub frequency: Option<String>,
    pub warnings: Vec<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionTemplateItemSummary {
    pub id: String,
    pub medication_id: Option<String>,
    pub drug_name: String,
    pub sig: String,
    pub quantity: Option<String>,
    pub refills: i32,
    pub duration_days: Option<i32>,
    pub instructions: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionTemplateSummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub diagnosis: Option<String>,
    pub instructions: Option<String>,
    pub active: bool,
    pub items: Vec<PrescriptionTemplateItemSummary>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionItemSummary {
    pub id: String,
    pub medication_id: Option<String>,
    pub drug_name: String,
    pub strength: Option<String>,
    pub sig: String,
    pub quantity: Option<String>,
    pub refills: i32,
    pub duration_days: Option<i32>,
    pub instructions: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionSummary {
    pub id: String,
    pub prescription_no: String,
    pub patient_id: String,
    pub patient_name: String,
    pub clinic_id: String,
    pub prescriber_name: String,
    pub status: String,
    pub diagnosis: Option<String>,
    pub notes: Option<String>,
    pub signed_at: Option<String>,
    pub signed_at_iso: Option<String>,
    pub printed_at: Option<String>,
    pub printed_at_iso: Option<String>,
    pub created_at: String,
    pub created_at_iso: String,
    pub items: Vec<PrescriptionItemSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PharmacyWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patients: Vec<PharmacyPatientOption>,
    pub medications: Vec<MedicationCatalogSummary>,
    pub templates: Vec<PrescriptionTemplateSummary>,
    pub prescriptions: Vec<PrescriptionSummary>,
}

/// GET /api/v1/workspaces/pharmacy
pub async fn pharmacy_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PatientScopeQuery>,
) -> ApiResult<Json<PharmacyWorkspace>> {
    auth.require_view(ViewKey::Pharmacy)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let patient_id = query
        .patient_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
        patient_id,
    };
    let patients = load_patients(&scope).await?;
    let medications = load_medications(&scope).await?;
    let templates = load_templates(&scope).await?;
    let prescriptions = load_prescriptions(&scope).await?;

    let can_mutate = can_mutate_pharmacy(&auth);

    Ok(Json(PharmacyWorkspace {
        source: "database",
        can_mutate,
        message: None,
        patients,
        medications,
        templates,
        prescriptions,
    }))
}

/// Which records the screen shows.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    patient_id: Option<&'a str>,
}

async fn load_patients(scope: &Scope<'_>) -> ApiResult<Vec<PharmacyPatientOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let patient_rows = db
        .query(
            r#"SELECT "id", "fullName", "phone", "clinicId", COALESCE("medicalAlerts", ARRAY[]::text[]),
                      "patientCode"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND ($3::text IS NULL OR "id" = $3)
               ORDER BY "fullName" ASC"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;
    Ok(patient_rows
        .into_iter()
        .map(|row| PharmacyPatientOption {
            id: row.get(0),
            patient_code: row.get(5),
            name: row.get(1),
            phone: row.get(2),
            clinic_id: row.get(3),
            medical_alerts: row.get::<_, Option<Vec<String>>>(4).unwrap_or_default(),
        })
        .collect())
}

async fn load_medications(scope: &Scope<'_>) -> ApiResult<Vec<MedicationCatalogSummary>> {
    let Scope { db, org_id, .. } = *scope;
    let medication_rows = db
        .query(
            r#"SELECT
                "id", "code", "genericName", "brandName", "strength", "form",
                "defaultSig", "defaultDose", "route", "frequency", COALESCE("warnings", ARRAY[]::text[]), "active"
               FROM "MedicationCatalogItem"
               WHERE "organizationId" = $1
               ORDER BY "code" ASC"#,
            &[org_id],
        )
        .await?;
    Ok(medication_rows
        .into_iter()
        .map(|row| MedicationCatalogSummary {
            id: row.get(0),
            code: row.get(1),
            generic_name: row.get(2),
            brand_name: row.get(3),
            strength: row.get(4),
            form: row.get(5),
            default_sig: row.get(6),
            default_dose: row.get(7),
            route: row.get(8),
            frequency: row.get(9),
            warnings: row.get(10),
            active: row.get(11),
        })
        .collect())
}

async fn load_templates(scope: &Scope<'_>) -> ApiResult<Vec<PrescriptionTemplateSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let template_rows = db
        .query(
            r#"SELECT "id", "code", "name", "diagnosis", "instructions", "active"
               FROM "PrescriptionTemplate"
               WHERE "organizationId" = $1
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))
               ORDER BY "code" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let template_ids: Vec<String> = template_rows.iter().map(|r| r.get(0)).collect();
    let mut items_by_template: HashMap<String, Vec<PrescriptionTemplateItemSummary>> =
        HashMap::new();
    if !template_ids.is_empty() {
        let item_rows = db
            .query(
                r#"SELECT
                    "templateId", "id", "medicationId", "drugName", "sig",
                    "quantity", "refills", "durationDays", "instructions"
                   FROM "PrescriptionTemplateItem"
                   WHERE "templateId" = ANY($1)
                   ORDER BY "drugName" ASC"#,
                &[&template_ids],
            )
            .await?;

        for row in item_rows {
            let tpl_id: String = row.get(0);
            items_by_template
                .entry(tpl_id)
                .or_default()
                .push(PrescriptionTemplateItemSummary {
                    id: row.get(1),
                    medication_id: row.get(2),
                    drug_name: row.get(3),
                    sig: row.get(4),
                    quantity: row.get(5),
                    refills: row.get(6),
                    duration_days: row.get(7),
                    instructions: row.get(8),
                });
        }
    }

    Ok(template_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let raw_items = items_by_template.remove(&id).unwrap_or_default();
            PrescriptionTemplateSummary {
                id,
                code: row.get(1),
                name: row.get(2),
                diagnosis: row.get(3),
                instructions: row.get(4),
                active: row.get(5),
                items: dedupe_template_items(raw_items),
            }
        })
        .collect())
}

async fn load_prescriptions(scope: &Scope<'_>) -> ApiResult<Vec<PrescriptionSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let rx_rows = db
        .query(
            r#"SELECT
                r."id",
                r."prescriptionNo",
                r."patientId",
                p."fullName",
                r."clinicId",
                u."fullName",
                r."status"::text,
                r."diagnosis",
                r."notes",
                r."signedAt",
                r."printedAt",
                r."createdAt"
               FROM "Prescription" r
               JOIN "Patient" p ON p."id" = r."patientId"
               JOIN "User" u ON u."id" = r."prescriberId"
               WHERE r."organizationId" = $1
                 AND r."clinicId" = ANY($2)
                 AND ($3::text IS NULL OR r."patientId" = $3)
               ORDER BY r."createdAt" DESC
               LIMIT 100"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    let rx_ids: Vec<String> = rx_rows.iter().map(|r| r.get(0)).collect();
    let mut items_by_rx: HashMap<String, Vec<PrescriptionItemSummary>> = HashMap::new();
    if !rx_ids.is_empty() {
        let rx_item_rows = db
            .query(
                r#"SELECT
                    "prescriptionId", "id", "medicationId", "drugName", "strength",
                    "sig", "quantity", "refills", "durationDays", "instructions"
                   FROM "PrescriptionItem"
                   WHERE "prescriptionId" = ANY($1)
                   ORDER BY "drugName" ASC"#,
                &[&rx_ids],
            )
            .await?;

        for row in rx_item_rows {
            let rx_id: String = row.get(0);
            items_by_rx
                .entry(rx_id)
                .or_default()
                .push(PrescriptionItemSummary {
                    id: row.get(1),
                    medication_id: row.get(2),
                    drug_name: row.get(3),
                    strength: row.get(4),
                    sig: row.get(5),
                    quantity: row.get(6),
                    refills: row.get(7),
                    duration_days: row.get(8),
                    instructions: row.get(9),
                });
        }
    }

    Ok(rx_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let signed_at = row
                .get::<_, Option<PrimitiveDateTime>>(9)
                .map(PrimitiveDateTime::assume_utc);
            let printed_at = row
                .get::<_, Option<PrimitiveDateTime>>(10)
                .map(PrimitiveDateTime::assume_utc);
            let created_at = row.get::<_, PrimitiveDateTime>(11).assume_utc();
            let items = items_by_rx.remove(&id).unwrap_or_default();

            PrescriptionSummary {
                id,
                prescription_no: row.get(1),
                patient_id: row.get(2),
                patient_name: row.get(3),
                clinic_id: row.get(4),
                prescriber_name: row.get(5),
                status: row.get(6),
                diagnosis: row.get(7),
                notes: row.get(8),
                signed_at: signed_at.map(vietnam_datetime_short),
                signed_at_iso: signed_at.map(iso_utc),
                printed_at: printed_at.map(vietnam_datetime_short),
                printed_at_iso: printed_at.map(iso_utc),
                created_at: vietnam_datetime_short(created_at),
                created_at_iso: iso_utc(created_at),
                items,
            }
        })
        .collect())
}

pub(super) fn dedupe_template_items(
    items: Vec<PrescriptionTemplateItemSummary>,
) -> Vec<PrescriptionTemplateItemSummary> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        let med_or_drug = item
            .medication_id
            .as_deref()
            .map(str::to_owned)
            .unwrap_or_else(|| item.drug_name.trim().to_lowercase());
        let key = format!(
            "{}|{}|{}|{}",
            med_or_drug,
            item.quantity.as_deref().unwrap_or("").trim().to_lowercase(),
            item.sig.trim().to_lowercase(),
            item.instructions
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_lowercase(),
        );
        if seen.insert(key) {
            result.push(item);
        }
    }
    result
}
