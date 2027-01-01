use crate::AppState;
use crate::dates::{VIETNAM, age_in_years, english_month, iso_utc, vietnam_date_key, vietnam_time};
use crate::db::to_utc_primitive;
use crate::demo_clinics::demo_clinic_defaults;
use crate::error::{ApiError, ApiResult};
use crate::money::cents_to_f64;
use crate::permissions::{APPOINTMENT_ACCESS_ROLES, AppRole, ViewKey, has_any_role};
use crate::routes::billing::due::load_standalone_invoice_due;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

const PATIENT_WORKSPACE_VIEWS: &[ViewKey] = &[
    ViewKey::Patients,
    ViewKey::Journey,
    ViewKey::Clinical,
    ViewKey::Treatment,
    ViewKey::Billing,
    ViewKey::Pharmacy,
    ViewKey::Forms,
    ViewKey::Crm,
];

const MUTABLE_PATIENT_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientsQuery {
    pub include_amount_due: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientClinicSummary {
    pub id: String,
    pub chain_id: Option<String>,
    pub chain_name: Option<String>,
    pub name: String,
    pub city: String,
    pub active: bool,
    pub chairs: usize,
    pub doctors: usize,
    pub today_visits: u32,
    pub utilization: u32,
    pub production: u64,
    pub collection: u64,
    pub pending_claims: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientConsentHistoryItem {
    pub id: String,
    pub status: &'static str,
    pub version: String,
    pub signed_at: Option<String>,
    pub recorded_at: String,
    pub channel: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientSummary {
    pub id: String,
    pub patient_code: Option<String>,
    /// When the record was last changed; an edit sends it back.
    pub updated_at: String,
    pub name: String,
    pub age: u32,
    pub phone: String,
    pub email: Option<String>,
    pub gender: Option<String>,
    pub visit_reason: Option<String>,
    pub lead_source: Option<String>,
    pub city: String,
    pub clinic_id: String,
    pub date_of_birth: Option<String>,
    pub guardian_name: Option<String>,
    pub address: Option<String>,
    pub national_id: Option<String>,
    pub next_visit: String,
    pub last_visit: String,
    pub balance: f64,
    pub consent: &'static str,
    pub reminder_enabled: bool,
    pub consent_version: Option<String>,
    pub consent_signed_at: Option<String>,
    pub consent_history: Vec<PatientConsentHistoryItem>,
    pub flags: Vec<String>,
    pub treatment_progress: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub clinics: Vec<PatientClinicSummary>,
    pub patients: Vec<PatientSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount_due_by_patient: Option<HashMap<String, f64>>,
}

struct RawPatientRow {
    id: String,
    patient_code: Option<String>,
    updated_at: OffsetDateTime,
    full_name: String,
    date_of_birth: Option<OffsetDateTime>,
    phone: String,
    email: Option<String>,
    gender: Option<String>,
    visit_reason: Option<String>,
    lead_source: Option<String>,
    clinic_id: String,
    city: String,
    guardian_name: Option<String>,
    address: Option<String>,
    national_id: Option<String>,
    reminder_enabled: bool,
    medical_alerts: Vec<String>,
}

struct RawConsentRow {
    id: String,
    status: String,
    signed_at: Option<OffsetDateTime>,
    expires_at: Option<OffsetDateTime>,
    version: String,
    channel: String,
    created_at: OffsetDateTime,
}

struct ServiceBillingRow {
    final_price: f64,
    status: String,
    current_progress_percent: f64,
    collected_amount: f64,
    credit_allocated_amount: f64,
}

pub async fn patients_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PatientsQuery>,
) -> Result<Json<PatientWorkspace>, ApiError> {
    if !PATIENT_WORKSPACE_VIEWS
        .iter()
        .any(|&view| auth.can_access_view(view))
    {
        return Err(ApiError::Forbidden);
    }

    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);

    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
        auth: &auth,
        user_id,
        now,
        now_p,
    };
    let clinics = load_clinics(&scope).await?;
    let raw_patients = load_patients(&scope).await?;

    let patient_ids: Vec<String> = raw_patients.iter().map(|p| p.id.clone()).collect();
    let include_amount_due =
        query.include_amount_due.unwrap_or(false) && auth.can_access_view(ViewKey::Billing);
    let mut consents_by_patient = load_consents(&scope, &patient_ids).await?;
    let visits_by_patient = load_visits(&scope, &patient_ids).await?;
    let balance_by_patient = load_balances(&scope, &patient_ids).await?;
    let plans_by_patient = load_plan_statuses(&scope, &patient_ids).await?;
    let amount_due_by_patient = load_amounts_due(&scope, &patient_ids, include_amount_due).await?;

    let patients: Vec<PatientSummary> = raw_patients
        .into_iter()
        .map(|patient| {
            let consents = consents_by_patient.remove(&patient.id).unwrap_or_default();
            let latest_consent = consents.first();
            let consent = consent_label(latest_consent, now);
            let consent_version = latest_consent.map(|c| c.version.clone());
            let consent_signed_at = latest_consent
                .and_then(|c| c.signed_at)
                .map(vietnam_date_key);

            let consent_history: Vec<PatientConsentHistoryItem> = consents
                .iter()
                .map(|item| PatientConsentHistoryItem {
                    id: item.id.clone(),
                    status: consent_label(Some(item), now),
                    version: item.version.clone(),
                    signed_at: item.signed_at.map(vietnam_date_key),
                    recorded_at: vietnam_date_key(item.created_at),
                    channel: item.channel.clone(),
                })
                .collect();

            let (next_visit_dt, last_visit_dt) = visits_by_patient
                .get(&patient.id)
                .copied()
                .unwrap_or((None, None));
            let next_visit = next_visit_dt
                .map_or_else(|| "Not booked".to_owned(), format_en_gb_vietnam_appointment);
            let last_visit = last_visit_dt
                .map_or_else(|| "No visit".to_owned(), format_en_gb_vietnam_appointment);

            let balance = balance_by_patient.get(&patient.id).copied().unwrap_or(0.0);
            let plan_statuses = plans_by_patient.get(&patient.id);
            let treatment_progress =
                plan_statuses.map_or(0, |statuses| treatment_progress_score(statuses.as_slice()));
            let flags = if patient.medical_alerts.is_empty() {
                vec!["No medical alerts recorded".to_owned()]
            } else {
                patient.medical_alerts
            };

            PatientSummary {
                id: patient.id,
                patient_code: patient.patient_code,
                updated_at: iso_utc(patient.updated_at),
                name: patient.full_name,
                age: patient
                    .date_of_birth
                    .map_or(0, |dob| age_in_years(dob, now)),
                phone: patient.phone,
                email: patient.email,
                reminder_enabled: patient.reminder_enabled,
                gender: patient.gender,
                visit_reason: patient.visit_reason,
                lead_source: patient.lead_source,
                city: patient.city,
                clinic_id: patient.clinic_id,
                date_of_birth: patient.date_of_birth.map(vietnam_date_key),
                guardian_name: patient.guardian_name,
                address: patient.address,
                national_id: patient.national_id,
                next_visit,
                last_visit,
                balance,
                consent,
                consent_version,
                consent_signed_at,
                consent_history,
                flags,
                treatment_progress,
            }
        })
        .collect();

    let can_mutate =
        has_any_role(auth.session.role_context(), MUTABLE_PATIENT_ROLES) && !clinics.is_empty();
    let message = if clinics.is_empty() {
        Some("Tài khoản này chưa có phòng khám hoạt động trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(PatientWorkspace {
        source: "database",
        can_mutate,
        message,
        clinics,
        patients,
        amount_due_by_patient,
    }))
}

