use crate::language::text as t;
use crate::{
    Failure, HeaderMap, IntoResponse, Markup, Pool, Response, Result, State, StatusCode, auth, html,
};
use axum::extract::Path;
pub mod avatar;
mod intake;
#[cfg(test)]
pub(crate) use intake::model_samples;
mod mesh;
pub use mesh::model;
enum Variant {
    Original,
    Preview,
    Mesh,
}
pub async fn geometry(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    serve(pool, headers, id, Variant::Mesh).await
}
pub use intake::{review, upload};
use tokio_postgres::Client;
const MAX_BYTES: i32 = 100 * 1024 * 1024;
pub(crate) fn private_storage_ready() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("CD_PRIVATE_ROOT")
            .is_some_and(|root| local::root_dir(std::path::Path::new(&root)).is_some())
    }
    #[cfg(not(target_os = "linux"))]
    false
}

pub(crate) fn configured() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("CD_PRIVATE_ROOT").is_some()
}

pub async fn panel(db: &Client, a: &auth::Actor, patient: &str, page: u32) -> Result<Markup> {
    let files=db.query(r#"SELECT id,title,"virusScanStatus"='CLEAN',"storageProvider"='local',
        to_char("createdAt"+interval '7 hours','DD/MM/YYYY'),xmin::text,"virusScanStatus",
        coalesce(to_char("retentionUntil"+interval '7 hours','YYYY-MM-DD'),''),"checksumSha256",coalesce("retentionUntil"<=now(),false),"mimeType"
        FROM "PatientFile" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3
          AND ($4 OR "retentionUntil" IS NULL OR "retentionUntil">now()) ORDER BY "createdAt" DESC,id LIMIT 101 OFFSET $5"#,&[&a.org,&a.clinic,&patient,&a.manages(),&(i64::from(page)*100)]).await?;
    Ok(html! {
        details.panel id="patient-files" open[page>0]{
            summary{(t("Tệp bệnh nhân"))}
            @if a.schedule()&&configured(){(intake::form(patient)?)}
            @if files.is_empty(){p{(t("Chưa có tệp."))}}
            @for r in files.iter().take(100){
                div.note{
                    b{(r.get::<_,&str>(1))} small{(r.get::<_,&str>(4))}
                    @if a.manages()&&r.get::<_,Option<bool>>(3)==Some(true){(intake::controls(patient,r))}
                    @if r.get::<_,bool>(9){small{(t("Đã hết hạn lưu trữ"))}}
                    @else if !a.clinical()||!r.get::<_,bool>(2){small{(t("Chưa được phép tải"))}}
                    @else if configured()&&r.get::<_,Option<bool>>(3)==Some(true)&&valid_id(r.get(0)){
                        (links(r.get(0),r.get(10)))
                    }@else{small{(t("Tệp không có sẵn trên máy chủ"))}}
                }
            }
            @if page>0 || files.len()>100{
                form.pager method="get" action="/journey#patient-files"{
                    input type="hidden" name="patient" value=(patient);
                    @if page>0{button name="files" value=(page-1){(t("Mới hơn"))}}
                    @if files.len()>100{button name="files" value=(page+1){(t("Cũ hơn"))}}
                }
            }
        }
    })
}
fn links(id: &str, mime: Option<&str>) -> Markup {
    if !configured() || !valid_id(id) {
        return html! {};
    }
    html! {
    div.pager{
        @if mesh::supported(mime){
            a href=(format!("/patient-files/{id}/model")){(t("Xem 3D"))}
        }
        @if raster(mime).is_some(){
            a href=(format!("/patient-files/{id}/preview")) target="_blank" rel="noopener noreferrer"{(t("Xem ảnh"))}
        }
        a href=(format!("/patient-files/{id}")){(t("Tải bản gốc"))}
    }}
}
pub(crate) fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn valid_key(key: &str, org: &str, patient: &str, id: &str) -> bool {
    let Some(name) = key.strip_prefix(&format!("patient-files/{org}/{patient}/{id}-")) else {
        return false;
    };
    valid_id(org)
        && valid_id(patient)
        && valid_id(id)
        && !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}

pub async fn download(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    serve(pool, headers, id, Variant::Original).await
}
pub async fn preview(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    serve(pool, headers, id, Variant::Preview).await
}

fn raster(mime: Option<&str>) -> Option<&'static str> {
    match mime? {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        _ => None,
    }
}

