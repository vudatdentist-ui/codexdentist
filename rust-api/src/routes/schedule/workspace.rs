use crate::AppState;
use crate::dates::{VIETNAM, age_in_years, iso_utc, vietnam_date_key, vietnam_time};
use crate::db::to_utc_primitive;
use crate::demo_clinics::demo_clinic_defaults;
use crate::error::{ApiError, ApiResult};
use crate::labels::appointment_status_label;
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::routes::billing::due::load_amounts_due;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use time::macros::time;
use time::{OffsetDateTime, PrimitiveDateTime};

const SCHEDULE_WORKSPACE_VIEWS: &[ViewKey] = &[
    ViewKey::Schedule,
    ViewKey::Journey,
    ViewKey::Clinical,
    ViewKey::Treatment,
    ViewKey::Billing,
];

const MUTABLE_SCHEDULE_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

const SCHEDULABLE_PROVIDER_ROLES: &[&str] = &["DENTIST", "HYGIENIST", "CLINIC_MANAGER"];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleQuery {
    pub patient_id: Option<String>,
    pub scope: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleClinicSummary {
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
pub struct SchedulePatientOption {
    pub id: String,
    pub patient_code: Option<String>,
    pub name: String,
    pub clinic_id: String,
    pub phone: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleProviderOption {
    pub id: String,
    pub name: String,
    pub role: String,
    pub clinic_ids: Vec<String>,
    pub operational_status: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleChairOption {
    pub id: String,
    pub name: String,
    pub clinic_id: String,
    pub operational_status: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleAppointment {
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
    pub duration: u64,
    pub starts_at: String,
    pub ends_at: String,
    #[serde(skip)]
    vietnam_day: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub clinics: Vec<ScheduleClinicSummary>,
    pub patients: Vec<SchedulePatientOption>,
    pub providers: Vec<ScheduleProviderOption>,
    pub chairs: Vec<ScheduleChairOption>,
    pub appointments: Vec<ScheduleAppointment>,
    /// What today's patients still owe, for people who may see money: the front desk collects it on the way out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount_due_by_patient: Option<HashMap<String, f64>>,
    /// What to know before today's patients sit down, for people who may open their records.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cautions_by_patient: Option<HashMap<String, PatientCaution>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientCaution {
    pub age: Option<u32>,
    pub alerts: Vec<String>,
}

pub async fn schedule_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<ScheduleQuery>,
) -> Result<Json<ScheduleWorkspace>, ApiError> {
    if !SCHEDULE_WORKSPACE_VIEWS
        .iter()
        .any(|&view| auth.can_access_view(view))
    {
        return Err(ApiError::Forbidden);
    }

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let patient_id = query
        .patient_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let load_all = query.scope.as_deref().map(str::trim) == Some("all");
    let now = OffsetDateTime::now_utc();
    let (day_start_p, day_end_p) = current_vietnam_day_range(now);

    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
        patient_id,
        load_all,
        day_start_p,
        day_end_p,
    };
    let (chairs, chairs_by_clinic) = load_chairs(&scope).await?;
    let clinics = load_clinics(&scope, &chairs_by_clinic).await?;
    let patients = load_patients(&scope).await?;
    let providers = load_providers(&scope).await?;
    let appointments = load_appointments(&scope).await?;
    let here_today = if patient_id.is_none() {
        patients_of_today(&appointments, now)
    } else {
        Vec::new()
    };
    let amount_due_by_patient = if patient_id.is_none() && auth.can_access_view(ViewKey::Billing) {
        Some(load_amounts_due(&db, org_id, clinic_ids, &here_today).await?)
    } else {
        None
    };
    let cautions_by_patient = if patient_id.is_none() && auth.can_access_view(ViewKey::Patients) {
        Some(load_cautions(&scope, &here_today, now).await?)
    } else {
        None
    };

    let can_mutate =
        has_any_role(auth.session.role_context(), MUTABLE_SCHEDULE_ROLES) && !clinics.is_empty();
    let message = if clinics.is_empty() {
        Some("Tài khoản này chưa có phòng khám hoạt động trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(ScheduleWorkspace {
        source: "database",
        can_mutate,
        message,
        clinics,
        patients,
        providers,
        chairs,
        appointments,
        amount_due_by_patient,
        cautions_by_patient,
    }))
}

/// The people who come to the clinic today, once each.
fn patients_of_today(appointments: &[ScheduleAppointment], now: OffsetDateTime) -> Vec<String> {
    let today = vietnam_date_key(now);
    let mut ids: Vec<String> = appointments
        .iter()
        .filter(|item| item.vietnam_day == today)
        .map(|item| item.patient_id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Which records the screen shows.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    patient_id: Option<&'a str>,
    load_all: bool,
    day_start_p: PrimitiveDateTime,
    day_end_p: PrimitiveDateTime,
}

async fn load_chairs(
    scope: &Scope<'_>,
) -> ApiResult<(Vec<ScheduleChairOption>, HashMap<String, usize>)> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let chair_rows = db
        .query(
            r#"SELECT chr."id", chr."name", chr."clinicId", chr."operationalStatus"
               FROM "Chair" chr
               JOIN "Clinic" c ON c."id" = chr."clinicId"
               WHERE c."organizationId" = $1
                 AND chr."clinicId" = ANY($2)
                 AND chr."active" = true
               ORDER BY c."name" ASC, chr."name" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let mut chairs_by_clinic: HashMap<String, usize> = HashMap::new();
    let chairs: Vec<ScheduleChairOption> = chair_rows
        .into_iter()
        .map(|row| {
            let clinic_id: String = row.get(2);
            *chairs_by_clinic.entry(clinic_id.clone()).or_insert(0) += 1;
            let op_status: Option<String> = row.get(3);
            ScheduleChairOption {
                id: row.get(0),
                name: row.get(1),
                clinic_id,
                operational_status: normalize_operational_status(op_status.as_deref()),
            }
        })
        .collect();

    Ok((chairs, chairs_by_clinic))
}

async fn load_clinics(
    scope: &Scope<'_>,
    chairs_by_clinic: &HashMap<String, usize>,
) -> ApiResult<Vec<ScheduleClinicSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let clinic_rows = db
        .query(
            r#"SELECT c."id", c."chainId", ch."name", c."name", c."city", c."active"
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
            let chair_count = chairs_by_clinic.get(&id).copied().unwrap_or(0);
            let defaults = demo_clinic_defaults(&id);

            ScheduleClinicSummary {
                id,
                chain_id: row.get(1),
                chain_name: row.get(2),
                name: row.get(3),
                city: row.get(4),
                active: row.get(5),
                chairs: chair_count,
                doctors: defaults.as_ref().map_or(0, |d| d.doctors),
                today_visits: defaults.as_ref().map_or(0, |d| d.today_visits),
                utilization: defaults.as_ref().map_or(0, |d| d.utilization),
                production: defaults.as_ref().map_or(0, |d| d.production),
                collection: defaults.as_ref().map_or(0, |d| d.collection),
                pending_claims: defaults.as_ref().map_or(0, |d| d.pending_claims),
            }
        })
        .collect())
}

