use super::{Failure, HeaderMap, Markup, Pool, Result, State, auth, html, valid_id};
use crate::language::text as t;
use crate::{Form, Redirect};
use axum::extract::Multipart;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};
use tokio::sync::Semaphore;
use tokio_postgres::Row;

const STATUSES: [(&str, &str); 5] = [
    ("NOT_SCANNED", "Chưa quét"),
    ("PENDING", "Chờ kết quả"),
    ("CLEAN", "Đã kiểm tra an toàn"),
    ("QUARANTINED", "Cách ly"),
    ("INFECTED", "Nhiễm mã độc"),
];
const CATEGORIES: [(&str, &str); 5] = [
    ("CLINICAL_IMAGE", "Ảnh lâm sàng"),
    ("XRAY", "Phim chụp"),
    ("DOCUMENT", "Tài liệu"),
    ("MODEL_3D", "Mẫu 3D"),
    ("VIDEO", "Video"),
];
const MB: usize = 1024 * 1024;
static UPLOADS: Semaphore = Semaphore::const_new(2);

pub(super) fn form(patient: &str) -> Result<Markup> {
    Ok(html! {
       form.stack method="post" action="/patient-files" enctype="multipart/form-data"{
           input type="hidden" name="id" value=(auth::id()?);
           input type="hidden" name="patient" value=(patient);
           label{(t("Tên tệp trong hồ sơ")) input name="title" required maxlength="180";}
           label{(t("Phân loại")) select name="category"{@for (key,label) in CATEGORIES{option value=(key){(t(label))}}}}
           label{(t("Tệp riêng tư")) input type="file" name="file" required accept=".jpg,.jpeg,.png,.webp,.gif,.heic,.pdf,.stl,.obj,.ply,.3mf,.glb,.gltf,.zip,.doc,.docx,.xls,.xlsx,.ppt,.pptx,.mov,.mp4";}
           small{(t("Ảnh tối đa 15 MB, tài liệu 25 MB, PDF 50 MB, mẫu 3D và video 100 MB. Tệp bị khóa cho đến khi được kiểm tra."))}
           button{(t("Tải lên"))}
       }
    })
}

pub(super) fn controls(patient: &str, r: &Row) -> Markup {
    html! {
       details{
           summary{(t("Kiểm tra và lưu trữ"))}
           @if let Some(digest)=r.get::<_,Option<&str>>(8){small.digest{"SHA-256 " (digest)}}
           form.stack method="post" action="/patient-files/review"{
               input type="hidden" name="patient" value=(patient);
               input type="hidden" name="id" value=(r.get::<_,&str>(0));
               input type="hidden" name="version" value=(r.get::<_,&str>(5));
               label{(t("Kết quả quét")) select name="status"{
                   @for (key,label) in STATUSES{option value=(key) selected[key==r.get::<_,&str>(6)]{(t(label))}}
               }}
               label{(t("Lưu đến hết ngày")) input type="date" name="until" value=(r.get::<_,&str>(7));}
               label.confirm{input type="checkbox" name="verified" value="yes";(t("Tôi đã đối chiếu kết quả quét an toàn với đúng mã SHA-256 của tệp này."))}
               button{(t("Lưu kết quả"))}
           }
       }
    }
}

#[derive(serde::Deserialize)]
pub struct Review {
    patient: String,
    id: String,
    status: String,
    until: String,
    version: String,
    verified: Option<String>,
}

