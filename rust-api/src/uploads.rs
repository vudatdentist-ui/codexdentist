//! Files people attach: reading them from a submitted form, checking what they really
//! are, and keeping them in private storage together with the record they belong to.

use crate::AppState;
use crate::db::{generate_id, to_utc_primitive};
use crate::durable_storage::storage_problem;
use crate::error::{ApiError, ApiResult};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{FromRequest, Multipart, Request};
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path as FsPath, PathBuf};
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use tokio_postgres::Transaction;

/// The most files one form can carry.
pub const MAX_FILES_PER_FORM: usize = 10;
const MAX_FORM_FIELDS_BYTES: usize = 2 * 1024 * 1024;

const MB: usize = 1024 * 1024;
const LIMIT_IMAGE_BYTES: usize = 15 * MB;
const LIMIT_DOCUMENT_BYTES: usize = 25 * MB;
const LIMIT_PDF_BYTES: usize = 50 * MB;
const LIMIT_MODEL3D_BYTES: usize = 100 * MB;
const LIMIT_VIDEO_BYTES: usize = 100 * MB;

/// One attached file whose type, size and content have been checked.
#[derive(Debug)]
pub struct UploadedFile {
    pub name: String,
    pub mime_type: String,
    pub kind: PatientFileKind,
    pub bytes: Vec<u8>,
}

impl UploadedFile {
    pub fn checked(name: &str, mime_type: Option<&str>, bytes: Vec<u8>) -> ApiResult<Self> {
        let name = sanitize_file_name(name);
        let mime_type = mime_type
            .filter(|mime| !mime.trim().is_empty())
            .unwrap_or("application/octet-stream")
            .to_lowercase();
        let kind = classify_patient_file(&name, &mime_type).ok_or(ApiError::UnsupportedFile)?;
        if bytes.len() > kind.max_bytes() {
            return Err(ApiError::FileTooLarge);
        }
        validate_upload_content(&bytes, kind, &name, &mime_type)
            .map_err(|_| ApiError::UnsupportedFile)?;
        Ok(Self {
            name,
            mime_type,
            kind,
            bytes,
        })
    }

    /// Refuses anything that is not a picture of at most `max_bytes`.
    pub fn require_image(&self, max_bytes: usize) -> ApiResult<()> {
        if self.kind != PatientFileKind::Image {
            return Err(ApiError::UnsupportedFile);
        }
        if self.bytes.len() > max_bytes {
            return Err(ApiError::FileTooLarge);
        }
        Ok(())
    }
}

/// A submitted form: plain JSON, or `multipart/form-data` with the same JSON in a
/// `payload` part followed by the attached files. Actions that take plain `Json`
/// refuse the second form, so a file can never be dropped without anyone noticing.
#[derive(Debug)]
pub struct Submission<T> {
    pub data: T,
    pub files: Vec<UploadedFile>,
}

impl<T: DeserializeOwned + Send> FromRequest<AppState> for Submission<T> {
    // Fields that do not parse are refused exactly as they are for plain `Json`.
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let is_form = request
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("multipart/form-data"));
        if !is_form {
            let body = axum::body::to_bytes(request.into_body(), MAX_FORM_FIELDS_BYTES)
                .await
                .map_err(|_| unreadable())?;
            return Ok(Self {
                data: parse_fields(&body)?,
                files: Vec::new(),
            });
        }

        let mut form = Multipart::from_request(request, state)
            .await
            .map_err(|_| malformed())?;
        let mut data = None;
        let mut files = Vec::new();
        while let Some(field) = form.next_field().await.map_err(|_| malformed())? {
            if field.name() == Some("payload") {
                let bytes = field.bytes().await.map_err(|_| unreadable())?;
                data = Some(parse_fields(&bytes).map_err(IntoResponse::into_response)?);
                continue;
            }
            let name = field.file_name().unwrap_or_default().to_owned();
            let mime_type = field.content_type().map(str::to_owned);
            let bytes = field
                .bytes()
                .await
                .map_err(|_| ApiError::FileTooLarge.into_response())?
                .to_vec();
            if files.len() == MAX_FILES_PER_FORM {
                return Err(
                    ApiError::BadRequest("At most 10 files can be attached.").into_response()
                );
            }
            files.push(
                UploadedFile::checked(&name, mime_type.as_deref(), bytes)
                    .map_err(IntoResponse::into_response)?,
            );
        }
        Ok(Self {
            data: data.ok_or_else(malformed)?,
            files,
        })
    }
}

