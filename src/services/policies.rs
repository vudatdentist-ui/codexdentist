use super::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, allowed, auth, html, views,
};
use crate::stock::units;
use std::collections::HashMap;

const RATES: [(&str, &str); 7] = [
    ("doctor", "Quỹ bác sĩ"),
    ("assistant", "Quỹ trợ thủ"),
    ("consult", "Tư vấn"),
    ("operator", "Điều trị"),
    ("support", "Hỗ trợ lâm sàng"),
    ("primary", "Trợ thủ chính"),
    ("secondary", "Trợ thủ phụ"),
];

pub async fn index(State(pool): State<Pool>, headers: HeaderMap) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) {
        return Err(Failure::Forbidden);
    }
    let rules=db.query(r#"SELECT r.id,concat(r.code,' · ',r.name,' · v',r.version),
  (SELECT count(*) FROM "ServiceCatalogItem" s WHERE s."organizationId"=$1 AND s."defaultCompensationRuleId"=r.id),
  ARRAY[(SELECT trim_scale("percentOfService")::text FROM "ServiceCompensationPoolRule" WHERE "ruleId"=r.id AND pool='DOCTOR'),
        (SELECT trim_scale("percentOfService")::text FROM "ServiceCompensationPoolRule" WHERE "ruleId"=r.id AND pool='ASSISTANT')]
  ||ARRAY(SELECT (SELECT trim_scale(h."sharePercent")::text FROM "ServiceCompensationShare" h
       JOIN "ServiceCompensationPoolRule" p ON p.id=h."poolRuleId" WHERE p."ruleId"=r.id AND h.role::text=v.role AND p.pool::text=v.pool)
      FROM (VALUES (1,'CONSULTANT','DOCTOR'),(2,'OPERATOR','DOCTOR'),(3,'CLINICAL_SUPPORT','DOCTOR'),
        (4,'ASSISTANT_PRIMARY','ASSISTANT'),(5,'ASSISTANT_SECONDARY','ASSISTANT')) v(n,role,pool) ORDER BY v.n)
 FROM "ServiceCompensationRule" r WHERE r."organizationId"=$1 AND r.active AND r."serviceId" IS NULL ORDER BY r.code,r.version"#,&[&a.org]).await?;
    Ok(views::workspace(
        &a,
        "Chính sách thù lao",
        html! {
           (super::catalog_links(true))
           details.panel{summary{"Thêm chính sách"}
               form.stack method="post" action="/services/policies"{
                   label{"Mã" input required name="code" maxlength="48";}
                   label{"Tên" input required name="name" maxlength="180";}
                   label{"Phiên bản" input required name="version" maxlength="32" value="1";}
                   @for (i,(key,label)) in RATES.iter().enumerate(){
                       @match i{0=>{h2{"Tỷ lệ trên giá dịch vụ"}} 2=>{h2{"Chia quỹ bác sĩ"}} 5=>{h2{"Chia quỹ trợ thủ"}} _=>{}}
                       label{(label) " (%)" input type="number" required min="0" max="100" step="0.01" name=(key);}
                   }
                   p{"Tổng tỷ lệ trong mỗi nhóm không vượt quá 100%."}
                   button name="op" value="create"{"Tạo chính sách"}
               }
           }
           section.panel{
               h2{"Đang áp dụng"}
               p{"Chọn chính sách tại từng dịch vụ. Khi ngừng, các ca mới dùng mức mặc định. Ca đã lập giữ nguyên phiên bản cũ."}
               @for r in rules{
                   details.note{
                       summary{(r.get::<_,&str>(1)) " · " (r.get::<_,i64>(2)) " dịch vụ"}
                       @for ((_,label),rate) in RATES.iter().zip(r.get::<_,Vec<Option<String>>>(3)){
                           div.amount{(label) strong{(rate.unwrap_or_else(||"0".into())) "%"}}
                       }
                       form.stack method="post" action="/services/policies"{
                           input type="hidden" name="rule" value=(r.get::<_,&str>(0));
                           label.confirm{input type="checkbox" name="confirm" value="yes" required;"Đã kiểm tra các dịch vụ bị ảnh hưởng"}
                           button name="op" value="retire"{"Ngừng chính sách"}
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
    Form(f): Form<HashMap<String, String>>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) {
        return Err(Failure::Forbidden);
    }
    let val = |k: &str| f.get(k).map_or("", |s| s.trim());
    let tx = db.transaction().await?;
    let rule = val("rule");
    let id = auth::id()?;
    let (action, key) = match val("op") {
        "create" => {
            let code = val("code").to_uppercase();
            let name = val("name");
            let version = val("version");
            for (s, n) in [(code.as_str(), 48), (name, 180), (version, 32)] {
                if s.is_empty() || s.chars().count() > n || s.chars().any(char::is_control) {
                    return Err(Failure::Invalid);
                }
            }
            let mut rates = [0; 7];
            for ((key, _), amount) in RATES.iter().zip(&mut rates) {
                *amount = units(val(key))?;
            }
            if [
                rates[..2].iter().sum::<i64>(),
                rates[2..5].iter().sum(),
                rates[5..].iter().sum(),
            ]
            .into_iter()
            .any(|n| n > 10000)
            {
                return Err(Failure::Invalid);
            }
            if tx.execute(r#"INSERT INTO "ServiceCompensationRule"(id,"organizationId",code,name,version,"updatedAt")
      VALUES($1,$2,$3,$4,$5,now()) ON CONFLICT DO NOTHING"#,&[&id,&a.org,&code,&name,&version]).await?!=1{return Err(Failure::Stale)}
            for (i, pool) in ["DOCTOR", "ASSISTANT"].iter().enumerate() {
                let pid = auth::id()?;
                tx.execute(r#"INSERT INTO "ServiceCompensationPoolRule"(id,"ruleId",pool,"percentOfService","updatedAt")
          VALUES($1,$2,$3::text::"ServiceCompensationPool",$4::bigint/100.0,now())"#,&[&pid,&id,pool,&rates[i]]).await?;
                for (index, role, fallback) in [
                    (2, "CONSULTANT", ""),
                    (3, "OPERATOR", ""),
                    (4, "CLINICAL_SUPPORT", "OPERATOR"),
                    (5, "ASSISTANT_PRIMARY", "OPERATOR"),
                    (6, "ASSISTANT_SECONDARY", "ASSISTANT_PRIMARY"),
                ] {
                    if (index < 5) != (i == 0) {
                        continue;
                    }
                    tx.execute(r#"INSERT INTO "ServiceCompensationShare"(id,"poolRuleId",role,"sharePercent","fallbackRole",required,"updatedAt")
            VALUES($1,$2,$3::text::"ServiceCompensationRole",$4::bigint/100.0,nullif($5,'')::"ServiceCompensationRole",$3='OPERATOR',now())"#,
            &[&auth::id()?,&pid,&role,&rates[index],&fallback]).await?;
                }
            }
            ("compensation_policy.created", id.as_str())
        }
        "bind" if f.contains_key("rule") => {
            if !rule.is_empty()&&tx.query_opt(r#"SELECT id FROM "ServiceCompensationRule" WHERE id=$1 AND "organizationId"=$2 AND active AND "serviceId" IS NULL FOR SHARE"#,&[&rule,&a.org]).await?.is_none(){return Err(Failure::Forbidden)}
            if tx.execute(r#"UPDATE "ServiceCatalogItem" SET "defaultCompensationRuleId"=nullif($3,''),"updatedAt"=now()
      WHERE id=$1 AND "organizationId"=$2 AND xmin::text=$4"#,&[&val("service"),&a.org,&rule,&val("revision")]).await?!=1{return Err(Failure::Stale)}
            ("compensation_policy.assigned", val("service"))
        }
        "retire" if val("confirm") == "yes" => {
            if tx.execute(r#"UPDATE "ServiceCompensationRule" SET active=false,"effectiveTo"=now(),"updatedAt"=now()
      WHERE id=$1 AND "organizationId"=$2 AND active AND "serviceId" IS NULL"#,&[&rule,&a.org]).await?!=1{return Err(Failure::Stale)}
            tx.execute(r#"UPDATE "ServiceCatalogItem" SET "defaultCompensationRuleId"=NULL,"updatedAt"=now()
      WHERE "defaultCompensationRuleId"=$1 AND "organizationId"=$2"#,&[&rule,&a.org]).await?;
            ("compensation_policy.retired", rule)
        }
        _ => return Err(Failure::Invalid),
    };
    let binding = val("op") == "bind";
    let entity = if binding {
        "ServiceCatalogItem"
    } else {
        "ServiceCompensationRule"
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,$4,$5,$6,jsonb_build_object('ruleId',nullif($7::text,'')))"#,
 &[&auth::id()?,&a.org,&a.user,&action,&entity,&key,&if binding{rule}else{key}]).await?;
    tx.commit().await?;
    Ok(Redirect::to(if binding {
        "/services"
    } else {
        "/services/policies"
    }))
}