/// Who is asking, which clinics they see, and as of when.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    auth: &'a AuthContext,
    user_id: &'a String,
    now: OffsetDateTime,
    now_p: PrimitiveDateTime,
}

async fn load_clinics(scope: &Scope<'_>) -> ApiResult<Vec<PatientClinicSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let clinic_rows = db
        .query(
            r#"SELECT
                c."id",
                c."chainId",
                ch."name",
                c."name",
                c."city",
                c."active",
                (
                    SELECT COUNT(*)::bigint
                    FROM "Chair" chr
                    WHERE chr."clinicId" = c."id"
                      AND chr."active" = true
                ),
                (
                    SELECT COUNT(*)::bigint
                    FROM "UserClinic" uc
                    WHERE uc."clinicId" = c."id"
                )
               FROM "Clinic" c
               LEFT JOIN "Chain" ch ON ch."id" = c."chainId"
               WHERE c."organizationId" = $1
                 AND c."id" = ANY($2)
               ORDER BY c."name" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    Ok(clinic_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let chair_count = usize::try_from(row.get::<_, i64>(6)).unwrap_or(0);
            let user_count = usize::try_from(row.get::<_, i64>(7)).unwrap_or(0);
            let defaults = demo_clinic_defaults(&id);

            PatientClinicSummary {
                id,
                chain_id: row.get(1),
                chain_name: row.get(2),
                name: row.get(3),
                city: row.get(4),
                active: row.get(5),
                chairs: chair_count,
                doctors: defaults.as_ref().map_or(user_count, |d| d.doctors),
                today_visits: defaults.as_ref().map_or(0, |d| d.today_visits),
                utilization: defaults.as_ref().map_or(0, |d| d.utilization),
                production: defaults.as_ref().map_or(0, |d| d.production),
                collection: defaults.as_ref().map_or(0, |d| d.collection),
                pending_claims: defaults.as_ref().map_or(0, |d| d.pending_claims),
            }
        })
        .collect())
}