async fn serve(pool: Pool, headers: HeaderMap, id: String, variant: Variant) -> Result<Response> {
    let preview = matches!(variant, Variant::Preview);
    let geometry = matches!(variant, Variant::Mesh);
    let mut db = pool.get().await?;
    let a = auth::identity(&db, &headers).await?;
    let staff = a.clinical();
    if !valid_id(&id)
        || ((preview || geometry) && !staff)
        || (!staff && !a.roles.iter().any(|r| r == "PATIENT"))
    {
        return Err(Failure::Forbidden);
    }
    let tx = db.transaction().await?;
    let lookup = r#"SELECT f."patientId",f."virusScanStatus",f."storageKey",f."checksumSha256",f."sizeBytes",f."mimeType"
        FROM "PatientFile" f JOIN "Patient" p ON p.id=f."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
        WHERE f."organizationId"=$1 AND f."clinicId"=$2 AND f.id=$3 AND ($4 OR p."portalUserId"=$5)
          AND f."storageProvider"='local' AND (f."retentionUntil" IS NULL OR f."retentionUntil">clock_timestamp())"#;
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] =
        &[&a.org, &a.clinic, &id, &staff, &a.user];
    let r = tx
        .query_opt(lookup, args)
        .await?
        .ok_or(Failure::Forbidden)?;
    let patient = r.get::<_, &str>(0);
    let status = r.get::<_, &str>(1);
    let key = r.get::<_, Option<&str>>(2).unwrap_or_default();
    let digest = r.get::<_, Option<&str>>(3).unwrap_or_default();
    let size = r.get::<_, Option<i32>>(4).unwrap_or_default();
    let mime = r.get::<_, Option<&str>>(5);
    let image = raster(mime);
    let result = if status != "CLEAN"
        || !valid_key(key, &a.org, patient, &id)
        || digest.len() != 64
        || !(1..=MAX_BYTES).contains(&size)
    {
        Err(StatusCode::LOCKED)
    } else if geometry && !mesh::supported(mime)
        || preview && (image.is_none() || size > 15 * 1024 * 1024)
    {
        Err(StatusCode::UNSUPPORTED_MEDIA_TYPE)
    } else if !configured() {
        Err(StatusCode::SERVICE_UNAVAILABLE)
    } else {
        let load = read(key.to_owned(), size as usize, digest.to_owned());
        if geometry {
            static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
            match LIMIT.try_acquire() {
                Ok(permit) => match load.await {
                    Some(data) => {
                        let stl = mime == Some("model/stl");
                        tokio::task::spawn_blocking(move || {
                            let _permit = permit;
                            mesh::decode(&data, stl)
                        })
                        .await
                        .unwrap_or_default()
                        .ok_or(StatusCode::UNSUPPORTED_MEDIA_TYPE)
                    }
                    None => Err(StatusCode::SERVICE_UNAVAILABLE),
                },
                Err(_) => Err(StatusCode::TOO_MANY_REQUESTS),
            }
        } else {
            load.await.ok_or(StatusCode::SERVICE_UNAVAILABLE)
        }
    };
    let current = tx.query_opt(lookup, args).await?.is_some_and(|now| {
        [0, 1, 2, 3, 5]
            .iter()
            .all(|&i| now.get::<_, Option<&str>>(i) == r.get::<_, Option<&str>>(i))
            && now.get::<_, Option<i32>>(4) == r.get::<_, Option<i32>>(4)
    });
    let result = if current {
        result
    } else {
        Err(StatusCode::FORBIDDEN)
    };
    let result = result.and_then(|bytes| {
        if preview {
            let ext = image.ok_or(StatusCode::UNSUPPORTED_MEDIA_TYPE)?;
            let (kind, limit) = intake::format(&format!("preview.{ext}"), &bytes)
                .map_err(|_| StatusCode::UNSUPPORTED_MEDIA_TYPE)?;
            if Some(kind) != mime || bytes.len() > limit {
                return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
            }
        }
        Ok(bytes)
    });
    let event = if result.is_ok() {
        "patient_file.viewed"
    } else {
        "patient_file.blocked"
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,$4,'PatientFile',$5,jsonb_build_object('patientId',$6::text,'clinicId',$7::text,'virusScanStatus',$8::text,'variant',$9::text))"#,
        &[&auth::id()?,&a.org,&a.user,&event,&id,&patient,&a.clinic,&status,&if geometry{"mesh"}else if preview{"preview"}else{"original"}]).await?;
    tx.commit().await?;
    let bytes = match result {
        Ok(bytes) => bytes,
        Err(status) => return Ok(status.into_response()),
    };
    if preview {
        return Ok((
            [
                ("content-type", mime.ok_or(Failure::Invalid)?),
                ("content-disposition", "inline"),
                ("cross-origin-resource-policy", "same-origin"),
            ],
            bytes,
        )
            .into_response());
    }
    if geometry {
        return Ok((
            [
                ("content-type", "application/octet-stream"),
                ("cross-origin-resource-policy", "same-origin"),
            ],
            bytes,
        )
            .into_response());
    }
    let extension = match mime {
        Some("application/pdf") => "pdf",
        Some("model/stl") => "stl",
        Some("model/ply") => "ply",
        Some("model/3mf") => "3mf",
        Some("model/gltf+json") => "gltf",
        Some("model/gltf-binary") => "glb",
        Some("application/zip") => "zip",
        Some("video/quicktime") => "mov",
        Some("model/obj") => "obj",
        Some("image/heic") => "heic",
        Some("video/mp4") => "mp4",
        _ => image.unwrap_or("bin"),
    };
    Ok((
        [
            ("content-type", "application/octet-stream"),
            (
                "content-disposition",
                &format!("attachment; filename=\"patient-file.{extension}\""),
            ),
        ],
        bytes,
    )
        .into_response())
}
async fn read(key: String, size: usize, digest: String) -> Option<Vec<u8>> {
    #[cfg(target_os = "linux")]
    {
        let root = std::path::PathBuf::from(std::env::var_os("CD_PRIVATE_ROOT")?);
        tokio::task::spawn_blocking(move || local::verified(&root, &key, size, &digest))
            .await
            .ok()?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (key, size, digest);
        None
    }
}

