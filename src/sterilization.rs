use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
pub const TITLE: &str = "Vô trùng dụng cụ";
fn stages(s: &str) -> (&'static str, &'static [&'static str]) {
    match s {
        "PREPARING" => ("Đang chuẩn bị", &["RUNNING"]),
        "RUNNING" => ("Đang chạy", &["PASSED", "FAILED"]),
        "PASSED" => ("Đạt", &["RELEASED"]),
        "FAILED" => ("Không đạt", &[]),
        "RELEASED" => ("Đã bàn giao", &[]),
        _ => ("Không xác định", &[]),
    }
}
fn write(a: &auth::Actor) -> bool {
    a.manages() || a.roles.iter().any(|r| r == "HYGIENIST")
}
const ITEMS: &str = r#"SELECT i.id,i.code,i.name,i.category,EXISTS(
    SELECT FROM "SterilizationCycleInstrument" link JOIN "SterilizationCycle" c ON c.id=link."cycleId"
    WHERE link."instrumentId"=i.id AND c.status IN ('PREPARING','RUNNING','PASSED')) busy
    FROM "SterilizationInstrument" i WHERE i."organizationId"=$1 AND i."clinicId"=$2 AND i.status='ACTIVE'
    AND ($3::text[] IS NULL OR i.id=ANY($3)) ORDER BY i.code"#;
