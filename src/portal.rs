use crate::language::text as t;
use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth,
    billing::exact,
    consent::{PURPOSE, VERSION},
    html, views,
};
use deadpool_postgres::Client;

async fn patient(db: &Client, headers: &HeaderMap) -> Result<auth::Actor> {
    let actor = auth::identity(db, headers).await?;
    if !actor.roles.iter().any(|r| r == "PATIENT") {
        return Err(Failure::Forbidden);
    }
    Ok(actor)
}
const PROFILE: &str = r#"SELECT id,"fullName" FROM "Patient" WHERE "portalUserId"=$1 AND "organizationId"=$2 AND "clinicId"=$3"#;

pub async fn index(State(pool): State<Pool>, headers: HeaderMap) -> Result<Markup> {
    let mut db = pool.get().await?;
    let a = patient(&db, &headers).await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let profile = tx
        .query_opt(PROFILE, &[&a.user, &a.org, &a.clinic])
        .await?
        .ok_or(Failure::Forbidden)?;
    let id = profile.get::<_, &str>(0);
    let (appointments, plans, credit, invoices, reminders, consent) = tokio::try_join!(
        async {
            tx.query(&tx.prepare_cached(r#"SELECT id,to_char("startsAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),status='REQUESTED',xmin::text
    FROM "Appointment" WHERE "patientId"=$1 AND "clinicId"=$2 AND "startsAt">now() AND status IN ('CONFIRMED','REQUESTED') ORDER BY "startsAt" LIMIT 20"#).await?,&[&id,&a.clinic]).await
        },
        async {
            tx.query(&tx.prepare_cached(r#"SELECT id,title,("patientDue"*100)::bigint,status::text,xmin::text FROM "TreatmentPlan"
    WHERE "patientId"=$1 AND status IN ('PRESENTED','ACCEPTED','IN_PROGRESS','COMPLETED') ORDER BY "updatedAt" DESC LIMIT 30"#).await?,&[&id]).await
        },
        async {
            tx.query_opt(&tx.prepare_cached(r#"SELECT (amount*100)::bigint FROM "PatientCreditBalance" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3"#).await?,&[&a.org,&a.clinic,&id]).await
        },
        async {
            tx.query(&tx.prepare_cached(r#"SELECT "invoiceNo",((amount-"paidAmount")*100)::bigint,to_char("dueDate"+interval '7 hours','DD/MM/YYYY'),id,xmin::text,NOT EXISTS(SELECT FROM "ReceiptAllocation" l WHERE l."invoiceId"=i.id AND l."treatmentServiceId" IS NOT NULL) FROM "Invoice" i
    WHERE "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3 AND status IN ('OPEN','PARTIAL','OVERDUE') ORDER BY "dueDate" LIMIT 50"#).await?,&[&a.org,&a.clinic,&id]).await
        },
        async {
            tx.query(&tx.prepare_cached(r#"SELECT subject,body,to_char("scheduledAt"+interval '7 hours','DD/MM/YYYY') FROM "Notification"
        WHERE "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3 AND ("userId" IS NULL OR "userId"=$4)
          AND channel='IN_APP' AND "templateKey"='PAYMENT_REMINDER' AND status IN ('SENT','SCHEDULED') AND "scheduledAt"<=now()
        ORDER BY "scheduledAt" DESC,"createdAt" DESC,id LIMIT 20"#).await?,&[&a.org,&a.clinic,&id,&a.user]).await
        },
        async {
            tx.query_opt(&tx.prepare_cached(r#"SELECT status='GRANTED' AND ("expiresAt" IS NULL OR "expiresAt">now()),to_char("expiresAt"+interval '7 hours','DD/MM/YYYY')
    FROM "PatientConsent" WHERE "patientId"=$1 AND purpose=$2 ORDER BY "createdAt" DESC,id DESC LIMIT 1"#).await?,&[&id,&PURPOSE]).await
        }
    )?;
    let credit = credit.map_or(0, |r| r.get::<_, i64>(0));
    tx.commit().await?;
    Ok(views::page(
        "Cổng bệnh nhân",
        html! {
            header{nav{(crate::language::switcher()) b.brand{"Codexdentist"} form method="post" action="/logout"{button{(t("Đăng xuất"))}}}}
            main{small{(a.clinic_name)} h1{(profile.get::<_,&str>(1))}
            div.split{
                section.panel.stack{
                    h2{(t("Lịch hẹn"))}
                    @if appointments.is_empty(){p{(t("Chưa có lịch hẹn."))}}
                    @for r in appointments{
                        b{(r.get::<_,&str>(1))}
                        @if r.get::<_,bool>(2){(action("appointment",r.get(0),r.get(3),"Xác nhận lịch hẹn"))}
                        @else{small{(t("Đã xác nhận"))}}
                    }
                    @if !reminders.is_empty(){
                        h2{(t("Nhắc thanh toán"))}
                        @for r in reminders{
                            details.note{summary{(r.get::<_,Option<&str>>(0).unwrap_or(t("Lịch thanh toán"))) " · " (r.get::<_,&str>(2))}p{(r.get::<_,&str>(1))}}
                        }
                    }
                    h2{(t("Hóa đơn cần thanh toán"))}
                    @if invoices.is_empty(){p{(t("Không có hóa đơn cần thanh toán."))}}
                    p{(t("Số dư trả trước")) " · " (exact(credit))}
                    @for r in invoices{
                     @let due=r.get::<_,i64>(1);
                     p{(r.get::<_,&str>(0)) " · " (exact(due)) br; (t("Hạn ")) (r.get::<_,&str>(2))}
                     @if due>0 && due<=credit && r.get::<_,bool>(5){
                      form.stack method="post" action="/patient-app"{
                       input type="hidden" name="kind" value="credit";
                       input type="hidden" name="id" value=(r.get::<_,&str>(3));
                       input type="hidden" name="version" value=(r.get::<_,&str>(4));
                       label.confirm{input type="checkbox" required name="confirm" value="yes";(t("Trừ số dư trả trước")) " · " (exact(due))}
                       button{(t("Thanh toán"))}
                      }
                     }
                    }
                }
                section.panel.stack{
                    h2{(t("Kế hoạch điều trị"))}
                    @if plans.is_empty(){p{(t("Chưa có kế hoạch được gửi."))}}
                    @for r in plans{
                        b{(r.get::<_,&str>(1))}
                        span{(t("Phần bạn cần trả ")) (exact(r.get(2)))}
                        @match r.get::<_,&str>(3){
                            "PRESENTED"=>{(action("plan",r.get(0),r.get(4),"Chấp nhận kế hoạch"))}
                            "ACCEPTED"=>{small{(t("Đã chấp nhận"))}}
                            "IN_PROGRESS"=>{small{(t("Đang điều trị"))}}
                            _=>{small{(t("Hoàn tất"))}}
                        }
                    }
                    h2{(t("Đồng ý xử lý dữ liệu"))}
                    @if let Some(r)=consent.filter(|r|r.get::<_,bool>(0)){
                        p{(t("Đã đồng ý")) @if let Some(expiry)=r.get::<_,Option<&str>>(1){(t(" đến ")) (expiry)}}
                    }@else{p{(t("Chưa có đồng ý còn hiệu lực."))}}
                    form.stack method="post" action="/patient-app"{
                        input type="hidden" name="kind" value="consent";
                        input type="hidden" name="id" value=(auth::id()?);
                        label.confirm{input type="checkbox" name="confirm" value="yes" required;(t("Tôi đồng ý để phòng khám xử lý dữ liệu sức khỏe phục vụ chăm sóc nha khoa trong 365 ngày tới."))}
                        button{(t("Ghi nhận đồng ý"))}
                    }
                }
            }}
        },
    ))
}

fn action(kind: &str, id: &str, rev: &str, label: &str) -> Markup {
    html! {form method="post" action="/patient-app"{
        input type="hidden" name="kind" value=(kind);
        input type="hidden" name="id" value=(id);
        input type="hidden" name="version" value=(rev);
        button{(t(label))}
    }}
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Credit,
    Appointment,
    Plan,
    Consent,
}
#[derive(serde::Deserialize)]
pub struct Decision {
    kind: Kind,
    id: String,
    version: Option<String>,
    confirm: Option<String>,
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Decision>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = patient(&db, &headers).await?;
    let tx = db.transaction().await?;
    let profile = tx
        .query_opt(
            &format!("{PROFILE} FOR UPDATE"),
            &[&a.user, &a.org, &a.clinic],
        )
        .await?
        .ok_or(Failure::Forbidden)?;
    let id = profile.get::<_, &str>(0);
    let (count,action,entity)=match f.kind{
        Kind::Credit=>{
            if f.confirm.as_deref()!=Some("yes"){return Err(Failure::Invalid)}
            crate::billing::spend_credit(&tx,&a,id,&f.id,f.version.as_deref().ok_or(Failure::Invalid)?).await?;
            tx.commit().await?;
            return Ok(Redirect::to("/patient-app"));
        },
        Kind::Appointment=>(tx.execute(r#"UPDATE "Appointment" SET status='CONFIRMED',"updatedAt"=now()
            WHERE id=$1 AND "patientId"=$2 AND "clinicId"=$3 AND status='REQUESTED' AND "startsAt">now() AND xmin::text=$4"#,&[&f.id,&id,&a.clinic,&f.version]).await?,
            "patient_portal.appointment_confirmed","Appointment"),
        Kind::Plan=>(tx.execute(r#"UPDATE "TreatmentPlan" SET status='ACCEPTED',"updatedAt"=now()
            WHERE id=$1 AND "patientId"=$2 AND status='PRESENTED' AND xmin::text=$3"#,&[&f.id,&id,&f.version]).await?,
            "patient_portal.treatment_accepted","TreatmentPlan"),
        Kind::Consent=>{
            if f.confirm.as_deref()!=Some("yes")||f.id.len()!=64||!f.id.bytes().all(|c|c.is_ascii_hexdigit()){return Err(Failure::Invalid)}
            (tx.execute(r#"INSERT INTO "PatientConsent"(id,"patientId",status,purpose,channel,"signedAt","expiresAt",version,"createdAt")
            VALUES($1,$2,'GRANTED',$3,'patient_portal',clock_timestamp(),clock_timestamp()+interval '365 days',$4,clock_timestamp()) ON CONFLICT(id) DO NOTHING"#,&[&f.id,&id,&PURPOSE,&VERSION]).await?,
            "patient_portal.consent_renewed","PatientConsent")
        }
    };
    if count != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(
        r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId")
    VALUES($1,$2,$3,$4,$5,$6)"#,
        &[&auth::id()?, &a.org, &a.user, &action, &entity, &f.id],
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/patient-app"))
}
