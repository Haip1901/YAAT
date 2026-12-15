//! The user's own database of ad / toxic apps. A plain JSON file so it can be
//! edited by hand, shared, or kept in git.

use crate::{config::write_atomic, error::Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::RwLock,
    time::{SystemTime, UNIX_EPOCH},
};

/// File name inside the app data folder. Rename here to rename the database.
pub const DB_FILE: &str = "hai-ads.json";
pub const DB_NAME: &str = "Hai Ads DB";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DbEntry {
    pub label: Option<String>,
    pub note: String,
    /// Unix seconds.
    pub added: u64,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DbFile {
    name: String,
    version: u32,
    /// package name -> why it is in the database
    packages: BTreeMap<String, DbEntry>,
    /// "Not an ad app" decisions; never flagged again
    allow: BTreeSet<String>,
    /// Whitelist by prefix (e.g. `com.google.` or `com.mycompany.`); never flagged
    allow_prefixes: BTreeSet<String>,
    /// Extra ad-SDK package prefixes of your own
    sdk_prefixes: Vec<String>,
}

pub struct Blocklist {
    path: PathBuf,
    inner: RwLock<DbFile>,
}

fn valid_pkg(p: &str) -> bool {
    crate::adb::is_safe_token(p) && !p.contains(':') && !p.contains('-')
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Blocklist {
    pub fn load(path: PathBuf) -> Self {
        let mut db: DbFile = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        db.name = DB_NAME.to_string();
        db.version = 1;
        Self { path, inner: RwLock::new(db) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn len(&self) -> usize {
        self.inner.read().unwrap().packages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn contains(&self, pkg: &str) -> bool {
        self.inner.read().unwrap().packages.contains_key(pkg)
    }

    /// Whitelisted either exactly or through a prefix entry.
    pub fn is_allowed(&self, pkg: &str) -> bool {
        let db = self.inner.read().unwrap();
        db.allow.contains(pkg) || db.allow_prefixes.iter().any(|p| pkg.starts_with(p.as_str()))
    }

    /// Whitelist entries: exact packages first, then prefixes (which end with '.').
    pub fn allow_list(&self) -> Vec<String> {
        let db = self.inner.read().unwrap();
        db.allow.iter().cloned().chain(db.allow_prefixes.iter().cloned()).collect()
    }

    /// Adds a package, or a prefix when `entry` ends with '.' or '*'.
    pub fn allow_entry(&self, entry: &str) -> Result<()> {
        let e = entry.trim().trim_end_matches('*');
        if e.ends_with('.') {
            let base = e.trim_end_matches('.');
            if base.len() < 3 || !valid_pkg(base) {
                return Err(crate::Error::other("Tên gói không hợp lệ"));
            }
            self.inner.write().unwrap().allow_prefixes.insert(e.to_string());
            self.save()
        } else {
            self.allow(e)
        }
    }

    pub fn unallow(&self, entry: &str) -> Result<()> {
        {
            let mut db = self.inner.write().unwrap();
            db.allow.remove(entry);
            db.allow_prefixes.remove(entry);
        }
        self.save()
    }

    pub fn extra_sdk_prefixes(&self) -> Vec<String> {
        self.inner.read().unwrap().sdk_prefixes.clone()
    }

    pub fn packages(&self) -> Vec<(String, DbEntry)> {
        self.inner.read().unwrap().packages.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    fn save(&self) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(&*self.inner.read().unwrap())?;
        write_atomic(&self.path, &bytes)
    }

    pub fn add(&self, pkg: &str, mut entry: DbEntry) -> Result<bool> {
        if !valid_pkg(pkg) {
            return Err(crate::Error::other("Tên gói không hợp lệ"));
        }
        if entry.added == 0 {
            entry.added = now_secs();
        }
        let is_new = {
            let mut db = self.inner.write().unwrap();
            db.allow.remove(pkg);
            db.packages.insert(pkg.to_string(), entry).is_none()
        };
        self.save()?;
        Ok(is_new)
    }

    pub fn remove(&self, pkg: &str) -> Result<()> {
        self.inner.write().unwrap().packages.remove(pkg);
        self.save()
    }

    /// "This is fine" - never flag it again.
    pub fn allow(&self, pkg: &str) -> Result<()> {
        if !valid_pkg(pkg) {
            return Err(crate::Error::other("Tên gói không hợp lệ"));
        }
        {
            let mut db = self.inner.write().unwrap();
            db.packages.remove(pkg);
            db.allow.insert(pkg.to_string());
        }
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_allow_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(DB_FILE);
        let db = Blocklist::load(p.clone());
        assert!(db.is_empty());
        assert!(db.add("com.bad.app", DbEntry { note: "x".into(), ..Default::default() }).unwrap());
        assert!(!db.add("com.bad.app", DbEntry::default()).unwrap()); // already there
        assert!(db.add("bad; rm", DbEntry::default()).is_err());
        db.allow("com.fine.app").unwrap();
        let db2 = Blocklist::load(p.clone());
        assert!(db2.contains("com.bad.app") && db2.is_allowed("com.fine.app"));
        db2.allow("com.bad.app").unwrap(); // allowing removes it from the toxic list
        assert!(!db2.contains("com.bad.app"));
        db2.allow_entry("com.mycorp.").unwrap();
        assert!(db2.is_allowed("com.mycorp.cleaner") && !db2.is_allowed("com.mycorpx.a"));
        assert!(db2.allow_entry("*").is_err() && db2.allow_entry("a;b.").is_err());
        db2.unallow("com.mycorp.").unwrap();
        assert!(!db2.is_allowed("com.mycorp.cleaner"));
        let text = fs::read_to_string(p).unwrap();
        assert!(text.contains("Hai Ads DB"));
    }
}
