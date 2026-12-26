//! Private files must land on a volume that outlives the container.
//!
//! Without this check a container started without its volume accepts uploads into its
//! own layer, and they disappear with the next release while their records remain.

use crate::config::AppConfig;
use std::fs;
use std::path::{Component, Path};

const DISPOSABLE_FILESYSTEMS: &[&str] = &[
    "overlay", "tmpfs", "ramfs", "squashfs", "proc", "sysfs", "devtmpfs",
];

/// `None` when files can be kept safely, otherwise the reason they cannot.
pub fn storage_problem(config: &AppConfig) -> Option<&'static str> {
    if !config.durable_files_required {
        return None;
    }
    let Some(root) = config.patient_file_storage_dir.as_deref() else {
        return Some("No private file folder is configured");
    };
    let plain = root.is_absolute()
        && root
            .components()
            .skip(1)
            .all(|part| matches!(part, Component::Normal(_)));
    if !plain || root.parent().is_none() {
        return Some("The private file folder must be a plain absolute path");
    }
    if !is_private_to_this_process(root) {
        return Some("The private file folder must belong to the app alone (mode 0700)");
    }
    let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    if !has_durable_mount(root, &mounts) {
        return Some("The private file volume is not mounted for writing");
    }
    None
}

#[cfg(unix)]
fn is_private_to_this_process(root: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::metadata("/proc/self").is_ok_and(|process| is_private_to(root, process.uid()))
}

/// A real folder only `uid` can open; the superuser never counts as its owner.
#[cfg(unix)]
fn is_private_to(root: &Path, uid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(folder) = fs::symlink_metadata(root) else {
        return false;
    };
    let resolved = fs::canonicalize(root).is_ok_and(|path| path == root);
    resolved && folder.is_dir() && folder.mode() & 0o777 == 0o700 && uid != 0 && folder.uid() == uid
}

#[cfg(not(unix))]
fn is_private_to_this_process(_root: &Path) -> bool {
    false
}

/// `root` itself is a writable mount of a filesystem that is kept.
fn has_durable_mount(root: &Path, mount_info: &str) -> bool {
    let root = root.to_string_lossy();
    // Later lines cover earlier ones at the same place.
    let mounted = mount_info.lines().rev().find_map(|line| {
        let (left, right) = line.split_once(" - ")?;
        let mut fields = left.split(' ').skip(4);
        let place = fields.next()?.replace("\\040", " ");
        let writable = fields.next()?.split(',').any(|option| option == "rw");
        let filesystem = right.split(' ').next()?;
        (place == root).then_some((writable, filesystem))
    });
    mounted.is_some_and(|(writable, filesystem)| {
        writable && !filesystem.is_empty() && !DISPOSABLE_FILESYSTEMS.contains(&filesystem)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_writable_kept_mount_of_the_exact_folder_counts() {
        let root = Path::new("/data/patient-files");
        let line = |place: &str, options: &str, filesystem: &str| {
            format!("30 20 8:1 /vol {place} {options} shared:1 - {filesystem} /dev/sda1 rw")
        };
        assert!(has_durable_mount(
            root,
            &line("/data/patient-files", "rw,relatime", "ext4")
        ));
        assert!(!has_durable_mount(root, ""));
        assert!(!has_durable_mount(root, &line("/data", "rw", "ext4")));
        assert!(!has_durable_mount(
            root,
            &line("/data/patient-files", "ro", "ext4")
        ));
        for filesystem in ["overlay", "tmpfs"] {
            assert!(!has_durable_mount(
                root,
                &line("/data/patient-files", "rw", filesystem)
            ));
        }
        let covered = format!(
            "{}\n{}",
            line("/data/patient-files", "rw", "ext4"),
            line("/data/patient-files", "rw", "tmpfs")
        );
        assert!(!has_durable_mount(root, &covered));
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_must_be_real_and_open_to_its_owner_alone() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
        let base = fs::canonicalize(std::env::temp_dir())
            .unwrap()
            .join(crate::db::generate_id("test_private_").unwrap());
        let root = base.join("files");
        fs::create_dir_all(&root).unwrap();
        let mode = |mode| fs::set_permissions(&root, fs::Permissions::from_mode(mode)).unwrap();
        mode(0o700);
        let owner = fs::metadata(&root).unwrap().uid();
        assert_eq!(is_private_to(&root, owner), owner != 0);
        assert!(!is_private_to(&root, owner + 1));
        let link = base.join("link");
        symlink(&root, &link).unwrap();
        assert!(!is_private_to(&link, owner));
        for open in [0o755, 0o770, 0o600] {
            mode(open);
            assert!(!is_private_to(&root, owner), "{open:o}");
        }
        mode(0o700);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_hosted_server_needs_a_mounted_private_folder() {
        let config = |entries: &'static [(&str, &str)]| {
            AppConfig::from_lookup(|key| {
                entries
                    .iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| (*value).to_owned())
            })
            .unwrap()
        };
        assert_eq!(storage_problem(&config(&[])), None);
        assert!(storage_problem(&config(&[("PATIENT_FILE_LOCAL_DURABLE", "true")])).is_some());
        for root in [
            "relative",
            "/",
            "/data/../etc",
            "/nonexistent-private-files",
        ] {
            let mut config = config(&[("PATIENT_FILE_LOCAL_DURABLE", "true")]);
            config.patient_file_storage_dir = Some(root.into());
            assert!(storage_problem(&config).is_some(), "{root}");
        }
    }
}
