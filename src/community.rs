use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
use axum::extract::Query;
pub const TITLE: &str = "Cộng đồng";
const KINDS: [(&str, &str); 5] = [
    ("ANNOUNCEMENT", "Thông báo"),
    ("CASE_DISCUSSION", "Thảo luận ca"),
    ("SHIFT_HANDOFF", "Bàn giao ca"),
    ("TRAINING", "Đào tạo"),
    ("POLICY", "Quy định"),
];
fn all(a: &auth::Actor) -> bool {
    a.roles
        .iter()
        .any(|s| matches!(s.as_str(), "OWNER" | "AREA_MANAGER"))
}
#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct Filter {
    q: String,
    page: u32,
}
pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if f.q.chars().count() > 150 {
        return Err(Failure::Invalid);
    }
    let rows=db.query(r#"SELECT p.id,p.title,p.body,p.type::text,u."fullName",p."authorId",p."clinicId" IS NULL,
        to_char(p."createdAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),coalesce(p.tags,'{}'),
        array(SELECT author."fullName"||' · '||to_char(c."createdAt"+interval '7 hours','DD/MM HH24:MI')||' — '||c.body
            FROM "PostComment" c JOIN "User" author ON author.id=c."authorId" AND author."organizationId"=$1
            WHERE c."postId"=p.id ORDER BY c."createdAt",c.id)
        FROM "CommunityPost" p JOIN "User" u ON p."authorId"=u.id AND u."organizationId"=$1
        WHERE p."organizationId"=$1 AND (p."clinicId"=$2 OR p."clinicId" IS NULL)
        AND ($3='' OR strpos(lower(concat_ws(' ',p.title,p.body,array_to_string(p.tags,' '),u."fullName")),lower($3))>0)
        ORDER BY p."createdAt" DESC,p.id LIMIT 16 OFFSET $4"#,&[&a.org,&a.clinic,&f.q.trim(),&(15*i64::from(f.page))]).await?;
    Ok(views::workspace(
        &a,
        TITLE,
        html! {
            div.split{
                section.panel.stack{
                    h2{"Đăng bài nội bộ"}
                    small{"Không đăng thông tin nhận dạng bệnh nhân."}
                    form.stack method="post" action="/community"{
                        input type="hidden" name="id" value=(auth::id()?);
                        label{"Chuyên mục" select name="kind"{@for (kind,label) in KINDS{option value=(kind){(label)}}}}
                        label{"Tiêu đề" input name="title" maxlength="200" required;}
                        label{"Nội dung" textarea rows="6" name="body" maxlength="6000" required{}}
                        label{"Thẻ, cách nhau bằng dấu phẩy" input name="tags" maxlength="250";}
                        @if all(&a){
                            label{"Phạm vi" select name="scope"{option value="clinic"{(a.clinic_name)}option value="all"{"Toàn tổ chức"}}}
                        }
                        button name="action" value="post"{"Đăng bài"}
                    }
                }
                section.panel.stack{
                    h2{"Bảng tin"}
                    form.search method="get" action="/community"{
                        input name="q" value=(f.q) aria-label="Tìm bài" placeholder="Nội dung, tác giả hoặc thẻ" maxlength="150";
                        button{"Tìm bài"}
                    }
                    @if rows.is_empty(){p{"Chưa có bài phù hợp."}}
                    @for r in rows.iter().take(15){
                        @let id=r.get::<_,&str>(0);
                        article.item{
                            small{(KINDS.iter().find(|k|k.0==r.get::<_,&str>(3)).map_or("Khác",|k|k.1)) " · " @if r.get::<_,bool>(6){"Toàn tổ chức"}@else{(a.clinic_name)}}
                            h3{(r.get::<_,&str>(1))}
                            small{(r.get::<_,&str>(4)) " · " (r.get::<_,&str>(7))}
                            p.post-copy{(r.get::<_,&str>(2))}
                            @for tag in r.get::<_,Vec<String>>(8){small{"#" (tag) " "}}
                            @let comments=r.get::<_,Vec<String>>(9);
                            details.note{
                                summary{"Bình luận (" (comments.len()) ")"}
                                @for comment in comments{p.post-copy{(comment)}}
                                form.stack method="post" action="/community"{
                                    input type="hidden" name="id" value=(auth::id()?);
                                    input type="hidden" name="post" value=(id);
                                    label{"Phản hồi" textarea name="body" maxlength="2000" required{}}
                                    button name="action" value="comment"{"Gửi bình luận"}
                                }
                            }
                            @if a.manages()||a.user==r.get::<_,&str>(5){
                                details.note{summary{"Xóa bài"}form.stack method="post" action="/community"{
                                    input type="hidden" name="post" value=(id);
                                    label.confirm{input type="checkbox" name="confirm" value="yes" required;"Xóa cả bài và mọi bình luận"}
                                    button name="action" value="delete"{"Xác nhận xóa"}
                                }}
                            }
                        }
                    }
                    form.pager method="get" action="/community"{
                        input type="hidden" name="q" value=(f.q);
                        @if f.page>0{button name="page" value=(f.page-1){"Trang trước"}}
                        @if rows.len()>15{button name="page" value=(f.page+1){"Trang sau"}}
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
    title: String,
    body: String,
    kind: String,
    scope: String,
    tags: String,
    post: String,
    confirm: String,
}
pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Entry>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    let body = f.body.trim();
    if f.action != "delete"
        && (body.is_empty()
            || body.chars().count() > 6000
            || f.id.len() != 64
            || !f.id.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let (event, entity, id) = match f.action.as_str() {
        "post" => {
            let clinic = match f.scope.as_str() {
                "" | "clinic" => Some(&a.clinic),
                "all" if all(&a) => None,
                _ => return Err(Failure::Forbidden),
            };
            if f.title.trim().is_empty()
                || f.title.chars().count() > 200
                || f.tags.chars().count() > 250
                || !KINDS.iter().any(|k| k.0 == f.kind)
            {
                return Err(Failure::Invalid);
            }
            let mut tags: Vec<_> = f
                .tags
                .split(',')
                .map(|s| s.trim().trim_start_matches('#').to_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            tags.sort();
            tags.dedup();
            if tx.execute(r#"INSERT INTO "CommunityPost"(id,"organizationId","clinicId","authorId",type,title,body,tags,"updatedAt")
                VALUES($1,$2,$3,$4,$5::text::"PostType",$6,$7,$8,now()) ON CONFLICT DO NOTHING"#,&[&f.id,&a.org,&clinic,&a.user,&f.kind,&f.title.trim(),&body,&tags]).await?!=1{return Err(Failure::Stale)}
            ("community_post.created", "CommunityPost", &f.id)
        }
        "comment" | "delete" => {
            tx.query_one(
                "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
                &[&format!("community/{}", f.post)],
            )
            .await?;
            let post=tx.query_opt(r#"SELECT "authorId" FROM "CommunityPost" WHERE id=$1 AND "organizationId"=$2 AND ("clinicId"=$3 OR "clinicId" IS NULL)"#,&[&f.post,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
            if f.action == "comment" {
                if body.chars().count() > 2000 {
                    return Err(Failure::Invalid);
                }
                if tx.execute(r#"INSERT INTO "PostComment"(id,"postId","authorId",body) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING"#,&[&f.id,&f.post,&a.user,&body]).await?!=1{return Err(Failure::Stale)}
                ("community_comment.created", "PostComment", &f.id)
            } else {
                if f.confirm != "yes" || (!a.manages() && a.user != post.get::<_, &str>(0)) {
                    return Err(Failure::Forbidden);
                }
                tx.execute(r#"DELETE FROM "PostComment" WHERE "postId"=$1"#, &[&f.post])
                    .await?;
                if tx.execute(r#"DELETE FROM "CommunityPost" WHERE id=$1 AND "organizationId"=$2 AND ("clinicId"=$3 OR "clinicId" IS NULL)"#,&[&f.post,&a.org,&a.clinic]).await?!=1{return Err(Failure::Stale)}
                ("community_post.deleted", "CommunityPost", &f.post)
            }
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,$4,$5,$6,jsonb_build_object('clinicId',$7::text,'postId',$8::text))"#,&[&auth::id()?,&a.org,&a.user,&event,&entity,id,&a.clinic,&if entity=="PostComment"{&f.post}else{id}]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/community"))
}
