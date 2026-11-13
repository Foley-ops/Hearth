//! Content-addressed blob storage at `<data_dir>/blobs/<first2>/<sha256>`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::{CoreError, CoreResult};

#[derive(Debug, Clone)]
pub struct BlobStore {
    root: PathBuf,
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl BlobStore {
    /// The same store for one household (hosted mode): `<root>/tenants/<household>`.
    pub fn scoped(&self, household_id: &str) -> Self {
        let safe: String = household_id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        Self { root: self.root.join("tenants").join(safe) }
    }

    /// A store rooted at `<data_dir>/blobs`.
    pub fn new(data_dir: &Path) -> Self {
        Self { root: data_dir.join("blobs") }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn path_for(&self, hash: &str) -> CoreResult<PathBuf> {
        if !valid_hash(hash) {
            return Err(CoreError::invalid("hash", "not a sha256 hash"));
        }
        Ok(self.root.join(&hash[..2]).join(hash))
    }

    pub fn hash_of(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    /// Store bytes; identical content is stored once. Returns the sha256 hex hash.
    pub fn put(&self, bytes: &[u8]) -> CoreResult<String> {
        let hash = Self::hash_of(bytes);
        let path = self.path_for(&hash)?;
        if !path.exists() {
            std::fs::create_dir_all(path.parent().expect("blob path has a parent")).map_err(CoreError::internal)?;
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, bytes).map_err(CoreError::internal)?;
            std::fs::rename(&tmp, &path).map_err(CoreError::internal)?;
        }
        Ok(hash)
    }

    pub fn get(&self, hash: &str) -> CoreResult<Vec<u8>> {
        let path = self.path_for(hash)?;
        std::fs::read(&path).map_err(|_| CoreError::not_found("blob"))
    }

    pub fn exists(&self, hash: &str) -> bool {
        self.path_for(hash).map(|p| p.exists()).unwrap_or(false)
    }

    /// Every stored hash.
    pub fn all(&self) -> CoreResult<Vec<String>> {
        let mut out = Vec::new();
        let Ok(dirs) = std::fs::read_dir(&self.root) else {
            return Ok(out);
        };
        for dir in dirs.flatten() {
            if let Ok(files) = std::fs::read_dir(dir.path()) {
                for f in files.flatten() {
                    let name = f.file_name().to_string_lossy().to_string();
                    if valid_hash(&name) {
                        out.push(name);
                    }
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Delete every blob not in `referenced`. Returns how many were removed.
    pub fn gc(&self, referenced: &HashSet<String>) -> CoreResult<usize> {
        let mut removed = 0;
        for hash in self.all()? {
            if !referenced.contains(&hash) {
                std::fs::remove_file(self.path_for(&hash)?).map_err(CoreError::internal)?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (BlobStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("hearth-blobs-{}", crate::ids::new_id()));
        (BlobStore::new(&dir), dir)
    }

    #[test]
    fn same_bytes_same_hash_stored_once() {
        let (store, dir) = temp_store();
        let a = store.put(b"hello").unwrap();
        let b = store.put(b"hello").unwrap();
        assert_eq!(a, b);
        assert_eq!(store.all().unwrap().len(), 1);
        assert!(store.exists(&a));
        assert_eq!(store.get(&a).unwrap(), b"hello");
        assert!(store.get("../../etc/passwd").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn gc_deletes_unreferenced_only() {
        let (store, dir) = temp_store();
        let keep = store.put(b"keep").unwrap();
        let drop = store.put(b"drop").unwrap();
        let removed = store.gc(&HashSet::from([keep.clone()])).unwrap();
        assert_eq!(removed, 1);
        assert!(store.exists(&keep));
        assert!(!store.exists(&drop));
        let _ = std::fs::remove_dir_all(dir);
    }
}
