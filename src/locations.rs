use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
use std::collections::HashMap;
use tokio_postgres::{Client, Row};

const ADMINS: &str = r#"SELECT u.id,u."fullName" FROM "User" u WHERE u."organizationId"=$1 AND u.active
 AND CASE WHEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id)
 THEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id AND "organizationId"=$1
 AND "clinicId" IS NULL AND active AND role IN ('OWNER','AREA_MANAGER'))
 ELSE u.role IN ('OWNER','AREA_MANAGER') END ORDER BY u."fullName",u.id"#;

pub async fn allowed(db: &Client, a: &auth::Actor) -> Result<bool> {
    Ok(a.manages()
        && db
            .query(ADMINS, &[&a.org])
            .await?
            .iter()
            .any(|r| r.get::<_, &str>(0) == a.user))
}

fn editor(chain: bool, row: Option<&Row>, choices: &[Row], current: &str) -> Result<Markup> {
    let val = |key: &str| {
        row.and_then(|r| r.get::<_, Option<&str>>(key))
            .unwrap_or("")
    };
    let id = if row.is_some() {
        val("id").to_owned()
    } else {
        auth::id()?
    };
    let kind = if chain { "chain" } else { "clinic" };
    let active = row.is_none_or(|r| r.get::<_, bool>("active"));
    Ok(html! {
       details.note{
         summary{
           @if row.is_some(){(val("name")) @if id==current{" · Đang dùng"} @if !active{" · Tạm ngừng"}}
           @else if chain{"Thêm chuỗi"}@else{"Thêm chi nhánh"}
         }
         form.stack method="post" action="/settings/locations"{
           input type="hidden" name="id" value=(id);
           input type="hidden" name="version" value=(val("revision"));
           label{"Tên" input name="name" value=(val("name")) required maxlength="150";}
           @if chain{
             label{"Người phụ trách" select name="owner"{
               option value=""{"Chưa chỉ định"}
               @for r in choices{option value=(r.get::<_,&str>(0)) selected[val("ownerId")==r.get::<_,&str>(0)]{(r.get::<_,&str>(1))}}
             }}
             @for (key,title) in [("brand","Thương hiệu"),("legal","Tên pháp lý"),("tax","Mã số thuế"),("email","Email"),("website","Trang web"),("specialty","Chuyên khoa")]{
               label{(title) input name=(key) value=(if key=="specialty"&&row.is_none(){"DENTAL"}else{val(key)}) maxlength="254";}
             }
           }@else{
             label{"Chuỗi" select name="chain"{
               option value=""{"Độc lập"}
               @for r in choices{
                 @let chosen=val("chainId")==r.get::<_,&str>("id");
                 @if chosen||r.get::<_,bool>("active"){option value=(r.get::<_,&str>("id")) selected[chosen]{(r.get::<_,&str>("name"))}}
               }
             }}
             label{"Tỉnh, thành phố" input required name="city" maxlength="120" value=(val("city"));}
             label{"Địa chỉ" input required name="address" maxlength="300" value=(val("address"));}
           }
           label{"Điện thoại" input name="phone" maxlength="32" value=(val("phone"));}
           button name="op" value=(kind){"Lưu"}
         }
         @if row.is_some()&&id!=current{
           form.stack method="post" action="/settings/locations"{
             input type="hidden" name="id" value=(id);
             input type="hidden" name="version" value=(val("revision"));
             input type="hidden" name="active" value=(!active);
             @if active{label.confirm{input type="checkbox" required;
               @if chain{"Đã ngừng các chi nhánh trong chuỗi"}@else{"Kết thúc phiên đăng nhập tại chi nhánh này"}
             }}
             button name="op" value=(format!("{kind}_status")){@if active{"Tạm ngừng"}@else{"Hoạt động trở lại"}}
           }
         }
       }
    })
}