fn unreadable() -> Response {
    ApiError::BadRequest("The request body could not be read.").into_response()
}

fn malformed() -> Response {
    ApiError::BadRequest("Malformed multipart upload payload.").into_response()
}

fn parse_fields<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Response> {
    if bytes.len() > MAX_FORM_FIELDS_BYTES {
        return Err(ApiError::BadRequest("The form fields are too long.").into_response());
    }
    let Json(data) = Json::from_bytes(bytes).map_err(IntoResponse::into_response)?;
    Ok(data)
}

/// Sample workspaces are public, so nothing can be uploaded into them.
pub async fn ensure_uploads_allowed(
    db: &impl deadpool_postgres::GenericClient,
    auth: &AuthContext,
) -> ApiResult<()> {
    let row = db
        .query_opt(
            r#"SELECT "isDemo" FROM "Organization" WHERE "id" = $1"#,
            &[&auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let is_demo: bool = row.get("isDemo");
    if auth.session.is_demo || is_demo {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

pub fn storage_root(state: &AppState) -> ApiResult<PathBuf> {
    if let Some(problem) = storage_problem(&state.config) {
        eprintln!("private_storage_unavailable reason={problem}");
        return Err(ApiError::ServiceUnavailable);
    }
    state
        .config
        .patient_file_storage_dir
        .clone()
        .ok_or(ApiError::ServiceUnavailable)
}

async fn write_object(root: &FsPath, key: &str, bytes: Vec<u8>) -> ApiResult<()> {
    let (root, key) = (root.to_owned(), key.to_owned());
    tokio::task::spawn_blocking(move || write_private_local_file(&root, &key, &bytes).map(|_| ()))
        .await
        .map_err(|err| ApiError::from_internal("patient_file_write_join", err))?
}

fn size_bytes(file: &UploadedFile) -> ApiResult<i32> {
    i32::try_from(file.bytes.len()).map_err(|_| ApiError::FileTooLarge)
}

/// Where a stored file belongs: `namespace/organization/owner/file`.
fn storage_key(namespace: &str, organization_id: &str, owner_id: &str, file: &str) -> String {
    let organization = sanitize_path_segment(organization_id);
    let owner = sanitize_path_segment(owner_id);
    format!("{namespace}/{organization}/{owner}/{file}")
}

// ============================================================================
// Files that belong to a single record: avatars, receipts, learning material
// ============================================================================

/// A stored file. It is deleted again unless `keep` is called, which must happen
/// right before the transaction that records its key is committed.
#[derive(Debug)]
pub struct StoredFile {
    root: PathBuf,
    kept: bool,
    pub storage_key: String,
    pub file_name: String,
    pub mime_type: String,
    pub kind: PatientFileKind,
    pub size_bytes: i32,
    pub checksum_sha256: String,
}

impl StoredFile {
    pub async fn write(
        root: &FsPath,
        namespace: &str,
        organization_id: &str,
        owner_id: &str,
        file: UploadedFile,
    ) -> ApiResult<Self> {
        let extension = extension_for(&file.name, &file.mime_type);
        let object = format!("{}{extension}", generate_id("file_")?);
        let stored = Self {
            root: root.to_owned(),
            kept: false,
            storage_key: storage_key(namespace, organization_id, owner_id, &object),
            size_bytes: size_bytes(&file)?,
            checksum_sha256: compute_sha256_hex(&file.bytes),
            file_name: file.name,
            mime_type: file.mime_type,
            kind: file.kind,
        };
        write_object(root, &stored.storage_key, file.bytes).await?;
        Ok(stored)
    }

    pub fn keep(&mut self) {
        self.kept = true;
    }
}

impl Drop for StoredFile {
    fn drop(&mut self) {
        if !self.kept {
            let _ = delete_private_local_file(&self.root, &self.storage_key);
        }
    }
}

// ============================================================================
// Patient files: a durable stage exists before the first byte is written
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct PatientFileOwner<'a> {
    pub organization_id: &'a str,
    pub clinic_id: &'a str,
    pub patient_id: &'a str,
    pub uploaded_by_id: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub struct PatientFileDetails<'a> {
    pub category: &'a str,
    pub title: &'a str,
    pub notes: Option<&'a str>,
}

#[derive(Debug)]
pub struct StagedPatientFile {
    pub stage_id: String,
    pub file_id: String,
    pub storage_key: String,
    pub file_name: String,
    pub mime_type: String,
    pub size_bytes: i32,
    pub checksum_sha256: String,
}

impl StagedPatientFile {
    pub fn url(&self) -> String {
        format!("/patient-files/{}", self.file_id)
    }
}

/// Commits a discoverable stage before any byte reaches disk. If this process dies
/// between the write and the commit of the record, cleanup finds the object.
pub async fn stage_patient_file(
    db: &deadpool_postgres::Object,
    root: &FsPath,
    owner: PatientFileOwner<'_>,
    file: UploadedFile,
) -> ApiResult<StagedPatientFile> {
    let file_id = generate_id("pfile_")?;
    let extension = extension_for(&file.name, &file.mime_type);
    let object = format!("{file_id}-{}{extension}", generate_id("")?);
    let staged = StagedPatientFile {
        stage_id: generate_id("pfst_")?,
        storage_key: storage_key(
            "patient-files",
            owner.organization_id,
            owner.patient_id,
            &object,
        ),
        size_bytes: size_bytes(&file)?,
        checksum_sha256: compute_sha256_hex(&file.bytes),
        file_id,
        file_name: file.name,
        mime_type: file.mime_type,
    };
    let now = OffsetDateTime::now_utc();
    db.execute(
        r#"INSERT INTO "PatientFileObjectStage"
            ("id", "organizationId", "clinicId", "patientId", "uploadedById",
             "targetPatientFileId", "fileName", "mimeType", "sizeBytes",
             "storageProvider", "storageKey", "checksumSha256", "state",
             "gcAfter", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'local', $10, $11, 'STAGED',
                   $12, $13, $13)"#,
        &[
            &staged.stage_id,
            &owner.organization_id,
            &owner.clinic_id,
            &owner.patient_id,
            &owner.uploaded_by_id,
            &staged.file_id,
            &staged.file_name,
            &staged.mime_type,
            &staged.size_bytes,
            &staged.storage_key,
            &staged.checksum_sha256,
            &to_utc_primitive(now + Duration::hours(24)),
            &to_utc_primitive(now),
        ],
    )
    .await?;

    if let Err(err) = write_object(root, &staged.storage_key, file.bytes).await {
        release_failed_upload(db, &staged.stage_id, "patient-file-object-write-failed").await;
        return Err(err);
    }
    Ok(staged)
}

/// Records a staged file in the patient's chart, in the caller's transaction.
pub async fn commit_staged_patient_file(
    tx: &Transaction<'_>,
    owner: PatientFileOwner<'_>,
    staged: &StagedPatientFile,
    details: PatientFileDetails<'_>,
) -> ApiResult<()> {
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    tx.execute(
        r#"INSERT INTO "PatientFile"
            ("id", "organizationId", "clinicId", "patientId", "uploadedById",
             "category", "title", "url", "fileName", "mimeType", "sizeBytes",
             "notes", "sourceType", "sourceId", "storageProvider", "storageKey",
             "checksumSha256", "virusScanStatus", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, $8, $9, $10, $11,
             $12, 'LOCAL_UPLOAD', $13, 'local', $13,
             $14, 'NOT_SCANNED', $15, $15
           )"#,
        &[
            &staged.file_id,
            &owner.organization_id,
            &owner.clinic_id,
            &owner.patient_id,
            &owner.uploaded_by_id,
            &details.category,
            &details.title,
            &staged.url(),
            &staged.file_name,
            &staged.mime_type,
            &staged.size_bytes,
            &details.notes,
            &staged.storage_key,
            &staged.checksum_sha256,
            &now,
        ],
    )
    .await?;

    let committed = tx
        .execute(
            r#"UPDATE "PatientFileObjectStage"
               SET "state" = 'COMMITTED',
                   "committedPatientFileId" = $2,
                   "storedAt" = $3,
                   "committedAt" = $3,
                   "lastErrorCode" = NULL,
                   "updatedAt" = $3
               WHERE "id" = $1
                 AND "state" = 'STAGED'
                 AND "targetPatientFileId" = $2
                 AND "clinicId" = $4"#,
            &[&staged.stage_id, &staged.file_id, &now, &owner.clinic_id],
        )
        .await?;
    if committed != 1 {
        return Err(ApiError::Conflict(
            "The patient record changed during the upload. Please upload the file again.",
        ));
    }
    Ok(())
}

/// Makes a failed upload eligible for the next cleanup run. If this update is lost
/// too, the stage still expires after 24 hours.
pub async fn release_failed_upload(
    db: &deadpool_postgres::Object,
    stage_id: &str,
    error_code: &str,
) {
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let released = db
        .execute(
            r#"UPDATE "PatientFileObjectStage"
               SET "state" = 'GC_PENDING', "gcAfter" = $2, "lastErrorCode" = $3, "updatedAt" = $2
               WHERE "id" = $1 AND "state" = 'STAGED'"#,
            &[&stage_id, &now, &error_code],
        )
        .await;
    if released.is_err() {
        eprintln!("patient_file_stage_release_failed stage={stage_id}");
    }
}

// ============================================================================
// Private local storage and content checks
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatientFileKind {
    Image,
    Pdf,
    Video,
    Model3d,
    Document,
}

impl PatientFileKind {
    pub const fn max_bytes(self) -> usize {
        match self {
            Self::Image => LIMIT_IMAGE_BYTES,
            Self::Pdf => LIMIT_PDF_BYTES,
            Self::Video => LIMIT_VIDEO_BYTES,
            Self::Model3d => LIMIT_MODEL3D_BYTES,
            Self::Document => LIMIT_DOCUMENT_BYTES,
        }
    }

    /// The name learning material is filed under.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Pdf => "pdf",
            Self::Video => "video",
            Self::Model3d => "model3d",
            Self::Document => "document",
        }
    }
}

pub fn classify_patient_file(file_name: &str, mime_type: &str) -> Option<PatientFileKind> {
    let mime = mime_type.trim().to_lowercase();
    let ext = extension_from_name(file_name);

    if matches!(
        mime.as_str(),
        "image/gif" | "image/heic" | "image/jpeg" | "image/png" | "image/webp"
    ) {
        return Some(PatientFileKind::Image);
    }

    if mime == "application/pdf" || ext == ".pdf" {
        return Some(PatientFileKind::Pdf);
    }

    if mime.starts_with("video/") || matches!(ext.as_str(), ".mov" | ".mp4") {
        return Some(PatientFileKind::Video);
    }

    if mime.starts_with("model/")
        || matches!(
            ext.as_str(),
            ".3mf" | ".glb" | ".gltf" | ".obj" | ".ply" | ".stl" | ".zip"
        )
    {
        return Some(PatientFileKind::Model3d);
    }

    if matches!(
        ext.as_str(),
        ".doc" | ".docx" | ".ppt" | ".pptx" | ".xls" | ".xlsx"
    ) || mime.starts_with("application/vnd.openxmlformats-officedocument.")
        || mime == "application/msword"
    {
        return Some(PatientFileKind::Document);
    }

    None
}

pub fn validate_upload_content(
    bytes: &[u8],
    file_kind: PatientFileKind,
    file_name: &str,
    mime_type: &str,
) -> Result<(), &'static str> {
    if bytes.is_empty() {
        return Err("Empty file is not allowed.");
    }

    let prefix_len = bytes.len().min(512);
    let leading_raw = String::from_utf8_lossy(&bytes[..prefix_len]);
    let leading = leading_raw
        .trim_start_matches('\u{feff}')
        .trim_start()
        .to_lowercase();

    if leading.starts_with("<svg")
        || leading.starts_with("<!doctype html")
        || leading.starts_with("<html")
        || leading.starts_with("<script")
    {
        return Err("Active web content is not allowed.");
    }

    match file_kind {
        PatientFileKind::Image => {
            let detected = detect_image_mime_type(bytes);
            if detected != Some(mime_type) {
                return Err("Image content does not match its declared MIME type.");
            }
        }
        PatientFileKind::Pdf => {
            if bytes.len() < 5 || &bytes[..5] != b"%PDF-" {
                return Err("Invalid PDF file signature.");
            }
        }
        PatientFileKind::Video => {
            if !has_iso_base_media_signature(bytes) {
                return Err("Invalid video file signature.");
            }
        }
        PatientFileKind::Document => {
            let ext = extension_from_name(file_name);
            if matches!(ext.as_str(), ".docx" | ".pptx" | ".xlsx") && !has_zip_signature(bytes) {
                return Err("Invalid Open XML document signature.");
            }
            if matches!(ext.as_str(), ".doc" | ".ppt" | ".xls")
                && !has_ole_compound_signature(bytes)
            {
                return Err("Invalid legacy Office document signature.");
            }
        }
        PatientFileKind::Model3d => {}
    }

    Ok(())
}