pub async fn review(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Review>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    if !valid_id(&f.patient)
        || !valid_id(&f.id)
        || !STATUSES.iter().any(|(s, _)| *s == f.status)
        || f.status == "CLEAN" && f.verified.as_deref() != Some("yes")
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    if !f.until.is_empty()
        && !tx
            .query_one(
                "SELECT $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date')",
                &[&f.until],
            )
            .await?
            .get::<_, bool>(0)
    {
        return Err(Failure::Invalid);
    }
    let old=tx.query_opt(r#"SELECT f."virusScanStatus",f."retentionUntil"::text,f."checksumSha256" FROM "PatientFile" f
 JOIN "Patient" p ON p.id=f."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
 WHERE f."organizationId"=$1 AND f."clinicId"=$2 AND f."patientId"=$3 AND f.id=$4 AND f.xmin::text=$5 AND f."storageProvider"='local' FOR UPDATE OF f"#,
 &[&a.org,&a.clinic,&f.patient,&f.id,&f.version]).await?.ok_or(Failure::Stale)?;
    let digest = old.get::<_, Option<&str>>(2);
    if f.status == "CLEAN"
        && !digest.is_some_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(Failure::Invalid);
    }
    if tx.execute(r#"UPDATE "PatientFile" SET "virusScanStatus"=$2,"retentionUntil"=nullif($3,'')::date+interval '17 hours'-interval '1 millisecond',"updatedAt"=now()
   WHERE id=$1 AND xmin::text=$4"#,&[&f.id,&f.status,&f.until,&f.version]).await?!=1{return Err(Failure::Stale)}
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'patient_file.reviewed','PatientFile',$4,jsonb_build_object('previousStatus',$5::text,'status',$6::text,'previousExpiry',$7::text,'until',$8::text,'sha256',$9::text))"#,
 &[&auth::id()?,&a.org,&a.user,&f.id,&old.get::<_,&str>(0),&f.status,&old.get::<_,Option<&str>>(1),&f.until,&digest]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/journey?patient={}", f.patient)))
}

