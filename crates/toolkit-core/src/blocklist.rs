//! Two databases of ad / toxic apps:
//! * the **community DB** (`data/ads-db.json` in the repository, compiled into the app, grown by pull requests);
//! * the user's **personal DB** (`hai-ads.json` in the app data folder, plain JSON, editable by hand).
//!
//! A package in either one is "known": it is always reported and pre-selected for removal, no scoring needed.
//! The user's whitelist still wins, and system-critical prefixes are never treated as known.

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
pub const DB_NAME: &str = "My Ads DB";
pub const COMMUNITY_NAME: &str = "YAAT Ads DB";

/// The community database, compiled in. See CONTRIBUTING.md.
const COMMUNITY_JSON: &str = include_str!("../../../data/ads-db.json");

/// Never auto-flagged, even if a database lists them (guards against a bad entry or pull request).
pub const PROTECTED_PREFIXES: &[&str] = &[
    "android.",
    "com.android.",
    "com.google.android.gms",
    "com.google.android.gsf",
    "com.google.android.webview",
    "com.google.android.packageinstaller",
    "com.google.android.permissioncontroller",
    "com.miui.home",
    "com.miui.securitycenter",
    "com.sec.android.app.launcher",
];

pub fn is_protected(pkg: &str) -> bool {
    PROTECTED_PREFIXES.iter().any(|p| pkg.starts_with(p))
}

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
    community: BTreeMap<String, DbEntry>,
}

/// Parses a community database file; a package listed twice is an error.
pub fn parse_community(json: &str) -> std::result::Result<BTreeMap<String, DbEntry>, String> {
    use serde::de::{MapAccess, Visitor};
    struct Pairs(Vec<(String, DbEntry)>);
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Pairs;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map of package name to entry")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> std::result::Result<Pairs, A::Error> {
            let mut v = Vec::new();
            while let Some(kv) = m.next_entry::<String, DbEntry>()? {
                v.push(kv);
            }
            Ok(Pairs(v))
        }
    }
    impl<'de> Deserialize<'de> for Pairs {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            d.deserialize_map(V)
        }
    }
    #[derive(Deserialize)]
    struct File {
        packages: Pairs,
    }
    let f: File = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for (k, v) in f.packages.0 {
        if out.insert(k.clone(), v).is_some() {
            return Err(format!("{k} is listed twice"));
        }
    }
    Ok(out)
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
        let community = parse_community(COMMUNITY_JSON).unwrap_or_default();
        Self { path, inner: RwLock::new(db), community }
    }

    /// Number of packages in the community database shipped with this build.
    pub fn community_len(&self) -> usize {
        self.community.len()
    }

    /// In the community or personal database (and not protected): always reported, always pre-selected.
    pub fn is_known(&self, pkg: &str) -> bool {
        !is_protected(pkg) && (self.community.contains_key(pkg) || self.contains(pkg))
    }

    /// Where a known package is listed and why.
    pub fn known_entry(&self, pkg: &str) -> Option<(&'static str, DbEntry)> {
        if is_protected(pkg) {
            return None;
        }
        if let Some(e) = self.community.get(pkg) {
            return Some((COMMUNITY_NAME, e.clone()));
        }
        self.inner.read().unwrap().packages.get(pkg).map(|e| (DB_NAME, e.clone()))
    }

    /// Personal packages in the format of `data/ads-db.json`, ready to paste into a pull request.
    pub fn export_json(&self) -> String {
        let pkgs: BTreeMap<String, serde_json::Value> = self
            .inner
            .read()
            .unwrap()
            .packages
            .iter()
            .filter(|(p, _)| !self.community.contains_key(*p) && !is_protected(p))
            .map(|(p, e)| {
                let mut o = serde_json::Map::new();
                if let Some(l) = &e.label {
                    o.insert("label".into(), l.clone().into());
                }
                let reasons: Vec<&String> = e.reasons.iter().take(3).collect();
                if !reasons.is_empty() {
                    o.insert("reasons".into(), serde_json::json!(reasons));
                }
                (p.clone(), serde_json::Value::Object(o))
            })
            .collect();
        serde_json::to_string_pretty(&serde_json::json!({ "name": COMMUNITY_NAME, "version": 1, "packages": pkgs })).unwrap_or_default()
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
    fn community_db_is_valid() {
        let map = parse_community(COMMUNITY_JSON).expect("data/ads-db.json must parse without duplicates");
        for (pkg, e) in &map {
            assert!(valid_pkg(pkg), "invalid package name: {pkg}");
            assert!(!is_protected(pkg), "protected package must not be listed: {pkg}");
            assert!(!crate::adware::is_trusted(pkg), "trusted package must not be listed: {pkg}");
            assert!(e.note.chars().count() <= 200, "note too long: {pkg}");
            assert!(e.reasons.len() <= 3, "too many reasons: {pkg}");
        }
    }

    #[test]
    fn protected_packages_are_never_known() {
        let d = tempfile::tempdir().unwrap();
        let db = Blocklist::load(d.path().join(DB_FILE));
        db.add("com.android.systemui", DbEntry::default()).unwrap();
        assert!(!db.is_known("com.android.systemui"));
        db.add("com.bad.app", DbEntry::default()).unwrap();
        assert!(db.is_known("com.bad.app"));
        assert!(db.known_entry("com.bad.app").is_some());
    }

    #[test]
    fn export_skips_community_and_roundtrips() {
        let d = tempfile::tempdir().unwrap();
        let db = Blocklist::load(d.path().join(DB_FILE));
        db.add("com.mine.only", DbEntry { note: "n".into(), ..Default::default() }).unwrap();
        let out = db.export_json();
        let parsed = parse_community(&out).unwrap();
        assert!(parsed.contains_key("com.mine.only"));
    }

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
        assert!(text.contains(DB_NAME));
    }
}
