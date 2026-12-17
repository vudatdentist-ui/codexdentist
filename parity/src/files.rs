use super::{Check, Transaction};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const UNSAFE: &str = "Invalid private snapshot, permissions or file type";
const MISMATCH: &str = "Private file content, inventory or database reference differs";

#[derive(PartialEq)]
enum Entry {
    Directory,
    File(u64, String),
}
type Inventory = BTreeMap<PathBuf, Entry>;

#[test]
fn staff_snapshot_rejects_missing_swapped_or_changed_content() {
    let hash = "a".repeat(64);
    let key = format!("staff-profile/o/u/u-token-{hash}.png");
    let mut files = Inventory::new();
    assert!(avatar(&files, &key, "o", "u", Some(12)).is_err());
    files.insert(PathBuf::from(&key), Entry::File(12, hash));
    assert!(avatar(&files, &key, "o", "u", Some(12)).is_ok());
    assert!(avatar(&files, &key, "o", "v", Some(12)).is_err());
    assert!(avatar(&files, &key, "o", "u", Some(11)).is_err());
    files.insert(PathBuf::from(&key), Entry::File(12, "b".repeat(64)));
    assert!(avatar(&files, &key, "o", "u", Some(12)).is_err());
}
fn avatar(files: &Inventory, key: &str, org: &str, user: &str, size: Option<i32>) -> Check<()> {
    let name = key
        .strip_prefix(&format!("staff-profile/{org}/{user}/{user}-"))
        .ok_or(MISMATCH)?;
    if name.contains('/') || key.split('/').any(|s| matches!(s, "" | "." | "..")) {
        return Err(MISMATCH);
    }
    let Some(Entry::File(bytes, digest)) = files.get(Path::new(key)) else {
        return Err(MISMATCH);
    };
    if !(1..=5 * 1024 * 1024).contains(bytes)
        || size.is_some_and(|n| u64::try_from(n).ok() != Some(*bytes))
    {
        return Err(MISMATCH);
    }
    let (stem, _) = name.rsplit_once('.').ok_or(MISMATCH)?;
    let stem = stem.strip_suffix("-thumbnail").unwrap_or(stem);
    if let Some((_, hash)) = stem.rsplit_once('-')
        && hash.len() == 64
        && hash != digest
    {
        return Err(MISMATCH);
    }
    Ok(())
}

fn fingerprint(path: &Path, metadata: &Metadata) -> Check<Entry> {
    if !metadata.is_file() || metadata.nlink() != 1 || metadata.mode() & 0o7777 != 0o600 {
        return Err(UNSAFE);
    }
    let mut file = File::open(path).map_err(|_| UNSAFE)?;
    let opened = file.metadata().map_err(|_| UNSAFE)?;
    if (opened.dev(), opened.ino()) != (metadata.dev(), metadata.ino()) {
        return Err(UNSAFE);
    }
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut size = 0;
    loop {
        let n = file.read(&mut buf).map_err(|_| UNSAFE)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        size += n as u64;
    }
    if size != metadata.len() {
        return Err(MISMATCH);
    }
    Ok(Entry::File(size, hex::encode(hash.finalize())))
}

// The caller supplies immutable, trusted offline mounts. Do not follow links.
fn inventory(root: &Path, owner: (u32, u32)) -> Check<Inventory> {
    let mut entries = BTreeMap::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let path = root.join(&relative);
        let m = path.symlink_metadata().map_err(|_| UNSAFE)?;
        if (m.uid(), m.gid()) != owner {
            return Err(UNSAFE);
        }
        let entry = if m.is_dir() {
            if m.mode() & 0o7777 != 0o700 {
                return Err(UNSAFE);
            }
            for item in fs::read_dir(path).map_err(|_| UNSAFE)? {
                pending.push(relative.join(item.map_err(|_| UNSAFE)?.file_name()));
            }
            Entry::Directory
        } else {
            fingerprint(&path, &m)?
        };
        entries.insert(relative, entry);
    }
    Ok(entries)
}

fn root(name: &str) -> Check<PathBuf> {
    let path = PathBuf::from(env::var_os(name).ok_or(UNSAFE)?);
    if !path.is_absolute() || !path.is_dir() || path.canonicalize().map_err(|_| UNSAFE)? != path {
        return Err(UNSAFE);
    }
    Ok(path)
}

pub fn verify(db: &mut Transaction<'_>) -> Check<()> {
    let left = root("CD_FILES_SOURCE")?;
    let right = root("CD_FILES_TARGET")?;
    let a = left.metadata().map_err(|_| UNSAFE)?;
    let b = right.metadata().map_err(|_| UNSAFE)?;
    if left.starts_with(&right)
        || right.starts_with(&left)
        || (a.dev(), a.ino()) == (b.dev(), b.ino())
    {
        return Err(UNSAFE);
    }
    let owner = (a.uid(), a.gid());
    let files = inventory(&left, owner)?;
    if files != inventory(&right, owner)? {
        return Err(MISMATCH);
    }
    let avatars=db.query(r#"SELECT "organizationId","userId","avatarStorageKey","avatarSizeBytes","avatarThumbnailStorageKey" FROM public."StaffProfile" WHERE "avatarStorageProvider"='local'"#,&[]).map_err(|_|MISMATCH)?;
    for row in avatars {
        let org = row.get::<_, &str>(0);
        let user = row.get::<_, &str>(1);
        let size = row.get::<_, Option<i32>>(3).ok_or(MISMATCH)?;
        avatar(
            &files,
            row.get::<_, Option<&str>>(2).ok_or(MISMATCH)?,
            org,
            user,
            Some(size),
        )?;
        if let Some(thumb) = row.get::<_, Option<&str>>(4) {
            avatar(&files, thumb, org, user, None)?
        }
    }
    let refs=db.query(r#"SELECT "storageKey","sizeBytes","checksumSha256","previewStorageKey","previewSizeBytes","thumbnailStorageKey","thumbnailSizeBytes"
        FROM public."PatientFile" WHERE "storageProvider"='local' OR "sourceType"='LOCAL_UPLOAD'"#,&[]).map_err(|_|MISMATCH)?;
    for row in refs {
        for (col, size_col) in [(0, 1), (3, 4), (5, 6)] {
            let key: Option<&str> = row.get(col);
            let size: Option<i32> = row.get(size_col);
            if col != 0 && key.is_none() && size.is_none() {
                continue;
            }
            let key = key.ok_or(MISMATCH)?;
            if !key.starts_with("patient-files/")
                || key.split('/').any(|s| matches!(s, "" | "." | ".."))
            {
                return Err(MISMATCH);
            }
            let Some(Entry::File(bytes, digest)) = files.get(Path::new(key)) else {
                return Err(MISMATCH);
            };
            if size.and_then(|n| u64::try_from(n).ok()) != Some(*bytes)
                || (col == 0 && row.get::<_, Option<&str>>(2) != Some(digest.as_str()))
            {
                return Err(MISMATCH);
            }
        }
    }
    Ok(())
}
