#![cfg(unix)]
#![forbid(unsafe_code)]

use std::{
    fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    process::Command,
};

#[test]
fn detached_release_signatures_and_private_files() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let run = |args: &[&str]| -> io::Result<bool> {
        let result = Command::new(env!("CARGO_BIN_EXE_codexdentist-release"))
            .current_dir(dir.path())
            .args(args)
            .output()?;
        Ok(result.status.success())
    };
    let keygen = ["keygen", "private", "public"];
    let verify = ["verify", "public", "artifact", "signature"];
    let secret = dir.path().join("private");
    let artifact = dir.path().join("artifact");
    fs::write(&artifact, [1u8; 16385])?;
    assert!(run(&keygen)?);
    assert_eq!(secret.metadata()?.permissions().mode() & 0o077, 0);
    assert!(!run(&keygen)?);
    assert!(run(&["sign", "private", "artifact", "signature"])?);
    assert!(run(&verify)?);
    let public = dir.path().join("public");
    let key = fs::read(&public)?;
    fs::write(&public, &key[..key.len() - 1])?;
    assert!(!run(&verify)?);
    fs::write(&public, [&key[..], &[0]].concat())?;
    assert!(!run(&verify)?);
    fs::write(&public, key)?;
    fs::write(&artifact, b"tampered")?;
    assert!(!run(&verify)?);

    symlink(&secret, dir.path().join("alias"))?;
    assert!(!run(&["sign", "alias", "artifact", "alias-signature"])?);
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644))?;
    assert!(!run(&["sign", "private", "artifact", "exposed-signature"])?);
    Ok(())
}