#[cfg(target_os = "linux")]
mod local {
    use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
    use sha2::{Digest, Sha256};
    use std::{fs::File, io::Read, os::unix::fs::MetadataExt, path::Path};
    #[test]
    fn durable_paths() {
        let patient = "patient-files/o/p/id-original.bin";
        let staff = "staff-profile/o/s/s-avatar.png";
        assert_eq!(volume_path(patient, true), "o/p/id-original.bin");
        assert_eq!(volume_path(patient, false), patient);
        assert_eq!(volume_path(staff, true), staff);
    }
    fn volume_path(key: &str, production: bool) -> &str {
        if production {
            key.strip_prefix("patient-files/").unwrap_or(key)
        } else {
            key
        }
    }
    fn storage_path(key: &str) -> &str {
        volume_path(
            key,
            std::env::var("CD_DEPLOYMENT").as_deref() == Ok("production"),
        )
    }
    pub(super) fn root_dir(root: &Path) -> Option<File> {
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK;
        if !root.is_absolute() {
            return None;
        }
        let dir = File::from(
            openat2(
                CWD,
                root,
                flags | OFlags::DIRECTORY,
                Mode::empty(),
                ResolveFlags::NO_SYMLINKS,
            )
            .ok()?,
        );
        let owner = rustix::process::geteuid().as_raw();
        let d = dir.metadata().ok()?;
        if d.uid() != owner || d.mode() & 0o7777 != 0o700 {
            return None;
        }
        Some(dir)
    }