fn detect_image_mime_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        return Some("image/jpeg");
    }
    if bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a] {
        return Some("image/png");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if has_iso_base_media_signature(bytes) {
        let brand = std::str::from_utf8(&bytes[8..12])
            .ok()?
            .to_ascii_lowercase();
        if matches!(
            brand.as_str(),
            "heic" | "heix" | "hevc" | "hevx" | "mif1" | "msf1"
        ) {
            return Some("image/heic");
        }
    }
    None
}

fn has_iso_base_media_signature(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp"
}

fn has_zip_signature(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && bytes[0] == 0x50
        && bytes[1] == 0x4b
        && matches!(bytes[2], 0x03 | 0x05 | 0x07)
        && matches!(bytes[3], 0x04 | 0x06 | 0x08)
}

fn has_ole_compound_signature(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[..8] == [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]
}

pub fn parse_safe_storage_segments(storage_key: &str) -> Result<Vec<String>, ApiError> {
    let normalized = storage_key.replace('\\', "/");
    let stripped = normalized
        .strip_prefix("patient-files/")
        .unwrap_or(&normalized);

    if stripped.is_empty() || stripped.starts_with('/') {
        return Err(ApiError::NotFound);
    }

    let mut segments = Vec::new();
    for part in stripped.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part
                .bytes()
                .any(|b| b <= 0x1f || b == 0x7f || b == b':' || b == b'\\')
        {
            return Err(ApiError::NotFound);
        }
        segments.push(part.to_owned());
    }

    if segments.is_empty() {
        return Err(ApiError::NotFound);
    }

    Ok(segments)
}