#[cfg(test)]
pub(crate) fn model_samples() -> [(&'static str, Vec<u8>, &'static str); 3] {
    let json = br#"{"asset":{"version":"2.0"}} "#;
    let mut glb = b"glTF\x02\0\0\0".to_vec();
    glb.extend(((20 + json.len()) as u32).to_le_bytes());
    glb.extend((json.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(json);
    let zip=hex::decode("504b030414000000000010798e5d0a7f96b8080000000800000008000000746573742e6f626a762031203220330a504b0102140014000000000010798e5d0a7f96b80800000008000000080000000000000000000000800100000000746573742e6f626a504b05060000000001000100360000002e0000000000").unwrap();
    [
        ("model.GLTF", json.to_vec(), "model/gltf+json"),
        ("model.glb", glb, "model/gltf-binary"),
        ("model.zip", zip, "application/zip"),
    ]
}
#[test]
fn model_containers() {
    for (name, bytes, mime) in model_samples() {
        assert_eq!(format(name, &bytes).unwrap(), (mime, 100 * MB));
        assert!(format(name, &bytes[..bytes.len() / 2]).is_err());
    }
    assert!(format("model.gltf", br#"{"name":"test"}"#).is_err());
    let [_, (_, mut glb, _), _] = model_samples();
    glb[16] = 0;
    assert!(format("model.glb", &glb).is_err());
    assert!(format("test.zip", b"PK\x03\x04").is_err());
}

// Identify containers only. Never resolve glTF resource URLs or unpack patient archives.
fn gltf(bytes: &[u8]) -> bool {
    #[derive(serde::Deserialize)]
    struct Document {
        asset: Asset,
    }
    #[derive(serde::Deserialize)]
    struct Asset {
        version: String,
    }
    serde_json::from_slice::<Document>(bytes).is_ok_and(|doc| doc.asset.version == "2.0")
}
fn le32(b: &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize)
}
fn glb(bytes: &[u8]) -> Option<()> {
    if !bytes.starts_with(b"glTF\x02\0\0\0") || le32(&bytes[8..])? != bytes.len() {
        return None;
    }
    let mut body = bytes.get(12..)?;
    let mut first = true;
    while !body.is_empty() {
        let size = le32(body)?;
        let kind = body.get(4..8)?;
        if !size.is_multiple_of(4) {
            return None;
        }
        let (chunk, remaining) = body[8..].split_at_checked(size)?;
        if first && (kind != b"JSON" || !gltf(chunk)) {
            return None;
        }
        if !first && kind == b"JSON" {
            return None;
        }
        first = false;
        body = remaining;
    }
    (!first).then_some(())
}
fn zip_directory(b: &[u8]) -> Option<()> {
    let start = b.len().saturating_sub(65535 + 22);
    let end = start + b[start..].windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let e = b.get(end..)?;
    let comment = u16::from_le_bytes(e.get(20..22)?.try_into().ok()?);
    if e.len() != 22 + usize::from(comment)
        || e[4..8] != [0; 4]
        || e[8..10] != e[10..12]
        || e[10..12] == [0; 2]
    {
        return None;
    }
    let offset = le32(&e[16..])?;
    let length = le32(&e[12..])?;
    if offset.checked_add(length)? != end
        || length < 46
        || !b.get(offset..)?.starts_with(b"PK\x01\x02")
    {
        return None;
    }
    Some(())
}
pub(super) fn format(name: &str, bytes: &[u8]) -> Result<(&'static str, usize)> {
    let ext = name
        .rsplit_once('.')
        .ok_or(Failure::Invalid)?
        .1
        .to_ascii_lowercase();
    let zip = bytes.starts_with(b"PK\x03\x04");
    let iso = bytes.get(4..8) == Some(b"ftyp");
    let (mime, limit) = match ext.as_str() {
        "pdf" if bytes.starts_with(b"%PDF-") => ("application/pdf", 50),
        "jpg" | "jpeg" if bytes.starts_with(b"\xff\xd8\xff") => ("image/jpeg", 15),
        "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => ("image/png", 15),
        "webp" if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => {
            ("image/webp", 15)
        }
        "gif" if bytes.starts_with(b"GIF89a") || bytes.starts_with(b"GIF87a") => ("image/gif", 15),
        "heic" if iso && matches!(bytes.get(8..12), Some(b"heic" | b"heix" | b"mif1")) => {
            ("image/heic", 15)
        }
        "mp4" if iso => ("video/mp4", 100),
        "mov" if iso => ("video/quicktime", 100),
        "gltf" if gltf(bytes) => ("model/gltf+json", 100),
        "glb" if glb(bytes).is_some() => ("model/gltf-binary", 100),
        "zip" if zip && zip_directory(bytes).is_some() => ("application/zip", 100),
        "3mf" if zip => ("model/3mf", 100),
        "stl"
            if bytes.starts_with(b"solid")
                || bytes.get(80..84).is_some_and(|v| {
                    84 + 50 * u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as u64
                        == bytes.len() as u64
                }) =>
        {
            ("model/stl", 100)
        }
        "obj"
            if std::str::from_utf8(bytes).is_ok_and(|s| s.lines().any(|l| l.starts_with("v "))) =>
        {
            ("model/obj", 100)
        }
        "ply" if bytes.starts_with(b"ply\n") || bytes.starts_with(b"ply\r\n") => ("model/ply", 100),
        "docx" | "xlsx" | "pptx" if zip => ("application/octet-stream", 25),
        "doc" | "xls" | "ppt" if bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") => {
            ("application/octet-stream", 25)
        }
        _ => return Err(Failure::Invalid),
    };
    Ok((mime, limit * MB))
}

struct Upload {
    fields: HashMap<String, String>,
    name: String,
    bytes: Vec<u8>,
}
async fn parse(mut form: Multipart) -> Result<Upload> {
    let mut fields = HashMap::new();
    let mut bytes = Vec::new();
    let mut name = String::new();
    while let Some(mut field) = form.next_field().await.map_err(|_| Failure::Invalid)? {
        let key = field.name().ok_or(Failure::Invalid)?.to_owned();
        let file = key == "file";
        if file {
            if !name.is_empty() {
                return Err(Failure::Invalid);
            }
            name = field.file_name().ok_or(Failure::Invalid)?.to_owned();
            if name.is_empty()
                || name.len() > 255
                || name.contains(['/', '\\'])
                || name.chars().any(char::is_control)
            {
                return Err(Failure::Invalid);
            }
        } else if !matches!(key.as_str(), "id" | "title" | "category" | "patient")
            || fields.contains_key(&key)
        {
            return Err(Failure::Invalid);
        }
        let mut value = Vec::new();
        while let Some(chunk) = field.chunk().await.map_err(|_| Failure::Invalid)? {
            let target = if file { &mut bytes } else { &mut value };
            if target.len() + chunk.len()
                > if file {
                    super::MAX_BYTES as usize
                } else {
                    1024
                }
            {
                return Err(Failure::Invalid);
            }
            target.extend_from_slice(&chunk);
        }
        if !file {
            fields.insert(key, String::from_utf8(value).map_err(|_| Failure::Invalid)?);
        }
    }
    Ok(Upload {
        fields,
        name,
        bytes,
    })
}

pub async fn upload(
    State(pool): State<Pool>,
    headers: HeaderMap,
    form: Multipart,
) -> Result<Redirect> {
    let db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    if !actor.schedule() {
        return Err(Failure::Forbidden);
    }
    drop(db);
    let _permit = UPLOADS.try_acquire().map_err(|_| Failure::Busy)?;
    let Upload {
        fields,
        name,
        bytes,
    } = tokio::time::timeout(Duration::from_secs(120), parse(form))
        .await
        .map_err(|_| Failure::Busy)??;
    let get = |k: &str| fields.get(k).map_or("", |s| s.trim());
    let (patient, title, category, id) = (get("patient"), get("title"), get("category"), get("id"));
    if !valid_id(patient)
        || !valid_id(&actor.org)
        || id.len() != 64
        || !id.bytes().all(|c| c.is_ascii_hexdigit())
        || title.is_empty()
        || title.chars().count() > 180
        || title.chars().any(char::is_control)
        || !CATEGORIES.iter().any(|(k, _)| *k == category)
    {
        return Err(Failure::Invalid);
    }
    let (name, bytes, mime, max) = tokio::task::spawn_blocking(move || {
        let (mime, max) = format(&name, &bytes)?;
        Ok::<_, Failure>((name, bytes, mime, max))
    })
    .await
    .map_err(|_| Failure::Busy)??;
    if bytes.is_empty() || bytes.len() > max {
        return Err(Failure::Invalid);
    }
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() || a.clinic != actor.clinic || a.user != actor.user || a.org != actor.org {
        return Err(Failure::Forbidden);
    }
    let tx = db.transaction().await?;
    if tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR SHARE"#,&[&patient,&a.org,&a.clinic]).await?.is_none(){return Err(Failure::Forbidden)}
    if !super::configured() {
        return Err(Failure::Database);
    }
    let key = format!("patient-files/{}/{patient}/{id}-original.bin", a.org);
    let size = bytes.len() as i32;
    let (bytes, digest) = tokio::task::spawn_blocking(move || {
        let hash = hex::encode(Sha256::digest(&bytes));
        (bytes, hash)
    })
    .await
    .map_err(|_| Failure::Busy)?;
    if tx.execute(r#"INSERT INTO "PatientFile"(id,"organizationId","clinicId","patientId","uploadedById",category,title,"fileName","mimeType",url,"sizeBytes","sourceType","storageProvider","storageKey","checksumSha256","virusScanStatus","updatedAt")
 VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'LOCAL_UPLOAD','local',$12,$13,'NOT_SCANNED',now()) ON CONFLICT DO NOTHING"#,
 &[&id,&a.org,&a.clinic,&patient,&a.user,&category,&title,&name,&mime,&format!("/patient-files/{id}"),&size,&key,&digest]).await?!=1{return Err(Failure::Stale)}
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId") VALUES($1,$2,$3,'patient_file.uploaded','PatientFile',$4)"#,&[&auth::id()?,&a.org,&a.user,&id]).await?;
    store(key, bytes).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/journey?patient={patient}")))
}

#[cfg(target_os = "linux")]
pub(super) async fn store(key: String, bytes: Vec<u8>) -> Result<()> {
    let root =
        std::path::PathBuf::from(std::env::var_os("CD_PRIVATE_ROOT").ok_or(Failure::Database)?);
    tokio::task::spawn_blocking(move || super::local::write(&root, &key, &bytes))
        .await
        .map_err(|_| Failure::Busy)?
        .ok_or(Failure::Database)
}
#[cfg(not(target_os = "linux"))]
pub(super) async fn store(_: String, _: Vec<u8>) -> Result<()> {
    Err(Failure::Database)
}
