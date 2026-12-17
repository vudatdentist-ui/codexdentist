use crate::{Failure, HeaderMap, IntoResponse, Pool, Response, Result, State, auth};
use deadpool_postgres::{GenericClient, Transaction};
use serde_json::Value;
use std::collections::HashSet;

const COLUMNS: [&str; 11] = [
    "scope_key",
    "clinic_name",
    "policy_name",
    "include_base_salary",
    "standard_workdays",
    "tax_percent",
    "insurance_percent",
    "other_deduction_vnd",
    "role_overrides_json",
    "staff_overrides_json",
    "active",
];

pub struct Snapshot {
    pub text: String,
    pub revision: String,
}

pub async fn snapshot(db: &impl GenericClient, a: &auth::Actor, wide: bool) -> Result<Snapshot> {
    let rows=db.query(r#"SELECT k."scopeKey",coalesce(c.name,'All clinics'),k.name,k."includeBaseSalary"::text,k."standardWorkdays"::text,k."taxPercent"::text,k."insurancePercent"::text,k."otherDeductionAmount"::text,coalesce(k."roleOverrides"::text,''),coalesce(k."staffOverrides"::text,''),k.active::text,k.xmin::text
 FROM "PayrollPolicy" k LEFT JOIN "Clinic" c ON c.id=k."clinicId" AND c."organizationId"=$1 AND c.active
 WHERE k."organizationId"=$1 AND ((k."scopeKey"=c.id AND (c.id=$2 OR $3)) OR ($3 AND k."clinicId" IS NULL AND k."scopeKey"='all'))
 ORDER BY k."scopeKey""#,&[&a.org,&a.clinic,&wide]).await?;
    let mut w = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(vec![]);
    w.write_record(COLUMNS).map_err(|_| Failure::Database)?;
    let mut rev = format!("{}:{}:{wide}", a.org, a.clinic);
    for r in rows {
        rev.push_str(&format!(":{}", r.get::<_, &str>(11)));
        w.write_record((0..11).map(|i| {
            let v = r.get::<_, &str>(i);
            crate::csv_export::cell(v)
        }))
        .map_err(|_| Failure::Database)?;
    }
    let text = String::from_utf8(w.into_inner().map_err(|_| Failure::Database)?)
        .map_err(|_| Failure::Database)?;
    Ok(Snapshot {
        revision: auth::digest(&(rev + &text)),
        text,
    })
}

pub async fn export(State(pool): State<Pool>, headers: HeaderMap) -> Result<Response> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    let s = snapshot(&db, &a, crate::locations::allowed(&db, &a).await?).await?;
    Ok((
        [
            ("content-type", "text/csv; charset=utf-8"),
            (
                "content-disposition",
                "attachment; filename=codexdentist-payroll.csv",
            ),
        ],
        format!("\u{feff}{}", s.text),
    )
        .into_response())
}

fn overrides(raw: &str, allowed: &HashSet<String>) -> Result<Option<String>> {
    if raw.is_empty() {
        return Ok(None);
    }
    let value: Value = serde_json::from_str(raw).map_err(|_| Failure::Invalid)?;
    for (key, obj) in value.as_object().ok_or(Failure::Invalid)? {
        if !allowed.contains(key) {
            return Err(Failure::Forbidden);
        }
        let fields = obj
            .as_object()
            .filter(|f| !f.is_empty())
            .ok_or(Failure::Invalid)?;
        for (name, v) in fields {
            if !v.is_number() {
                return Err(Failure::Invalid);
            }
            match name.as_str() {
                "standardWorkdays" if matches!(v.as_u64(), Some(1..=31)) => (),
                "otherDeductionAmount" if matches!(v.as_u64(), Some(0..=9999999999)) => (),
                "taxPercent" | "insurancePercent" => {
                    crate::accounting::percent(&v.to_string())?;
                }
                _ => return Err(Failure::Invalid),
            }
        }
    }
    Ok(Some(value.to_string()))
}