async fn load_patients(scope: &Scope<'_>) -> ApiResult<Vec<RawPatientRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        auth,
        user_id,
        now,
        ..
    } = *scope;
    let patient_rows = if auth.session.role == AppRole::Patient {
        db.query(
            r#"SELECT
                p."id",
                p."fullName",
                p."dateOfBirth",
                p."phone",
                p."email",
                p."gender",
                p."visitReason",
                p."leadSource",
                p."clinicId",
                c."city",
                p."guardianName",
                p."address",
                p."nationalId",
                COALESCE(p."medicalAlerts", ARRAY[]::text[]), COALESCE(p."reminderEmail"=p.email,false),
                p."patientCode", p."updatedAt"
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND p."portalUserId" = $2
               ORDER BY p."fullName" ASC"#,
            &[org_id, user_id],
        )
        .await?
    } else if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        let window_from = to_utc_primitive(now - Duration::days(30));
        let window_to = to_utc_primitive(now + Duration::days(7));
        db.query(
            r#"SELECT
                p."id",
                p."fullName",
                p."dateOfBirth",
                p."phone",
                p."email",
                p."gender",
                p."visitReason",
                p."leadSource",
                p."clinicId",
                c."city",
                p."guardianName",
                p."address",
                p."nationalId",
                COALESCE(p."medicalAlerts", ARRAY[]::text[]), COALESCE(p."reminderEmail"=p.email,false),
                p."patientCode", p."updatedAt"
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND (
                     p."clinicId" = ANY($2)
                     OR EXISTS (
                         SELECT 1
                         FROM "Appointment" a
                         WHERE a."patientId" = p."id"
                           AND a."providerId" = $3
                           AND a."startsAt" >= $4
                           AND a."startsAt" <= $5
                           AND a."status" NOT IN (
                               'CANCELLED'::"AppointmentStatus",
                               'NO_SHOW'::"AppointmentStatus"
                           )
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         WHERE ts."patientId" = p."id"
                           AND ts."createdById" = $3
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         JOIN "TreatmentServiceProgressEvent" pe
                           ON pe."treatmentServiceId" = ts."id"
                         WHERE ts."patientId" = p."id"
                           AND (
                               pe."consultantId" = $3
                               OR pe."performedById" = $3
                               OR pe."clinicalSupportId" = $3
                               OR pe."assistantPrimaryId" = $3
                               OR pe."assistantSecondaryId" = $3
                           )
                     )
                 )
               ORDER BY p."fullName" ASC"#,
            &[org_id, clinic_ids, user_id, &window_from, &window_to],
        )
        .await?
    } else {
        db.query(
            r#"SELECT
                p."id",
                p."fullName",
                p."dateOfBirth",
                p."phone",
                p."email",
                p."gender",
                p."visitReason",
                p."leadSource",
                p."clinicId",
                c."city",
                p."guardianName",
                p."address",
                p."nationalId",
                COALESCE(p."medicalAlerts", ARRAY[]::text[]), COALESCE(p."reminderEmail"=p.email,false),
                p."patientCode", p."updatedAt"
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
               ORDER BY p."fullName" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?
    };

    Ok(patient_rows
        .into_iter()
        .map(|row| RawPatientRow {
            id: row.get(0),
            patient_code: row.get(15),
            updated_at: row.get::<_, PrimitiveDateTime>(16).assume_utc(),
            full_name: row.get(1),
            date_of_birth: row
                .get::<_, Option<PrimitiveDateTime>>(2)
                .map(PrimitiveDateTime::assume_utc),
            phone: row.get(3),
            email: row.get(4),
            gender: row.get(5),
            visit_reason: row.get(6),
            lead_source: row.get(7),
            clinic_id: row.get(8),
            city: row.get(9),
            guardian_name: row.get(10),
            address: row.get(11),
            national_id: row.get(12),
            medical_alerts: row.get::<_, Option<Vec<String>>>(13).unwrap_or_default(),
            reminder_enabled: row.get(14),
        })
        .collect())
}

