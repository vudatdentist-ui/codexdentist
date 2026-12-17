use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
pub const TITLE: &str = "Đào tạo";
const TYPES: [(&str, &str); 6] = [
    ("BOOK", "Sách"),
    ("ARTICLE", "Bài viết"),
    ("VIDEO", "Video"),
    ("COURSE", "Khóa học"),
    ("CHECKLIST", "Danh sách kiểm tra"),
    ("POLICY", "Quy định"),
];
const STATUS: [(&str, &str); 4] = [
    ("ASSIGNED", "Đã giao"),
    ("IN_PROGRESS", "Đang học"),
    ("COMPLETED", "Đã hoàn tất"),
    ("EXPIRED", "Hết hạn"),
];
const STAFF: &str = r#"SELECT u.id,u."fullName",u.email FROM "User" u JOIN "UserClinic" m ON m."userId"=u.id AND m."clinicId"=$2
    WHERE u."organizationId"=$1 AND u.active AND u.role<>'PATIENT'
      AND ($3::text IS NULL OR u.id=$3)
      AND (NOT EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id) OR EXISTS(
        SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id AND "organizationId"=$1 AND ("clinicId"=$2 OR "clinicId" IS NULL)
          AND active AND role<>'PATIENT')) ORDER BY u."fullName",u.id"#;
