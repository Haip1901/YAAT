//! UAD-ng package database (https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation).
//! The data file is GPL-3.0; a snapshot is bundled and refreshed on app start.

use crate::{config::write_atomic, error::{Error, Result}};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{Arc, RwLock},
    time::Duration,
};

pub const LIST_URL: &str = "https://raw.githubusercontent.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation/main/resources/assets/uad_lists.json";
static BUNDLED: &[u8] = include_bytes!("../assets/uad_lists.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Safety {
    Safe,
    Advanced,
    Expert,
    Danger,
    Unknown,
}

impl Safety {
    fn from_removal(s: &str) -> Self {
        match s {
            "Recommended" => Safety::Safe,
            "Advanced" => Safety::Advanced,
            "Expert" => Safety::Expert,
            "Unsafe" => Safety::Danger,
            _ => Safety::Unknown,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawEntry {
    #[serde(default)]
    list: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    dependencies: Vec<String>,
    #[serde(default, rename = "neededBy")]
    needed_by: Vec<String>,
    #[serde(default)]
    removal: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UadEntry {
    pub list: String,
    pub description: String,
    pub dependencies: Vec<String>,
    pub needed_by: Vec<String>,
    pub safety: Safety,
}

#[derive(Debug, Default)]
pub struct UadDb {
    map: HashMap<String, UadEntry>,
}

impl UadDb {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let raw: HashMap<String, RawEntry> = serde_json::from_slice(bytes)?;
        if raw.len() < 100 {
            return Err(Error::other("uad_lists.json có vẻ không hợp lệ (quá ít mục)"));
        }
        let map = raw
            .into_iter()
            .map(|(k, v)| {
                let safety = Safety::from_removal(&v.removal);
                (
                    k,
                    UadEntry {
                        list: v.list,
                        description: v.description,
                        dependencies: v.dependencies,
                        needed_by: v.needed_by,
                        safety,
                    },
                )
            })
            .collect();
        Ok(Self { map })
    }

    pub fn get(&self, package: &str) -> Option<&UadEntry> {
        self.map.get(package)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOutcome {
    pub updated: bool,
    pub count: usize,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Meta {
    etag: Option<String>,
}

pub struct UadStore {
    file: PathBuf,
    meta_file: PathBuf,
    db: RwLock<Arc<UadDb>>,
}

impl UadStore {
    /// Loads the cached list if valid, otherwise the bundled snapshot.
    pub fn load(dir: PathBuf) -> Self {
        let file = dir.join("uad_lists.json");
        let meta_file = dir.join("uad_lists.meta.json");
        let db = fs::read(&file)
            .ok()
            .and_then(|b| UadDb::parse(&b).ok())
            .or_else(|| UadDb::parse(BUNDLED).ok())
            .unwrap_or_default();
        Self { file, meta_file, db: RwLock::new(Arc::new(db)) }
    }

    pub fn current(&self) -> Arc<UadDb> {
        self.db.read().unwrap().clone()
    }

    /// Conditional download (ETag). Never replaces the cache with an invalid file.
    pub async fn update(self: &Arc<Self>) -> Result<UpdateOutcome> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.update_blocking())
            .await
            .map_err(|e| Error::other(e.to_string()))?
    }

    fn update_blocking(&self) -> Result<UpdateOutcome> {
        let meta: Meta = fs::read(&self.meta_file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();

        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .build();
        let mut req = agent.get(LIST_URL).set("User-Agent", "adb-toolkit");
        // Only send the ETag if we also have a cached file to fall back on.
        if let (Some(etag), true) = (&meta.etag, self.file.exists()) {
            req = req.set("If-None-Match", etag);
        }
        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(304, _)) => {
                return Ok(UpdateOutcome { updated: false, count: self.current().len() });
            }
            Err(e) => return Err(Error::other(format!("Không tải được danh sách UAD: {e}"))),
        };
        // ureq 2 returns 304 as a normal response with an empty body, not as an error.
        if resp.status() == 304 {
            return Ok(UpdateOutcome { updated: false, count: self.current().len() });
        }
        let etag = resp.header("ETag").map(str::to_string);
        let mut bytes = Vec::with_capacity(2_000_000);
        std::io::Read::read_to_end(&mut resp.into_reader().take(32_000_000), &mut bytes)?;
        if bytes.is_empty() {
            return Err(Error::other("Máy chủ trả về dữ liệu rỗng (mạng/proxy/GitHub chặn?). Giữ danh sách hiện có, thử lại sau."));
        }
        let db = UadDb::parse(&bytes).map_err(|_| Error::other("Danh sách tải về bị lỗi, giữ danh sách hiện có."))?; // validate before touching the cache
        write_atomic(&self.file, &bytes)?;
        write_atomic(&self.meta_file, &serde_json::to_vec(&Meta { etag })?)?;
        let count = db.len();
        *self.db.write().unwrap() = Arc::new(db);
        Ok(UpdateOutcome { updated: true, count })
    }
}

use std::io::Read as _;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_list_parses_and_maps_safety() {
        let db = UadDb::parse(BUNDLED).expect("bundled list must parse");
        assert!(db.len() > 4000, "len={}", db.len());
        let e = db.get("android.ext.shared").unwrap();
        assert_eq!(e.safety, Safety::Danger);
        let e = db.get("org.lineageos.jelly").unwrap();
        assert_eq!(e.safety, Safety::Safe);
        assert!(db.get("com.does.not.exist").is_none());
    }

    #[test]
    fn rejects_tiny_or_broken() {
        assert!(UadDb::parse(b"{}").is_err());
        assert!(UadDb::parse(b"<html>").is_err());
    }
}
