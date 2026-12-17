use super::*;
use crate::{Redirect, accounts};
use axum::extract::{Multipart, Query};
use image::{ImageDecoder, ImageFormat, ImageReader};
use sha2::{Digest, Sha256};
use std::io::Cursor;

#[test]
fn shrinks_without_enlargement() {
    for (w, h, expected) in [(960, 480, (480, 240)), (20, 40, (20, 40))] {
        let mut original = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(w, h)
            .write_to(&mut original, ImageFormat::Png)
            .unwrap();
        let (mime, preview) = thumbnail(original.get_ref()).unwrap();
        assert_eq!(mime, "image/png");
        assert_eq!(
            ImageReader::with_format(Cursor::new(preview), ImageFormat::Png)
                .into_dimensions()
                .unwrap(),
            expected
        );
    }
}

const MAX: usize = 5 * 1024 * 1024;
static DECODERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
fn thumbnail(bytes: &[u8]) -> Option<(&'static str, Vec<u8>)> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mime = match reader.format()? {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        ImageFormat::Gif => "image/gif",
        ImageFormat::WebP => "image/webp",
        _ => return None,
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(160_000_000);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if !(1..=40_000_000).contains(&w.checked_mul(h)?) || decoder.total_bytes() > 160_000_000 {
        return None;
    }
    let orientation = decoder.orientation().ok()?;
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    let img = if w > 480 || h > 480 {
        img.thumbnail(480, 480)
    } else {
        img
    };
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png).ok()?;
    Some((mime, buf.into_inner()))
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
    mut form: Multipart,
) -> Result<Response> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    accounts::assignable(&a)?;
    drop(db);
    if !valid_id(&id) || !valid_id(&a.org) {
        return Err(Failure::Invalid);
    }
    let permit = DECODERS.try_acquire().map_err(|_| Failure::Busy)?;
    let (version, bytes) = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        let mut version = None;
        let mut bytes = None;
        while let Some(field) = form.next_field().await.map_err(|_| Failure::Invalid)? {
            match field.name() {
                Some("version") if version.is_none() => {
                    version = Some(field.text().await.map_err(|_| Failure::Invalid)?)
                }
                Some("file") if bytes.is_none() => {
                    bytes = Some(field.bytes().await.map_err(|_| Failure::Invalid)?)
                }
                _ => return Err(Failure::Invalid),
            }
        }
        let version = version.filter(|v| v.len() <= 64).ok_or(Failure::Invalid)?;
        let bytes = bytes
            .filter(|b| (1..=MAX).contains(&b.len()))
            .ok_or(Failure::Invalid)?;
        Ok::<_, Failure>((version, bytes))
    })
    .await
    .map_err(|_| Failure::Busy)??;
    let (original, mime, thumb) = tokio::task::spawn_blocking(move || {
        let _guard = permit;
        let (mime, thumb) = thumbnail(&bytes)?;
        Some((bytes.to_vec(), mime, thumb))
    })
    .await
    .map_err(|_| Failure::Busy)?
    .ok_or(Failure::Invalid)?;
    if !configured() {
        return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response());
    }
    let mut db = pool.get().await?;
    let tx = db.transaction().await?;
    tx.query_one(r#"SELECT id FROM "User" WHERE id=$1 FOR SHARE"#, &[&a.user])
        .await?;
    let current = auth::actor(&tx, &headers).await?;
    if current.user != a.user || current.org != a.org || current.clinic != a.clinic {
        return Err(Failure::Forbidden);
    }
    let roles = accounts::assignable(&current)?;
    let sql = format!(
        r#"SELECT u.email {} AND u.active AND u.id=$5 FOR UPDATE OF u"#,
        accounts::TARGET
    );
    let row = tx
        .query_opt(&sql, &[&a.org, &a.clinic, &a.user, &roles, &id])
        .await?
        .ok_or(Failure::Forbidden)?;
    if accounts::protected(row.get(0)) {
        return Err(Failure::Forbidden);
    }
    let ext = raster(Some(mime)).ok_or(Failure::Invalid)?;
    let prefix = format!("staff-profile/{}/{id}/{id}-{}", a.org, auth::id()?);
    let key = format!("{prefix}-{}.{ext}", hex::encode(Sha256::digest(&original)));
    let small = format!(
        "{prefix}-{}-thumbnail.png",
        hex::encode(Sha256::digest(&thumb))
    );
    if tx.execute(r#"UPDATE "StaffProfile" SET "avatarFileName"=$5,"avatarMimeType"=$6,"avatarSizeBytes"=$7,
"avatarStorageProvider"='local',"avatarStorageKey"=$8,"avatarThumbnailMimeType"='image/png',
"avatarThumbnailStorageKey"=$9,"updatedAt"=clock_timestamp()
WHERE "organizationId"=$1 AND "clinicId"=$2 AND "userId"=$3 AND active AND "updatedAt"::text=$4"#,
&[&a.org,&a.clinic,&id,&version,&format!("avatar.{ext}"),&mime,&(original.len() as i32),&key,&small]).await?!=1{return Err(Failure::Stale)}
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
VALUES($1,$2,$3,'staff.avatar','User',$4,jsonb_build_object('clinicId',$5::text))"#,&[&auth::id()?,&a.org,&a.user,&id,&a.clinic]).await?;
    intake::store(key, original).await?;
    intake::store(small, thumb).await?;
    tx.commit().await?;
    Ok(Redirect::to("/settings/accounts").into_response())
}

