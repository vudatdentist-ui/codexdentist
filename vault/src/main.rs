//! Offline file encryption. Keep the private key off the backup host. Authenticate
//! the sealed artifact separately before restore: HPKE Base has no sender identity.
use std::{
    env,
    fs::File,
    io::{Read, Write},
    path::Path,
    process::ExitCode,
};

use hpke::{
    Deserializable, Kem, OpModeR, OpModeS, Serializable, aead::AesGcm256, kdf::HkdfSha384,
    kem::XWingRejectNonContrib as Hybrid, setup_receiver, setup_sender,
};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Secret = <Hybrid as Kem>::PrivateKey;
type Public = <Hybrid as Kem>::PublicKey;
type Encapsulation = <Hybrid as Kem>::EncappedKey;

// v1 fixes the HPKE suite above and the record size. Each file gets a fresh
// sender context. HPKE sequences nonces. The trusted snapshot ID, version and
// total plaintext length are bound to every record, even for an empty file.
const FORMAT: &[u8; 8] = b"CDVAULT1";
const CHUNK: usize = 1024 * 1024;
const TAG: usize = 16;
const MAX_BYTES: u64 = 64 << 30;
const USAGE: &str = "codexdentist-vault keygen PRIVATE | public PRIVATE PUBLIC |
  seal PUBLIC SNAPSHOT_ID INPUT OUTPUT | open PRIVATE SNAPSHOT_ID INPUT OUTPUT
Use a private directory and an immutable input file. Pin the recipient key.
Verify the sender's detached signature and snapshot ID before opening.";

fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("vault: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<()> {
    match args {
        [op, path] if op == "keygen" => {
            let (secret, _) = Hybrid::gen_keypair();
            let mut bytes = Zeroizing::new(vec![0; Secret::size()]);
            secret.write_exact(&mut bytes);
            publish(path, |file| Ok(file.write_all(&bytes)?))
        }
        [op, private, public] if op == "public" => {
            let key = Hybrid::sk_to_pk(&secret_key(private)?);
            publish(public, |file| Ok(file.write_all(&key.to_bytes())?))
        }
        [op, key, id, input, output] if op == "seal" || op == "open" => {
            if id.is_empty()
                || id.len() > 128
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            {
                return Err("expected an opaque snapshot ID (1..128 ASCII letters, digits, dash, dot or underscore)".into());
            }
            let info = [FORMAT.as_slice(), id.as_bytes()].concat();
            let mut source = regular_file(input)?;
            publish(output, |destination| {
                if op == "seal" {
                    let public = read_key::<Public>(regular_file(key)?)?;
                    let length = source.metadata()?.len();
                    let (enc, mut sender) = setup_sender::<AesGcm256, HkdfSha384, Hybrid>(
                        &OpModeS::Base,
                        &public,
                        &info,
                    )?;
                    destination.write_all(FORMAT)?;
                    destination.write_all(&length.to_be_bytes())?;
                    destination.write_all(&enc.to_bytes())?;
                    records(&mut source, length, 0, |plaintext, size| {
                        destination.write_all(&sender.seal(plaintext, size)?)?;
                        Ok(())
                    })
                } else {
                    let mut header = [0; 8];
                    source.read_exact(&mut header)?;
                    if &header != FORMAT {
                        return Err("unsupported vault format".into());
                    }
                    source.read_exact(&mut header)?;
                    let length = u64::from_be_bytes(header);
                    let mut bytes = vec![0; Encapsulation::size()];
                    source.read_exact(&mut bytes)?;
                    let enc = Encapsulation::from_bytes(&bytes)?;
                    let mut receiver = setup_receiver::<AesGcm256, HkdfSha384, Hybrid>(
                        &OpModeR::Base,
                        &secret_key(key)?,
                        &enc,
                        &info,
                    )?;
                    records(&mut source, length, TAG, |ciphertext, size| {
                        let plaintext = Zeroizing::new(receiver.open(ciphertext, size)?);
                        destination.write_all(&plaintext)?;
                        Ok(())
                    })
                }
            })
        }
        _ => Err(USAGE.into()),
    }
}

fn regular_file(path: &str) -> Result<File> {
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err("expected a regular file".into());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let f = options.open(path)?;
    if !f.metadata()?.is_file() {
        return Err("expected a regular file".into());
    }
    Ok(f)
}

fn secret_key(path: &str) -> Result<Secret> {
    let f = regular_file(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if f.metadata()?.permissions().mode() & 0o077 != 0 {
            return Err("private key must be owner-only".into());
        }
    }
    read_key(f)
}

