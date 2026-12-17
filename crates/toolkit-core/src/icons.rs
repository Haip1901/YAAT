//! Host-side cache of app labels and icons. Icons are produced on the device
//! (see helper.rs) because only Android can correctly render adaptive/vector
//! icons. One PNG per package on disk + a small JSON index.

use crate::{config::write_atomic, error::Result};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::PathBuf, sync::Mutex};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Entry {
    version: u64,
    label: Option<String>,
    has_icon: bool,
    /// Entries written before version/size existed lack this and are fetched once more.
    #[serde(default)]
    meta: bool,
    #[serde(default)]
    version_name: Option<String>,
    #[serde(default)]
    apk_bytes: i64,
    #[serde(default)]
    total_bytes: i64,
}

/// What the helper reported next to the icon.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AppMeta {
    pub version_name: Option<String>,
    pub apk_bytes: i64,
    pub total_bytes: i64,
}

pub struct IconStore {
    dir: PathBuf,
    index: Mutex<HashMap<String, Entry>>,
}

fn safe_name(pkg: &str) -> bool {
    !pkg.is_empty() && pkg.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
}

impl IconStore {
    pub fn open(dir: PathBuf) -> Self {
        let index = fs::read(dir.join("index.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self { dir, index: Mutex::new(index) }
    }

    fn png_path(&self, pkg: &str) -> PathBuf {
        self.dir.join(format!("{pkg}.png"))
    }

    pub fn label(&self, pkg: &str) -> Option<String> {
        self.index.lock().unwrap().get(pkg).and_then(|e| e.label.clone())
    }

    pub fn meta(&self, pkg: &str) -> Option<AppMeta> {
        self.index.lock().unwrap().get(pkg).filter(|e| e.meta).map(|e| AppMeta {
            version_name: e.version_name.clone().filter(|v| !v.is_empty()),
            apk_bytes: e.apk_bytes,
            total_bytes: e.total_bytes,
        })
    }

    pub fn has_icon(&self, pkg: &str) -> bool {
        self.index.lock().unwrap().get(pkg).is_some_and(|e| e.has_icon)
    }

    pub fn png(&self, pkg: &str) -> Option<Vec<u8>> {
        if !safe_name(pkg) {
            return None;
        }
        fs::read(self.png_path(pkg)).ok()
    }

    /// True when we never fetched this package, or its version changed.
    /// Failures are remembered per version, so a broken icon is not retried forever.
    pub fn needs_fetch(&self, pkg: &str, version: u64) -> bool {
        match self.index.lock().unwrap().get(pkg) {
            None => true,
            Some(e) => !e.meta || (version != 0 && e.version != version),
        }
    }

    pub fn put(&self, pkg: &str, version: u64, label: Option<String>, png: Option<&[u8]>, meta: Option<AppMeta>) -> Result<()> {
        if !safe_name(pkg) {
            return Ok(());
        }
        if let Some(bytes) = png {
            fs::create_dir_all(&self.dir)?;
            fs::write(self.png_path(pkg), bytes)?;
        }
        self.index.lock().unwrap().insert(
            pkg.to_string(),
            Entry {
                version,
                label,
                has_icon: png.is_some(),
                meta: meta.is_some(),
                version_name: meta.as_ref().and_then(|m| m.version_name.clone()),
                apk_bytes: meta.as_ref().map_or(0, |m| m.apk_bytes),
                total_bytes: meta.as_ref().map_or(0, |m| m.total_bytes),
            },
        );
        Ok(())
    }

    pub fn flush(&self) -> Result<()> {
        let bytes = serde_json::to_vec(&*self.index.lock().unwrap())?;
        write_atomic(&self.dir.join("index.json"), &bytes)
    }

    pub fn clear(&self) -> Result<()> {
        self.index.lock().unwrap().clear();
        if self.dir.exists() {
            fs::remove_dir_all(&self.dir)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_and_invalidates_by_version() {
        let d = tempfile::tempdir().unwrap();
        let s = IconStore::open(d.path().join("icons"));
        assert!(s.needs_fetch("com.a", 1));
        s.put("com.a", 1, Some("A".into()), Some(b"png"), Some(AppMeta { version_name: Some("1.0".into()), apk_bytes: 5, total_bytes: -1 })).unwrap();
        s.flush().unwrap();
        let s = IconStore::open(d.path().join("icons"));
        assert!(!s.needs_fetch("com.a", 1));
        assert!(s.needs_fetch("com.a", 2));
        assert!(!s.needs_fetch("com.a", 0)); // unknown version never refetches
        assert_eq!(s.label("com.a").as_deref(), Some("A"));
        assert_eq!(s.meta("com.a").unwrap().version_name.as_deref(), Some("1.0"));
        // an entry cached before meta existed is fetched again, once
        s.put("com.old", 1, Some("O".into()), None, None).unwrap();
        assert!(s.needs_fetch("com.old", 1));
        assert_eq!(s.png("com.a").unwrap(), b"png");
        assert!(s.png("../evil").is_none());
    }
}