fn can_transition(current: &str, next: &str, manager: bool) -> bool {
    current != next
        && STATUS.iter().any(|s| s.0 == next)
        && (manager
            || matches!(
                (current, next),
                ("ASSIGNED", "IN_PROGRESS" | "COMPLETED") | ("IN_PROGRESS", "COMPLETED")
            ))
}
pub async fn index(State(pool): State<Pool>, headers: HeaderMap) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    let manager = a.manages();
    let people = if manager {
        db.query(STAFF, &[&a.org, &a.clinic, &None::<String>])
            .await?
    } else {
        Vec::new()
    };
    let lessons=db.query(r#"SELECT id,title,code,summary,body,"durationMinutes",type::text FROM "LearningContent"
        WHERE "organizationId"=$1 AND ("clinicId"=$2 OR "clinicId" IS NULL) AND active AND "publishedAt"<=now()
        ORDER BY "publishedAt" DESC,id"#,&[&a.org,&a.clinic]).await?;
    let progress=db.query(r#"SELECT e.id,e.status::text,e.score::text,c.title,u."fullName",e."userId"=$3,c.body,
        to_char(e."assignedAt"+interval '7 hours','DD/MM/YYYY')
        FROM "LearningEnrollment" e JOIN "LearningContent" c ON c.id=e."contentId" AND c."organizationId"=$1
          AND (c."clinicId" IS NULL OR c."clinicId"=$2) AND c.active AND c."publishedAt"<=now()
        JOIN "User" u ON u.id=e."userId" AND u."organizationId"=$1
        JOIN "UserClinic" m ON m."userId"=u.id AND m."clinicId"=$2
        WHERE e."organizationId"=$1 AND (e."clinicId" IS NULL OR e."clinicId"=$2) AND (e."userId"=$3 OR $4)
        ORDER BY e.status='COMPLETED',e."assignedAt" DESC,e.id"#,&[&a.org,&a.clinic,&a.user,&manager]).await?;
    Ok(views::workspace(
        &a,
        TITLE,
        html! {
            (views::metrics([
                ("Tài liệu",lessons.len() as i64),
                ("Đã giao",progress.len() as i64),
                ("Đang học",progress.iter().filter(|r|r.get::<_,&str>(1)=="IN_PROGRESS").count() as i64),
                ("Hoàn tất",progress.iter().filter(|r|r.get::<_,&str>(1)=="COMPLETED").count() as i64)
            ]))
            div.workbench{
                @for (id,title,course) in [("courses","Khóa học",true),("materials","Tài liệu",false)]{
                @let filtered=lessons.iter().filter(|l|(l.get::<_,&str>(6)=="COURSE")==course);
                @let count=filtered.clone().count();
                section.panel.stack id=(id) data-tab=(crate::language::text(title)) data-count=(count){
                    h2{(title)}
                    @if manager{
                        details.note{summary{"Tạo tài liệu"}
                            form.stack method="post" action="/learning"{
                                input type="hidden" name="id" value=(auth::id()?);
                                label{"Mã" input name="code" maxlength="80" required;}
                                label{"Tiêu đề" input name="title" maxlength="200" required;}
                                label{"Loại" select name="kind"{@for (k,label) in TYPES{option value=(k) selected[course&&k=="COURSE"]{(label)}}}}
                                label{"Thời lượng (phút)" input type="number" name="minutes" min="1" max="99999";}
                                label{"Tóm tắt" textarea name="summary" maxlength="500"{}}
                                label{"Nội dung" textarea rows="8" name="body" maxlength="8000" required{}}
                                button name="action" value="publish"{"Đăng tài liệu"}
                            }
                        }
                    }
                    @if count==0{p{"Chưa có tài liệu."}}
                    @for l in filtered{
                        details.note{
                            summary{(l.get::<_,&str>(1))}
                            small{(l.get::<_,&str>(2)) " · " (TYPES.iter().find(|k|k.0==l.get::<_,&str>(6)).map_or("Khác",|k|k.1)) @if let Some(n)=l.get::<_,Option<i32>>(5){" · " (n) " phút"}}
                            @for i in [3,4]{@if let Some(v)=l.get::<_,Option<&str>>(i){p.post-copy{(v)}}}
                            @if manager{
                                form.stack method="post" action="/learning"{
                                    input type="hidden" name="id" value=(auth::id()?);
                                    input type="hidden" name="content" value=(l.get::<_,&str>(0));
                                    label{"Giao cho" select name="user" required{
                                        option value=""{"Chọn nhân viên"}
                                        @for p in &people{option value=(p.get::<_,&str>(0)){(p.get::<_,&str>(1)) " · " (p.get::<_,&str>(2))}}
                                    }}
                                    button name="action" value="assign"{"Giao bài"}
                                }
                            }
                        }
                    }
                }
                }
                section.panel.stack id="assignments" data-tab=(crate::language::text("Bài đã giao")) data-count=(progress.len()){
                    h2{@if manager{"Theo dõi tiến độ"}@else{"Bài được giao"}}
                    @if progress.is_empty(){p{"Chưa có bài được giao."}}
                    @for r in progress{
                        @let current=r.get::<_,&str>(1);
                        details.note{
                            summary{(r.get::<_,&str>(3)) " · " (STATUS.iter().find(|s|s.0==current).map_or("Khác",|s|s.1))}
                            small{@if r.get::<_,bool>(5){"Bạn"}@else{(r.get::<_,&str>(4))} " · " (r.get::<_,&str>(7))}
                            @if let Some(score)=r.get::<_,Option<&str>>(2){p{"Điểm " (score)}}
                            @if let Some(v)=r.get::<_,Option<&str>>(6){p.post-copy{(v)}}
                            @if STATUS.iter().any(|s|can_transition(current,s.0,manager)){
                                form.stack method="post" action="/learning"{
                                    input type="hidden" name="id" value=(r.get::<_,&str>(0));
                                    input type="hidden" name="previous" value=(current);
                                    label{"Tiến độ" select name="status" required{
                                        option value=""{"Chọn trạng thái"}
                                        @for (key,label) in STATUS{@if can_transition(current,key,manager){option value=(key){(label)}}}
                                    }}
                                    label{"Điểm khi hoàn tất" input name="score" type="number" min="0" max="100" step="0.01";}
                                    button name="action" value="progress"{"Cập nhật"}
                                }
                            }
                        }
                    }
                }
            }
        },
    ))
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct Entry {
    action: String,
    id: String,
    kind: String,
    title: String,
    code: String,
    summary: String,
    body: String,
    minutes: String,
    content: String,
    user: String,
    previous: String,
    status: String,
    score: String,
}
pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Entry>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() && f.action != "progress" {
        return Err(Failure::Forbidden);
    }
    if f.id.is_empty()
        || (f.action != "progress"
            && (f.id.len() != 64 || !f.id.bytes().all(|c| c.is_ascii_hexdigit())))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let (action, kind) = match f.action.as_str() {
        "publish" => {
            if !TYPES.iter().any(|t| t.0 == f.kind)
                || [(&f.title, 200), (&f.code, 80), (&f.body, 8000)]
                    .iter()
                    .any(|(v, max)| v.trim().is_empty() || v.chars().count() > *max)
                || f.summary.chars().count() > 500
            {
                return Err(Failure::Invalid);
            }
            let minutes = if f.minutes.is_empty() {
                None
            } else {
                Some(
                    f.minutes
                        .parse::<i32>()
                        .ok()
                        .filter(|n| (1..=99999).contains(n))
                        .ok_or(Failure::Invalid)?,
                )
            };
            if tx.execute(r#"INSERT INTO "LearningContent"(id,"organizationId","clinicId","authorId",code,type,title,summary,body,"durationMinutes","publishedAt","updatedAt")
                VALUES($1,$2,$3,$4,upper($5),$6::text::"LearningContentType",$7,nullif($8,''),$9,$10,now(),now()) ON CONFLICT DO NOTHING"#,
                &[&f.id,&a.org,&a.clinic,&a.user,&f.code.trim(),&f.kind,&f.title.trim(),&f.summary.trim(),&f.body.trim(),&minutes]).await?!=1{return Err(Failure::Stale)}
            ("learning.content_upserted", "LearningContent")
        }
        "assign" => {
            let person = tx
                .query_opt(STAFF, &[&a.org, &a.clinic, &f.user])
                .await?
                .ok_or(Failure::Forbidden)?;
            let content=tx.query_opt(r#"SELECT title FROM "LearningContent" WHERE id=$1 AND "organizationId"=$2 AND ("clinicId"=$3 OR "clinicId" IS NULL) AND active AND "publishedAt"<=now()"#,&[&f.content,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
            if tx.execute(r#"INSERT INTO "LearningEnrollment"(id,"organizationId","clinicId","contentId","userId","assignedById")
                VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING"#,&[&f.id,&a.org,&a.clinic,&f.content,&f.user,&a.user]).await?!=1{return Err(Failure::Stale)}
            tx.execute(r#"INSERT INTO "Notification"(id,"organizationId","clinicId","userId",channel,status,"templateKey",recipient,subject,body,"scheduledAt",metadata,"updatedAt")
                VALUES($1,$2,$3,$4,'IN_APP','SCHEDULED','LEARNING_ASSIGNMENT',$5,'Bài học mới',$6,now(),jsonb_build_object('contentId',$7::text,'enrollmentId',$8::text),now())"#,
                &[&auth::id()?,&a.org,&a.clinic,&f.user,&person.get::<_,&str>(2),&content.get::<_,&str>(0),&f.content,&f.id]).await?;
            ("learning.content_assigned", "LearningEnrollment")
        }
        "progress" => {
            if !can_transition(&f.previous, &f.status, a.manages()) {
                return Err(Failure::Invalid);
            }
            let score = if f.score.is_empty() {
                None
            } else {
                let n = crate::stock::units(&f.score)?;
                if n > 10000 || f.status != "COMPLETED" {
                    return Err(Failure::Invalid);
                }
                Some(n)
            };
            if tx.execute(r#"UPDATE "LearningEnrollment" e SET status=$5::text::"LearningEnrollmentStatus",score=$6::bigint/100.0,
                "startedAt"=CASE WHEN $5='ASSIGNED' THEN NULL ELSE coalesce(e."startedAt",now()) END,
                "completedAt"=CASE WHEN $5='COMPLETED' THEN now() END
                FROM "LearningContent" c,"UserClinic" m WHERE e.id=$1 AND e."organizationId"=$2 AND (e."clinicId"=$3 OR e."clinicId" IS NULL)
                  AND e.status::text=$4 AND (e."userId"=$7 OR $8) AND m."userId"=e."userId" AND m."clinicId"=$3
                  AND c.id=e."contentId" AND c."organizationId"=$2 AND (c."clinicId"=$3 OR c."clinicId" IS NULL) AND c.active AND c."publishedAt"<=now()"#,
                  &[&f.id,&a.org,&a.clinic,&f.previous,&f.status,&score,&a.user,&a.manages()]).await?!=1{return Err(Failure::Stale)}
            ("learning.enrollment_updated", "LearningEnrollment")
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,$4,$5,$6,jsonb_strip_nulls(jsonb_build_object('clinicId',$7::text,'status',nullif($8,''),'contentId',nullif($9,''),'userId',nullif($10,''))))"#,&[&auth::id()?,&a.org,&a.user,&action,&kind,&f.id,&a.clinic,&f.status,&f.content,&f.user]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/learning"))
}