async fn load_consents(
    scope: &Scope<'_>,
    patient_ids: &[String],
) -> ApiResult<HashMap<String, Vec<RawConsentRow>>> {
    let db = scope.db;
    let mut consents_by_patient: HashMap<String, Vec<RawConsentRow>> = HashMap::new();
    if patient_ids.is_empty() {
        return Ok(consents_by_patient);
    }
    let consent_rows = db
        .query(
            r#"SELECT
                "id",
                "patientId",
                "status"::text,
                "signedAt",
                "expiresAt",
                "version",
                "channel",
                "createdAt"
               FROM (
                   SELECT
                       "id",
                       "patientId",
                       "status",
                       "signedAt",
                       "expiresAt",
                       "version",
                       "channel",
                       "createdAt",
                       ROW_NUMBER() OVER (
                           PARTITION BY "patientId"
                           ORDER BY "createdAt" DESC
                       ) AS rn
                   FROM "PatientConsent"
                   WHERE "patientId" = ANY($1)
               ) ranked
               WHERE rn <= 5
               ORDER BY "patientId" ASC, rn ASC"#,
            &[&patient_ids],
        )
        .await?;

    for row in consent_rows {
        let pid: String = row.get(1);
        let consent = RawConsentRow {
            id: row.get(0),
            status: row.get(2),
            signed_at: row
                .get::<_, Option<PrimitiveDateTime>>(3)
                .map(PrimitiveDateTime::assume_utc),
            expires_at: row
                .get::<_, Option<PrimitiveDateTime>>(4)
                .map(PrimitiveDateTime::assume_utc),
            version: row.get(5),
            channel: row.get(6),
            created_at: row.get::<_, PrimitiveDateTime>(7).assume_utc(),
        };
        consents_by_patient.entry(pid).or_default().push(consent);
    }

    Ok(consents_by_patient)
}

