use super::access::requires_direct_patient_link;
use crate::AppState;
use crate::dates::{iso_utc, vietnam_date_key, vietnam_datetime_english};
use crate::db::to_utc_primitive;
use crate::error::ApiResult;
use crate::labels::{appointment_status_label, invoice_status_label, treatment_status_label};
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::Serialize;
use std::collections::HashMap;
use time::{OffsetDateTime, PrimitiveDateTime};

const PORTAL_MUTATE_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::FrontDesk,
    AppRole::Patient,
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalPatientSummary {
    pub id: String,
    pub name: String,
    pub clinic_id: String,
    pub clinic: String,
    pub phone: String,
    pub email: Option<String>,
    pub consent: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalAppointmentSummary {
    pub id: String,
    pub time: String,
    pub patient: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub provider: String,
    pub provider_id: String,
    pub room: String,
    pub chair_id: Option<String>,
    pub procedure: String,
    pub status: &'static str,
    pub duration: i64,
    pub starts_at: String,
    pub ends_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalInvoiceSummary {
    pub id: String,
    pub patient: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub amount: f64,
    pub paid_amount: f64,
    pub status: &'static str,
    pub due: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalTreatmentPlanSummary {
    pub id: String,
    pub patient: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub title: String,
    pub phase: String,
    pub status: &'static str,
    pub estimated_cost: f64,
    pub patient_share: f64,
    pub tasks: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalPatientFileSummary {
    pub id: String,
    pub category: String,
    pub title: String,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub url: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalTreatmentServiceSummary {
    pub id: String,
    pub service_code: String,
    pub service_name: String,
    pub target_summary: Option<String>,
    pub status: String,
    pub final_price: f64,
    pub current_progress_percent: f64,
    pub collected_amount: f64,
    pub remaining_amount: f64,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientPortalWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patient: Option<PortalPatientSummary>,
    pub appointments: Vec<PortalAppointmentSummary>,
    pub invoices: Vec<PortalInvoiceSummary>,
    pub outstanding_balance: f64,
    pub treatment_plans: Vec<PortalTreatmentPlanSummary>,
    pub patient_files: Vec<PortalPatientFileSummary>,
    pub treatment_services: Vec<PortalTreatmentServiceSummary>,
}

pub async fn patient_portal_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<PatientPortalWorkspace>> {
    auth.require_view(ViewKey::PatientApp)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let direct_link_required =
        requires_direct_patient_link(auth.session.role, &auth.effective_roles);

    let db = state.pool.get().await?;

    let patient_row = if direct_link_required {
        db.query_opt(
            r#"SELECT
                   p."id",
                   p."fullName",
                   p."clinicId",
                   c."name",
                   p."phone",
                   p."email",
                   (
                       SELECT pc."status"::text
                       FROM "PatientConsent" pc
                       WHERE pc."patientId" = p."id"
                       ORDER BY pc."createdAt" DESC
                       LIMIT 1
                   )
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
                 AND p."portalUserId" = $3
               ORDER BY p."fullName" ASC
               LIMIT 1"#,
            &[org_id, clinic_ids, &auth.session.user_id],
        )
        .await?
    } else {
        db.query_opt(
            r#"SELECT
                   p."id",
                   p."fullName",
                   p."clinicId",
                   c."name",
                   p."phone",
                   p."email",
                   (
                       SELECT pc."status"::text
                       FROM "PatientConsent" pc
                       WHERE pc."patientId" = p."id"
                       ORDER BY pc."createdAt" DESC
                       LIMIT 1
                   )
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
               ORDER BY p."fullName" ASC
               LIMIT 1"#,
            &[org_id, clinic_ids],
        )
        .await?
    };

    let Some(patient_row) = patient_row else {
        let message = if direct_link_required {
            "Tài khoản này chưa được liên kết với hồ sơ bệnh nhân."
        } else {
            "Chưa có dữ liệu trong phạm vi hiện tại."
        };
        return Ok(Json(PatientPortalWorkspace {
            source: "database",
            can_mutate: false,
            message: Some(message.to_owned()),
            patient: None,
            appointments: Vec::new(),
            invoices: Vec::new(),
            outstanding_balance: 0.0,
            treatment_plans: Vec::new(),
            patient_files: Vec::new(),
            treatment_services: Vec::new(),
        }));
    };

    let patient_id: String = patient_row.get(0);
    let patient_name: String = patient_row.get(1);
    let patient_clinic_id: String = patient_row.get(2);
    let clinic_name: String = patient_row.get(3);
    let phone: String = patient_row.get(4);
    let email: Option<String> = patient_row.get(5);
    let latest_consent_status: Option<String> = patient_row.get(6);

    let now_dt = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now_dt);
    let scope = Scope {
        db: &db,
        org_id,
        patient_id: &patient_id,
        patient_name: &patient_name,
        patient_clinic_id: &patient_clinic_id,
        now_dt,
        now_p,
    };
    let appointments = load_appointments(&scope).await?;
    let invoices = load_invoices(&scope).await?;
    let outstanding_balance = load_outstanding_balance(&scope).await?;
    let treatment_plans = load_treatment_plans(&scope).await?;
    let patient_files = load_patient_files(&scope).await?;
    let treatment_services = load_treatment_services(&scope).await?;

    let can_mutate = has_any_role(auth.session.role_context(), PORTAL_MUTATE_ROLES);

    Ok(Json(PatientPortalWorkspace {
        source: "database",
        can_mutate,
        message: None,
        patient: Some(PortalPatientSummary {
            id: patient_id,
            name: patient_name,
            clinic_id: patient_clinic_id,
            clinic: clinic_name,
            phone,
            email,
            consent: if latest_consent_status.as_deref() == Some("GRANTED") {
                "Granted"
            } else {
                "Needs renewal"
            },
        }),
        appointments,
        invoices,
        outstanding_balance,
        treatment_plans,
        patient_files,
        treatment_services,
    }))
}

/// Whose records, and as of when.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    patient_id: &'a String,
    patient_name: &'a String,
    patient_clinic_id: &'a String,
    now_dt: OffsetDateTime,
    now_p: PrimitiveDateTime,
}

async fn load_appointments(scope: &Scope<'_>) -> ApiResult<Vec<PortalAppointmentSummary>> {
    let Scope {
        db,
        patient_id,
        patient_name,
        patient_clinic_id,
        now_p,
        ..
    } = *scope;
    let appt_rows = db
        .query(
            r#"SELECT
                   a."id",
                   a."startsAt",
                   a."endsAt",
                   a."providerId",
                   u."fullName",
                   a."chairId",
                   ch."name",
                   a."reason",
                   a."status"::text
               FROM "Appointment" a
               JOIN "User" u ON u."id" = a."providerId"
               LEFT JOIN "Chair" ch ON ch."id" = a."chairId"
               WHERE a."patientId" = $1
                 AND a."startsAt" >= $2
                 AND a."status" NOT IN (
                     'CANCELLED'::"AppointmentStatus",
                     'COMPLETED'::"AppointmentStatus",
                     'NO_SHOW'::"AppointmentStatus"
                 )
               ORDER BY a."startsAt" ASC
               LIMIT 6"#,
            &[&patient_id, &now_p],
        )
        .await?;

    Ok(appt_rows
        .into_iter()
        .map(|row| {
            let starts: OffsetDateTime = row.get::<_, PrimitiveDateTime>(1).assume_utc();
            let ends: OffsetDateTime = row.get::<_, PrimitiveDateTime>(2).assume_utc();
            let status_raw: String = row.get(8);
            let chair_name: Option<String> = row.get(6);
            let duration = ((ends - starts).whole_seconds() + 30) / 60;
            PortalAppointmentSummary {
                id: row.get(0),
                time: vietnam_datetime_english(starts),
                patient: patient_name.clone(),
                patient_id: patient_id.clone(),
                clinic_id: patient_clinic_id.clone(),
                provider_id: row.get(3),
                provider: row.get(4),
                chair_id: row.get(5),
                room: chair_name.unwrap_or_else(|| "Unassigned".to_owned()),
                procedure: row.get(7),
                status: appointment_status_label(&status_raw),
                duration: duration.max(0),
                starts_at: iso_utc(starts),
                ends_at: iso_utc(ends),
            }
        })
        .collect())
}

async fn load_invoices(scope: &Scope<'_>) -> ApiResult<Vec<PortalInvoiceSummary>> {
    let Scope {
        db,
        org_id,
        patient_id,
        patient_name,
        patient_clinic_id,
        now_dt,
        ..
    } = *scope;
    let invoice_rows = db
        .query(
            r#"SELECT "invoiceNo", "amount"::float8, "paidAmount"::float8, "status"::text, "dueDate"
               FROM "Invoice"
               WHERE "patientId" = $1
                 AND "organizationId" = $2
               ORDER BY "dueDate" ASC
               LIMIT 6"#,
            &[&patient_id, org_id],
        )
        .await?;

    Ok(invoice_rows
        .into_iter()
        .map(|row| {
            let status_raw: String = row.get(3);
            let due_dt = row.get::<_, PrimitiveDateTime>(4).assume_utc();
            PortalInvoiceSummary {
                id: row.get(0),
                patient: patient_name.clone(),
                patient_id: patient_id.clone(),
                clinic_id: patient_clinic_id.clone(),
                amount: row.get(1),
                paid_amount: row.get(2),
                status: invoice_status_label(&status_raw, due_dt, now_dt),
                due: vietnam_date_key(due_dt),
            }
        })
        .collect())
}

async fn load_outstanding_balance(scope: &Scope<'_>) -> ApiResult<f64> {
    let Scope {
        db,
        org_id,
        patient_id,
        ..
    } = *scope;
    let totals_row = db
        .query_one(
            r#"SELECT
                   COALESCE(SUM("amount"), 0)::float8,
                   COALESCE(SUM("paidAmount"), 0)::float8
               FROM "Invoice"
               WHERE "patientId" = $1
                 AND "organizationId" = $2
                 AND "status" NOT IN ('PAID'::"InvoiceStatus", 'VOID'::"InvoiceStatus")"#,
            &[&patient_id, org_id],
        )
        .await?;
    let total_amount: f64 = totals_row.get(0);
    let total_paid: f64 = totals_row.get(1);
    Ok((total_amount - total_paid).max(0.0))
}

async fn load_treatment_plans(scope: &Scope<'_>) -> ApiResult<Vec<PortalTreatmentPlanSummary>> {
    let Scope {
        db,
        patient_id,
        patient_name,
        patient_clinic_id,
        ..
    } = *scope;
    let plan_rows = db
        .query(
            r#"SELECT "id", "title", "status"::text, "totalAmount"::float8, "patientDue"::float8, "createdAt"
               FROM "TreatmentPlan"
               WHERE "patientId" = $1
               ORDER BY "updatedAt" DESC
               LIMIT 4"#,
            &[&patient_id],
        )
        .await?;

    let plan_ids: Vec<String> = plan_rows.iter().map(|r| r.get(0)).collect();
    let mut phases_by_plan: HashMap<String, Vec<(String, Vec<String>)>> = HashMap::new();
    if !plan_ids.is_empty() {
        let phase_rows = db
            .query(
                r#"SELECT "treatmentPlanId", "name", COALESCE("procedures", ARRAY[]::text[])
                   FROM "TreatmentPhase"
                   WHERE "treatmentPlanId" = ANY($1)
                   ORDER BY "sequence" ASC"#,
                &[&plan_ids],
            )
            .await?;
        for row in phase_rows {
            let pid: String = row.get(0);
            let name: String = row.get(1);
            let procs: Vec<String> = row.get(2);
            phases_by_plan.entry(pid).or_default().push((name, procs));
        }
    }

    Ok(plan_rows
        .into_iter()
        .map(|row| {
            let pid: String = row.get(0);
            let status_raw: String = row.get(2);
            let created_dt = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            let phases = phases_by_plan.remove(&pid).unwrap_or_default();
            let first_phase = phases
                .first()
                .map(|(n, _)| n.clone())
                .unwrap_or_else(|| "Unphased".to_owned());
            let mut tasks: Vec<String> = phases.into_iter().flat_map(|(_, procs)| procs).collect();
            if tasks.is_empty() {
                tasks.push("No procedures added".to_owned());
            }
            PortalTreatmentPlanSummary {
                id: pid,
                patient: patient_name.clone(),
                patient_id: patient_id.clone(),
                clinic_id: patient_clinic_id.clone(),
                title: row.get(1),
                phase: first_phase,
                status: treatment_status_label(&status_raw),
                estimated_cost: row.get(3),
                patient_share: row.get(4),
                tasks,
                created_at: iso_utc(created_dt),
            }
        })
        .collect())
}

async fn load_patient_files(scope: &Scope<'_>) -> ApiResult<Vec<PortalPatientFileSummary>> {
    let Scope {
        db,
        org_id,
        patient_id,
        ..
    } = *scope;
    let file_rows = db
        .query(
            r#"SELECT "id", "category", "title", "fileName", "mimeType", "sourceType", "url", "createdAt"
               FROM "PatientFile"
               WHERE "patientId" = $1
                 AND "organizationId" = $2
               ORDER BY "createdAt" DESC
               LIMIT 8"#,
            &[&patient_id, org_id],
        )
        .await?;

    Ok(file_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let source_type: Option<String> = row.get(5);
            let raw_url: String = row.get(6);
            let url = if source_type.as_deref() == Some("LOCAL_UPLOAD") {
                format!("/patient-files/{id}")
            } else {
                raw_url
            };
            let created_dt = row.get::<_, PrimitiveDateTime>(7).assume_utc();
            PortalPatientFileSummary {
                id,
                category: row.get(1),
                title: row.get(2),
                file_name: row.get(3),
                mime_type: row.get(4),
                url,
                created_at: vietnam_datetime_english(created_dt),
            }
        })
        .collect())
}

async fn load_treatment_services(
    scope: &Scope<'_>,
) -> ApiResult<Vec<PortalTreatmentServiceSummary>> {
    let Scope {
        db,
        org_id,
        patient_id,
        ..
    } = *scope;
    let service_rows = db
        .query(
            r#"SELECT
                   ts."id",
                   ts."serviceCode",
                   ts."serviceName",
                   ts."targetSummary",
                   ts."status"::text,
                   ts."finalPrice"::float8,
                   ts."currentProgressPercent"::float8,
                   COALESCE((
                       SELECT SUM(ra."amount")::float8
                       FROM "ReceiptAllocation" ra
                       WHERE ra."treatmentServiceId" = ts."id"
                   ), 0.0),
                   ts."updatedAt"
               FROM "TreatmentService" ts
               WHERE ts."patientId" = $1
                 AND ts."organizationId" = $2
               ORDER BY ts."updatedAt" DESC
               LIMIT 8"#,
            &[&patient_id, org_id],
        )
        .await?;

    Ok(service_rows
        .into_iter()
        .map(|row| {
            let status_raw: String = row.get(4);
            let final_price: f64 = row.get(5);
            let collected_amount: f64 = row.get(7);
            let updated_dt = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            PortalTreatmentServiceSummary {
                id: row.get(0),
                service_code: row.get(1),
                service_name: row.get(2),
                target_summary: row.get(3),
                status: treatment_service_status_label(&status_raw),
                final_price,
                current_progress_percent: row.get(6),
                collected_amount,
                remaining_amount: (final_price - collected_amount).max(0.0),
                updated_at: vietnam_datetime_english(updated_dt),
            }
        })
        .collect())
}

fn treatment_service_status_label(status: &str) -> String {
    match status {
        "PLANNED" => "Planned".to_owned(),
        "IN_PROGRESS" => "In progress".to_owned(),
        "COMPLETED" => "Completed".to_owned(),
        "CANCELLED" => "Cancelled".to_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::community::posts::{TagsInput, parse_lowercase_tags};
    use crate::routes::learning::workspace::LearningWorkspace;

    #[test]
    fn workspace_and_action_responses_serialize_in_camel_case() {
        let portal = PatientPortalWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            patient: Some(PortalPatientSummary {
                id: "pat_1".to_owned(),
                name: "Nguyen Van A".to_owned(),
                clinic_id: "cln_1".to_owned(),
                clinic: "Saigon Q1".to_owned(),
                phone: "0901000001".to_owned(),
                email: Some("a@example.com".to_owned()),
                consent: "Granted",
            }),
            appointments: Vec::new(),
            invoices: Vec::new(),
            outstanding_balance: 1_500_000.0,
            treatment_plans: Vec::new(),
            patient_files: Vec::new(),
            treatment_services: Vec::new(),
        };
        let v = serde_json::to_value(&portal).unwrap();
        assert_eq!(v["canMutate"], true);
        assert_eq!(v["outstandingBalance"], 1_500_000.0);
        assert_eq!(v["patient"]["clinicId"], "cln_1");
        assert!(v.get("treatmentPlans").is_some());
        assert!(v.get("patientFiles").is_some());
        assert!(v.get("treatmentServices").is_some());

        let learning = LearningWorkspace {
            source: "database",
            can_mutate: true,
            can_self_update: true,
            message: None,
            clinics: Vec::new(),
            users: Vec::new(),
            contents: Vec::new(),
            enrollments: Vec::new(),
        };
        let lv = serde_json::to_value(&learning).unwrap();
        assert_eq!(lv["canMutate"], true);
        assert_eq!(lv["canSelfUpdate"], true);

        let tags = parse_lowercase_tags(
            Some(&TagsInput::Text(" Endo, endo, Implant,  , VIP ".to_owned())),
            6,
        );
        assert_eq!(tags, vec!["endo", "implant", "vip"]);
    }
}
