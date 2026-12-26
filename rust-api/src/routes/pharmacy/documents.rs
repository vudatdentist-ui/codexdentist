use super::workspace::{
    PrescriptionItemSummary, PrescriptionSummary, PrescriptionTemplateItemSummary,
    dedupe_template_items,
};
use crate::AppState;
use crate::access::PatientScopeQuery;
use crate::dates::{age_in_years, iso_utc, vietnam_date, vietnam_datetime_short};
use crate::db::to_utc_primitive;
use crate::error::{ApiError, ApiResult};
use crate::input::required_text;
use crate::permissions::{APPOINTMENT_ACCESS_ROLES, ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Serialize;
use time::{OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintablePrescription {
    #[serde(flatten)]
    pub summary: PrescriptionSummary,
    pub organization_name: String,
    pub clinic_name: String,
    pub clinic_city: String,
    pub clinic_address: Option<String>,
    pub clinic_phone: Option<String>,
    pub patient_date_of_birth: Option<String>,
    pub patient_age: Option<String>,
    pub patient_gender: Option<String>,
    pub patient_national_id: Option<String>,
    pub patient_guardian_name: Option<String>,
    pub patient_phone: Option<String>,
    pub patient_email: Option<String>,
    pub patient_address: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintablePrescriptionTemplateItem {
    pub id: String,
    pub drug_name: String,
    pub sig: String,
    pub quantity: Option<String>,
    pub duration_days: Option<i32>,
    pub instructions: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintablePrescriptionTemplate {
    pub template_code: String,
    pub template_name: String,
    pub organization_name: String,
    pub clinic_name: String,
    pub clinic_city: String,
    pub clinic_address: String,
    pub clinic_phone: String,
    pub patient_name: String,
    pub patient_date_of_birth: String,
    pub patient_age: String,
    pub patient_gender: String,
    pub patient_national_id: String,
    pub patient_guardian_name: String,
    pub patient_phone: String,
    pub patient_address: String,
    pub diagnosis: String,
    pub notes: Option<String>,
    pub prescriber_name: String,
    pub created_at: String,
    pub items: Vec<PrintablePrescriptionTemplateItem>,
}

/// GET /api/v1/pharmacy/prescriptions/{prescriptionNo}/printable
pub async fn printable_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(prescription_no): Path<String>,
) -> ApiResult<Json<PrintablePrescription>> {
    auth.require_view(ViewKey::Pharmacy)?;

    let prescription_no = required_text(&prescription_no, 128, "prescriptionNo is required.")?;
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();
    let db = state.pool.get().await?;

    let row = if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        let window_from = to_utc_primitive(now - time::Duration::days(30));
        let window_to = to_utc_primitive(now + time::Duration::days(7));
        db.query_opt(
            r#"SELECT
                r."id", r."prescriptionNo", r."patientId", p."fullName", r."clinicId",
                u."fullName", r."status"::text, r."diagnosis", r."notes",
                r."signedAt", r."printedAt", r."createdAt",
                o."name", c."name", c."city", c."address", c."phone",
                p."dateOfBirth", p."gender", p."nationalId", p."guardianName",
                p."phone", p."email", p."address"
               FROM "Prescription" r
               JOIN "Organization" o ON o."id" = r."organizationId"
               JOIN "Clinic" c ON c."id" = r."clinicId"
               JOIN "Patient" p ON p."id" = r."patientId"
               JOIN "User" u ON u."id" = r."prescriberId"
               WHERE r."prescriptionNo" = $1
                 AND r."organizationId" = $2
                 AND p."organizationId" = $2
                 AND (
                     p."clinicId" = ANY($3)
                     OR EXISTS (
                         SELECT 1 FROM "Appointment" a
                         WHERE a."patientId" = p."id"
                           AND a."providerId" = $4
                           AND a."startsAt" >= $5
                           AND a."startsAt" <= $6
                           AND a."status" NOT IN ('CANCELLED'::"AppointmentStatus", 'NO_SHOW'::"AppointmentStatus")
                     )
                     OR EXISTS (
                         SELECT 1 FROM "TreatmentService" ts
                         WHERE ts."patientId" = p."id" AND ts."createdById" = $4
                     )
                 )"#,
            &[
                &prescription_no,
                org_id,
                clinic_ids,
                user_id,
                &window_from,
                &window_to,
            ],
        )
        .await?
    } else {
        db.query_opt(
            r#"SELECT
                r."id", r."prescriptionNo", r."patientId", p."fullName", r."clinicId",
                u."fullName", r."status"::text, r."diagnosis", r."notes",
                r."signedAt", r."printedAt", r."createdAt",
                o."name", c."name", c."city", c."address", c."phone",
                p."dateOfBirth", p."gender", p."nationalId", p."guardianName",
                p."phone", p."email", p."address"
               FROM "Prescription" r
               JOIN "Organization" o ON o."id" = r."organizationId"
               JOIN "Clinic" c ON c."id" = r."clinicId"
               JOIN "Patient" p ON p."id" = r."patientId"
               JOIN "User" u ON u."id" = r."prescriberId"
               WHERE r."prescriptionNo" = $1
                 AND r."organizationId" = $2
                 AND p."organizationId" = $2
                 AND p."clinicId" = ANY($3)"#,
            &[&prescription_no, org_id, clinic_ids],
        )
        .await?
    }
    .ok_or(ApiError::NotFound)?;

    let rx_id: String = row.get(0);
    let item_rows = db
        .query(
            r#"SELECT
                "id", "medicationId", "drugName", "strength", "sig",
                "quantity", "refills", "durationDays", "instructions"
               FROM "PrescriptionItem"
               WHERE "prescriptionId" = $1
               ORDER BY "drugName" ASC"#,
            &[&rx_id],
        )
        .await?;
    let items: Vec<PrescriptionItemSummary> = item_rows
        .into_iter()
        .map(|ir| PrescriptionItemSummary {
            id: ir.get(0),
            medication_id: ir.get(1),
            drug_name: ir.get(2),
            strength: ir.get(3),
            sig: ir.get(4),
            quantity: ir.get(5),
            refills: ir.get(6),
            duration_days: ir.get(7),
            instructions: ir.get(8),
        })
        .collect();

    let signed_at = row
        .get::<_, Option<PrimitiveDateTime>>(9)
        .map(PrimitiveDateTime::assume_utc);
    let printed_at = row
        .get::<_, Option<PrimitiveDateTime>>(10)
        .map(PrimitiveDateTime::assume_utc);
    let created_at = row.get::<_, PrimitiveDateTime>(11).assume_utc();
    let dob = row
        .get::<_, Option<PrimitiveDateTime>>(17)
        .map(PrimitiveDateTime::assume_utc);

    Ok(Json(PrintablePrescription {
        summary: PrescriptionSummary {
            id: rx_id,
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
        },
        organization_name: row.get(12),
        clinic_name: row.get(13),
        clinic_city: row.get(14),
        clinic_address: row.get(15),
        clinic_phone: row.get(16),
        patient_date_of_birth: dob.map(vietnam_date),
        patient_age: dob.map(|d| age_in_years(d, now).to_string()),
        patient_gender: row.get(18),
        patient_national_id: row.get(19),
        patient_guardian_name: row.get(20),
        patient_phone: row.get(21),
        patient_email: row.get(22),
        patient_address: row.get(23),
    }))
}

/// GET /api/v1/pharmacy/templates/{templateId}/printable
pub async fn printable_prescription_template(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(template_id): Path<String>,
    Query(query): Query<PatientScopeQuery>,
) -> ApiResult<Json<PrintablePrescriptionTemplate>> {
    auth.require_view(ViewKey::Pharmacy)?;

    let template_id = required_text(&template_id, 128, "templateId is required.")?;
    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();
    let db = state.pool.get().await?;

    let tpl_row = db
        .query_opt(
            r#"SELECT
                t."id", t."code", t."name", t."diagnosis", t."instructions",
                o."name", c."name", c."city", c."address", c."phone"
               FROM "PrescriptionTemplate" t
               JOIN "Organization" o ON o."id" = t."organizationId"
               LEFT JOIN "Clinic" c ON c."id" = t."clinicId"
               WHERE t."id" = $1
                 AND t."organizationId" = $2
                 AND t."active" = true
                 AND (t."clinicId" IS NULL OR t."clinicId" = ANY($3))"#,
            &[&template_id, org_id, clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_tpl_id: String = tpl_row.get(0);
    let tpl_code: String = tpl_row.get(1);
    let tpl_name: String = tpl_row.get(2);
    let tpl_diagnosis: Option<String> = tpl_row.get(3);
    let tpl_instructions: Option<String> = tpl_row.get(4);
    let org_name: String = tpl_row.get(5);
    let tpl_clinic_name: Option<String> = tpl_row.get(6);
    let tpl_clinic_city: Option<String> = tpl_row.get(7);
    let tpl_clinic_address: Option<String> = tpl_row.get(8);
    let tpl_clinic_phone: Option<String> = tpl_row.get(9);

    let item_rows = db
        .query(
            r#"SELECT "id", "medicationId", "drugName", "sig", "quantity", "refills", "durationDays", "instructions"
               FROM "PrescriptionTemplateItem"
               WHERE "templateId" = $1
               ORDER BY "drugName" ASC"#,
            &[&found_tpl_id],
        )
        .await?;
    let raw_items: Vec<PrescriptionTemplateItemSummary> = item_rows
        .into_iter()
        .map(|row| PrescriptionTemplateItemSummary {
            id: row.get(0),
            medication_id: row.get(1),
            drug_name: row.get(2),
            sig: row.get(3),
            quantity: row.get(4),
            refills: row.get(5),
            duration_days: row.get(6),
            instructions: row.get(7),
        })
        .collect();

    let patient_id = query
        .patient_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let patient_row = if let Some(pid) = patient_id {
        db.query_opt(
            r#"SELECT
                p."fullName", p."dateOfBirth", p."gender", p."nationalId",
                p."guardianName", p."phone", p."address",
                c."name", c."city", c."address", c."phone"
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."id" = $1
                 AND p."organizationId" = $2
                 AND p."clinicId" = ANY($3)"#,
            &[&pid, org_id, clinic_ids],
        )
        .await?
    } else {
        None
    };

    let (
        patient_name,
        patient_dob,
        patient_age,
        patient_gender,
        patient_national_id,
        patient_guardian,
        patient_phone,
        patient_address,
        patient_clinic,
    ) = if let Some(ref prow) = patient_row {
        let dob = prow
            .get::<_, Option<PrimitiveDateTime>>(1)
            .map(PrimitiveDateTime::assume_utc);
        (
            prow.get::<_, String>(0),
            dob.map(vietnam_date).unwrap_or_default(),
            dob.map(|d| age_in_years(d, now).to_string())
                .unwrap_or_default(),
            prow.get::<_, Option<String>>(2).unwrap_or_default(),
            prow.get::<_, Option<String>>(3).unwrap_or_default(),
            prow.get::<_, Option<String>>(4).unwrap_or_default(),
            prow.get::<_, Option<String>>(5).unwrap_or_default(),
            prow.get::<_, Option<String>>(6).unwrap_or_default(),
            Some((
                prow.get::<_, String>(7),
                prow.get::<_, String>(8),
                prow.get::<_, String>(9),
                prow.get::<_, Option<String>>(10).unwrap_or_default(),
            )),
        )
    } else {
        (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            None,
        )
    };

    let (clinic_name, clinic_city, clinic_address, clinic_phone) = if let Some(c) = patient_clinic {
        c
    } else if let Some(name) = tpl_clinic_name {
        (
            name,
            tpl_clinic_city.unwrap_or_default(),
            tpl_clinic_address.unwrap_or_default(),
            tpl_clinic_phone.unwrap_or_default(),
        )
    } else if let Some(fallback_id) = auth
        .session
        .active_clinic_id
        .as_deref()
        .or_else(|| auth.session.clinic_ids.first().map(String::as_str))
    {
        if let Some(crow) = db
            .query_opt(
                r#"SELECT "name", "city", "address", "phone"
                       FROM "Clinic"
                       WHERE "id" = $1 AND "organizationId" = $2"#,
                &[&fallback_id, org_id],
            )
            .await?
        {
            (
                crow.get::<_, String>(0),
                crow.get::<_, String>(1),
                crow.get::<_, String>(2),
                crow.get::<_, Option<String>>(3).unwrap_or_default(),
            )
        } else {
            (String::new(), String::new(), String::new(), String::new())
        }
    } else {
        (String::new(), String::new(), String::new(), String::new())
    };

    let items = dedupe_template_items(raw_items)
        .into_iter()
        .map(|item| PrintablePrescriptionTemplateItem {
            id: item.id,
            drug_name: item.drug_name,
            sig: merge_prescription_directions(&item.sig, item.instructions.as_deref()),
            quantity: item.quantity,
            duration_days: item.duration_days,
            instructions: None,
        })
        .collect();

    Ok(Json(PrintablePrescriptionTemplate {
        template_code: tpl_code,
        template_name: tpl_name,
        organization_name: org_name,
        clinic_name,
        clinic_city,
        clinic_address,
        clinic_phone,
        patient_name,
        patient_date_of_birth: patient_dob,
        patient_age,
        patient_gender,
        patient_national_id,
        patient_guardian_name: patient_guardian,
        patient_phone,
        patient_address,
        diagnosis: if patient_row.is_some() {
            tpl_diagnosis.unwrap_or_default()
        } else {
            String::new()
        },
        notes: tpl_instructions,
        prescriber_name: auth.session.full_name,
        created_at: vietnam_datetime_short(now),
        items,
    }))
}

fn merge_prescription_directions(sig: &str, instructions: Option<&str>) -> String {
    let clean_sig = sig.trim();
    let clean_instructions = instructions.map(str::trim).unwrap_or("");
    if clean_instructions.is_empty() || clean_sig == clean_instructions {
        clean_sig.to_owned()
    } else {
        format!("{clean_sig}\n{clean_instructions}")
    }
}