pub fn write_private_local_file(
    storage_root: &FsPath,
    storage_key: &str,
    bytes: &[u8],
) -> ApiResult<PathBuf> {
    let segments = parse_safe_storage_segments(storage_key)?;
    ensure_private_dir(storage_root)?;
    let canonical_root = fs::canonicalize(storage_root)
        .map_err(|err| ApiError::from_internal("storage_root_canonicalize", err))?;

    let mut current = canonical_root.clone();
    let dir_count = segments.len().saturating_sub(1);
    for segment in &segments[..dir_count] {
        current.push(segment);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(ApiError::Forbidden);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                create_single_private_dir(&current)?;
            }
            Err(err) => {
                return Err(ApiError::from_internal("storage_dir_stat", err));
            }
        }
    }

    let canonical_parent = fs::canonicalize(&current)
        .map_err(|err| ApiError::from_internal("storage_parent_canonicalize", err))?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err(ApiError::Forbidden);
    }

    let file_segment = segments
        .last()
        .ok_or(ApiError::BadRequest("Invalid storage key."))?;
    let target = canonical_parent.join(file_segment);
    if !target.starts_with(&canonical_root) || target == canonical_root {
        return Err(ApiError::Forbidden);
    }

    let mut open_opts = OpenOptions::new();
    open_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open_opts.mode(0o600);
    }

    let mut file = open_opts
        .open(&target)
        .map_err(|err| ApiError::from_internal("storage_file_create", err))?;
    file.write_all(bytes)
        .map_err(|err| ApiError::from_internal("storage_file_write", err))?;
    file.sync_all()
        .map_err(|err| ApiError::from_internal("storage_file_sync", err))?;

    Ok(target)
}

