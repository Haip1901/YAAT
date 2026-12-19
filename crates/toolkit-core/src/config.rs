use crate::error::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::RwLock,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub adb_path: Option<String>,
    /// Android user id passed as `--user` to pm (0 = owner).
    pub user_id: u32,
    /// "system" | "dark" | "light"
    pub theme: String,
    pub auto_update_lists: bool,
    pub auto_backup_before_change: bool,
    pub tcpip_port: u16,
    pub last_serial: Option<String>,
    pub fetch_icons: bool,
    /// Private adb server port (0 = adb default 5037).
    pub adb_server_port: u16,
    /// Keep a private, auto-updated copy of Google's platform-tools and prefer it.
    pub auto_platform_tools: bool,
    /// Download and keep scrcpy up to date automatically.
    pub auto_scrcpy: bool,
    /// Check GitHub for a newer YAAT release when the app opens.
    pub auto_app_update: bool,
    /// Keep wireless devices connected (mDNS ports and remembered tcpip addresses).
    pub auto_wifi_reconnect: bool,
    /// Fixed `ip:port` addresses (tcpip mode) to reconnect to.
    pub wifi_known: Vec<String>,
    /// "auto" (follow the system), "vi" or "en".
    pub language: String,
    /// "" = built-in green, "system" = Windows accent colour, or "#rrggbb".
    pub accent: String,
    /// Tint the background with the accent (Material You / Monet look).
    pub monet: bool,
    /// Battery current sign per device serial, from the "calibrate" button of the hardware monitor:
    /// Per phone (serial): how to read the battery current (sign, x10, dual cell).
    pub battery_fix: std::collections::BTreeMap<String, crate::perf::BatteryFix>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            adb_path: None,
            user_id: 0,
            theme: "system".into(),
            auto_update_lists: true,
            auto_backup_before_change: true,
            tcpip_port: 5555,
            last_serial: None,
            fetch_icons: true,
            adb_server_port: 5038,
            auto_platform_tools: true,
            auto_scrcpy: true,
            auto_app_update: true,
            auto_wifi_reconnect: true,
            wifi_known: vec![],
            language: "auto".into(),
            accent: String::new(),
            monet: false,
            battery_fix: Default::default(),
        }
    }
}

pub struct ConfigStore {
    path: PathBuf,
    cur: RwLock<Config>,
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

impl ConfigStore {
    pub fn load(path: PathBuf) -> Self {
        let cur = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Config>(&b).ok())
            .unwrap_or_default();
        Self { path, cur: RwLock::new(cur) }
    }

    pub fn get(&self) -> Config {
        self.cur.read().unwrap().clone()
    }

    pub fn set(&self, c: Config) -> Result<()> {
        write_atomic(&self.path, &serde_json::to_vec_pretty(&c)?)?;
        *self.cur.write().unwrap() = c;
        Ok(())
    }

    pub fn update(&self, f: impl FnOnce(&mut Config)) -> Result<Config> {
        let mut c = self.get();
        f(&mut c);
        self.set(c.clone())?;
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        let s = ConfigStore::load(p.clone());
        assert_eq!(s.get().tcpip_port, 5555);
        s.update(|c| c.theme = "dark".into()).unwrap();
        let s2 = ConfigStore::load(p);
        assert_eq!(s2.get().theme, "dark");
    }

    #[test]
    fn tolerates_partial_and_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        fs::write(&p, br#"{"theme":"light","unknownField":1}"#).unwrap();
        assert_eq!(ConfigStore::load(p.clone()).get().theme, "light");
        fs::write(&p, b"not json").unwrap();
        assert_eq!(ConfigStore::load(p).get().theme, "system");
    }
}
