use crate::language::text as t;
use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html};

pub const SOURCES: [(&str, &str); 12] = [
    ("WALK_IN", "Vãng lai"),
    ("FACEBOOK_ADS", "Facebook Ads"),
    ("GOOGLE_ADS", "Google Ads"),
    ("TIKTOK", "TikTok"),
    ("SOCIAL", "Cộng đồng"),
    ("TELESALE", "Telesale"),
    ("WEBSITE", "Website"),
    ("ZALO", "Zalo"),
    ("PATIENT_REFERRAL", "Bệnh nhân giới thiệu"),
    ("STAFF_REFERRAL", "Nhân sự giới thiệu"),
    ("PARTNER", "Đối tác"),
    ("OTHER", "Khác"),
];

pub fn form() -> Markup {
    profile(None)
}
pub async fn editor(db: &tokio_postgres::Client, id: &str, a: &auth::Actor) -> Result<Markup> {
    let row=db.query_opt(r#"SELECT id,xmin::text AS version,"fullName" AS name,phone,to_char("dateOfBirth"+interval '7 hours','YYYY-MM-DD') birth,
        "visitReason" reason,email,address,gender,"guardianName" guardian,"nationalId" national,array_to_string("medicalAlerts",chr(10)) alert
        FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3"#,&[&id,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    Ok(html! {
        @if let Some(alert)=row.get::<_,Option<&str>>("alert").filter(|v|!v.is_empty()){
            h3{(t("Lưu ý y khoa"))} ul{@for item in alert.lines(){li{(item)}}}
        }
        (profile(Some(&row)))
    })
}
fn profile(row: Option<&tokio_postgres::Row>) -> Markup {
    let val = |key: &str| {
        row.and_then(|r| r.get::<_, Option<&str>>(key))
            .unwrap_or("")
    };
    let edit = row.is_some();
    html! {
        details class=(if edit{"edit-patient"}else{"new-patient"}) data-dialog=(t("Đóng")){
            summary{(crate::icons::icon(if edit{"edit"}else{"add"}))(if edit{t("Sửa hồ sơ")}else{t("Thêm hồ sơ bệnh nhân")})}
            form.stack method="post" action=(if edit{"/patients/edit"}else{"/patients"}){
                @if edit{
                    input type="hidden" name="patient" value=(val("id"));
                    input type="hidden" name="version" value=(val("version"));
                }
                @for (key,label,kind,max,required) in [
                    ("name",t("Họ và tên"),"text",150,true),("phone",t("Điện thoại"),"tel",32,true),
                    ("birth",t("Ngày sinh"),"date",10,false),("gender",t("Giới tính"),"text",30,false),
                    ("email","Email","email",254,false),("address",t("Địa chỉ"),"text",300,false),
                    ("guardian",t("Người giám hộ"),"text",150,false),("national",t("Số giấy tờ"),"text",50,false),
                    ("reason",t("Lý do khám"),"text",300,false)]{
                    label{(label) input type=(kind) name=(key) value=(val(key)) maxlength=(max) required[required];}
                }
                @if !edit{label{(t("Nguồn khách")) select name="source"{@for (key,label) in SOURCES{option value=(key){(t(label))}}}}}
                label{(t("Lưu ý y khoa (mỗi dòng một mục)")) textarea name="alert" maxlength="1000"{(val("alert"))}}
                button{(t("Lưu hồ sơ"))}
            }
        }
    }
}