async fn load_patients(scope: &Scope<'_>) -> ApiResult<Vec<SchedulePatientOption>> {
    let Scope {
        db,
        org_id,
        patient_id,
        ..
    } = *scope;
    let patient_rows = if let Some(pid) = patient_id {
        db.query(
            r#"SELECT "id", "fullName", "clinicId", "phone", "patientCode"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "id" = $2
               ORDER BY "fullName" ASC"#,
            &[org_id, &pid],
        )
        .await?
    } else {
        db.query(
            r#"SELECT "id", "fullName", "clinicId", "phone", "patientCode"
               FROM "Patient"
               WHERE "organizationId" = $1
               ORDER BY "fullName" ASC"#,
            &[org_id],
        )
        .await?
    };

    Ok(patient_rows
        .into_iter()
        .map(|row| SchedulePatientOption {
            id: row.get(0),
            patient_code: row.get(4),
            name: row.get(1),
            clinic_id: row.get(2),
            phone: row.get(3),
        })
        .collect())
}

/// Age and medical alerts of the given patients, within the clinics this person may enter.
async fn load_cautions(
    scope: &Scope<'_>,
    patient_ids: &[String],
    now: OffsetDateTime,
) -> ApiResult<HashMap<String, PatientCaution>> {
    let rows = scope
        .db
        .query(
            r#"SELECT "id", "dateOfBirth", COALESCE("medicalAlerts", ARRAY[]::text[])
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "id" = ANY($3)"#,
            &[scope.org_id, scope.clinic_ids, &patient_ids],
        )
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let born: Option<PrimitiveDateTime> = row.get(1);
            (
                row.get(0),
                PatientCaution {
                    age: born.map(|date| age_in_years(date.assume_utc(), now)),
                    alerts: row.get(2),
                },
            )
        })
        .collect())
}

