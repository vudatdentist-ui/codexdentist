#![forbid(unsafe_code)]

use ml_dsa::{KeyInit, MlDsa65, Verifier};
use sha2::{Digest, Sha512};
use slh_dsa::Sha2_192f;
use std::{
    env,
    fs::File,
    io::{self, Read},
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type MlPublic = ml_dsa::VerifyingKey<MlDsa65>;
type SlhPublic = slh_dsa::VerifyingKey<Sha2_192f>;

// The suite and the complete public key pair are bound into both signatures.
// No algorithm negotiation or fallback is permitted for this artifact format.
const DOMAIN: &[u8] = b"codexdentist/release/v1/ML-DSA-65+SLH-DSA-SHA2-192f/SHA512\0";
const ML_PUBLIC: usize = 1952;
const PUBLIC: usize = ML_PUBLIC + 48;
const ML_SIGNATURE: usize = 3309;
const SIGNATURE: usize = ML_SIGNATURE + 35664;

fn read_public(path: &Path, size: usize) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err("expected a regular file".into());
    }
    let mut bytes = Vec::with_capacity(size);
    file.take((size + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() != size {
        return Err("invalid verification input length".into());
    }
    Ok(bytes)
}

#[cfg(unix)]
fn read_exact_file(mut file: File, bytes: &mut [u8]) -> Result<()> {
    if !file.metadata()?.is_file() {
        return Err("expected a regular file".into());
    }
    file.read_exact(bytes)?;
    if file.read(&mut [0])? != 0 {
        return Err("unexpected trailing bytes".into());
    }
    Ok(())
}

fn manifest(public: &[u8], artifact: impl Read) -> Result<Vec<u8>> {
    let mut hash = Sha512::new();
    let mut input = io::BufReader::new(artifact);
    loop {
        let chunk = io::BufRead::fill_buf(&mut input)?;
        if chunk.is_empty() {
            break;
        }
        hash.update(chunk);
        let len = chunk.len();
        io::BufRead::consume(&mut input, len);
    }
    Ok([DOMAIN, public, hash.finalize().as_slice()].concat())
}

fn verify(public: &[u8], artifact: impl Read, signature: &[u8]) -> Result<()> {
    if public.len() != PUBLIC || signature.len() != SIGNATURE {
        return Err("invalid key or signature length".into());
    }
    let message = manifest(public, artifact)?;
    let ml = MlPublic::new_from_slice(&public[..ML_PUBLIC])?;
    let slh = SlhPublic::try_from(&public[ML_PUBLIC..])?;
    ml.verify(
        &message,
        &ml_dsa::Signature::try_from(&signature[..ML_SIGNATURE])?,
    )?;
    slh.verify(
        &message,
        &slh_dsa::Signature::try_from(&signature[ML_SIGNATURE..])?,
    )?;
    Ok(())
}

#[cfg(any(unix, test))]
mod offline {
    use super::*;
    use getrandom::{SysRng, rand_core::UnwrapErr};
    use ml_dsa::{Keypair, Signer};
    use zeroize::Zeroizing;

    pub const SECRET: usize = 32 + 96;
    pub struct Keys(ml_dsa::SigningKey<MlDsa65>, slh_dsa::SigningKey<Sha2_192f>);

    impl Keys {
        pub fn generate() -> Result<Zeroizing<[u8; SECRET]>> {
            let mut secret = Zeroizing::new([0; SECRET]);
            getrandom::fill(&mut secret[..32])?;
            let slh = slh_dsa::SigningKey::<Sha2_192f>::new(&mut UnwrapErr(SysRng));
            secret[32..].copy_from_slice(&Zeroizing::new(slh.to_bytes())[..]);
            Ok(secret)
        }

        pub fn decode(secret: &[u8; SECRET]) -> Result<Self> {
            Ok(Self(
                ml_dsa::SigningKey::new_from_slice(&secret[..32])?,
                slh_dsa::SigningKey::try_from(&secret[32..])?,
            ))
        }

        pub fn public(&self) -> Vec<u8> {
            [
                self.0.verifying_key().encode().as_slice(),
                self.1.verifying_key().to_bytes().as_slice(),
            ]
            .concat()
        }

        pub fn sign(&self, artifact: impl Read) -> Result<Vec<u8>> {
            let message = manifest(&self.public(), artifact)?;
            let ml = self.0.try_sign(&message)?;
            let slh = self.1.try_sign(&message)?;
            let bytes = [ml.encode().as_slice(), slh.to_bytes().as_slice()].concat();
            // Check both signatures before publishing, including key consistency.
            self.0.verifying_key().verify(&message, &ml)?;
            self.1.verifying_key().verify(&message, &slh)?;
            Ok(bytes)
        }
    }

    #[cfg(unix)]
    pub fn save(path: &Path, bytes: &[u8]) -> Result<()> {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    }

    #[cfg(unix)]
    pub fn load(path: &Path) -> Result<Keys> {
        use rustix::fs::{Mode, OFlags, open};
        use std::os::unix::fs::MetadataExt;
        let file = File::from(open(
            path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        let metadata = file.metadata()?;
        if metadata.uid() != rustix::process::geteuid().as_raw()
            || metadata.mode() & 0o077 != 0
            || metadata.nlink() != 1
        {
            return Err("secret key must be private, owned by this user, and have one link".into());
        }
        let mut secret = Zeroizing::new([0; SECRET]);
        read_exact_file(file, secret.as_mut())?;
        Keys::decode(&secret)
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        #[cfg(unix)]
        [cmd, secret, public] if cmd == "keygen" => {
            let bytes = offline::Keys::generate()?;
            let keys = offline::Keys::decode(&bytes)?;
            offline::save(Path::new(secret), bytes.as_ref())?;
            offline::save(Path::new(public), &keys.public())?;
        }
        #[cfg(unix)]
        [cmd, secret, artifact, signature] if cmd == "sign" => {
            let keys = offline::load(Path::new(secret))?;
            offline::save(Path::new(signature), &keys.sign(File::open(artifact)?)?)?;
        }
        [cmd, public, artifact, signature] if cmd == "verify" => {
            let key = read_public(Path::new(public), PUBLIC)?;
            let sig = read_public(Path::new(signature), SIGNATURE)?;
            verify(&key, File::open(artifact)?, &sig)?;
            println!("Both release signatures verified.");
        }
        _ => return Err("usage: verify PUBLIC ARTIFACT SIGNATURE | Unix only: keygen SECRET PUBLIC | sign SECRET ARTIFACT SIGNATURE".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_tampering_with_either_key_signature_or_artifact() -> Result<()> {
        let secret = offline::Keys::generate()?;
        let keys = offline::Keys::decode(&secret)?;
        let mut public = keys.public();
        let artifact = b"release artifact".as_slice();
        let mut sig = keys.sign(artifact)?;
        verify(&public, artifact, &sig)?;
        assert!(verify(&public, b"changed".as_slice(), &sig).is_err());
        for pos in [0, ML_SIGNATURE] {
            sig[pos] ^= 1;
            assert!(verify(&public, artifact, &sig).is_err());
            sig[pos] ^= 1;
        }
        for pos in [0, ML_PUBLIC] {
            public[pos] ^= 1;
            assert!(verify(&public, artifact, &sig).is_err());
            public[pos] ^= 1;
        }
        assert!(verify(&public, artifact, &sig[..ML_SIGNATURE]).is_err());
        sig.push(0);
        assert!(verify(&public, artifact, &sig).is_err());
        Ok(())
    }
}