fn read_key<K: Serializable + Deserializable>(mut f: File) -> Result<K> {
    let mut bytes = Zeroizing::new(vec![0; K::size()]);
    f.read_exact(&mut bytes)?;
    check_end(&mut f)?;
    Ok(K::from_bytes(&bytes)?)
}

fn check_end(f: &mut File) -> Result<()> {
    if f.read(&mut [0])? != 0 {
        return Err("unexpected trailing bytes".into());
    }
    Ok(())
}

fn records(
    f: &mut File,
    length: u64,
    tag: usize,
    mut process: impl FnMut(&[u8], &[u8; 8]) -> Result<()>,
) -> Result<()> {
    if length > MAX_BYTES {
        return Err("file exceeds 64 GiB limit".into());
    }
    let mut remaining = length;
    let mut buffer = Zeroizing::new(vec![0; CHUNK + tag]);
    loop {
        let n = remaining.min(CHUNK as u64) as usize;
        let record = &mut buffer[..n + tag];
        f.read_exact(record)?;
        process(record, &length.to_be_bytes())?;
        remaining -= n as u64;
        if remaining == 0 {
            return check_end(f);
        }
    }
}

// Publish only after every record has verified and the whole file was read.
// Use a trusted output directory with private ACLs, including on Windows.
fn publish(path: &str, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let parent = Path::new(path).parent().ok_or("invalid output path")?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    if Path::new(path).try_exists()? {
        return Err("destination already exists".into());
    }
    let mut temp = NamedTempFile::new_in(parent)?;
    write(temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn call(args: &[&str]) -> Result<()> {
        run(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[cfg(unix)]
    #[test]
    fn rejects_shared_or_linked_private_keys() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("key");
        let key = path.to_str().unwrap();
        call(&["keygen", key])?;
        let link = dir.path().join("link");
        symlink(key, &link)?;
        assert!(secret_key(link.to_str().unwrap()).is_err());
        fs::set_permissions(key, fs::Permissions::from_mode(0o644))?;
        assert!(secret_key(key).is_err());
        Ok(())
    }

    #[test]
    fn immutable_outputs_and_streaming_boundaries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let name = |n: &str| dir.path().join(n).to_str().unwrap().to_owned();
        let (private, public, source) = (name("secret"), name("public"), name("source"));
        call(&["keygen", &private])?;
        call(&["public", &private, &public])?;
        assert!(call(&["keygen", &private]).is_err());
        for len in [0, 1, CHUNK, CHUNK + 1] {
            let sealed = name(&format!("{len}.sealed"));
            let opened = name(&format!("{len}.opened"));
            let patient_data = vec![0x36; len];
            fs::write(&source, &patient_data)?;
            call(&["seal", &public, "s1", &source, &sealed])?;
            call(&["open", &private, "s1", &sealed, &opened])?;
            assert_eq!(fs::read(&opened)?, patient_data);
            assert!(call(&["open", &private, "s1", &sealed, &source]).is_err());
            assert_eq!(fs::read(&source)?, patient_data);
        }
        Ok(())
    }

    #[test]
    fn corruption_or_wrong_recipient_never_publishes_plaintext() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let name = |n: &str| dir.path().join(n).to_str().unwrap().to_owned();
        let (key, other, public) = (name("secret"), name("other"), name("public"));
        let (source, sealed, out) = (name("source"), name("sealed"), name("opened"));
        call(&["keygen", &key])?;
        call(&["keygen", &other])?;
        call(&["public", &key, &public])?;
        fs::write(&source, vec![0x09; CHUNK + 17])?;
        call(&["seal", &public, "s2", &source, &sealed])?;
        let data = fs::read(&sealed)?;
        let reject = |k: &str, id: &str| {
            assert!(call(&["open", k, id, &sealed, &out]).is_err());
            assert!(!Path::new(&out).exists());
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 5);
        };
        reject(&other, "s2");
        reject(&key, "s1");
        reject(&key, "");
        for i in [0, 8, 15, 16, 16 + Encapsulation::size(), data.len() - 1] {
            let mut damaged = data.clone();
            damaged[i] ^= 1;
            fs::write(&sealed, &damaged)?;
            reject(&key, "s2");
        }
        fs::write(&sealed, &data[..data.len() - 1])?;
        reject(&key, "s2");
        fs::write(&sealed, [&data[..], &[0]].concat())?;
        reject(&key, "s2");
        Ok(())
    }
}
