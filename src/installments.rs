use crate::language::text as t;
use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, billing, billing::exact,
    html,
};
use tokio_postgres::Client;

pub async fn panel(db: &Client, a: &auth::Actor, patient: &str) -> Result<Markup> {
    let rows=db.query(r#"SELECT p."planNo",i.sequence,(i.amount*100)::bigint,to_char(i."dueAt"+interval '7 hours','DD/MM/YYYY'),i.status
        FROM (SELECT id,"planNo","createdAt" FROM "PaymentPlan" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3
            AND status='ACTIVE' ORDER BY "createdAt" DESC,id LIMIT 20) p
        JOIN "PaymentPlanInstallment" i ON i."paymentPlanId"=p.id
        ORDER BY p."createdAt" DESC,p.id,i.sequence"#,&[&a.org,&a.clinic,&patient]).await?;
    let notices=db.query(r#"SELECT body,to_char("scheduledAt"+interval '7 hours','DD/MM/YYYY') FROM "Notification"
        WHERE "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3 AND channel='IN_APP'
        AND "templateKey"='PAYMENT_REMINDER' AND status='SCHEDULED' AND "scheduledAt" IS NOT NULL
        AND metadata->>'planNo' IS NULL ORDER BY "createdAt" DESC,id LIMIT 20"#,&[&a.org,&a.clinic,&patient]).await?;
    Ok(html! {
        details.note{
            summary{(t("Kế hoạch và nhắc thanh toán"))}
            @if billing::can_issue(a){
                small{(t("Lịch nhắc trong ứng dụng không làm thay đổi số phải thu."))}
                @for (action,label) in [("plan",t("Lập kế hoạch trả góp")),("remind",t("Tạo nhắc thanh toán một lần"))]{
                    details.note{
                        summary{(label)}
                        form.stack method="post" action="/billing/plan"{
                            input type="hidden" name="id" value=(auth::id()?);
                            input type="hidden" name="patient" value=(patient);
                            label{(t("Tổng tiền (₫)")) input name="amount" type="number" min="0.01" step="0.01" max="9999999999.99" required;}
                            @if action=="plan"{
                                label{(t("Số kỳ")) input type="number" name="count" min="1" max="24" required;}
                                label{(t("Số ngày giữa hai kỳ")) input type="number" name="days" min="1" max="3650" value="30" required;}
                            }
                            label{@if action=="plan"{(t("Hạn kỳ đầu"))}@else{(t("Ngày nhắc"))} input name="first" type="date" required;}
                            label{(t("Lời nhắn cho bệnh nhân")) textarea name="note" maxlength="1000"{}}
                            button name="action" value=(action){(label)}
                        }
                    }
                }
            }
            @for group in rows.chunk_by(|a,b|a.get::<_,&str>(0)==b.get::<_,&str>(0)){
                details.note{
                    summary{(group[0].get::<_,&str>(0)) " · " (group.len()) (t(" kỳ"))}
                    @for r in group{
                        p{(t("Kỳ ")) (r.get::<_,i32>(1)) " · " (r.get::<_,&str>(3)) " · " (exact(r.get(2))) @if r.get::<_,&str>(4)=="PAID"{(t(" · Đã thu"))}}
                    }
                }
            }
            @for n in notices{p{(n.get::<_,&str>(1)) " · " (n.get::<_,&str>(0))}}
        }
    })
}

#[derive(serde::Deserialize)]
pub struct Schedule {
    id: String,
    patient: String,
    action: String,
    first: String,
    #[serde(deserialize_with = "billing::hundredths")]
    amount: i64,
    count: Option<i32>,
    days: Option<i32>,
    note: Option<String>,
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    form: std::result::Result<Form<Schedule>, axum::extract::rejection::FormRejection>,
) -> Result<Redirect> {
    let Form(f) = form.map_err(|_| Failure::Invalid)?;
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !billing::can_issue(&a) {
        return Err(Failure::Forbidden);
    }
    let note = f.note.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let (count, days) = match f.action.as_str() {
        "remind" => (1, 1),
        "plan" => (
            f.count.ok_or(Failure::Invalid)?,
            f.days.ok_or(Failure::Invalid)?,
        ),
        _ => return Err(Failure::Invalid),
    };
    if !(1..=24).contains(&count)
        || !(1..=3650).contains(&days)
        || !(1..=999_999_999_999).contains(&f.amount)
        || (count > 1 && f.amount < i64::from(count) * 100)
        || f.id.len() != 64
        || !f.id.bytes().all(|b| b.is_ascii_hexdigit())
        || note.is_some_and(|s| s.chars().count() > 1000)
        || !f
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let patient = tx
        .query_opt(
            r#"SELECT coalesce(phone,email,"fullName") FROM "Patient"
        WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR SHARE"#,
            &[&f.patient, &a.org, &a.clinic],
        )
        .await?
        .ok_or(Failure::Forbidden)?;
    if !tx
        .query_one(
            r#"SELECT $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date')"#,
            &[&f.first],
        )
        .await?
        .get::<_, bool>(0)
    {
        return Err(Failure::Invalid);
    }
    let (plan, event, entity) = if f.action == "plan" {
        let number = billing::number(&tx, &a.org, "PP").await?;
        if tx.execute(r#"INSERT INTO "PaymentPlan"(id,"organizationId","clinicId","patientId","createdById","planNo","totalAmount",note,"updatedAt")
            VALUES($1,$2,$3,$4,$5,$6,$7::bigint/100.0,$8,now()) ON CONFLICT DO NOTHING"#,&[&f.id,&a.org,&a.clinic,&f.patient,&a.user,&number,&f.amount,&note]).await?!=1{return Err(Failure::Stale)}
        (Some(number), "billing.payment_plan_created", "PaymentPlan")
    } else {
        (
            None,
            "billing.payment_plan_reminder_created",
            "Notification",
        )
    };
    let base = f.amount / 100 / i64::from(count) * 100;
    for i in 1..=count {
        let amount = if i == count {
            f.amount - base * i64::from(count - 1)
        } else {
            base
        };
        let id = if plan.is_some() {
            auth::id()?
        } else {
            f.id.clone()
        };
        let subject = if plan.is_some() {
            format!("Nhắc thanh toán {i}/{count}")
        } else {
            "Nhắc thanh toán".to_string()
        };
        let body = format!(
            "Khoản thanh toán theo lịch là {}. {}",
            exact(amount),
            note.unwrap_or("")
        );
        if tx.execute(r#"INSERT INTO "Notification"(id,"organizationId","clinicId","patientId",channel,status,"templateKey",recipient,subject,body,"scheduledAt",metadata,"updatedAt")
            VALUES($1,$2,$3,$4,'IN_APP','SCHEDULED','PAYMENT_REMINDER',$5,$6,$7,
            ($8::text::date+$9::int)+interval '17 hours'-interval '1 millisecond',
            jsonb_strip_nulls(jsonb_build_object('planNo',$10::text,'amount',$11::bigint/100.0,'sequence',$12::int,'note',$13::text)),now())
            ON CONFLICT DO NOTHING"#,&[&id,&a.org,&a.clinic,&f.patient,&patient.get::<_,&str>(0),&subject,&body.trim(),&f.first,&((i-1)*days),&plan,&amount,&plan.as_ref().map(|_|i),&note]).await?!=1{return Err(Failure::Stale)}
        if plan.is_some() {
            tx.execute(r#"INSERT INTO "PaymentPlanInstallment"(id,"paymentPlanId",sequence,amount,"dueAt","notificationId","updatedAt")
                SELECT $1,$2,$3,$4::bigint/100.0,"scheduledAt",id,now() FROM "Notification" WHERE id=$5"#,&[&auth::id()?,&f.id,&i,&amount,&id]).await?;
        }
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,$4,$5,$6,jsonb_build_object('patientId',$7::text) || CASE WHEN $8::text IS NULL
        THEN jsonb_build_object('amount',$9::bigint/100.0,'scheduledAt',(SELECT "scheduledAt" AT TIME ZONE 'UTC' FROM "Notification" WHERE id=$6))
        ELSE jsonb_build_object('planNo',$8::text,'totalAmount',$9::bigint/100.0,'installmentCount',$10::int,'intervalDays',$11::int) END)"#,
        &[&auth::id()?,&a.org,&a.user,&event,&entity,&f.id,&f.patient,&plan,&f.amount,&count,&days]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!(
        "/billing?q={}&id={}",
        f.patient, f.patient
    )))
}