pub async fn index(State(pool): State<Pool>, headers: HeaderMap) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    let items = db
        .query(ITEMS, &[&a.org, &a.clinic, &None::<Vec<String>>])
        .await?;
    let cycles=db.query(r#"SELECT c.id,c."cycleNo",c.status,c.method,c."machineName",c.notes,
    to_char(c."startedAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),
    to_char(c."completedAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),
    to_char(c."releasedAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),
    array(SELECT i.code||' · '||i.name FROM "SterilizationCycleInstrument" l JOIN "SterilizationInstrument" i ON i.id=l."instrumentId"
    WHERE l."cycleId"=c.id AND i."organizationId"=$1 AND i."clinicId"=$2 ORDER BY i.code)
    FROM "SterilizationCycle" c WHERE c."organizationId"=$1 AND c."clinicId"=$2
    ORDER BY c.status IN ('RELEASED','FAILED'),c."createdAt" DESC,c.id LIMIT 100"#,&[&a.org,&a.clinic]).await?;
    Ok(views::workspace(
        &a,
        TITLE,
        html! {
            div.split{
                section.panel.stack{
                    h2{"Dụng cụ"}
                    @if write(&a){
                        details.note{summary{"Thêm dụng cụ"}
                            form.stack method="post" action="/sterilization"{
                                input type="hidden" name="id" value=(auth::id()?);
                                @for (key,label) in [("code","Mã"),("name","Tên dụng cụ"),("category","Phân loại")]{
                                    label{(label) input name=(key) maxlength="160" required;}
                                }
                                button name="action" value="add"{"Lưu dụng cụ"}
                            }
                        }
                        @if items.iter().any(|r|!r.get::<_,bool>(4)){
                            details.note{summary{"Tạo chu trình"}
                                form.stack method="post" action="/sterilization"{
                                    input type="hidden" name="id" value=(auth::id()?);
                                    label{"Phương pháp" input name="method" maxlength="160" required;}
                                    label{"Tên máy" input name="machine" maxlength="160";}
                                    label{"Ghi chú" textarea name="notes" maxlength="1500"{}}
                                    @for r in items.iter().filter(|r|!r.get::<_,bool>(4)){
                                        label.confirm{input type="checkbox" name="instrument" value=(r.get::<_,&str>(0));(r.get::<_,&str>(1)) " · " (r.get::<_,&str>(2))}
                                    }
                                    button name="action" value="create"{"Tạo chu trình"}
                                }
                            }
                        }
                    }
                    @if items.is_empty(){p{"Chưa có dụng cụ."}}
                    @for r in items{
                        div.item{b{(r.get::<_,&str>(1)) " · " (r.get::<_,&str>(2))}small{(r.get::<_,&str>(3)) @if r.get::<_,bool>(4){" · Đang trong chu trình"}}}
                    }
                }
                section.panel{
                    h2{"Chu trình gần đây"}
                    @if cycles.is_empty(){p{"Chưa có chu trình."}}
                    @for r in cycles{
                        @let state=r.get::<_,&str>(2);
                        @let (label,options)=stages(state);
                        details.note{
                            summary{(r.get::<_,&str>(1)) " · " (label)}
                            @for i in r.get::<_,Vec<String>>(9){p{(i)}}
                            dl{@for (i,key) in [(3,"Phương pháp"),(4,"Máy"),(5,"Ghi chú"),(6,"Bắt đầu"),(7,"Hoàn tất"),(8,"Bàn giao")]{
                                @if let Some(v)=r.get::<_,Option<&str>>(i){dt{(key)}dd{(v)}}
                            }}
                            @if write(&a)&&!options.is_empty(){
                                form.stack method="post" action="/sterilization"{
                                    input type="hidden" name="id" value=(r.get::<_,&str>(0));
                                    input type="hidden" name="previous" value=(state);
                                    label{"Trạng thái mới" select name="next" required{
                                        option value=""{"Chọn trạng thái"}
                                        @for next in options{option value=(next){(stages(next).0)}}
                                    }}
                                    button name="action" value="advance"{"Ghi nhận"}
                                }
                            }
                        }
                    }
                }
            }
        },
    ))
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(fields): Form<Vec<(String, String)>>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !write(&a) {
        return Err(Failure::Forbidden);
    }
    let field = |name: &str| {
        fields
            .iter()
            .find(|(key, _)| key == name)
            .map_or("", |(_, v)| v.trim())
    };
    let id = field("id");
    let action = field("action");
    if id.is_empty()
        || (action != "advance" && (id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit())))
        || fields
            .iter()
            .any(|(key, value)| value.chars().count() > if key == "notes" { 1500 } else { 160 })
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let previous = field("previous");
    let next = field("next");
    let (event, kind) = match action {
        "add" => {
            if ["code", "name", "category"]
                .iter()
                .any(|key| field(key).is_empty())
            {
                return Err(Failure::Invalid);
            }
            if tx.execute(r#"INSERT INTO "SterilizationInstrument"(id,"organizationId","clinicId",code,name,category)
            VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING"#,&[&id,&a.org,&a.clinic,&field("code"),&field("name"),&field("category")]).await?!=1{return Err(Failure::Stale)}
            (
                "sterilization.instrument_created",
                "SterilizationInstrument",
            )
        }
        "create" => {
            let mut ids: Vec<_> = fields
                .iter()
                .filter(|(k, _)| k == "instrument")
                .map(|(_, v)| v.as_str())
                .collect();
            if ids.is_empty() || ids.len() > 100 || field("method").is_empty() {
                return Err(Failure::Invalid);
            }
            ids.sort_unstable();
            ids.dedup();
            for key in &ids {
                tx.query_one(
                    "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
                    &[&format!("sterilization/{}/{key}", a.clinic)],
                )
                .await?;
            }
            let rows = tx.query(ITEMS, &[&a.org, &a.clinic, &ids]).await?;
            if rows.len() != ids.len() {
                return Err(Failure::Forbidden);
            }
            if rows.iter().any(|r| r.get::<_, bool>(4)) {
                return Err(Failure::Stale);
            }
            if tx.execute(r#"INSERT INTO "SterilizationCycle"(id,"organizationId","clinicId","cycleNo",method,"machineName",notes,"createdById")
            VALUES($1,$2,$3,'STZ-'||to_char(now(),'YYYYMMDD')||'-'||upper(left($1,8)),$4,nullif($5,''),nullif($6,''),$7) ON CONFLICT DO NOTHING"#,&[&id,&a.org,&a.clinic,&field("method"),&field("machine"),&field("notes"),&a.user]).await?!=1{return Err(Failure::Stale)}
            tx.execute(r#"INSERT INTO "SterilizationCycleInstrument"("cycleId","organizationId","clinicId","instrumentId")
            SELECT $1,$2,$3,unnest($4::text[])"#,&[&id,&a.org,&a.clinic,&ids]).await?;
            ("sterilization.cycle_created", "SterilizationCycle")
        }
        "advance" => {
            if !stages(previous).1.contains(&next) {
                return Err(Failure::Invalid);
            }
            if tx.execute(r#"UPDATE "SterilizationCycle" SET status=$5,"updatedAt"=now(),
              "startedAt"=CASE WHEN $5='RUNNING' THEN now() ELSE "startedAt" END,
              "completedAt"=CASE WHEN $5 IN ('PASSED','FAILED') THEN now() ELSE "completedAt" END,
              "releasedAt"=CASE WHEN $5='RELEASED' THEN now() ELSE "releasedAt" END
              WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND status=$4 AND EXISTS(
              SELECT FROM "SterilizationCycleInstrument" WHERE "cycleId"=$1 AND "organizationId"=$2 AND "clinicId"=$3)"#,&[&id,&a.org,&a.clinic,&previous,&next]).await?!=1{return Err(Failure::Stale)}
            ("sterilization.cycle_status_changed", "SterilizationCycle")
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
    VALUES($1,$2,$3,$4,$5,$6,jsonb_build_object('clinicId',$7::text,'from',nullif($8,''),'to',nullif($9,'')))"#,&[&auth::id()?,&a.org,&a.user,&event,&kind,&id,&a.clinic,&previous,&next]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/sterilization"))
}