pub fn read_private_local_file(storage_root: &FsPath, storage_key: &str) -> ApiResult<Vec<u8>> {
    let target = resolve_existing_contained_file(storage_root, storage_key)?;
    fs::read(&target).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            ApiError::NotFound
        } else {
            ApiError::from_internal("storage_file_read", err)
        }
    })
}

pub fn delete_private_local_file(storage_root: &FsPath, storage_key: &str) -> ApiResult<()> {
    let target = resolve_existing_contained_file(storage_root, storage_key)?;
    match fs::remove_file(&target) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(ApiError::from_internal("storage_file_delete", err)),
    }
}

pub fn resolve_existing_contained_file(
    storage_root: &FsPath,
    storage_key: &str,
) -> ApiResult<PathBuf> {
    let segments = parse_safe_storage_segments(storage_key)?;
    let root_meta = fs::symlink_metadata(storage_root).map_err(|_| ApiError::NotFound)?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(ApiError::NotFound);
    }
    let canonical_root = fs::canonicalize(storage_root).map_err(|_| ApiError::NotFound)?;

    let mut walk = canonical_root.clone();
    for (idx, segment) in segments.iter().enumerate() {
        walk.push(segment);
        let meta = fs::symlink_metadata(&walk).map_err(|_| ApiError::NotFound)?;
        if meta.file_type().is_symlink() {
            return Err(ApiError::NotFound);
        }
        let is_last = idx + 1 == segments.len();
        if is_last {
            if !meta.is_file() {
                return Err(ApiError::NotFound);
            }
        } else if !meta.is_dir() {
            return Err(ApiError::NotFound);
        }
    }

    let canonical_target = fs::canonicalize(&walk).map_err(|_| ApiError::NotFound)?;
    if canonical_target == canonical_root || !canonical_target.starts_with(&canonical_root) {
        return Err(ApiError::NotFound);
    }

    // Double check there are no relative parent components remaining.
    if canonical_target
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(ApiError::NotFound);
    }

    Ok(canonical_target)
}