pub async fn import(
    tx: &Transaction<'_>,
    a: &auth::Actor,
    wide: bool,
    raw: &str,
    revision: &str,
) -> Result<()> {
    if raw.len() > 512 * 1024 {
        return Err(Failure::Invalid);
    }
    if snapshot(tx, a, wide).await?.revision != revision {
        return Err(Failure::Stale);
    }
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(raw.as_bytes());
    if !reader
        .headers()
        .map_err(|_| Failure::Invalid)?
        .iter()
        .eq(COLUMNS)
    {
        return Err(Failure::Invalid);
    }
    let roles: HashSet<_> = crate::accounts::ROLES
        .iter()
        .map(|r| r.0.to_owned())
        .chain(["AREA_MANAGER".into(), "OWNER".into()])
        .collect();
    let mut seen = HashSet::new();
    for row in reader.records() {
        let r = row.map_err(|_| Failure::Invalid)?;
        let key = &r[0];
        if !seen.insert(key.to_owned())
            || seen.len() > 500
            || r[2].is_empty()
            || r[2].len() > 240
            || !crate::csv_export::safe(&r[2])
        {
            return Err(Failure::Invalid);
        }
        let clinic = if key == "all" && wide && &r[1] == "All clinics" {
            None
        } else {
            if (!wide && key!=a.clinic)||tx.query_opt(r#"SELECT id FROM "Clinic" WHERE "organizationId"=$1 AND id=$2 AND name=$3 AND active FOR SHARE"#,&[&a.org,&key,&&r[1]]).await?.is_none(){return Err(Failure::Forbidden)}
            Some(key)
        };
        let boolean = |n: usize| r[n].parse::<bool>().map_err(|_| Failure::Invalid);
        let days = r[4].parse::<i32>().map_err(|_| Failure::Invalid)?;
        let tax = crate::accounting::percent(&r[5])?;
        let insurance = crate::accounting::percent(&r[6])?;
        let amount = crate::stock::units(&r[7])?;
        if !(1..=31).contains(&days) || amount % 100 != 0 {
            return Err(Failure::Invalid);
        }
        let mut staff = HashSet::new();
        if !r[9].is_empty() {
            for p in tx.query(r#"SELECT id,"employeeCode" FROM "StaffProfile" WHERE "organizationId"=$1 AND ($2::text IS NULL OR "clinicId"=$2)"#,&[&a.org,&clinic]).await?{
 staff.insert(p.get::<_,String>(0));
 staff.insert(p.get::<_,String>(1));
 }
        }
        let role_json = overrides(&r[8], &roles)?;
        let staff_json = overrides(&r[9], &staff)?;
        let saved=tx.query_opt(r#"INSERT INTO "PayrollPolicy" AS k(id,"organizationId","clinicId","scopeKey",name,"includeBaseSalary","standardWorkdays","taxPercent","insurancePercent","otherDeductionAmount","roleOverrides","staffOverrides",active,"updatedAt")
 VALUES($1,$2,$3,$4,$5,$6,$7,$8::bigint/100.0,$9::bigint/100.0,$10::bigint,$11::text::jsonb,$12::text::jsonb,$13,clock_timestamp())
 ON CONFLICT ("organizationId","scopeKey") DO UPDATE SET name=excluded.name,"includeBaseSalary"=$6,"standardWorkdays"=$7,"taxPercent"=excluded."taxPercent","insurancePercent"=excluded."insurancePercent","otherDeductionAmount"=excluded."otherDeductionAmount","roleOverrides"=excluded."roleOverrides","staffOverrides"=excluded."staffOverrides",active=$13,"updatedAt"=clock_timestamp()
 WHERE k."clinicId" IS NOT DISTINCT FROM excluded."clinicId" RETURNING id"#,
 &[&auth::id()?,&a.org,&clinic,&key,&&r[2],&boolean(3)?,&days,&tax,&insurance,&(amount/100),&role_json,&staff_json,&boolean(10)?]).await?.ok_or(Failure::Stale)?;
        tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata) VALUES($1,$2,$3,'payroll.import','PayrollPolicy',$4,jsonb_build_object('scope',$5::text,'previous',$6::text))"#,&[&auth::id()?,&a.org,&a.user,&saved.get::<_,&str>(0),&key,&revision]).await?;
    }
    if seen.is_empty() {
        return Err(Failure::Invalid);
    }
    Ok(())
}
