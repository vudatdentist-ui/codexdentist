use crate::language::text as t;
use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html};
use deadpool_postgres::Client;

pub async fn history(db: &Client, actor: &auth::Actor, patient: &str, page: u32) -> Result<Markup> {
    if !actor.clinical() {
        return Ok(html! {});
    }
    let state=db.query_opt(&db.prepare_cached(r#"SELECT xmin::text,coalesce("treatmentGoal",''),coalesce("treatmentPlan",''),coalesce(array_to_string("odontogramTeeth",E'\n'),'') FROM "PatientJourneyState"
        WHERE "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3"#).await?,&[&actor.org,&actor.clinic,&patient]).await?;
    let current = |i: usize| state.as_ref().map(|r| r.get::<_, &str>(i)).unwrap_or("");
    let rows=db.query(&db.prepare_cached(r#"SELECT to_char(n."createdAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),
 u."fullName",n.subjective,n.objective,n.assessment,n.prognosis,n.plan,n."lockedAt" IS NOT NULL,n.id,n.xmin::text
 FROM "ClinicalNote" n JOIN "Patient" p ON p.id=n."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
 JOIN "User" u ON u.id=n."authorId" AND u."organizationId"=$1 WHERE p.id=$3
 ORDER BY n."createdAt" DESC,n.id DESC LIMIT 26 OFFSET $4"#).await?,&[&actor.org,&actor.clinic,&patient,&(25*i64::from(page))]).await?;
    Ok(html! {
    div{
    form.stack.exam method="post" action="/clinical"{
    input type="hidden" name="patient" value=(patient);
    @for (key,label) in FIELDS[..2].iter().copied(){label{(t(label)) textarea name=(key) rows="2" maxlength="1200"{}}}
    label{(t("Bệnh sử")) textarea name="history" maxlength="1200"{}}
    div.vitals{ @for (key,label) in [("pulse","Mạch (lần/phút)"),("temperature","Nhiệt độ (°C)"),("pressure","Huyết áp (mmHg)")]{
        label{(t(label)) input name=(key) maxlength="40";}
    }
    }
    @for (key,label) in FIELDS[2..].iter().copied(){label{(t(label)) textarea name=(key) rows="2" maxlength="1200"{}}}
    input type="hidden" name="journey_version" value=(current(0));
    label.confirm{input type="checkbox" name="update_plan" value="yes"; (t("Cập nhật mục tiêu và kế hoạch trong hồ sơ bệnh nhân"))}
    label{(t("Mục tiêu điều trị")) textarea name="goal" maxlength="1200"{(current(1))}}
    label{(t("Kế hoạch điều trị")) textarea name="strategy" maxlength="1200"{(current(2))}}
    small{(t("Đánh dấu cập nhật khi thay đổi kế hoạch. Bỏ trống cả hai ô sẽ xóa kế hoạch hiện tại nếu đánh dấu."))}
    label.confirm{input type="checkbox" name="confirm" value="yes" required; (t("Tôi đã kiểm tra nội dung và hiểu bản ghi sẽ được khóa."))}
    button{(t("Lưu và khóa bản ghi"))}
    }}
    details.panel{
    summary{(t("Mục tiêu và vị trí điều trị"))}
    form.stack method="post" action="/journey/plan"{
    input type="hidden" name="patient" value=(patient);
    input type="hidden" name="revision" value=(current(0));
    label{(t("Mục tiêu điều trị")) textarea name="goal" maxlength="1200"{(current(1))}}
    label{(t("Kế hoạch điều trị")) textarea name="strategy" maxlength="1200"{(current(2))}}
    label{(t("Vị trí đã chọn")) textarea name="targets" rows="4" maxlength="4800"{(current(3))}}
    small{(t("Mỗi dòng là một vị trí hoặc nhóm răng, ví dụ R11 R12. Lưu tại đây không phát sinh chi phí."))}
    label.confirm{input type="checkbox" name="confirm" value="yes" required;(t("Tôi đã kiểm tra nội dung thay thế kế hoạch hiện tại"))}
    button{(t("Lưu kế hoạch điều trị"))}
    }}
    @if !rows.is_empty() || page>0 {section.panel id="clinical-notes"{h2{(t("Ghi chú lâm sàng"))}
    @for row in rows.iter().take(25){
    details.note{
    summary{(row.get::<_,&str>(0)) " · " (row.get::<_,&str>(1)) @if row.get::<_,bool>(7){(t(" · Đã khóa"))}}
    dl{@for (i,(_,label)) in FIELDS.iter().enumerate(){
    @if let Some(content)=row.get::<_,Option<&str>>(i+2){dt{(t(label))} dd{(content)}}}}
    @if !row.get::<_,bool>(7){
        form.stack method="post" action="/clinical/lock"{
            input type="hidden" name="patient" value=(patient);
            input type="hidden" name="id" value=(row.get::<_,&str>(8));
            input type="hidden" name="version" value=(row.get::<_,&str>(9));
            label.confirm{input type="checkbox" name="confirm" value="yes" required;(t("Đã kiểm tra bản ghi này"))}
            button{(t("Khóa bản ghi"))}
        }
    }
    }}
    @if page>0 || rows.len()>25 {
        form.pager method="get" action="/journey#clinical-notes" {
            input type="hidden" name="patient" value=(patient);
            @if page>0{button name="notes" value=(page-1){(t("Mới hơn"))}}
            @if rows.len()>25{button name="notes" value=(page+1){(t("Cũ hơn"))}}
        }
    }
    }}
    })
}
const FIELDS: [(&str, &str); 5] = [
    ("subjective", "Lý do khám"),
    ("objective", "Thăm khám"),
    ("assessment", "Chẩn đoán"),
    ("prognosis", "Tiên lượng"),
    ("plan", "Hướng xử trí"),
];

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Note {
    patient: String,
    subjective: String,
    objective: String,
    assessment: String,
    prognosis: String,
    plan: String,
    confirm: String,
    history: String,
    pulse: String,
    temperature: String,
    pressure: String,
    update_plan: String,
    goal: String,
    strategy: String,
    journey_version: Option<String>,
}
pub async fn finalize(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(mut note): Form<Note>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    if !actor.clinical() {
        return Err(Failure::Forbidden);
    }
    note.goal = note.goal.replace("\r\n", "\n");
    note.strategy = note.strategy.replace("\r\n", "\n");
    let update = note.update_plan == "yes";
    if [&note.pulse, &note.temperature, &note.pressure]
        .iter()
        .any(|s| s.chars().count() > 40 || s.chars().any(char::is_control))
        || [
            &note.subjective,
            &note.objective,
            &note.assessment,
            &note.prognosis,
            &note.plan,
            &note.history,
            &note.goal,
            &note.strategy,
        ]
        .iter()
        .any(|s| s.chars().count() > 1200 || s.contains('\0'))
    {
        return Err(Failure::Invalid);
    }
    let mut objective = note.objective.trim().to_owned();
    let mut plan = note.plan.trim().to_owned();
    let append = |out: &mut String, label: &str, text: &str| {
        if !text.trim().is_empty() {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(&format!("{label}: {}", text.trim()));
        }
    };
    append(&mut objective, "Bệnh sử", &note.history);
    for (label, text) in [
        ("Mạch", &note.pulse),
        ("Nhiệt độ", &note.temperature),
        ("Huyết áp", &note.pressure),
    ] {
        append(&mut objective, label, text);
    }
    if update {
        append(&mut plan, "Mục tiêu điều trị", &note.goal);
        append(&mut plan, "Kế hoạch điều trị", &note.strategy);
    }
    let values = [
        note.subjective,
        objective,
        note.assessment,
        note.prognosis,
        plan,
    ];
    if note.confirm != "yes"
        || values.iter().all(|s| s.trim().is_empty())
        || !note
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let id = auth::id()?;
    let count = tx
        .execute(
            r#"INSERT INTO "ClinicalNote"
 (id,"patientId","authorId",subjective,objective,assessment,prognosis,plan,"lockedAt","updatedAt")
 SELECT $1,p.id,$2,nullif($3,''),nullif($4,''),nullif($5,''),nullif($6,''),nullif($7,''),now(),now()
 FROM "Patient" p WHERE p.id=$8 AND p."organizationId"=$9 AND p."clinicId"=$10 FOR UPDATE"#,
            &[
                &id,
                &actor.user,
                &values[0].trim(),
                &values[1].trim(),
                &values[2].trim(),
                &values[3].trim(),
                &values[4].trim(),
                &note.patient,
                &actor.org,
                &actor.clinic,
            ],
        )
        .await?;
    if count != 1 {
        return Err(Failure::Forbidden);
    }
    if let Some(version) = &note.journey_version {
        let state=tx.query_opt(r#"SELECT id,xmin::text,coalesce("treatmentGoal",''),coalesce("treatmentPlan",'') FROM "PatientJourneyState"
            WHERE "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3 FOR UPDATE"#,&[&actor.org,&actor.clinic,&note.patient]).await?;
        let old = |i: usize| state.as_ref().map(|r| r.get::<_, &str>(i)).unwrap_or("");
        if old(1) != version {
            return Err(Failure::Stale);
        }
        if !update
            && (note.goal.trim() != old(2).trim().replace("\r\n", "\n")
                || note.strategy.trim() != old(3).trim().replace("\r\n", "\n"))
        {
            return Err(Failure::Invalid);
        }
        if update {
            save_plan(
                &tx,
                &actor,
                &note.patient,
                version,
                &note.goal,
                &note.strategy,
                None,
            )
            .await?;
        }
    } else if update || !note.goal.is_empty() || !note.strategy.is_empty() {
        return Err(Failure::Invalid);
    }
    if !values[0].trim().is_empty() {
        tx.execute(r#"UPDATE "Patient" SET "visitReason"=$1,"updatedAt"=now() WHERE id=$2 AND "organizationId"=$3 AND "clinicId"=$4"#,
 &[&values[0].trim(),&note.patient,&actor.org,&actor.clinic]).await?;
    }
    tx.execute(r#"INSERT INTO "AuditLog" (id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'clinical_note.created','ClinicalNote',$4,jsonb_build_object('patientId',$5::text,'finalized',true))"#,
 &[&auth::id()?,&actor.org,&actor.user,&id,&note.patient]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/journey?patient={}", note.patient)))
}

#[derive(serde::Deserialize)]
pub struct Lock {
    patient: String,
    id: String,
    version: String,
    confirm: String,
}

pub async fn lock(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Lock>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.clinical() {
        return Err(Failure::Forbidden);
    }
    if f.confirm != "yes"
        || !f
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    if tx.execute(r#"UPDATE "ClinicalNote" n SET "lockedAt"=now(),"updatedAt"=now()
        WHERE n.id=$1 AND n."patientId"=$2 AND n.xmin::text=$3 AND n."lockedAt" IS NULL
        AND EXISTS(SELECT 1 FROM "Patient" WHERE id=$2 AND "organizationId"=$4 AND "clinicId"=$5 FOR UPDATE)"#,
        &[&f.id,&f.patient,&f.version,&a.org,&a.clinic]).await?!=1{return Err(Failure::Stale)}
    tx.execute(
        r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId")
        VALUES($1,$2,$3,'clinical_note.locked','ClinicalNote',$4)"#,
        &[&auth::id()?, &a.org, &a.user, &f.id],
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/journey?patient={}", f.patient)))
}

#[derive(serde::Deserialize)]
pub struct Plan {
    patient: String,
    revision: String,
    goal: String,
    strategy: String,
    targets: String,
    confirm: String,
}

pub async fn plan(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Plan>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.clinical() {
        return Err(Failure::Forbidden);
    }
    let targets: Vec<_> = f
        .targets
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if f.confirm != "yes"
        || f.patient.is_empty()
        || !f
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || [&f.goal, &f.strategy]
            .iter()
            .any(|s| s.chars().count() > 1200 || s.contains('\0'))
        || targets.len() > 52
        || targets.iter().enumerate().any(|(i, t)| {
            t.chars().count() > 150 || t.chars().any(char::is_control) || targets[..i].contains(t)
        })
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    save_plan(
        &tx,
        &a,
        &f.patient,
        &f.revision,
        &f.goal,
        &f.strategy,
        Some(&targets),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/journey?patient={}", f.patient)))
}
async fn save_plan(
    tx: &tokio_postgres::Transaction<'_>,
    actor: &auth::Actor,
    patient: &str,
    version: &str,
    goal: &str,
    strategy: &str,
    targets: Option<&[&str]>,
) -> Result<()> {
    let row=tx.query_opt(r#"INSERT INTO "PatientJourneyState" AS s(id,"organizationId","clinicId","patientId","treatmentGoal","treatmentPlan","updatedById","updatedAt","odontogramTeeth","odontogramSnapshot")
 SELECT $1,$2,$3,$4,nullif($5,''),nullif($6,''),$7,now(),$9::text[],CASE WHEN $9 IS NOT NULL THEN jsonb_build_object('selectedTargets',$9) END
 WHERE $8='' OR EXISTS(SELECT FROM "PatientJourneyState" WHERE "patientId"=$4 AND "organizationId"=$2 AND "clinicId"=$3 AND xmin::text=$8)
 ON CONFLICT("patientId") DO UPDATE SET "treatmentGoal"=excluded."treatmentGoal","treatmentPlan"=excluded."treatmentPlan",
 "odontogramTeeth"=coalesce($9,s."odontogramTeeth"),
 "odontogramSnapshot"=CASE WHEN $9 IS NULL THEN s."odontogramSnapshot" ELSE coalesce(nullif(s."odontogramSnapshot",'null'::jsonb),'{}'::jsonb)||excluded."odontogramSnapshot" END,
 "updatedById"=$7,"updatedAt"=now() WHERE s."organizationId"=$2 AND s."clinicId"=$3 AND s.xmin::text=$8
 AND ($9 IS NULL OR coalesce(jsonb_typeof(s."odontogramSnapshot"),'object') IN ('object','null')) RETURNING id"#,
 &[&auth::id()?,&actor.org,&actor.clinic,&patient,&goal.trim(),&strategy.trim(),&actor.user,&version,&targets]).await?.ok_or(Failure::Stale)?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'journey.state_updated','PatientJourneyState',$4,jsonb_build_object('previous',$5::text,'targetCount',$6::int))"#,&[&auth::id()?,&actor.org,&actor.user,&row.get::<_,&str>(0),&version,&targets.map(|t|t.len() as i32)]).await?;
    Ok(())
}