async fn load_visits(
    scope: &Scope<'_>,
    patient_ids: &[String],
) -> ApiResult<HashMap<String, (Option<OffsetDateTime>, Option<OffsetDateTime>)>> {
    let Scope { db, now_p, .. } = *scope;
    let mut visits_by_patient: HashMap<String, (Option<OffsetDateTime>, Option<OffsetDateTime>)> =
        HashMap::new();
    if patient_ids.is_empty() {
        return Ok(visits_by_patient);
    }

    let visit_rows = db
        .query(
            r#"SELECT
                "patientId",
                MIN("startsAt") FILTER (WHERE "startsAt" >= $2),
                MAX("startsAt") FILTER (WHERE "startsAt" < $2)
               FROM "Appointment"
               WHERE "patientId" = ANY($1)
               GROUP BY "patientId""#,
            &[&patient_ids, &now_p],
        )
        .await?;

    for row in visit_rows {
        let pid: String = row.get(0);
        let next_visit = row
            .get::<_, Option<PrimitiveDateTime>>(1)
            .map(PrimitiveDateTime::assume_utc);
        let last_visit = row
            .get::<_, Option<PrimitiveDateTime>>(2)
            .map(PrimitiveDateTime::assume_utc);
        visits_by_patient.insert(pid, (next_visit, last_visit));
    }

    Ok(visits_by_patient)
}

async fn load_balances(
    scope: &Scope<'_>,
    patient_ids: &[String],
) -> ApiResult<HashMap<String, f64>> {
    let db = scope.db;
    let mut balance_by_patient: HashMap<String, f64> = HashMap::new();
    if patient_ids.is_empty() {
        return Ok(balance_by_patient);
    }

    let invoice_rows = db
        .query(
            r#"SELECT
                "patientId",
                COALESCE(
                    SUM(
                        CASE
                            WHEN "status" IN (
                                'PAID'::"InvoiceStatus",
                                'VOID'::"InvoiceStatus"
                            ) THEN 0
                            ELSE "amount" - "paidAmount"
                        END
                    ),
                    0
                )::double precision
               FROM "Invoice"
               WHERE "patientId" = ANY($1)
               GROUP BY "patientId""#,
            &[&patient_ids],
        )
        .await?;

    for row in invoice_rows {
        let pid: String = row.get(0);
        let balance: f64 = row.get(1);
        balance_by_patient.insert(pid, balance);
    }

    Ok(balance_by_patient)
}

async fn load_plan_statuses(
    scope: &Scope<'_>,
    patient_ids: &[String],
) -> ApiResult<HashMap<String, Vec<String>>> {
    let db = scope.db;
    let mut plans_by_patient: HashMap<String, Vec<String>> = HashMap::new();
    if patient_ids.is_empty() {
        return Ok(plans_by_patient);
    }

    let plan_rows = db
        .query(
            r#"SELECT "patientId", "status"::text
               FROM "TreatmentPlan"
               WHERE "patientId" = ANY($1)"#,
            &[&patient_ids],
        )
        .await?;

    for row in plan_rows {
        let pid: String = row.get(0);
        let status: String = row.get(1);
        plans_by_patient.entry(pid).or_default().push(status);
    }

    Ok(plans_by_patient)
}