async fn load_providers(scope: &Scope<'_>) -> ApiResult<Vec<ScheduleProviderOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let provider_rows = db
        .query(
            r#"SELECT
                u."id",
                u."fullName",
                u."role"::text,
                u."operationalStatus",
                COALESCE(
                    ARRAY(
                        SELECT uc."clinicId"
                        FROM "UserClinic" uc
                        WHERE uc."userId" = u."id"
                        ORDER BY uc."clinicId" ASC
                    ),
                    ARRAY[]::text[]
                ),
                COALESCE(
                    ARRAY(
                        SELECT ura."role"::text
                        FROM "UserRoleAssignment" ura
                        WHERE ura."userId" = u."id"
                          AND ura."active" = true
                          AND ura."role" IN (
                              'DENTIST'::"UserRole",
                              'HYGIENIST'::"UserRole",
                              'CLINIC_MANAGER'::"UserRole"
                          )
                          AND (ura."clinicId" IS NULL OR ura."clinicId" = ANY($2))
                    ),
                    ARRAY[]::text[]
                )
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."active" = true
                 AND EXISTS (
                     SELECT 1
                     FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = ANY($2)
                 )
                 AND (
                     u."role" IN (
                         'DENTIST'::"UserRole",
                         'HYGIENIST'::"UserRole",
                         'CLINIC_MANAGER'::"UserRole"
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "UserRoleAssignment" ura
                         WHERE ura."userId" = u."id"
                           AND ura."active" = true
                           AND ura."role" IN (
                               'DENTIST'::"UserRole",
                               'HYGIENIST'::"UserRole",
                               'CLINIC_MANAGER'::"UserRole"
                           )
                           AND (ura."clinicId" IS NULL OR ura."clinicId" = ANY($2))
                     )
                 )
               ORDER BY u."fullName" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    Ok(provider_rows
        .into_iter()
        .map(|row| {
            let legacy_role: String = row.get(2);
            let op_status: Option<String> = row.get(3);
            let provider_clinic_ids: Vec<String> = row.get(4);
            let assignment_roles: Vec<String> = row.get(5);
            ScheduleProviderOption {
                id: row.get(0),
                name: row.get(1),
                role: provider_role_for_schedule(&legacy_role, &assignment_roles).to_owned(),
                clinic_ids: provider_clinic_ids,
                operational_status: normalize_operational_status(op_status.as_deref()),
            }
        })
        .collect())
}

async fn load_appointments(scope: &Scope<'_>) -> ApiResult<Vec<ScheduleAppointment>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
        load_all,
        day_start_p,
        day_end_p,
    } = *scope;
    let appt_rows = match (patient_id, load_all) {
        (Some(pid), true) => {
            db.query(
                r#"SELECT
                    a."id",
                    a."startsAt",
                    a."endsAt",
                    p."id",
                    p."fullName",
                    a."clinicId",
                    a."providerId",
                    u."fullName",
                    a."chairId",
                    chr."name",
                    a."reason",
                    a."status"::text
                   FROM "Appointment" a
                   JOIN "Clinic" c ON c."id" = a."clinicId"
                   JOIN "Patient" p ON p."id" = a."patientId"
                   JOIN "User" u ON u."id" = a."providerId"
                   LEFT JOIN "Chair" chr ON chr."id" = a."chairId"
                   WHERE c."organizationId" = $1
                     AND p."organizationId" = $1
                     AND a."clinicId" = ANY($2)
                     AND a."patientId" = $3
                   ORDER BY a."startsAt" ASC"#,
                &[org_id, clinic_ids, &pid],
            )
            .await?
        }
        (Some(pid), false) => {
            db.query(
                r#"SELECT
                    a."id",
                    a."startsAt",
                    a."endsAt",
                    p."id",
                    p."fullName",
                    a."clinicId",
                    a."providerId",
                    u."fullName",
                    a."chairId",
                    chr."name",
                    a."reason",
                    a."status"::text
                   FROM "Appointment" a
                   JOIN "Clinic" c ON c."id" = a."clinicId"
                   JOIN "Patient" p ON p."id" = a."patientId"
                   JOIN "User" u ON u."id" = a."providerId"
                   LEFT JOIN "Chair" chr ON chr."id" = a."chairId"
                   WHERE c."organizationId" = $1
                     AND p."organizationId" = $1
                     AND a."clinicId" = ANY($2)
                     AND a."patientId" = $3
                     AND a."startsAt" >= $4
                     AND a."startsAt" < $5
                   ORDER BY a."startsAt" ASC"#,
                &[org_id, clinic_ids, &pid, &day_start_p, &day_end_p],
            )
            .await?
        }
        (None, true) => {
            db.query(
                r#"SELECT
                    a."id",
                    a."startsAt",
                    a."endsAt",
                    p."id",
                    p."fullName",
                    a."clinicId",
                    a."providerId",
                    u."fullName",
                    a."chairId",
                    chr."name",
                    a."reason",
                    a."status"::text
                   FROM "Appointment" a
                   JOIN "Clinic" c ON c."id" = a."clinicId"
                   JOIN "Patient" p ON p."id" = a."patientId"
                   JOIN "User" u ON u."id" = a."providerId"
                   LEFT JOIN "Chair" chr ON chr."id" = a."chairId"
                   WHERE c."organizationId" = $1
                     AND p."organizationId" = $1
                     AND a."clinicId" = ANY($2)
                   ORDER BY a."startsAt" ASC"#,
                &[org_id, clinic_ids],
            )
            .await?
        }
        (None, false) => {
            db.query(
                r#"SELECT
                    a."id",
                    a."startsAt",
                    a."endsAt",
                    p."id",
                    p."fullName",
                    a."clinicId",
                    a."providerId",
                    u."fullName",
                    a."chairId",
                    chr."name",
                    a."reason",
                    a."status"::text
                   FROM "Appointment" a
                   JOIN "Clinic" c ON c."id" = a."clinicId"
                   JOIN "Patient" p ON p."id" = a."patientId"
                   JOIN "User" u ON u."id" = a."providerId"
                   LEFT JOIN "Chair" chr ON chr."id" = a."chairId"
                   WHERE c."organizationId" = $1
                     AND p."organizationId" = $1
                     AND a."clinicId" = ANY($2)
                     AND a."startsAt" >= $3
                     AND a."startsAt" < $4
                   ORDER BY a."startsAt" ASC"#,
                &[org_id, clinic_ids, &day_start_p, &day_end_p],
            )
            .await?
        }
    };

    Ok(appt_rows
        .into_iter()
        .map(|row| {
            let starts_at = row.get::<_, PrimitiveDateTime>(1).assume_utc();
            let ends_at = row.get::<_, PrimitiveDateTime>(2).assume_utc();
            let chair_name: Option<String> = row.get(9);
            let status_raw: String = row.get(11);

            ScheduleAppointment {
                id: row.get(0),
                time: vietnam_time(starts_at),
                patient: row.get(4),
                patient_id: row.get(3),
                clinic_id: row.get(5),
                provider: row.get(7),
                provider_id: row.get(6),
                room: chair_name.unwrap_or_else(|| "Unassigned".to_owned()),
                chair_id: row.get(8),
                procedure: row.get(10),
                status: appointment_status_label(&status_raw),
                duration: compute_duration_minutes(starts_at, ends_at),
                starts_at: iso_utc(starts_at),
                ends_at: iso_utc(ends_at),
                vietnam_day: vietnam_date_key(starts_at),
            }
        })
        .collect())
}

