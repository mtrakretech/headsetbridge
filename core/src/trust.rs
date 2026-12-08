//! Paired devices, persisted as JSON.

use crate::identity::Fingerprint;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrustedDevice {
    pub fingerprint: Fingerprint,
    pub name: String,
    pub added_at: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct TrustFile {
    devices: Vec<TrustedDevice>,
}

pub struct TrustStore {
    path: PathBuf,
    file: TrustFile,
}

impl TrustStore {
    /// Loads the store; a missing file is an empty store.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let file = match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).map_err(std::io::Error::other)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => TrustFile::default(),
            Err(e) => return Err(e),
        };
        Ok(Self { path: path.to_path_buf(), file })
    }

    pub fn add(&mut self, fp: Fingerprint, name: String) {
        let added_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        self.file.devices.retain(|d| d.fingerprint != fp);
        self.file.devices.push(TrustedDevice { fingerprint: fp, name, added_at });
    }

    pub fn remove(&mut self, fp: &Fingerprint) {
        self.file.devices.retain(|d| d.fingerprint != *fp);
    }

    pub fn contains(&self, fp: &Fingerprint) -> bool {
        self.file.devices.iter().any(|d| d.fingerprint == *fp)
    }

    pub fn list(&self) -> Vec<TrustedDevice> {
        self.file.devices.clone()
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.file).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::Fingerprint;

    #[test]
    fn trust_store_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trusted.json");
        let fp = Fingerprint([7u8; 32]);
        let mut t = TrustStore::load(&path).unwrap();
        assert!(!t.contains(&fp));
        t.add(fp, "POCO X4 GT".into());
        t.save().unwrap();
        let t2 = TrustStore::load(&path).unwrap();
        assert!(t2.contains(&fp));
        assert_eq!(t2.list()[0].name, "POCO X4 GT");
        let mut t3 = t2;
        t3.remove(&fp);
        assert!(!t3.contains(&fp));
    }

    #[test]
    fn add_same_device_twice_keeps_one_entry() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = TrustStore::load(&dir.path().join("t.json")).unwrap();
        t.add(Fingerprint([1; 32]), "a".into());
        t.add(Fingerprint([1; 32]), "renamed".into());
        assert_eq!(t.list().len(), 1);
        assert_eq!(t.list()[0].name, "renamed");
    }
}
