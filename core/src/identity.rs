//! Long-term device identity: an Ed25519 self-signed certificate whose SHA-256 is the
//! device fingerprint used for pinning.

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("certificate: {0}")]
    Cert(#[from] rcgen::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("bad fingerprint hex")]
    BadHex,
}

/// SHA-256 of a device's certificate DER.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    pub fn of(cert_der: &[u8]) -> Fingerprint {
        Fingerprint(Sha256::digest(cert_der).into())
    }

    /// 6 decimal digits users compare on both screens when pairing.
    pub fn short_code(&self) -> String {
        let n = u32::from_be_bytes(self.0[..4].try_into().unwrap());
        format!("{:06}", n % 1_000_000)
    }

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    pub fn from_hex(s: &str) -> Result<Fingerprint, IdentityError> {
        let v = hex::decode(s).map_err(|_| IdentityError::BadHex)?;
        Ok(Fingerprint(v.try_into().map_err(|_| IdentityError::BadHex)?))
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Fingerprint::from_hex(&s).map_err(serde::de::Error::custom)
    }
}

/// Code shown on both screens during pairing. It covers both certificates, so a
/// man-in-the-middle (different certs on each leg) produces mismatched codes.
pub fn pairing_code(server: &Fingerprint, client: &Fingerprint) -> String {
    let mut both = [0u8; 64];
    both[..32].copy_from_slice(&server.0);
    both[32..].copy_from_slice(&client.0);
    Fingerprint::of(&both).short_code()
}

#[derive(Clone)]
pub struct DeviceIdentity {
    cert_der: Vec<u8>,
    key_der: Vec<u8>,
}

impl DeviceIdentity {
    pub fn generate(name: &str) -> Result<Self, IdentityError> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519)?;
        let mut params = rcgen::CertificateParams::new(vec!["hb.local".to_string()])?;
        params.distinguished_name.push(rcgen::DnType::CommonName, name);
        let cert = params.self_signed(&key)?;
        Ok(Self { cert_der: cert.der().to_vec(), key_der: key.serialize_der() })
    }

    /// Loads `identity.der` + `identity.key` from `dir`, creating them on first run.
    pub fn load_or_create(dir: &Path, name: &str) -> Result<Self, IdentityError> {
        let cert_path = dir.join("identity.der");
        let key_path = dir.join("identity.key");
        if cert_path.exists() && key_path.exists() {
            return Ok(Self { cert_der: std::fs::read(cert_path)?, key_der: std::fs::read(key_path)? });
        }
        std::fs::create_dir_all(dir)?;
        let id = Self::generate(name)?;
        std::fs::write(&cert_path, &id.cert_der)?;
        write_private(&key_path, &id.key_der)?;
        Ok(id)
    }

    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.cert_der)
    }

    pub fn cert_der(&self) -> &[u8] {
        &self.cert_der
    }

    pub(crate) fn rustls_cert(&self) -> CertificateDer<'static> {
        CertificateDer::from(self.cert_der.clone())
    }

    pub(crate) fn rustls_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_der.clone()))
    }
}

#[cfg(unix)]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.write_all(data)
}

#[cfg(not(unix))]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_persists() {
        let dir = tempfile::tempdir().unwrap();
        let a = DeviceIdentity::load_or_create(dir.path(), "pc").unwrap();
        let b = DeviceIdentity::load_or_create(dir.path(), "pc").unwrap();
        assert_eq!(a.fingerprint(), b.fingerprint());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("identity.key")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn distinct_identities_differ() {
        let a = DeviceIdentity::generate("a").unwrap();
        let b = DeviceIdentity::generate("b").unwrap();
        assert_ne!(a.fingerprint(), b.fingerprint());
    }

    #[test]
    fn short_code_is_6_digits() {
        let fp = DeviceIdentity::generate("x").unwrap().fingerprint();
        let c = fp.short_code();
        assert_eq!(c.len(), 6);
        assert!(c.chars().all(|ch| ch.is_ascii_digit()));
        assert_eq!(Fingerprint([0u8; 32]).short_code(), "000000");
    }

    #[test]
    fn pairing_code_binds_both_devices() {
        let a = Fingerprint([1; 32]);
        let b = Fingerprint([2; 32]);
        let c = Fingerprint([3; 32]);
        assert_eq!(pairing_code(&a, &b), pairing_code(&a, &b));
        assert_ne!(pairing_code(&a, &b), pairing_code(&a, &c));
        assert_ne!(pairing_code(&a, &b), pairing_code(&c, &b));
        assert_eq!(pairing_code(&a, &b).len(), 6);
    }

    #[test]
    fn fingerprint_hex_roundtrip() {
        let fp = DeviceIdentity::generate("x").unwrap().fingerprint();
        assert_eq!(Fingerprint::from_hex(&fp.to_hex()).unwrap(), fp);
        assert!(Fingerprint::from_hex("zz").is_err());
    }
}
