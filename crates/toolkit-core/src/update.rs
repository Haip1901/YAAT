//! Self-update from GitHub releases (https://github.com/Haip1901/YAAT).
//! Check = one read-only GitHub API call. Install = download the release's `.exe` installer into the temp
//! folder and launch it; the user sees the normal installer. The download URL must live under this repo's
//! releases, nothing else is ever fetched or run.

use crate::{Error, Result};
use serde::Serialize;
use std::{io::Read, path::PathBuf, time::Duration};

pub const REPO: &str = "Haip1901/YAAT";
pub const REPO_URL: &str = "https://github.com/Haip1901/YAAT";
const DOWNLOAD_PREFIX: &str = "https://github.com/Haip1901/YAAT/releases/download/";
const MAX_INSTALLER: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: Option<String>,
    pub available: bool,
    pub notes: String,
    pub page_url: String,
    /// installer `.exe` (None when the release has no installer attached)
    pub asset_url: Option<String>,
    pub asset_name: Option<String>,
}

/// `v1.2.3`, `1.2.3-beta` -> (1,2,3). Anything unparsable is None.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.');
    let a = it.next()?.parse().ok()?;
    let b = it.next().unwrap_or("0").parse().ok()?;
    let c = it.next().unwrap_or("0").parse().ok()?;
    Some((a, b, c))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Only installers hosted in this repo's releases are acceptable.
pub fn valid_asset_url(url: &str) -> bool {
    url.starts_with(DOWNLOAD_PREFIX) && url.to_lowercase().ends_with(".exe") && !url.contains("..") && !url.contains(' ')
}

pub fn parse_release(current: &str, json: &str) -> Result<UpdateInfo> {
    let v: serde_json::Value = serde_json::from_str(json)?;
    let tag = v["tag_name"].as_str().unwrap_or("").to_string();
    let mut info = UpdateInfo { current: current.to_string(), page_url: v["html_url"].as_str().unwrap_or(REPO_URL).to_string(), ..Default::default() };
    if tag.is_empty() || v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Ok(info);
    }
    info.latest = Some(tag.trim_start_matches(['v', 'V']).to_string());
    info.available = is_newer(&tag, current);
    info.notes = v["body"].as_str().unwrap_or("").chars().take(1500).collect();
    if !info.page_url.starts_with(REPO_URL) {
        info.page_url = format!("{REPO_URL}/releases");
    }
    if let Some(assets) = v["assets"].as_array() {
        let pick = assets
            .iter()
            .filter_map(|a| Some((a["name"].as_str()?, a["browser_download_url"].as_str()?)))
            .filter(|(n, u)| n.to_lowercase().ends_with(".exe") && valid_asset_url(u))
            .min_by_key(|(n, _)| (!n.to_lowercase().contains("setup")) as u8);
        if let Some((n, u)) = pick {
            info.asset_name = Some(n.to_string());
            info.asset_url = Some(u.to_string());
        }
    }
    Ok(info)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(600)).build()
}

pub fn check_blocking(current: &str) -> Result<UpdateInfo> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    match agent().get(&url).set("User-Agent", "YAAT").set("Accept", "application/vnd.github+json").timeout(Duration::from_secs(15)).call() {
        Ok(r) => {
            let mut body = String::new();
            r.into_reader().take(1_000_000).read_to_string(&mut body)?;
            parse_release(current, &body)
        }
        // no release published yet
        Err(ureq::Error::Status(404, _)) => Ok(UpdateInfo { current: current.to_string(), page_url: format!("{REPO_URL}/releases"), ..Default::default() }),
        Err(e) => Err(Error::other(format!("Không kiểm tra được bản cập nhật: {e}"))),
    }
}

pub async fn check(current: String) -> Result<UpdateInfo> {
    tokio::task::spawn_blocking(move || check_blocking(&current)).await.map_err(|e| Error::other(e.to_string()))?
}

/// Downloads the installer to the temp folder and starts it. Returns its path.
pub fn download_and_run_blocking(asset_url: &str) -> Result<PathBuf> {
    if !valid_asset_url(asset_url) {
        return Err(Error::other("Link cài đặt không hợp lệ"));
    }
    let r = agent().get(asset_url).set("User-Agent", "YAAT").call().map_err(|e| Error::other(format!("Tải bản cập nhật lỗi: {e}")))?;
    let mut buf = Vec::new();
    r.into_reader().take(MAX_INSTALLER).read_to_end(&mut buf)?;
    if buf.len() < 1_000_000 || &buf[..2] != b"MZ" {
        return Err(Error::other("File tải về không phải bộ cài hợp lệ"));
    }
    let path = std::env::temp_dir().join("YAAT-setup.exe");
    std::fs::write(&path, &buf)?;
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(&path);
    cmd.spawn().map_err(|e| Error::other(format!("Không chạy được bộ cài: {e}")))?;
    Ok(path)
}

pub async fn download_and_run(asset_url: String) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || download_and_run_blocking(&asset_url)).await.map_err(|e| Error::other(e.to_string()))?
}

/// Pages we are willing to open in the browser for the user.
pub fn valid_page_url(url: &str) -> bool {
    (url == REPO_URL || url.starts_with(&format!("{REPO_URL}/")) || url == "https://github.com/Haip1901") && !url.contains(' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare() {
        assert!(is_newer("v1.0.1", "1.0.0"));
        assert!(is_newer("1.1.0", "1.0.9"));
        assert!(is_newer("v2.0.0", "1.9.9"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("0.9.0", "1.0.0"));
        assert!(!is_newer("garbage", "1.0.0"));
        assert_eq!(parse_version("v1.2.3-beta.1"), Some((1, 2, 3)));
    }

    #[test]
    fn only_repo_installers() {
        assert!(valid_asset_url("https://github.com/Haip1901/YAAT/releases/download/v1.0.1/YAAT_1.0.1_x64-setup.exe"));
        assert!(!valid_asset_url("https://github.com/evil/YAAT/releases/download/v1/a.exe"));
        assert!(!valid_asset_url("https://github.com/Haip1901/YAAT/releases/download/v1/a.zip"));
        assert!(!valid_asset_url("https://example.com/Haip1901/YAAT/releases/download/a.exe"));
        assert!(valid_page_url("https://github.com/Haip1901/YAAT") && valid_page_url("https://github.com/Haip1901/YAAT/releases"));
        assert!(!valid_page_url("https://github.com/Haip1901/YAATevil") && !valid_page_url("file:///c:/x"));
    }

    #[test]
    fn parses_release() {
        let j = r#"{"tag_name":"v1.2.0","html_url":"https://github.com/Haip1901/YAAT/releases/tag/v1.2.0","body":"notes","draft":false,"prerelease":false,
          "assets":[{"name":"YAAT_1.2.0_x64-setup.exe","browser_download_url":"https://github.com/Haip1901/YAAT/releases/download/v1.2.0/YAAT_1.2.0_x64-setup.exe"},
                    {"name":"x.zip","browser_download_url":"https://github.com/Haip1901/YAAT/releases/download/v1.2.0/x.zip"}]}"#;
        let i = parse_release("1.0.0", j).unwrap();
        assert!(i.available);
        assert_eq!(i.latest.as_deref(), Some("1.2.0"));
        assert_eq!(i.asset_name.as_deref(), Some("YAAT_1.2.0_x64-setup.exe"));
        let same = parse_release("1.2.0", j).unwrap();
        assert!(!same.available);
        let pre = parse_release("1.0.0", r#"{"tag_name":"v9.0.0","prerelease":true}"#).unwrap();
        assert!(!pre.available && pre.latest.is_none());
    }
}