    pub fn write(root: &Path, key: &str, data: &[u8]) -> Option<()> {
        use rustix::fs::{AtFlags, mkdirat, unlinkat};
        use std::io::Write;
        let mut dir = root_dir(root)?;
        let resolve = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV;
        let (path, name) = storage_path(key).rsplit_once('/')?;
        if name.is_empty() || matches!(name, "." | "..") {
            return None;
        }
        for part in path.split('/') {
            if !super::valid_id(part) {
                return None;
            }
            match mkdirat(&dir, part, Mode::from_raw_mode(0o700)) {
                Ok(()) => dir.sync_all().ok()?,
                Err(rustix::io::Errno::EXIST) => (),
                Err(_) => return None,
            }
            dir = File::from(
                openat2(
                    &dir,
                    part,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                    Mode::empty(),
                    resolve,
                )
                .ok()?,
            );
            let m = dir.metadata().ok()?;
            if m.uid() != rustix::process::geteuid().as_raw() || m.mode() & 0o7777 != 0o700 {
                return None;
            }
        }
        let mut file = File::from(
            openat2(
                &dir,
                name,
                OFlags::WRONLY | OFlags::CLOEXEC | OFlags::CREATE | OFlags::EXCL,
                Mode::from_raw_mode(0o600),
                resolve,
            )
            .ok()?,
        );
        if file
            .write_all(data)
            .and_then(|()| file.sync_all())
            .and_then(|()| dir.sync_all())
            .is_err()
        {
            let _ = unlinkat(&dir, name, AtFlags::empty());
            return None;
        }
        Some(())
    }
    pub fn verified(root: &Path, key: &str, size: usize, digest: &str) -> Option<Vec<u8>> {
        let data = bounded(root, key, size)?;
        (data.len() == size && hex::encode(Sha256::digest(&data)) == digest).then_some(data)
    }
    pub fn bounded(root: &Path, key: &str, size: usize) -> Option<Vec<u8>> {
        let dir = root_dir(root)?;
        let owner = rustix::process::geteuid().as_raw();
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK;
        let file = File::from(
            openat2(
                &dir,
                storage_path(key),
                flags,
                Mode::empty(),
                ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
            )
            .ok()?,
        );
        let m = file.metadata().ok()?;
        if !m.is_file()
            || m.nlink() != 1
            || m.uid() != owner
            || m.mode() & 0o7777 != 0o600
            || m.len() > size as u64
        {
            return None;
        }
        let mut data = Vec::with_capacity(m.len() as usize);
        file.take(size as u64 + 1).read_to_end(&mut data).ok()?;
        (data.len() as u64 == m.len()).then_some(data)
    }
    #[test]
    fn rejects_aliases_and_corruption() {
        use std::{
            fs,
            os::unix::fs::{PermissionsExt, symlink},
        };
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("test");
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let key = "patient-files/o/p/new-original.bin";
        assert!(write(root.path(), key, b"abc").is_some());
        assert!(write(root.path(), key, b"changed").is_none());
        assert_eq!(fs::read(root.path().join(key)).unwrap(), b"abc");
        symlink("patient-files", root.path().join("alias-dir")).unwrap();
        assert!(write(root.path(), "alias-dir/file", b"abc").is_none());
        fs::write(&path, b"abc").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let hash = hex::encode(Sha256::digest(b"abc"));
        assert!(verified(root.path(), "test", 3, &hash).is_some());
        symlink("test", root.path().join("alias")).unwrap();
        assert!(verified(root.path(), "alias", 3, &hash).is_none());
        fs::write(&path, b"bad").unwrap();
        assert!(verified(root.path(), "test", 3, &hash).is_none());
    }
}
#[test]
fn binds_object_to_patient_and_file() {
    assert!(valid_key("patient-files/o/p/a-data.jpg", "o", "p", "a"));
    for key in [
        "patient-files/o/p/a-../other",
        "patient-files/o/q/a-doc",
        "patient-files/o/p/b-doc",
        "patient-files/t/p/a-doc",
    ] {
        assert!(!valid_key(key, "o", "p", "a"))
    }
}