fn ensure_private_dir(path: &FsPath) -> ApiResult<()> {
    if path.exists() {
        let meta = fs::symlink_metadata(path)
            .map_err(|err| ApiError::from_internal("storage_root_stat", err))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(ApiError::ServiceUnavailable);
        }
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(path)
        .map_err(|err| ApiError::from_internal("storage_root_mkdir", err))
}

#[allow(unused_mut)]
fn create_single_private_dir(path: &FsPath) -> ApiResult<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(ApiError::from_internal("storage_subdir_mkdir", err)),
    }
}

pub fn compute_sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn verify_sha256_constant_time(bytes: &[u8], expected_hex: &str) -> bool {
    let expected_lower = expected_hex.trim().to_ascii_lowercase();
    if expected_lower.len() != 64 {
        return false;
    }
    let actual = compute_sha256_hex(bytes);
    bool::from(actual.as_bytes().ct_eq(expected_lower.as_bytes()))
}

pub(crate) fn sanitize_file_name(file_name: &str) -> String {
    let filtered: String = file_name
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-' | ' '))
        .collect();
    let collapsed = filtered.split_whitespace().collect::<Vec<_>>().join("-");
    let truncated: String = collapsed.chars().take(120).collect();
    if truncated.is_empty() || truncated == "." || truncated == ".." {
        "patient-file".to_owned()
    } else {
        truncated
    }
}

pub(crate) fn sanitize_path_segment(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    if cleaned.is_empty() {
        "unknown".to_owned()
    } else {
        cleaned
    }
}

pub(crate) fn extension_from_name(file_name: &str) -> String {
    let lower = file_name.to_ascii_lowercase();
    let Some((_, ext)) = lower.rsplit_once('.') else {
        return String::new();
    };
    if (1..=8).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
        format!(".{ext}")
    } else {
        String::new()
    }
}