#[derive(serde::Deserialize)]
pub struct Options {
    variant: Option<String>,
}
pub async fn show(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(opts): Query<Options>,
) -> Result<Response> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !valid_id(&id) || !valid_id(&a.org) {
        return Err(Failure::Forbidden);
    }
    let row=db.query_opt(r#"SELECT p."avatarStorageKey",p."avatarMimeType",p."avatarSizeBytes",p."avatarThumbnailStorageKey",p."avatarThumbnailMimeType"
FROM "StaffProfile" p JOIN "User" u ON u.id=p."userId" AND u."organizationId"=$1 AND u.active
JOIN "UserClinic" m ON m."userId"=u.id AND m."clinicId"=$2
WHERE p."organizationId"=$1 AND p."userId"=$3 AND p.active AND p."avatarStorageProvider"='local'"#,&[&a.org,&a.clinic,&id]).await?.ok_or(Failure::Forbidden)?;
    let small =
        opts.variant.as_deref() == Some("thumbnail") && row.get::<_, Option<&str>>(3).is_some();
    let idx = if small { 3 } else { 0 };
    let key = row.get::<_, Option<&str>>(idx).ok_or(Failure::Forbidden)?;
    let mime = row
        .get::<_, Option<&str>>(idx + 1)
        .ok_or(Failure::Forbidden)?;
    let ext = raster(Some(mime)).ok_or(Failure::Forbidden)?;
    let name = key
        .strip_prefix(&format!("staff-profile/{}/{id}/{id}-", a.org))
        .ok_or(Failure::Forbidden)?;
    let (stem, suffix) = name.rsplit_once('.').ok_or(Failure::Forbidden)?;
    if !valid_id(stem)
        || !(suffix.eq_ignore_ascii_case(ext)
            || ext == "jpg" && suffix.eq_ignore_ascii_case("jpeg"))
    {
        return Err(Failure::Forbidden);
    }
    let bytes = load(key.to_owned()).await.ok_or(Failure::Forbidden)?;
    if !small && row.get::<_, Option<i32>>(2) != Some(bytes.len() as i32) {
        return Err(Failure::Forbidden);
    }
    let stem = stem.strip_suffix("-thumbnail").unwrap_or(stem);
    if let Some((_, hash)) = stem.rsplit_once('-')
        && hash.len() == 64
        && hex::encode(Sha256::digest(&bytes)) != hash
    {
        return Err(Failure::Forbidden);
    }
    if intake::format(&format!("avatar.{ext}"), &bytes)?.0 != mime {
        return Err(Failure::Forbidden);
    }
    Ok((
        [
            ("content-type", mime),
            ("content-disposition", "inline"),
            ("cross-origin-resource-policy", "same-origin"),
        ],
        bytes,
    )
        .into_response())
}
#[cfg(target_os = "linux")]
async fn load(key: String) -> Option<Vec<u8>> {
    let root = std::path::PathBuf::from(std::env::var_os("CD_PRIVATE_ROOT")?);
    tokio::task::spawn_blocking(move || super::local::bounded(&root, &key, MAX))
        .await
        .ok()?
}
#[cfg(not(target_os = "linux"))]
async fn load(_: String) -> Option<Vec<u8>> {
    None
}
