// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! Who this computer is and which phones it trusts.
//!
//! The computer has a key and a certificate it signed itself. A phone is
//! known by the fingerprint (SHA-256) of the certificate it shows in the
//! handshake; pairing writes that fingerprint down on both sides.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub struct Identity {
    /// A random name of this installation, not tied to the hardware.
    pub id: String,
    /// What the phone shows: the name of the computer.
    pub name: String,
    pub(crate) certificate: Vec<u8>,
    pub(crate) key: Vec<u8>,
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

fn random_id() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(hex(&bytes))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Fingerprint of a certificate in DER, in hexadecimal.
pub fn fingerprint(certificate: &[u8]) -> String {
    hex(&Sha256::digest(certificate))
}

/// The six digits both sides show while pairing. They come from both
/// fingerprints, so someone in the middle would change them.
pub fn code(a: &str, b: &str) -> String {
    let (first, second) = if a <= b { (a, b) } else { (b, a) };
    let d = Sha256::digest(format!("{first}{second}").as_bytes());
    let mut n = 0u64;
    for b in &d[..8] {
        n = (n << 8) | u64::from(*b);
    }
    format!("{:06}", n % 1_000_000)
}

impl Identity {
    /// Reads the identity kept in `dir`, or makes one there.
    pub fn load_or_create(dir: &Path) -> io::Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let (key_path, cert_path, id_path) = (
            dir.join("key.pem"),
            dir.join("certificate.pem"),
            dir.join("id"),
        );
        if !key_path.exists() || !cert_path.exists() {
            let key = rcgen::KeyPair::generate().map_err(other)?;
            let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).map_err(other)?;
            params.distinguished_name = rcgen::DistinguishedName::new();
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, "StarSync");
            params.not_before = rcgen::date_time_ymd(2026, 1, 1);
            params.not_after = rcgen::date_time_ymd(2076, 1, 1);
            let cert = params.self_signed(&key).map_err(other)?;
            write_private(&key_path, key.serialize_pem().as_bytes())?;
            write_private(&cert_path, cert.pem().as_bytes())?;
        }
        if !id_path.exists() {
            write_private(&id_path, random_id()?.as_bytes())?;
        }
        let key = rustls_pemfile::pkcs8_private_keys(&mut fs::read(&key_path)?.as_slice())
            .next()
            .ok_or_else(|| other("no key in key.pem"))??
            .secret_pkcs8_der()
            .to_vec();
        let certificate = rustls_pemfile::certs(&mut fs::read(&cert_path)?.as_slice())
            .next()
            .ok_or_else(|| other("no certificate in certificate.pem"))??
            .to_vec();
        let name = fs::read_to_string("/etc/hostname")
            .map(|s| s.trim().to_owned())
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "PinkStarOS".to_owned());
        Ok(Self {
            id: fs::read_to_string(&id_path)?.trim().to_owned(),
            name,
            certificate,
            key,
        })
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.certificate)
    }
}

/// A phone this computer trusts.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Phone {
    pub name: String,
    #[serde(default)]
    pub id: String,
}

/// The phones this computer trusts, by fingerprint, kept in a file.
pub struct Trusted {
    path: PathBuf,
    phones: BTreeMap<String, Phone>,
}

impl Trusted {
    /// A file that cannot be read counts as "nobody is trusted".
    pub fn load(path: &Path) -> Self {
        let phones = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path: path.to_owned(),
            phones,
        }
    }

    pub fn has(&self, fingerprint: &str) -> bool {
        self.phones.contains_key(fingerprint)
    }

    pub fn all(&self) -> &BTreeMap<String, Phone> {
        &self.phones
    }

    pub fn add(&mut self, fingerprint: &str, phone: Phone) -> io::Result<()> {
        self.phones.insert(fingerprint.to_owned(), phone);
        self.save()
    }

    pub fn remove(&mut self, fingerprint: &str) -> io::Result<()> {
        if self.phones.remove(fingerprint).is_some() {
            self.save()?;
        }
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        let tmp = self.path.with_extension("new");
        write_private(
            &tmp,
            &serde_json::to_vec_pretty(&self.phones).map_err(other)?,
        )?;
        fs::rename(tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("starsync-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_identity_stays_the_same() {
        let dir = scratch("identity");
        let first = Identity::load_or_create(&dir).unwrap();
        let again = Identity::load_or_create(&dir).unwrap();
        assert_eq!(first.fingerprint(), again.fingerprint());
        assert_eq!(first.id, again.id);
        assert_eq!(first.fingerprint().len(), 64);
        assert_eq!(first.id.len(), 32);
        let mode = fs::metadata(dir.join("key.pem"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "only the user may read the key");
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_code_is_the_same_on_both_sides() {
        let (a, b) = ("aa11", "bb22");
        assert_eq!(code(a, b), code(b, a));
        assert_eq!(code(a, b).len(), 6);
        assert!(code(a, b).bytes().all(|c| c.is_ascii_digit()));
        assert_ne!(code(a, b), code(a, "bb23"));
        // The value the app computes for the same pair (Identity.code).
        assert_eq!(code("00", "ff"), {
            let d = Sha256::digest(b"00ff");
            let n = u64::from_be_bytes(d[..8].try_into().unwrap());
            format!("{:06}", n % 1_000_000)
        });
    }

    #[test]
    fn trust_is_written_down_and_taken_back() {
        let dir = scratch("trusted");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("phones.json");
        let mut t = Trusted::load(&path);
        assert!(!t.has("abc"));
        t.add(
            "abc",
            Phone {
                name: "Telefon".into(),
                id: "1".into(),
            },
        )
        .unwrap();
        assert!(Trusted::load(&path).has("abc"));
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        t.remove("abc").unwrap();
        assert!(!Trusted::load(&path).has("abc"));
        // A broken file means nobody is trusted, not a crash.
        fs::write(&path, b"{ not json").unwrap();
        assert!(Trusted::load(&path).all().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