pub(crate) fn extension_for(file_name: &str, mime_type: &str) -> String {
    let mapped = match mime_type {
        "application/3mf" => ".3mf",
        "application/msword" => ".doc",
        "application/pdf" => ".pdf",
        "application/vnd.ms-excel" => ".xls",
        "application/vnd.ms-powerpoint" => ".ppt",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => ".pptx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => ".xlsx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => ".docx",
        "image/gif" => ".gif",
        "image/heic" => ".heic",
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/webp" => ".webp",
        "model/gltf-binary" => ".glb",
        "model/gltf+json" => ".gltf",
        "model/obj" => ".obj",
        "model/stl" => ".stl",
        "video/mp4" => ".mp4",
        "video/quicktime" => ".mov",
        _ => "",
    };
    if !mapped.is_empty() {
        return mapped.to_owned();
    }
    extension_from_name(file_name)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    #[test]
    fn magic_byte_and_active_content_validation_blocks_spoofed_uploads() {
        let valid_png = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00];
        assert!(
            validate_upload_content(&valid_png, PatientFileKind::Image, "xray.png", "image/png")
                .is_ok()
        );
        assert!(
            validate_upload_content(&valid_png, PatientFileKind::Image, "xray.jpg", "image/jpeg")
                .is_err()
        );

        let svg_payload =
            b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>";
        assert!(
            validate_upload_content(svg_payload, PatientFileKind::Image, "x.png", "image/png")
                .is_err()
        );

        let html_payload = b"  <!DOCTYPE html><html><script>evil()</script></html>";
        assert!(
            validate_upload_content(
                html_payload,
                PatientFileKind::Pdf,
                "consent.pdf",
                "application/pdf"
            )
            .is_err()
        );

        let valid_pdf = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n";
        assert!(
            validate_upload_content(
                valid_pdf,
                PatientFileKind::Pdf,
                "consent.pdf",
                "application/pdf"
            )
            .is_ok()
        );

        let fake_pdf = b"NOT-A-PDF-HEADER";
        assert!(
            validate_upload_content(
                fake_pdf,
                PatientFileKind::Pdf,
                "consent.pdf",
                "application/pdf"
            )
            .is_err()
        );
    }

    #[test]
    fn path_traversal_segments_are_rejected_and_local_roundtrip_verifies_sha256() {
        assert!(parse_safe_storage_segments("../etc/passwd").is_err());
        assert!(parse_safe_storage_segments("patient-files/../../secret").is_err());
        assert!(parse_safe_storage_segments("/absolute/path.png").is_err());
        assert!(parse_safe_storage_segments("org_1/pat_1/file\0.png").is_err());
        assert!(parse_safe_storage_segments("C:/Windows/win.ini").is_err());

        let unique = generate_id("test_pf_").unwrap();
        let root = std::env::temp_dir().join(unique);
        fs::create_dir_all(&root).unwrap();

        let key = "patient-files/org_1/pat_1/pfile_1-abc.pdf";
        let payload = b"%PDF-1.7\npatient-record-bytes";
        let written = write_private_local_file(&root, key, payload).unwrap();
        assert!(written.starts_with(fs::canonicalize(&root).unwrap()));

        let read_back = read_private_local_file(&root, key).unwrap();
        assert_eq!(read_back, payload);

        let digest = compute_sha256_hex(payload);
        assert!(verify_sha256_constant_time(&read_back, &digest));
        assert!(!verify_sha256_constant_time(b"tampered", &digest));

        delete_private_local_file(&root, key).unwrap();
        assert!(read_private_local_file(&root, key).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_private_folder_cannot_redirect_a_read_or_a_write() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(generate_id("test_link_").unwrap());
        let (root, outside) = (base.join("private"), base.join("outside"));
        fs::create_dir_all(root.join("org_1")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("untouched.txt"), "synthetic").unwrap();
        symlink(&outside, root.join("org_1/linked")).unwrap();
        symlink(outside.join("untouched.txt"), root.join("org_1/file.txt")).unwrap();

        for key in [
            "org_1/linked/injected.pdf",
            "org_1/linked",
            "org_1/file.txt",
        ] {
            assert!(write_private_local_file(&root, key, b"%PDF-1.7").is_err());
        }
        for key in ["org_1/linked/untouched.txt", "org_1/file.txt"] {
            assert!(read_private_local_file(&root, key).is_err());
        }
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        assert_eq!(
            fs::read(outside.join("untouched.txt")).unwrap(),
            b"synthetic"
        );
        fs::remove_dir_all(&base).unwrap();
    }
}