fn provider_role_for_schedule(legacy_role: &str, assignments: &[String]) -> &'static str {
    for &candidate in SCHEDULABLE_PROVIDER_ROLES {
        if assignments.iter().any(|role| role == candidate) {
            return candidate;
        }
    }
    for &candidate in SCHEDULABLE_PROVIDER_ROLES {
        if legacy_role == candidate {
            return candidate;
        }
    }
    "DENTIST"
}

fn normalize_operational_status(value: Option<&str>) -> &'static str {
    if value == Some("BUSY") {
        "BUSY"
    } else {
        "READY"
    }
}

fn current_vietnam_day_range(now_utc: OffsetDateTime) -> (PrimitiveDateTime, PrimitiveDateTime) {
    let vn = now_utc.to_offset(VIETNAM);
    let start = vn.replace_time(time!(00:00:00));
    let end = vn.replace_time(time!(23:59:59.999));
    (to_utc_primitive(start), to_utc_primitive(end))
}

fn compute_duration_minutes(starts_at: OffsetDateTime, ends_at: OffsetDateTime) -> u64 {
    let minutes = ((ends_at - starts_at).as_seconds_f64() / 60.0).round();
    if minutes <= 0.0 { 0 } else { minutes as u64 }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn vietnam_day_range_crosses_utc_date_boundary_correctly() {
        let utc_evening = datetime!(2026-05-10 18:30:00 UTC);
        let (start, end) = current_vietnam_day_range(utc_evening);
        assert_eq!(start, to_utc_primitive(datetime!(2026-05-10 17:00:00 UTC)));
        assert_eq!(
            end,
            to_utc_primitive(datetime!(2026-05-11 16:59:59.999 UTC))
        );
    }

    #[test]
    fn status_labels_and_provider_roles_match_ts() {
        assert_eq!(appointment_status_label("REQUESTED"), "Requested");
        assert_eq!(appointment_status_label("IN_CHAIR"), "In chair");
        assert_eq!(appointment_status_label("NO_SHOW"), "No-show");
        assert_eq!(appointment_status_label("UNKNOWN"), "Confirmed");

        let multi = vec!["HYGIENIST".to_owned(), "DENTIST".to_owned()];
        assert_eq!(
            provider_role_for_schedule("CLINIC_MANAGER", &multi),
            "DENTIST"
        );
        let hyg = vec!["HYGIENIST".to_owned()];
        assert_eq!(
            provider_role_for_schedule("CLINIC_MANAGER", &hyg),
            "HYGIENIST"
        );
        assert_eq!(
            provider_role_for_schedule("CLINIC_MANAGER", &[]),
            "CLINIC_MANAGER"
        );
        assert_eq!(provider_role_for_schedule("OWNER", &[]), "DENTIST");

        assert_eq!(normalize_operational_status(Some("BUSY")), "BUSY");
        assert_eq!(normalize_operational_status(Some("READY")), "READY");
        assert_eq!(normalize_operational_status(None), "READY");
    }

    #[test]
    fn time_iso_and_duration_formatting_match_ts() {
        let start = datetime!(2026-01-05 01:05:00 UTC);
        let end = datetime!(2026-01-05 02:35:00 UTC);
        assert_eq!(vietnam_time(start), "08:05");
        assert_eq!(iso_utc(start), "2026-01-05T01:05:00.000Z");
        assert_eq!(compute_duration_minutes(start, end), 90);
        assert_eq!(compute_duration_minutes(end, start), 0);
    }

    #[test]
    fn schedule_workspace_serializes_exact_camel_case_fields() {
        let ws = ScheduleWorkspace {
            source: "database",
            can_mutate: false,
            message: Some("empty".to_owned()),
            clinics: Vec::new(),
            patients: Vec::new(),
            providers: Vec::new(),
            chairs: Vec::new(),
            appointments: Vec::new(),
            amount_due_by_patient: None,
            cautions_by_patient: None,
        };
        let value = serde_json::to_value(&ws).unwrap();
        assert_eq!(value["source"], "database");
        assert_eq!(value["canMutate"], false);
        assert_eq!(value["message"], "empty");
        assert!(value["clinics"].is_array());
        assert!(value["patients"].is_array());
        assert!(value["providers"].is_array());
        assert!(value["chairs"].is_array());
        assert!(value["appointments"].is_array());
        assert!(value.get("amountDueByPatient").is_none());
        assert!(value.get("cautionsByPatient").is_none());
    }
}