async fn load_amounts_due(
    scope: &Scope<'_>,
    patient_ids: &[String],
    include_amount_due: bool,
) -> ApiResult<Option<HashMap<String, f64>>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let mut amount_due_by_patient: Option<HashMap<String, f64>> = if include_amount_due {
        Some(HashMap::new())
    } else {
        None
    };
    if patient_ids.is_empty() {
        return Ok(amount_due_by_patient);
    }

    if include_amount_due {
        let service_rows = db
            .query(
                r#"SELECT
                    ts."patientId",
                    ts."finalPrice"::double precision,
                    ts."status"::text,
                    ts."currentProgressPercent"::double precision,
                    GREATEST(
                        COALESCE(SUM(CASE WHEN r."method" <> 'credit_balance' THEN ra."amount" ELSE 0 END), 0)
                        - COALESCE((
                            SELECT SUM((-p."amount") * ii."amount" / NULLIF(i."amount", 0))
                            FROM "InvoiceItem" ii
                            JOIN "Invoice" i ON i."id" = ii."invoiceId"
                            JOIN "Payment" p ON p."invoiceId" = i."id" AND p."amount" < 0
                             AND p."method" <> 'void_reversal'
                            WHERE ii."treatmentServiceId" = ts."id"
                        ), 0),
                        0
                    )::double precision,
                    COALESCE(
                        SUM(
                            CASE
                                WHEN r."method" = 'credit_balance' THEN ra."amount"
                                ELSE 0
                            END
                        ),
                        0
                    )::double precision
                   FROM "TreatmentService" ts
                   LEFT JOIN "ReceiptAllocation" ra
                     ON ra."treatmentServiceId" = ts."id"
                    AND ra."organizationId" = $1
                    AND ra."clinicId" = ANY($2)
                   LEFT JOIN "Receipt" r ON r."id" = ra."receiptId"
                   WHERE ts."organizationId" = $1
                     AND ts."clinicId" = ANY($2)
                     AND ts."patientId" = ANY($3)
                   GROUP BY
                     ts."id",
                     ts."patientId",
                     ts."finalPrice",
                     ts."status",
                     ts."currentProgressPercent""#,
                &[org_id, clinic_ids, &patient_ids],
            )
            .await?;

        let mut services_by_patient: HashMap<String, Vec<ServiceBillingRow>> = HashMap::new();
        for row in service_rows {
            let pid: String = row.get(0);
            let item = ServiceBillingRow {
                final_price: row.get(1),
                status: row.get(2),
                current_progress_percent: row.get(3),
                collected_amount: row.get(4),
                credit_allocated_amount: row.get(5),
            };
            services_by_patient.entry(pid).or_default().push(item);
        }

        let mut computed = HashMap::with_capacity(services_by_patient.len());
        for (pid, rows) in services_by_patient {
            computed.insert(pid, compute_patient_due_amount(&rows));
        }
        let standalone = load_standalone_invoice_due(db, org_id, clinic_ids, patient_ids).await?;
        for (pid, due_cents) in standalone {
            *computed.entry(pid).or_insert(0.0) += cents_to_f64(due_cents);
        }
        amount_due_by_patient = Some(computed);
    }

    Ok(amount_due_by_patient)
}

fn consent_label(consent: Option<&RawConsentRow>, now: OffsetDateTime) -> &'static str {
    let Some(item) = consent else {
        return "Needs renewal";
    };
    if item.status != "GRANTED" {
        return "Needs renewal";
    }
    if item.expires_at.is_some_and(|exp| exp < now) {
        return "Needs renewal";
    }
    "Granted"
}

fn treatment_progress_score(statuses: &[String]) -> u32 {
    if statuses.is_empty() {
        return 0;
    }

    let total: u64 = statuses
        .iter()
        .map(|status| match status.as_str() {
            "DRAFT" => 10,
            "PRESENTED" => 25,
            "ACCEPTED" => 45,
            "IN_PROGRESS" => 70,
            "COMPLETED" => 100,
            _ => 0,
        })
        .sum();

    (total as f64 / statuses.len() as f64).round() as u32
}

fn compute_patient_due_amount(services: &[ServiceBillingRow]) -> f64 {
    let mut minimum_due_amount = 0.0;
    let mut paid_amount = 0.0;

    for service in services {
        if service.status != "CANCELLED" && service.current_progress_percent > 0.0 {
            minimum_due_amount += service.final_price;
        }
        let collected = service.collected_amount.max(0.0);
        let credit = service.credit_allocated_amount.max(0.0);
        let applied = collected + credit;
        paid_amount += applied.min(service.final_price);
    }

    (minimum_due_amount - paid_amount).max(0.0)
}