#[derive(serde::Deserialize)]
pub struct Intake {
    name: String,
    phone: String,
    birth: String,
    source: Option<String>,
    reason: String,
    alert: String,
    email: String,
    gender: String,
    address: String,
    guardian: String,
    national: String,
    patient: Option<String>,
    version: Option<String>,
}
pub async fn create(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Intake>,
) -> Result<Redirect> {
    save(pool, headers, f, false).await
}
pub async fn edit(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Intake>,
) -> Result<Redirect> {
    save(pool, headers, f, true).await
}
async fn save(pool: Pool, headers: HeaderMap, f: Intake, edit: bool) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !(if edit { a.schedule() } else { a.intake() }) {
        return Err(Failure::Forbidden);
    }
    let name = f.name.trim();
    let phone = f.phone.trim();
    let national = f.national.trim();
    let alerts: Vec<&str> = f
        .alert
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if name.is_empty()
        || phone.is_empty()
        || f.alert.chars().count() > 1000
        || alerts.iter().any(|s| s.chars().any(char::is_control))
        || [
            (name, 150),
            (phone, 32),
            (&f.reason, 300),
            (&f.birth, 10),
            (&f.email, 254),
            (&f.gender, 30),
            (&f.address, 300),
            (&f.guardian, 150),
            (national, 50),
        ]
        .iter()
        .any(|(s, max)| s.chars().count() > *max || s.chars().any(char::is_control))
        || (!f.email.trim().is_empty()
            && !f.email.trim().split_once('@').is_some_and(|(user, host)| {
                !user.is_empty()
                    && !host.is_empty()
                    && !host.contains('@')
                    && !f.email.chars().any(char::is_whitespace)
            }))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let id = if edit {
        let id = f.patient.ok_or(Failure::Invalid)?;
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(Failure::Invalid);
        }
        let current=tx.query_opt(r#"SELECT xmin::text FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&id,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
        if Some(current.get::<_, &str>(0)) != f.version.as_deref() {
            return Err(Failure::Stale);
        }
        id
    } else {
        auth::id()?
    };
    if !national.is_empty() {
        tx.query_one(
            "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
            &[&format!("identity/{}/{national}", a.org)],
        )
        .await?;
        if tx.query_opt(r#"SELECT 1 FROM "Patient" WHERE "organizationId"=$1 AND "nationalId"=$2 AND id<>$3 LIMIT 1"#,&[&a.org,&national,&id]).await?.is_some(){return Err(Failure::DuplicateId)}
    }
    if !f.birth.is_empty()&&!tx.query_one(r#"SELECT CASE WHEN $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date')
    THEN $1::text::date BETWEEN date '1800-01-01' AND (now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date ELSE false END"#,&[&f.birth]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
    let source = f.source.as_deref().unwrap_or_default();
    let reason = f.reason.trim();
    let email = f.email.trim();
    let gender = f.gender.trim();
    let address = f.address.trim();
    let guardian = f.guardian.trim();
    let mut args: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = vec![
        &id, &a.org, &a.clinic, &name, &phone, &f.birth, &reason, &alerts, &email, &gender,
        &address, &guardian, &national,
    ];
    let sql = if edit {
        r#"UPDATE "Patient" SET "fullName"=$4,phone=$5,"dateOfBirth"=nullif($6,'')::date,"visitReason"=nullif($7,''),"medicalAlerts"=$8,
        email=nullif($9,''),gender=nullif($10,''),address=nullif($11,''),"guardianName"=nullif($12,''),"nationalId"=nullif($13,''),"updatedAt"=now()
        WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3"#
    } else {
        if !SOURCES.iter().any(|(key, _)| *key == source) {
            return Err(Failure::Invalid);
        }
        args.push(&source);
        r#"INSERT INTO "Patient"(id,"organizationId","clinicId","fullName",phone,"dateOfBirth","visitReason","medicalAlerts",email,gender,address,"guardianName","nationalId","leadSource","updatedAt")
        VALUES($1,$2,$3,$4,$5,nullif($6,'')::date,nullif($7,''),$8,nullif($9,''),nullif($10,''),nullif($11,''),nullif($12,''),nullif($13,''),$14,now())"#
    };
    if tx.execute(sql, &args).await.map_err(|err| {
        if err.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) {
            Failure::Duplicate
        } else {
            err.into()
        }
    })? != 1
    {
        return Err(Failure::Stale);
    }
    let action = if edit {
        "patient.updated"
    } else {
        "patient.created"
    };
    tx.execute(
        r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId")
    VALUES($1,$2,$3,$4,'Patient',$5)"#,
        &[&auth::id()?, &a.org, &a.user, &action, &id],
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/patients?q={id}")))
}
