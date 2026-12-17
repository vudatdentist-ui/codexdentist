use crate::language::text as t;
use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html};
use serde::Deserialize;
use tokio_postgres::Client;

pub const PURPOSE: &str = "Health data processing for dental care";
pub const VERSION: &str = "vn-simple-v1";

#[derive(Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Decision {
    Granted,
    Revoked,
    Expired,
}

impl Decision {
    fn code(self) -> &'static str {
        match self {
            Self::Granted => "GRANTED",
            Self::Revoked => "REVOKED",
            Self::Expired => "EXPIRED",
        }
    }
}
pub async fn panel(db: &Client, patient: &str, a: &auth::Actor) -> Result<Markup> {
    let history = db
        .query(
            r#"SELECT d.id,d.status::text,d.version,
 to_char(d."createdAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),
 d."expiresAt" IS NOT NULL AND d."expiresAt"<=now()
 FROM "PatientConsent" d JOIN "Patient" p ON p.id=d."patientId"
 WHERE p.id=$1 AND p."organizationId"=$2 AND p."clinicId"=$3 AND d.purpose=$4
 ORDER BY d."createdAt" DESC,d.id DESC LIMIT 5"#,
            &[&patient, &a.org, &a.clinic, &PURPOSE],
        )
        .await?;
    let state = |r: &tokio_postgres::Row| match r.get::<_, &str>(1) {
        "GRANTED" if !r.get::<_, bool>(4) => t("Đã đồng ý"),
        "REVOKED" => t("Đã thu hồi"),
        _ => t("Hết hạn"),
    };
    let current = history.first().map(state).unwrap_or(t("Chưa ghi nhận"));
    let previous = history
        .first()
        .map(|r| r.get::<_, &str>(0))
        .unwrap_or_default();
    Ok(html! {
    details.note{
    summary{(t("Đồng ý xử lý dữ liệu · ")) (current)}
    @for row in &history{ p{(state(row)) " · " (row.get::<_,&str>(3)) " · " (row.get::<_,&str>(2))}}
    @if a.schedule(){
    form.stack method="post" action="/patients/consent"{
    input type="hidden" name="patient" value=(patient);
    input type="hidden" name="previous" value=(previous);
    label{(t("Quyết định của bệnh nhân")) select name="decision" required{
    option value=""{(t("Chọn trạng thái"))} option value="GRANTED"{(t("Đồng ý"))} option value="REVOKED"{(t("Thu hồi"))} option value="EXPIRED"{(t("Hết hạn"))}
    }}
    label.confirm{input type="checkbox" name="confirm" value="yes" required; (t("Tôi đã kiểm tra căn cứ ghi nhận cho hồ sơ này."))}
    button{(t("Ghi nhận"))}
    }}
    }})
}
#[derive(Deserialize)]
pub struct Record {
    patient: String,
    previous: String,
    decision: Decision,
    confirm: String,
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(record): Form<Record>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    if record.confirm != "yes"
        || !record
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&record.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    let latest=tx.query_opt(r#"SELECT id FROM "PatientConsent" WHERE "patientId"=$1 AND purpose=$2 ORDER BY "createdAt" DESC,id DESC LIMIT 1"#,&[&record.patient,&PURPOSE]).await?;
    if latest
        .as_ref()
        .map(|r| r.get::<_, &str>(0))
        .unwrap_or_default()
        != record.previous
    {
        return Err(Failure::Stale);
    }
    let decision = record.decision.code();
    let id = auth::id()?;
    tx.execute(r#"INSERT INTO "PatientConsent"(id,"patientId",status,purpose,channel,"signedAt",version,"createdAt")
 VALUES($1,$2,$3::text::"ConsentStatus",$4,'staff',CASE WHEN $3='GRANTED' THEN clock_timestamp() END,$5,clock_timestamp())"#,
 &[&id,&record.patient,&decision,&PURPOSE,&VERSION]).await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'patient.consent_updated','Patient',$4,jsonb_build_object('status',$5::text,'consentId',$6::text))"#,
 &[&auth::id()?,&a.org,&a.user,&record.patient,&decision,&id]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/patients?q={}", record.patient)))
}
