//! Fastboot (bootloader) mode: identify a phone with `fastboot getvar all`. Read-only plus a few
//! whitelisted reboots. There is deliberately no flash / unlock / erase here.

use crate::adb::{is_safe_token, Adb};
use crate::{Error, Result};
use serde::Serialize;
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::process::Command;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FastbootInfo {
    pub serial: String,
    pub product: Option<String>,
    pub variant: Option<String>,
    pub bootloader: Option<String>,
    pub baseband: Option<String>,
    pub secure: Option<bool>,
    pub unlocked: Option<bool>,
    pub slot: Option<String>,
    pub slot_count: Option<u32>,
    pub userspace: Option<bool>,
    pub max_download: Option<String>,
    pub battery_mv: Option<String>,
    pub hw_revision: Option<String>,
    /// every variable, in the order the device reported them
    pub vars: Vec<(String, String)>,
}

fn exe() -> &'static str {
    if cfg!(windows) {
        "fastboot.exe"
    } else {
        "fastboot"
    }
}

/// fastboot lives next to adb in platform-tools; fall back to PATH.
pub fn resolve(adb: &Adb) -> Result<PathBuf> {
    if let Ok(a) = adb.resolve() {
        if let Some(dir) = a.parent() {
            let c = dir.join(exe());
            if c.is_file() {
                return Ok(c);
            }
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let c = dir.join(exe());
            if c.is_file() {
                return Ok(c);
            }
        }
    }
    Err(Error::other("Không tìm thấy fastboot. Bật “Tự tải platform-tools” trong Cài đặt."))
}

async fn run(adb: &Adb, args: &[&str], dur: Duration) -> Result<(String, String, bool)> {
    let mut cmd = Command::new(resolve(adb)?);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(dur, cmd.output()).await.map_err(|_| Error::Timeout)??;
    Ok((
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
        out.status.success(),
    ))
}

/// `SERIAL\tfastboot` lines (fastbootd reports the same way).
pub fn parse_devices(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let (s, st) = (it.next()?, it.next()?);
            st.starts_with("fastboot").then(|| s.to_string())
        })
        .collect()
}

pub async fn devices(adb: &Adb) -> Result<Vec<String>> {
    let (o, e, _) = run(adb, &["devices"], Duration::from_secs(8)).await?;
    Ok(parse_devices(&format!("{o}\n{e}")))
}

/// `(bootloader) key: value` or `key: value`; the same key can repeat (partition-size:...).
pub fn parse_getvar(serial: &str, text: &str) -> FastbootInfo {
    let mut info = FastbootInfo { serial: serial.to_string(), ..Default::default() };
    for l in text.lines() {
        let l = l.trim().trim_start_matches("(bootloader)").trim();
        let Some((k, v)) = l.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() || k.contains(' ') || k == "Finished" || k == "Sending" || k == "OKAY" {
            continue;
        }
        info.vars.push((k.to_string(), v.to_string()));
    }
    let get = |k: &str| info.vars.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
    let yes = |k: &str| get(k).map(|v| matches!(v.as_str(), "yes" | "true" | "1"));
    info.product = get("product");
    info.variant = get("variant");
    info.bootloader = get("version-bootloader");
    info.baseband = get("version-baseband");
    info.secure = yes("secure");
    info.unlocked = yes("unlocked");
    info.slot = get("current-slot");
    info.slot_count = get("slot-count").and_then(|v| v.parse().ok());
    info.userspace = yes("is-userspace");
    info.max_download = get("max-download-size");
    info.battery_mv = get("battery-voltage");
    info.hw_revision = get("hw-revision");
    info
}

pub async fn info(adb: &Adb, serial: &str) -> Result<FastbootInfo> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    // getvar prints to stderr; both streams are merged so either layout parses
    let (o, e, _) = run(adb, &["-s", serial, "getvar", "all"], Duration::from_secs(25)).await?;
    let info = parse_getvar(serial, &format!("{e}\n{o}"));
    if info.vars.is_empty() {
        return Err(Error::other("Máy không trả lời fastboot. Kiểm tra cáp và driver USB (Google USB / bootloader)."));
    }
    Ok(info)
}

pub async fn reboot(adb: &Adb, serial: &str, mode: &str) -> Result<()> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let args: Vec<&str> = match mode {
        "system" => vec!["-s", serial, "reboot"],
        "bootloader" | "recovery" | "fastboot" => vec!["-s", serial, "reboot", mode],
        _ => return Err(Error::other("Chế độ khởi động không hợp lệ")),
    };
    let (_, e, ok) = run(adb, &args, Duration::from_secs(15)).await?;
    if !ok && e.to_lowercase().contains("fail") {
        return Err(Error::other(e.trim().to_string()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_and_getvar() {
        assert_eq!(parse_devices("ABC123\tfastboot\nXYZ\tfastbootd\n"), vec!["ABC123", "XYZ"]);
        assert!(parse_devices("").is_empty());
        let t = "(bootloader) product: marlin\n(bootloader) unlocked: yes\n(bootloader) secure: no\n(bootloader) current-slot: a\n(bootloader) slot-count: 2\n(bootloader) version-bootloader: 1.2\n(bootloader) max-download-size: 0x20000000\nall: \nFinished. Total time: 0.1s\n";
        let i = parse_getvar("ABC", t);
        assert_eq!(i.product.as_deref(), Some("marlin"));
        assert_eq!(i.unlocked, Some(true));
        assert_eq!(i.secure, Some(false));
        assert_eq!((i.slot.as_deref(), i.slot_count), (Some("a"), Some(2)));
        assert_eq!(i.max_download.as_deref(), Some("0x20000000"));
        assert!(i.vars.iter().all(|(k, _)| k != "Finished."));
    }
}
