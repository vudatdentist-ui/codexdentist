use super::access::{PharmacyMutationResponse, require_pharmacy_mutation};
use crate::AppState;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::ApiResult;
use crate::input::{MAX_CODE_LEN, MAX_DESCRIPTION_LEN, MAX_NAME_LEN, optional_text, required_text};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleStringList {
    List(Vec<String>),
    Text(String),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateMedicationRequest {
    pub code: String,
    pub generic_name: String,
    pub brand_name: Option<String>,
    pub strength: Option<String>,
    pub form: Option<String>,
    pub default_sig: Option<String>,
    pub default_dose: Option<String>,
    pub route: Option<String>,
    pub frequency: Option<String>,
    #[serde(default)]
    pub warnings: Option<FlexibleStringList>,
}

/// 1. `createMedicationAction`
pub async fn create_medication(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateMedicationRequest>,
) -> ApiResult<(StatusCode, Json<PharmacyMutationResponse>)> {
    require_pharmacy_mutation(&auth)?;

    let code =
        required_text(&payload.code, MAX_CODE_LEN, "Medication code is required.")?.to_uppercase();
    let generic_name = required_text(
        &payload.generic_name,
        MAX_NAME_LEN,
        "Medication genericName is required.",
    )?;
    let brand_name = optional_text(
        payload.brand_name.as_deref(),
        MAX_NAME_LEN,
        "brandName is too long.",
    )?;
    let strength = optional_text(payload.strength.as_deref(), 120, "strength is too long.")?;
    let form = optional_text(payload.form.as_deref(), 120, "form is too long.")?;
    let default_sig = optional_text(
        payload.default_sig.as_deref(),
        MAX_DESCRIPTION_LEN,
        "defaultSig is too long.",
    )?;
    let default_dose = optional_text(
        payload.default_dose.as_deref(),
        120,
        "defaultDose is too long.",
    )?;
    let route = optional_text(payload.route.as_deref(), 120, "route is too long.")?;
    let frequency = optional_text(payload.frequency.as_deref(), 120, "frequency is too long.")?;
    let warnings = normalize_string_list(payload.warnings);

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    let new_id = generate_id("med_")?;

    let row = tx
        .query_one(
            r#"INSERT INTO "MedicationCatalogItem"
                ("id", "organizationId", "code", "genericName", "brandName",
                 "strength", "form", "defaultSig", "defaultDose", "route",
                 "frequency", "warnings", "active", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6, $7, $8, $9, $10,
                 $11, $12, true, $13, $13
               )
               ON CONFLICT ("organizationId", "code") DO UPDATE
                 SET "genericName" = EXCLUDED."genericName",
                     "brandName" = EXCLUDED."brandName",
                     "strength" = EXCLUDED."strength",
                     "form" = EXCLUDED."form",
                     "defaultSig" = EXCLUDED."defaultSig",
                     "defaultDose" = EXCLUDED."defaultDose",
                     "route" = EXCLUDED."route",
                     "frequency" = EXCLUDED."frequency",
                     "warnings" = EXCLUDED."warnings",
                     "active" = true,
                     "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_id,
                org_id,
                &code,
                &generic_name,
                &brand_name,
                &strength,
                &form,
                &default_sig,
                &default_dose,
                &route,
                &frequency,
                &warnings,
                &now_p,
            ],
        )
        .await?;
    let med_id: String = row.get(0);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "medication.upserted",
            entity_type: "MedicationCatalogItem",
            entity_id: Some(&code),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "id": med_id, "code": code })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(PharmacyMutationResponse {
            ok: true,
            id: med_id,
            code: Some(code),
            prescription_no: None,
            status: None,
        }),
    ))
}

pub fn display_medication_name(
    generic_name: &str,
    brand_name: Option<&str>,
    strength: Option<&str>,
) -> String {
    let strength_part = strength
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!(" {s}"))
        .unwrap_or_default();
    let generic = generic_name.trim();
    let brand = brand_name.map(str::trim).filter(|s| !s.is_empty());
    let lower_generic = generic.to_lowercase();
    let is_combination = generic.contains('+')
        || generic.contains('/')
        || lower_generic.contains("clavulanic")
        || lower_generic.contains("clavulanate")
        || lower_generic.contains("phối hợp");

    if let Some(brand) = brand {
        if is_combination {
            return format!("{brand}{strength_part}");
        }
        return format!("{generic}{strength_part} ({brand})");
    }

    format!("{generic}{strength_part}")
}

fn normalize_string_list(input: Option<FlexibleStringList>) -> Vec<String> {
    match input {
        None => Vec::new(),
        Some(FlexibleStringList::List(items)) => items
            .into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(FlexibleStringList::Text(text)) => text
            .split(['\n', ','])
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::pharmacy::prescriptions::compose_prescription_sig;

    #[test]
    fn medication_display_and_sig_composition_match_ts() {
        assert_eq!(
            display_medication_name("Paracetamol", Some("Efferalgan"), Some("500mg")),
            "Paracetamol 500mg (Efferalgan)"
        );
        assert_eq!(
            display_medication_name(
                "Amoxicillin + Acid clavulanic",
                Some("Augmentin"),
                Some("625mg")
            ),
            "Augmentin 625mg"
        );
        assert_eq!(
            display_medication_name("Metronidazole", None, Some("250mg")),
            "Metronidazole 250mg"
        );

        assert_eq!(
            compose_prescription_sig(Some("1 viên"), Some("Uống"), Some("Mỗi 8 giờ"), Some(5)),
            Some("Uống - 1 viên - Mỗi 8 giờ. Dùng trong 5 ngày.".to_owned())
        );
        assert_eq!(
            compose_prescription_sig(None, None, None, Some(3)),
            Some("Dùng trong 3 ngày.".to_owned())
        );
        assert_eq!(compose_prescription_sig(None, None, None, None), None);
    }
}