pub async fn index(State(pool): State<Pool>, headers: HeaderMap) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    let admins = db.query(ADMINS, &[&a.org]).await?;
    if !a.manages() || !admins.iter().any(|r| r.get::<_, &str>(0) == a.user) {
        return Err(Failure::Forbidden);
    }
    let chains=db.query(r#"SELECT id,name,xmin::text revision,"ownerId","brandName" brand,"legalName" legal,"taxCode" tax,email,website,specialty,phone,active FROM "Chain" WHERE "organizationId"=$1 ORDER BY active DESC,name"#,&[&a.org]).await?;
    let clinics=db.query(r#"SELECT id,name,xmin::text revision,city,address,phone,"chainId",active FROM "Clinic" WHERE "organizationId"=$1 ORDER BY active DESC,name"#,&[&a.org]).await?;
    Ok(views::workspace(
        &a,
        "Chuỗi và chi nhánh",
        html! {
            (crate::settings::sections("/settings/locations",true))
           a href="/clinics"{"Đổi chi nhánh làm việc"}
           div.split{
               section.panel{h2{"Chuỗi phòng khám"}(editor(true,None,&admins,&a.clinic)?)
                   @for row in &chains{(editor(true,Some(row),&admins,&a.clinic)?)}
               }
               section.panel{h2{"Chi nhánh"}(editor(false,None,&chains,&a.clinic)?)
                   @for row in &clinics{(editor(false,Some(row),&chains,&a.clinic)?)}
               }
           }
        },
    ))
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(data): Form<HashMap<String, String>>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    let get = |k: &str| data.get(k).map_or("", |v| v.trim());
    let (op, id, rev, name, phone) = (
        get("op"),
        get("id"),
        get("version"),
        get("name"),
        get("phone"),
    );
    if id.is_empty()
        || id.len() > 160
        || data
            .values()
            .any(|s| s.chars().count() > 300 || s.chars().any(char::is_control))
        || phone.len() > 32
        || name.chars().count() > 150
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
        &[&format!("locations/{}", a.org)],
    )
    .await?;
    let admins = tx.query(ADMINS, &[&a.org]).await?;
    let eligible = |user: &str| admins.iter().any(|r| r.get::<_, &str>(0) == user);
    if !eligible(&a.user) {
        return Err(Failure::Forbidden);
    }
    let org = &a.org;
    let (entity, action, count) = match op {
        "chain" | "clinic" => {
            if name.is_empty()
                || rev.is_empty() && (id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err(Failure::Invalid);
            }
            if op == "chain" {
                let owner = get("owner");
                if !owner.is_empty() && !eligible(owner) {
                    return Err(Failure::Forbidden);
                }
                if !get("email").is_empty() && !auth::valid_email(get("email")) {
                    return Err(Failure::Invalid);
                }
                let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[
                    &id,
                    org,
                    &name,
                    &owner,
                    &get("brand"),
                    &get("legal"),
                    &get("tax"),
                    &get("email"),
                    &get("website"),
                    &get("specialty"),
                    &phone,
                    &rev,
                ];
                let n = if rev.is_empty() {
                    tx.execute(r#"INSERT INTO "Chain"(id,"organizationId",name,"ownerId","brandName","legalName","taxCode",email,website,specialty,phone,"updatedAt")
          VALUES($1,$2,$3,nullif($4,''),nullif($5,''),nullif($6,''),nullif($7,''),nullif($8,''),nullif($9,''),coalesce(nullif($10,''),'DENTAL'),nullif($11,''),now()) ON CONFLICT DO NOTHING"#,&args[..11]).await?
                } else {
                    tx.execute(r#"UPDATE "Chain" SET name=$3,"ownerId"=nullif($4,''),"brandName"=nullif($5,''),"legalName"=nullif($6,''),"taxCode"=nullif($7,''),email=nullif($8,''),website=nullif($9,''),specialty=coalesce(nullif($10,''),'DENTAL'),phone=nullif($11,''),"updatedAt"=now()
          WHERE id=$1 AND "organizationId"=$2 AND xmin::text=$12 AND NOT EXISTS(SELECT FROM "Chain" WHERE "organizationId"=$2 AND name=$3 AND id<>$1)"#,args).await?
                };
                (
                    "Chain",
                    if rev.is_empty() {
                        "chain.created"
                    } else {
                        "chain.updated"
                    },
                    n,
                )
            } else {
                let (city, address, chain) = (get("city"), get("address"), get("chain"));
                if city.is_empty() || address.is_empty() || city.chars().count() > 120 {
                    return Err(Failure::Invalid);
                }
                if !chain.is_empty()&&tx.query_opt(r#"SELECT id FROM "Chain" WHERE id=$1 AND "organizationId"=$2 AND active FOR SHARE"#,&[&chain,org]).await?.is_none(){return Err(Failure::Forbidden)}
                if rev.is_empty() {
                    if tx.execute(r#"INSERT INTO "Clinic"(id,"organizationId",name,city,address,phone,"chainId","updatedAt")
            VALUES($1,$2,$3,$4,$5,nullif($6,''),nullif($7,''),now()) ON CONFLICT DO NOTHING"#,&[&id,org,&name,&city,&address,&phone,&chain]).await?!=1{return Err(Failure::Stale)}
                    let n = tx
                        .execute(
                            r#"INSERT INTO "UserClinic"("userId","clinicId") VALUES($1,$2)"#,
                            &[&a.user, &id],
                        )
                        .await?;
                    ("Clinic", "clinic.created", n)
                } else {
                    let n=tx.execute(r#"UPDATE "Clinic" SET name=$3,city=$4,address=$5,phone=nullif($6,''),"chainId"=nullif($7,''),"updatedAt"=now()
            WHERE id=$1 AND "organizationId"=$2 AND xmin::text=$8 AND NOT EXISTS(SELECT FROM "Clinic" WHERE "organizationId"=$2 AND name=$3 AND id<>$1)"#,&[&id,org,&name,&city,&address,&phone,&chain,&rev]).await?;
                    ("Clinic", "clinic.updated", n)
                }
            }
        }
        "clinic_status" | "chain_status" => {
            let active = get("active")
                .parse::<bool>()
                .map_err(|_| Failure::Invalid)?;
            if op == "chain_status" {
                let n=tx.execute(r#"UPDATE "Chain" SET active=$4,"updatedAt"=now() WHERE id=$1 AND "organizationId"=$2 AND xmin::text=$3 AND active<>$4 AND ($4 OR NOT EXISTS(SELECT FROM "Clinic" WHERE "chainId"=$1 AND active))"#,&[&id,org,&rev,&active]).await?;
                (
                    "Chain",
                    if active {
                        "chain.activated"
                    } else {
                        "chain.deactivated"
                    },
                    n,
                )
            } else {
                if id == a.clinic {
                    return Err(Failure::Stale);
                }
                let n=tx.execute(r#"UPDATE "Clinic" c SET active=$4,"updatedAt"=now() WHERE id=$1 AND "organizationId"=$2 AND xmin::text=$3 AND active<>$4
          AND (NOT $4 OR "chainId" IS NULL OR EXISTS(SELECT FROM "Chain" WHERE id=c."chainId" AND "organizationId"=$2 AND active))
          AND ($4 OR (EXISTS(SELECT FROM "Clinic" WHERE id=$5 AND "organizationId"=$2 AND active)
           AND NOT EXISTS(SELECT FROM "Appointment" WHERE "clinicId"=$1 AND status IN ('ARRIVED','IN_CHAIR'))))"#,&[&id,org,&rev,&active,&a.clinic]).await?;
                if n == 1 && !active {
                    tx.execute(r#"DELETE FROM "Session" WHERE "activeClinicId"=$1"#, &[&id])
                        .await?;
                }
                (
                    "Clinic",
                    if active {
                        "clinic.activated"
                    } else {
                        "clinic.deactivated"
                    },
                    n,
                )
            }
        }
        _ => return Err(Failure::Invalid),
    };
    if count != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId") VALUES($1,$2,$3,$4,$5,$6)"#,&[&auth::id()?,org,&a.user,&action,&entity,&id]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/settings/locations"))
}