fn format_en_gb_vietnam_appointment(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(VIETNAM);
    format!(
        "{:02} {}, {}",
        vn.day(),
        english_month(vn.month()),
        vietnam_time(dt)
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn en_gb_vietnam_appointment_format_matches_node_intl() {
        let jan = datetime!(2026-01-05 01:05:00 UTC);
        assert_eq!(format_en_gb_vietnam_appointment(jan), "05 Jan, 08:05");

        let sept = datetime!(2026-09-05 01:05:00 UTC);
        assert_eq!(format_en_gb_vietnam_appointment(sept), "05 Sept, 08:05");

        let midnight_vn = datetime!(2026-12-31 17:00:00 UTC);
        assert_eq!(
            format_en_gb_vietnam_appointment(midnight_vn),
            "01 Jan, 00:00"
        );
        assert_eq!(vietnam_date_key(midnight_vn), "2027-01-01");
    }

    #[test]
    fn age_and_consent_and_treatment_progress_match_ts() {
        let now = datetime!(2026-05-10 00:00:00 UTC);
        assert_eq!(age_in_years(datetime!(1990-05-10 00:00:00 UTC), now), 36);
        assert_eq!(age_in_years(datetime!(1990-05-11 00:00:00 UTC), now), 35);
        assert_eq!(age_in_years(datetime!(2030-01-01 00:00:00 UTC), now), 0);

        let granted = RawConsentRow {
            id: "c1".to_owned(),
            status: "GRANTED".to_owned(),
            signed_at: Some(now),
            expires_at: Some(datetime!(2027-05-10 00:00:00 UTC)),
            version: "v1".to_owned(),
            channel: "in_clinic".to_owned(),
            created_at: now,
        };
        assert_eq!(consent_label(Some(&granted), now), "Granted");
        assert_eq!(consent_label(None, now), "Needs renewal");

        let expired = RawConsentRow {
            expires_at: Some(datetime!(2025-05-10 00:00:00 UTC)),
            ..granted
        };
        assert_eq!(consent_label(Some(&expired), now), "Needs renewal");

        assert_eq!(treatment_progress_score(&[]), 0);
        assert_eq!(
            treatment_progress_score(&[
                "DRAFT".to_owned(),
                "IN_PROGRESS".to_owned(),
                "COMPLETED".to_owned(),
            ]),
            60
        );
    }

    #[test]
    fn compute_patient_due_amount_matches_billing_calculations() {
        let rows = vec![
            ServiceBillingRow {
                final_price: 1_000_000.0,
                status: "IN_PROGRESS".to_owned(),
                current_progress_percent: 50.0,
                collected_amount: 300_000.0,
                credit_allocated_amount: 100_000.0,
            },
            ServiceBillingRow {
                final_price: 500_000.0,
                status: "PLANNED".to_owned(),
                current_progress_percent: 0.0,
                collected_amount: 200_000.0,
                credit_allocated_amount: 0.0,
            },
            ServiceBillingRow {
                final_price: 800_000.0,
                status: "CANCELLED".to_owned(),
                current_progress_percent: 50.0,
                collected_amount: 0.0,
                credit_allocated_amount: 0.0,
            },
        ];
        assert!((compute_patient_due_amount(&rows) - 400_000.0).abs() < 0.001);
    }

    #[test]
    fn workspace_omits_amount_due_when_none() {
        let ws = PatientWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            clinics: Vec::new(),
            patients: Vec::new(),
            amount_due_by_patient: None,
        };
        let value = serde_json::to_value(&ws).unwrap();
        assert!(value.get("amountDueByPatient").is_none());
        assert_eq!(value["canMutate"], true);
        assert!(value["message"].is_null());
    }
}
