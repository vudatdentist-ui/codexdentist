use crate::billing::exact;
use crate::language::text as t;
use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, patients::money,
    views,
};
use tokio_postgres::Transaction;

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IncomeFilter {
    month: String,
    page: u32,
}

pub async fn income(
    State(pool): State<Pool>,
    headers: HeaderMap,
    query: std::result::Result<
        axum::extract::Query<IncomeFilter>,
        axum::extract::rejection::QueryRejection,
    >,
) -> Result<Markup> {
    let mut db = pool.get().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let a = auth::actor(&tx, &headers).await?;
    let axum::extract::Query(mut f) = query.map_err(|_| Failure::Invalid)?;
    if f.month.is_empty() {
        f.month = tx
            .query_one(
                "SELECT to_char(now() AT TIME ZONE 'Asia/Ho_Chi_Minh','YYYY-MM')",
                &[],
            )
            .await?
            .get(0);
    }
    if !crate::accounting::valid_month(&f.month) || f.page > 20000 {
        return Err(Failure::Invalid);
    }
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] =
        &[&a.org, &a.clinic, &a.user, &f.month];
    let slip=tx.query_opt(&format!(r#"SELECT r.status::text,(l."baseAmount"*100)::bigint,(l."commissionAmount"*100)::bigint,
        (l."bonusAmount"*100)::bigint,(l."deductionAmount"*100)::bigint,(l."netAmount"*100)::bigint,
        l.metrics->>'workedDays',l.metrics->>'standardWorkdays',{RECONCILED}
        FROM "PayrollRun" r JOIN "PayrollLine" l ON r.id=l."payrollRunId"
        JOIN "StaffProfile" p ON p.id=l."staffProfileId" AND p."userId"=$3 AND p.active
            AND p."organizationId"=$1 AND p."clinicId"=$2
        WHERE r."organizationId"=$1 AND r."clinicId"=$2 AND r.status IN ('APPROVED','PAID')
          AND to_char(r."periodStart"+interval '7 hours','YYYY-MM')=$4"#),args).await?;
    let amounts = if let Some(row) = slip {
        if !row.get::<_, bool>(8) {
            return Err(Failure::Stale);
        }
        row
    } else {
        tx.query_opt(
            concat!(
                include_str!("payroll.sql"),
                r#"SELECT 'estimate'::text,(base*100)::bigint,(commission*100)::bigint,
            0::bigint,(withheld*100)::bigint,((base+commission-withheld)*100)::bigint,
            worked::text,units::text,true,(approved*100)::bigint,((commission-approved)*100)::bigint
            FROM totals WHERE units>0 AND rate BETWEEN 0 AND 100 AND ins BETWEEN 0 AND 100
            AND fixed>=0 AND salary>=0 AND commission>=0"#
            ),
            &[
                &a.org,
                &a.clinic,
                &None::<String>,
                &None::<bool>,
                &a.user,
                &f.month,
            ],
        )
        .await?
        .ok_or(Failure::Forbidden)?
    };
    let cumulative: i64 = tx
        .query_one(
            r#"SELECT (coalesce(sum(l.amount),0)*100)::bigint
        FROM "CompensationAccrualLine" l JOIN "CompensationAccrual" a ON a.id=l."accrualId"
        WHERE l."organizationId"=$1 AND l."clinicId"=$2 AND l."userId"=$3
        AND a."organizationId"=$1 AND a."clinicId"=$2 AND a.status<>'VOID'"#,
            &args[..3],
        )
        .await?
        .get(0);
    let gross = (1..=3)
        .try_fold(0_i64, |sum, n: usize| sum.checked_add(amounts.get(n)))
        .ok_or(Failure::Stale)?;
    let history=tx.query(r#"SELECT to_char(a."createdAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),
        s."serviceCode",s."serviceName",a.status::text,(sum(l.amount)*100)::bigint
        FROM "CompensationAccrualLine" l JOIN "CompensationAccrual" a ON a.id=l."accrualId"
        JOIN "TreatmentService" s ON s.id=a."treatmentServiceId" AND s."organizationId"=$1 AND s."clinicId"=$2
        WHERE l."organizationId"=$1 AND l."clinicId"=$2 AND l."userId"=$3 AND a."organizationId"=$1 AND a."clinicId"=$2
        AND a.status<>'VOID' AND a."createdAt">=($4::text||'-01')::date-interval '7 hours'
        AND a."createdAt"<($4::text||'-01')::date+interval '1 month'-interval '7 hours'
        GROUP BY a.id,s.id ORDER BY a."createdAt" DESC,a.id LIMIT 26 OFFSET $5"#,
        &[&a.org,&a.clinic,&a.user,&f.month,&(25*i64::from(f.page))]).await?;
    tx.commit().await?;
    let state = amounts.get::<_, &str>(0);
    Ok(views::workspace(
        &a,
        "Thu nhập của tôi",
        html! {
            form.search method="get" action="/employee-app/income"{
                label{(t("Kỳ lương")) input type="month" name="month" required value=(f.month);}
                button{(t("Xem thu nhập"))}
                a href="/employee-app"{(t("Ca làm của tôi"))}
            }
            div.split{
                section.panel.stack{
                    h2{(t(match state{"PAID"=>"Phiếu lương đã chi","APPROVED"=>"Phiếu lương đã duyệt",_=>"Thu nhập tạm tính"}))}
                    @if state=="estimate"{small{(t("Ước tính theo ngày công, thù lao và chính sách hiện hành. Số tiền có thể thay đổi khi duyệt lương."))}}
                    @if let Some(days)=amounts.get::<_,Option<&str>>(6){
                        p{(t("Ngày công")) " · " (days) @if let Some(units)=amounts.get::<_,Option<&str>>(7){" / " (units)}}
                    }
                    dl{
                        @for (n,label) in ["Lương cơ bản","Thù lao","Tiền thưởng","Khấu trừ","Thực lĩnh"].iter().enumerate(){
                            @if n==3{dt{(t("Tổng trước khấu trừ"))}dd{(exact(gross))}}
                            dt{(t(label))}dd{(exact(amounts.get(n+1)))}
                        }
                    }
                    @if state=="estimate"{
                        small{(t("Thù lao đã duyệt hoặc đã chi")) " · " (exact(amounts.get(9)))}
                        small{(t("Thù lao chờ duyệt")) " · " (exact(amounts.get(10)))}
                    }
                }
                section.panel{
                    h2{(t("Thù lao theo dịch vụ"))}
                    p{(t("Thù lao tích lũy tại chi nhánh")) " · " (exact(cumulative))}
                    @if history.is_empty(){p{(t("Không có giao dịch trên trang này."))}}
                    @for r in history.iter().take(25){
                        article.item{
                            small{(r.get::<_,&str>(0)) " · " (r.get::<_,&str>(1))}
                            b{(r.get::<_,&str>(2))}
                            span{(exact(r.get(4))) " · " (t(match r.get::<_,&str>(3){"PAID"=>"Đã chi","APPROVED"=>"Đã duyệt",_=>"Chờ duyệt"}))}
                        }
                    }
                    @if f.page>0 || history.len()>25{
                        form.pager method="get" action="/employee-app/income"{
                            input type="hidden" name="month" value=(f.month);
                            @if f.page>0{button name="page" value=(f.page-1){(t("Mới hơn"))}}
                            @if history.len()>25{button name="page" value=(f.page+1){(t("Cũ hơn"))}}
                        }
                    }
                }
            }
        },
    ))
}

// Use the same reconciliation for history, approval, and recording payment.
const RECONCILED: &str = r#"(SELECT coalesce(
    bool_and(l."baseAmount"+l."commissionAmount"+l."bonusAmount"=l."netAmount"+l."deductionAmount"
        AND l."netAmount">=0 AND l."deductionAmount">=0)
    AND sum(l."netAmount")=r."netAmount" AND sum(l."deductionAmount")=r."deductionAmount"
    AND sum(l."baseAmount"+l."commissionAmount"+l."bonusAmount")=r."grossAmount",
    r.status='VOID' AND r."grossAmount"=0 AND r."netAmount"=0 AND r."deductionAmount"=0)
    FROM "PayrollLine" l WHERE l."payrollRunId"=r.id)"#;

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct Periods {
    page: u32,
    review: bool,
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    axum::extract::Query(filter): axum::extract::Query<Periods>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    if filter.page > 100000 {
        return Err(Failure::Invalid);
    }
    let snapshot =
        crate::policies::snapshot(&db, &a, crate::locations::allowed(&db, &a).await?).await?;
    let policy=db.query_one(r#"SELECT to_char(now() AT TIME ZONE 'Asia/Ho_Chi_Minh','YYYY-MM'),
 coalesce(k."includeBaseSalary",true),coalesce(k."standardWorkdays",26),coalesce(k."taxPercent",0)::text,
 coalesce(k."insurancePercent",0)::text,coalesce(k."otherDeductionAmount",0)::bigint,
 coalesce((SELECT xmin::text FROM "PayrollPolicy" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "scopeKey"=$2),'new')
 FROM (SELECT 1) d LEFT JOIN "PayrollPolicy" k ON k."organizationId"=$1 AND k.active
 AND ((k."clinicId"=$2 AND k."scopeKey"=$2) OR (k."clinicId" IS NULL AND k."scopeKey"='all'))
 ORDER BY k."clinicId" NULLS LAST LIMIT 1"#,&[&a.org,&a.clinic]).await?;
    let staff=db.query(&format!(r#"SELECT p.id,p."updatedAt"::text,x."fullName",p."employeeCode",coalesce(p."baseSalary",0)::bigint
 FROM "StaffProfile" p JOIN (SELECT u.id,u."fullName" {} AND u.active) x ON x.id=p."userId"
 WHERE p.active AND p."organizationId"=$1 AND p."clinicId"=$2 ORDER BY x."fullName""#,crate::accounts::TARGET),
 &[&a.org,&a.clinic,&a.user,&crate::accounts::assignable(&a)?]).await?;
    let runs=db.query(&format!(r#"WITH history AS (
 SELECT r.*, {RECONCILED} AS reconciled FROM "PayrollRun" r WHERE "organizationId"=$1 AND "clinicId"=$2)
 SELECT id,status::text,to_char("periodStart"+interval '7 hours','DD/MM/YYYY'),to_char("periodEnd"+interval '7 hours','DD/MM/YYYY'),
 ("grossAmount"*100)::bigint,("deductionAmount"*100)::bigint,("netAmount"*100)::bigint,reconciled,
 count(*) FILTER (WHERE NOT reconciled) OVER ()
 FROM history WHERE NOT $3::boolean OR NOT reconciled
 ORDER BY "periodStart" DESC,"createdAt" DESC,id LIMIT 37 OFFSET $4"#),&[&a.org,&a.clinic,&filter.review,&(36*i64::from(filter.page))]).await?;
    let flagged: i64 = runs.first().map_or(0, |r| r.get(8));
    let ids: Vec<&str> = runs.iter().take(36).map(|r| r.get(0)).collect();
    let lines=db.query(r#"SELECT l."payrollRunId",l."employeeCode",u."fullName",(l."baseAmount"*100)::bigint,(l."commissionAmount"*100)::bigint,
 (l."deductionAmount"*100)::bigint,(l."netAmount"*100)::bigint,l.metrics->>'workedDays',(l."bonusAmount"*100)::bigint,
 l."baseAmount"+l."commissionAmount"+l."bonusAmount"=l."netAmount"+l."deductionAmount" AND l."netAmount">=0 AND l."deductionAmount">=0 FROM "PayrollLine" l
 JOIN "StaffProfile" p ON p.id=l."staffProfileId" AND p."organizationId"=$1 AND p."clinicId"=$2
 JOIN "User" u ON u.id=p."userId" AND u."organizationId"=$1
 WHERE l."payrollRunId"=ANY($3) ORDER BY l."employeeCode""#,&[&a.org,&a.clinic,&ids]).await?;
    Ok(views::workspace(
        &a,
        "Bảng lương",
        html! {
        div.split{
        section.panel{h2{(t("Lập bảng lương tháng"))}
        form.stack method="post" action="/staff/payroll"{
        label{(t("Kỳ lương")) input type="month" name="month" required value=(policy.get::<_,&str>(0));}
        label.confirm{input type="checkbox" name="base" checked[policy.get::<_,bool>(1)];(t("Tính lương cơ bản theo ngày công"))}
        small{(policy.get::<_,i32>(2)) (t(" ngày công chuẩn · Thuế ")) (policy.get::<_,&str>(3)) (t("% · Bảo hiểm ")) (policy.get::<_,&str>(4)) "%"}
        small{(t("Khấu trừ khác ")) (money(policy.get(5))) (t(". Ưu tiên chính sách riêng của nhân viên, sau đó theo vai trò."))}
        button name="action" value="draft"{(t("Tạo bản nháp"))}
        }
        details.note{summary{(t("Chính sách chi nhánh"))}
        form.stack method="post" action="/staff/payroll"{
            input type="hidden" name="previous" value=(policy.get::<_,&str>(6));
            label.confirm{input type="checkbox" name="base" checked[policy.get::<_,bool>(1)];(t("Mặc định tính lương cơ bản"))}
            label{(t("Ngày công chuẩn")) input type="number" name="days" min="1" max="31" required value=(policy.get::<_,i32>(2));}
            @for (label,key,n) in [("Thuế (%)","tax",3),("Bảo hiểm (%)","insurance",4)]{
                label{(t(label)) input type="number" name=(key) min="0" max="100" step="0.01" required value=(policy.get::<_,&str>(n));}
            }
            label{(t("Khấu trừ khác (₫)")) input type="number" name="amount" min="0" required value=(policy.get::<_,i64>(5));}
            button name="action" value="policy"{(t("Lưu chính sách"))}
        }}
        details.note{summary{(t("Nhập chính sách từ CSV"))}
        a href="/staff/payroll-policy-export"{(t("Tải CSV hiện tại"))}
        form.stack method="post" action="/staff/payroll"{
        input type="hidden" name="revision" value=(snapshot.revision);
        label{(t("Dán bảng CSV kèm tiêu đề")) textarea name="csv" rows="7" required {(snapshot.text)}}
        small{(t("Mỗi dòng thay thế chính sách của một phạm vi. Xóa dòng để giữ nguyên chính sách đó. Mã chi nhánh hiện tại là ")) (a.clinic) "."}
        label.confirm{input type="checkbox" name="confirmed" value="yes" required;(t("Tôi đã kiểm tra các mức khấu trừ và phạm vi áp dụng"))}
        button name="action" value="import"{(t("Nhập chính sách"))}
        }}
        details.note{summary{(t("Lương cơ bản theo tháng"))}
        @for r in staff{
            form.stack.note method="post" action="/staff/payroll"{
                input type="hidden" name="id" value=(r.get::<_,&str>(0));
                input type="hidden" name="previous" value=(r.get::<_,&str>(1));
                label{(r.get::<_,&str>(2)) " · " (r.get::<_,&str>(3)) " (₫)"
                input type="number" name="amount" min="0" required value=(r.get::<_,i64>(4));}
                button name="action" value="salary"{(t("Lưu lương"))}
            }
        }}
        }
        section.panel id="periods"{h2{(t("Các kỳ lương"))}
        @if filter.review{a href="/staff/payroll#periods"{(t("Xem tất cả kỳ lương"))}}
        @else if flagged>0{a href="/staff/payroll?review=true#periods"{(t("Số liệu cần đối chiếu · ")) (flagged) (t(" kỳ lương"))}}
        @if runs.is_empty(){p{(t("Chưa có bảng lương."))}}
        @for r in runs.iter().take(36){
        @let id=r.get::<_,&str>(0);
        @let status=r.get::<_,&str>(1);
        article.item{
        b{(r.get::<_,&str>(2)) " – " (r.get::<_,&str>(3))}
        small{(match status{"DRAFT"=>t("Bản nháp"),"APPROVED"=>t("Đã duyệt"),"PAID"=>t("Đã chi"),_=>t("Đã hủy")})}
        @if r.get::<_,bool>(7){p{(t("Tổng ")) (exact(r.get(4))) (t(" · Khấu trừ ")) (exact(r.get(5)))}}
        @else{p{(t("Số liệu cần đối chiếu. Tổng lương hoặc chi tiết nhân viên chưa khớp."))}}
        b{(t("Thực lĩnh ")) (exact(r.get(6)))}
        @if lines.iter().any(|l|l.get::<_,&str>(0)==id){
        details{summary{(t("Chi tiết nhân viên"))}
        @for l in lines.iter().filter(|l|l.get::<_,&str>(0)==id){
        div.note{b{(l.get::<_,&str>(2)) " · " (l.get::<_,&str>(1))}
        small{@if let Some(n)=l.get::<_,Option<&str>>(7){(n) (t(" ngày công · "))}(t("Lương ")) (exact(l.get(3))) (t(" · Thù lao ")) (exact(l.get(4)))}
        @if l.get::<_,i64>(8)!=0{small{(t("Thưởng ")) (exact(l.get(8)))}}
        @if !l.get::<_,bool>(9){strong{(t("Cần kiểm tra thực lĩnh của nhân viên này."))}}
        small{(t("Khấu trừ ")) (exact(l.get(5))) (t(" · Thực lĩnh ")) (exact(l.get(6)))}}
        }}}
        @if matches!(status,"DRAFT"|"APPROVED"){
        @for (action,label) in [(if status=="DRAFT"{"approve"}else{"pay"},if status=="DRAFT"{"Duyệt bảng lương"}else{"Ghi nhận đã chi"}),("void","Hủy bảng lương")]{
        @if action=="void" || r.get::<_,bool>(7){form.stack method="post" action="/staff/payroll"{
        input type="hidden" name="id" value=(id);
        input type="hidden" name="previous" value=(status);
        @if action=="void"{label{(t("Lý do hủy")) input name="reason" minlength="3" maxlength="300" required;}}
        @if action=="pay"{label.confirm{input type="checkbox" name="confirmed" required;(t("Đã chi trả đủ cho nhân viên"))}}
        button name="action" value=(action){(t(label))}
        }}}}
        }}
        @if filter.page>0 || runs.len()>36{
            form.pager method="get" action="/staff/payroll#periods"{
                input type="hidden" name="review" value=(filter.review);
                @if filter.page>0{button name="page" value=(filter.page-1){(t("Mới hơn"))}}
                @if runs.len()>36{button name="page" value=(filter.page+1){(t("Cũ hơn"))}}
            }
        }
        }}
        },
    ))
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Input {
    action: String,
    revision: String,
    csv: String,
    month: String,
    base: String,
    id: String,
    previous: String,
    reason: String,
    confirmed: String,
    amount: String,
    days: i32,
    tax: String,
    insurance: String,
}

async fn draft(tx: &Transaction<'_>, a: &auth::Actor, f: &Input, id: &str) -> Result<()> {
    if !crate::accounting::valid_month(&f.month) {
        return Err(Failure::Invalid);
    }
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 3] = [&a.org, &a.clinic, &id];
    let include = f.base == "on";
    if tx.execute(r#"WITH bounds AS (SELECT ($4::text||'-01')::date-interval '7 hours' lo,
 ($4::text||'-01')::date+interval '1 month'-interval '7 hours 1 millisecond' hi)
 INSERT INTO "PayrollRun"(id,"organizationId","clinicId","periodStart","periodEnd","updatedAt")
 SELECT $3,$1,$2,lo,hi,now() FROM bounds WHERE NOT EXISTS(
 SELECT FROM "PayrollRun" WHERE "organizationId"=$1 AND ("clinicId"=$2 OR "clinicId" IS NULL) AND status<>'VOID'
 AND "periodStart"<=hi AND "periodEnd">=lo)"#,&[&a.org,&a.clinic,&id,&f.month]).await?!=1{return Err(Failure::Stale)}
    tx.execute(r#"UPDATE "CompensationAccrual" a SET "payrollRunId"=$3,status='APPROVED',"updatedAt"=now()
 FROM "PayrollRun" r WHERE r.id=$3 AND a."organizationId"=$1 AND a."clinicId"=$2
 AND a."createdAt" BETWEEN r."periodStart" AND r."periodEnd" AND a.status='EARNED' AND a."payrollRunId" IS NULL"#,&args).await?;
    if tx
        .execute(
            concat!(include_str!("payroll.sql"),r#"INSERT INTO "PayrollLine"(id,"payrollRunId","staffProfileId","employeeCode","baseAmount","commissionAmount","deductionAmount","netAmount",metrics,"updatedAt")
SELECT gen_random_uuid()::text,$3,id,"employeeCode",base,commission,withheld,base+commission-withheld,
    jsonb_build_object('standardWorkdays',units,'workedDays',worked,'monthlyBaseSalary',salary,
        'compensationLineCount',n,'taxPercent',rate,'taxAmount',withholding,'insurancePercent',ins,
        'insuranceAmount',premium,'otherDeductionAmount',fixed,'overrideSource',source),now()
FROM totals WHERE NOT EXISTS(
    SELECT FROM totals WHERE units<=0 OR rate NOT BETWEEN 0 AND 100 OR ins NOT BETWEEN 0 AND 100
    OR fixed<0 OR salary<0 OR commission<0
);"#),
            &[&a.org, &a.clinic, &id, &include,&None::<String>,&None::<String>],
        )
        .await?
        == 0
    {
        return Err(Failure::Stale);
    }
    tx.execute(r#"UPDATE "CompensationAccrualLine" l SET "payrollLineId"=p.id,"updatedAt"=now()
 FROM "StaffProfile" s JOIN "PayrollLine" p ON p."staffProfileId"=s.id AND p."payrollRunId"=$3,"CompensationAccrual" a
 WHERE a.id=l."accrualId" AND a."payrollRunId"=$3 AND s."userId"=l."userId" AND s."organizationId"=$1 AND s."clinicId"=$2
 AND l."organizationId"=$1 AND l."clinicId"=$2 AND l."payrollLineId" IS NULL"#,&args).await?;
    if tx.execute(r#"UPDATE "PayrollRun" SET "grossAmount"=t.gross,"deductionAmount"=t.d,"netAmount"=t.net
 FROM (SELECT sum("baseAmount"+"commissionAmount") gross,sum("deductionAmount") d,sum("netAmount") net
 FROM "PayrollLine" WHERE "payrollRunId"=$1) t WHERE id=$1 AND t.gross>0 AND t.gross=t.d+t.net
 AND NOT EXISTS(SELECT FROM "CompensationAccrual" a LEFT JOIN "CompensationAccrualLine" l ON l."accrualId"=a.id
 LEFT JOIN "PayrollLine" p ON p.id=l."payrollLineId" WHERE a."payrollRunId"=$1 AND p."payrollRunId" IS DISTINCT FROM $1)"#,&[&id]).await?!=1{return Err(Failure::Stale)}
    Ok(())
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Input>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    let wide = f.action == "import" && crate::locations::allowed(&db, &a).await?;
    let tx = db.transaction().await?;
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
        &[&format!("payroll:{}", a.org)],
    )
    .await?;
    if f.action == "import" {
        if f.confirmed != "yes" {
            return Err(Failure::Invalid);
        }
        crate::policies::import(&tx, &a, wide, &f.csv, &f.revision).await?;
        tx.commit().await?;
        return Ok(Redirect::to("/staff/payroll"));
    }
    if matches!(f.action.as_str(), "salary" | "policy") {
        configure(&tx, &a, &f).await?;
        tx.commit().await?;
        return Ok(Redirect::to("/staff/payroll"));
    }
    let id = if f.action == "draft" {
        auth::id()?
    } else {
        f.id.clone()
    };
    if f.action == "draft" {
        draft(&tx, &a, &f, &id).await?;
    } else {
        let status = match (f.action.as_str(), f.previous.as_str()) {
            ("approve", "DRAFT") => "APPROVED",
            ("pay", "APPROVED") if f.confirmed == "on" => "PAID",
            ("void", "DRAFT" | "APPROVED")
                if (3..=300).contains(&f.reason.trim().chars().count()) =>
            {
                "VOID"
            }
            _ => return Err(Failure::Stale),
        };
        if tx
            .execute(
                &format!(
                    r#"UPDATE "PayrollRun" r SET status=$5::text::"PayrollStatus","updatedAt"=now(),
 "approvedAt"=CASE WHEN $5='APPROVED' THEN now() ELSE "approvedAt" END,
 "paidAt"=CASE WHEN $5='PAID' THEN now() ELSE "paidAt" END
 WHERE r."organizationId"=$1 AND r."clinicId"=$2 AND r.id=$3 AND r.status::text=$4
 AND NOT EXISTS(SELECT FROM "PayrollLine" l JOIN "StaffProfile" p ON p.id=l."staffProfileId"
 WHERE l."payrollRunId"=r.id AND (p."organizationId"<>$1 OR p."clinicId" IS DISTINCT FROM $2))
 AND NOT EXISTS(SELECT FROM "CompensationAccrual" c WHERE c."payrollRunId"=r.id
 AND (c."organizationId"<>$1 OR c."clinicId"<>$2 OR c.status<>'APPROVED'))
 AND ($5='VOID' OR {RECONCILED})"#
                ),
                &[&a.org, &a.clinic, &id, &f.previous, &status],
            )
            .await?
            != 1
        {
            return Err(Failure::Stale);
        }
        if status == "VOID" {
            tx.execute(r#"UPDATE "CompensationAccrualLine" l SET "payrollLineId"=NULL,"updatedAt"=now()
 FROM "PayrollLine" p WHERE p.id=l."payrollLineId" AND p."payrollRunId"=$3 AND l."organizationId"=$1 AND l."clinicId"=$2"#,&[&a.org,&a.clinic,&id]).await?;
        }
        if status != "APPROVED" {
            tx.execute(r#"UPDATE "CompensationAccrual" SET status=CASE WHEN $4 THEN 'PAID' ELSE 'EARNED' END::"CompensationAccrualStatus",
 "payrollRunId"=CASE WHEN $4 THEN $3 ELSE NULL END,"updatedAt"=now()
 WHERE "organizationId"=$1 AND "clinicId"=$2 AND "payrollRunId"=$3"#,&[&a.org,&a.clinic,&id,&(status=="PAID")]).await?;
        }
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 SELECT $1,$2,$3,$4,'PayrollRun',id,jsonb_build_object('clinicId',"clinicId",'grossAmount',"grossAmount",'netAmount',"netAmount",
 'deductionAmount',"deductionAmount",'status',status,'reason',$6::text) FROM "PayrollRun" WHERE id=$5"#,
 &[&auth::id()?,&a.org,&a.user,&format!("payroll.{}",f.action),&id,&f.reason.trim()]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/staff/payroll"))
}
async fn configure(tx: &Transaction<'_>, a: &auth::Actor, f: &Input) -> Result<()> {
    let amount = crate::stock::units(&f.amount)?;
    if amount % 100 != 0 {
        return Err(Failure::Invalid);
    }
    let amount = amount / 100;
    let (entity, id) = if f.action == "salary" {
        let sql = format!(
            r#"UPDATE "StaffProfile" p SET "baseSalary"=$7::bigint,"updatedAt"=clock_timestamp()
 WHERE p."organizationId"=$1 AND p."clinicId"=$2 AND p.id=$5 AND p."updatedAt"::text=$6 AND p.active
 AND p."userId" IN (SELECT u.id {} AND u.active)"#,
            crate::accounts::TARGET
        );
        if tx
            .execute(
                &sql,
                &[
                    &a.org,
                    &a.clinic,
                    &a.user,
                    &crate::accounts::assignable(a)?,
                    &f.id,
                    &f.previous,
                    &amount,
                ],
            )
            .await?
            != 1
        {
            return Err(Failure::Stale);
        }
        ("StaffProfile", f.id.clone())
    } else {
        let tax = crate::accounting::percent(&f.tax)?;
        let insurance = crate::accounting::percent(&f.insurance)?;
        if !(1..=31).contains(&f.days) {
            return Err(Failure::Invalid);
        }
        let row=tx.query_opt(r#"INSERT INTO "PayrollPolicy" AS k(id,"organizationId","clinicId","scopeKey",name,"includeBaseSalary","standardWorkdays","taxPercent","insurancePercent","otherDeductionAmount","updatedAt")
 SELECT $1,$2,$3,$3,'Chính sách chi nhánh',$4,$5,$6::bigint/100.0,$7::bigint/100.0,$8::bigint,clock_timestamp()
 WHERE $9='new' OR EXISTS(SELECT FROM "PayrollPolicy" WHERE "organizationId"=$2 AND "clinicId"=$3 AND "scopeKey"=$3 AND xmin::text=$9)
 ON CONFLICT ("organizationId","scopeKey") DO UPDATE SET "includeBaseSalary"=$4,"standardWorkdays"=$5,
 "taxPercent"=excluded."taxPercent","insurancePercent"=excluded."insurancePercent","otherDeductionAmount"=$8::bigint,
 active=true,"updatedAt"=clock_timestamp() WHERE k.xmin::text=$9 AND k."clinicId"=$3 RETURNING id"#,
 &[&auth::id()?,&a.org,&a.clinic,&(f.base=="on"),&f.days,&tax,&insurance,&amount,&f.previous]).await?.ok_or(Failure::Stale)?;
        ("PayrollPolicy", row.get(0))
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,$4,$5,$6,jsonb_build_object('clinicId',$7::text))"#,&[&auth::id()?,&a.org,&a.user,&format!("payroll.{}",f.action),&entity,&id,&a.clinic]).await?;
    Ok(())
}
