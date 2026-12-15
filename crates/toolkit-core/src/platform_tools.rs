//! Keeps a private copy of Google's platform-tools (adb) up to date.
//!
//! Old or mismatched adb binaries (the one in PATH, the one shipped by 3uTools,
//! Mi Flash...) caused most of the flaky connection errors, so the app downloads
//! the official zip into `<app data>/platform-tools/` and prefers it over anything else.
//! The folder path never changes, so the firewall rule for its adb.exe stays valid.

use crate::{
    config::write_atomic,
    error::{Error, Result},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
const URL: &str = "https://dl.google.com/android/repository/platform-tools-latest-windows.zip";
#[cfg(target_os = "macos")]
const URL: &str = "https://dl.google.com/android/repository/platform-tools-latest-darwin.zip";
#[cfg(all(not(windows), not(target_os = "macos")))]
const URL: &str = "https://dl.google.com/android/repository/platform-tools-latest-linux.zip";

pub const DIR_NAME: &str = "platform-tools";
const META_FILE: &str = "platform-tools.meta.json";
const MAX_ZIP: u64 = 150_000_000;
/// Do not ask Google more than once per this many seconds on automatic checks.
const CHECK_EVERY: u64 = 12 * 3600;

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Meta {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub length: Option<u64>,
    /// Unix seconds of the last successful check.
    pub checked_at: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOutcome {
    pub updated: bool,
    pub installed: bool,
    pub message: String,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn managed_dir(root: &Path) -> PathBuf {
    root.join(DIR_NAME)
}

pub fn managed_adb(root: &Path) -> PathBuf {
    managed_dir(root).join(if cfg!(windows) { "adb.exe" } else { "adb" })
}

pub fn load_meta(root: &Path) -> Meta {
    fs::read(root.join(META_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_meta(root: &Path, m: &Meta) -> Result<()> {
    write_atomic(&root.join(META_FILE), &serde_json::to_vec(m)?)
}

/// True when the remote file differs from what we installed.
pub fn differs(local: &Meta, etag: &Option<String>, last_modified: &Option<String>, length: Option<u64>) -> bool {
    if let (Some(a), Some(b)) = (&local.etag, etag) {
        return a != b;
    }
    if let (Some(a), Some(b)) = (&local.last_modified, last_modified) {
        return a != b;
    }
    match (local.length, length) {
        (Some(a), Some(b)) => a != b,
        _ => true,
    }
}

/// Extracts the zip into `dest` (created fresh), dropping the top-level `platform-tools/` folder.
/// Rejects paths that would escape `dest`.
pub fn extract(zip_bytes: &[u8], dest: &Path) -> Result<()> {
    extract_with(zip_bytes, dest, if cfg!(windows) { "adb.exe" } else { "adb" })
}

/// Same as `extract`, but checks that `required` (an executable name) exists afterwards.
pub fn extract_with(zip_bytes: &[u8], dest: &Path, required: &str) -> Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| Error::other(format!("File zip hỏng: {e}")))?;
    if dest.exists() {
        fs::remove_dir_all(dest)?;
    }
    fs::create_dir_all(dest)?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| Error::other(format!("File zip hỏng: {e}")))?;
        let Some(rel) = f.enclosed_name() else { continue }; // None = unsafe path, skip
        let mut comps = rel.components();
        if comps.next().is_none() {
            continue;
        }
        let rel: PathBuf = comps.collect();
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = dest.join(&rel);
        if f.is_dir() {
            fs::create_dir_all(&out)?;
        } else {
            if let Some(p) = out.parent() {
                fs::create_dir_all(p)?;
            }
            let mut buf = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut buf)?;
            fs::write(&out, &buf)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(mode) = f.unix_mode() {
                    let _ = fs::set_permissions(&out, fs::Permissions::from_mode(mode));
                }
            }
        }
    }
    if !dest.join(required).is_file() {
        return Err(Error::other(format!("Gói tải về không có {required}, giữ nguyên bản cũ")));
    }
    Ok(())
}

/// Replaces `<root>/platform-tools` with the freshly extracted folder.
/// The caller must have stopped the adb server first (Windows locks adb.exe while it runs).
fn swap(root: &Path, fresh: &Path) -> Result<()> {
    swap_dir(&managed_dir(root), &root.join("platform-tools.old"), fresh)
}

/// Moves `fresh` to `cur`, keeping the previous `cur` as `old` until the move succeeds.
pub fn swap_dir(cur: &Path, old: &Path, fresh: &Path) -> Result<()> {
    let (cur, old) = (cur.to_path_buf(), old.to_path_buf());
    if old.exists() {
        let _ = fs::remove_dir_all(&old);
    }
    if cur.exists() {
        let mut last = None;
        for _ in 0..10 {
            match fs::rename(&cur, &old) {
                Ok(()) => {
                    last = None;
                    break;
                }
                Err(e) => {
                    last = Some(e);
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        }
        if let Some(e) = last {
            let _ = fs::remove_dir_all(fresh);
            return Err(Error::other(format!("Không thay được bản cũ (đang chạy?): {e}")));
        }
    }
    if let Err(e) = fs::rename(fresh, &cur) {
        // Put the old one back so the app keeps working.
        if old.exists() {
            let _ = fs::rename(&old, &cur);
        }
        return Err(e.into());
    }
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

struct Remote {
    etag: Option<String>,
    last_modified: Option<String>,
    length: Option<u64>,
}

pub fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(300)).build()
}

fn head() -> Result<Remote> {
    let r = agent()
        .head(URL)
        .set("User-Agent", "adb-toolkit")
        .timeout(Duration::from_secs(15))
        .call()
        .map_err(|e| Error::other(format!("Không hỏi được Google: {e}")))?;
    Ok(Remote {
        etag: r.header("ETag").map(str::to_string),
        last_modified: r.header("Last-Modified").map(str::to_string),
        length: r.header("Content-Length").and_then(|v| v.parse().ok()),
    })
}

fn download() -> Result<Vec<u8>> {
    let r = agent().get(URL).set("User-Agent", "adb-toolkit").call().map_err(|e| Error::other(format!("Tải platform-tools lỗi: {e}")))?;
    let mut buf = Vec::new();
    r.into_reader().take(MAX_ZIP).read_to_end(&mut buf)?;
    if buf.len() < 1_000_000 {
        return Err(Error::other("File tải về quá nhỏ, có thể bị chặn mạng"));
    }
    Ok(buf)
}

/// Checks Google and installs a newer platform-tools when there is one.
/// `stop_adb` is called right before the swap (kill the adb server there).
/// `force` skips the "checked recently" throttle. Blocking: run it in `spawn_blocking`.
pub fn update_blocking(root: &Path, force: bool, stop_adb: impl FnOnce()) -> Result<UpdateOutcome> {
    let meta = load_meta(root);
    let installed = managed_adb(root).is_file();
    if !force && installed && now().saturating_sub(meta.checked_at) < CHECK_EVERY {
        return Ok(UpdateOutcome { updated: false, installed, message: "Đã kiểm tra gần đây".into() });
    }
    let remote = head()?;
    if installed && !differs(&meta, &remote.etag, &remote.last_modified, remote.length) {
        save_meta(root, &Meta { checked_at: now(), ..meta })?;
        return Ok(UpdateOutcome { updated: false, installed, message: "platform-tools đã là bản mới nhất".into() });
    }
    let bytes = download()?;
    let fresh = root.join("platform-tools.new");
    extract(&bytes, &fresh)?;
    stop_adb();
    swap(root, &fresh)?;
    save_meta(root, &Meta { etag: remote.etag, last_modified: remote.last_modified, length: remote.length.or(Some(bytes.len() as u64)), checked_at: now() })?;
    Ok(UpdateOutcome { updated: true, installed: true, message: "Đã cập nhật platform-tools".into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            w.start_file(*name, opt).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn adb_name() -> &'static str {
        if cfg!(windows) { "platform-tools/adb.exe" } else { "platform-tools/adb" }
    }

    #[test]
    fn extract_strips_top_folder() {
        let z = make_zip(&[(adb_name(), b"bin"), ("platform-tools/lib64/x.dll", b"x"), ("platform-tools/source.properties", b"v")]);
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("out");
        extract(&z, &dest).unwrap();
        assert!(dest.join(if cfg!(windows) { "adb.exe" } else { "adb" }).is_file());
        assert!(dest.join("lib64/x.dll").is_file());
    }

    #[test]
    fn extract_rejects_zip_without_adb_and_path_escape() {
        let d = tempfile::tempdir().unwrap();
        let z = make_zip(&[("platform-tools/readme.txt", b"x")]);
        assert!(extract(&z, &d.path().join("a")).is_err());
        let evil = make_zip(&[("platform-tools/../../evil.txt", b"x"), (adb_name(), b"b")]);
        extract(&evil, &d.path().join("b")).unwrap();
        assert!(!d.path().join("evil.txt").exists());
        assert!(!d.path().parent().unwrap().join("evil.txt").exists());
    }

    #[test]
    fn swap_replaces_and_keeps_path() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        fs::create_dir_all(managed_dir(root)).unwrap();
        fs::write(managed_dir(root).join("old.txt"), "o").unwrap();
        let fresh = root.join("platform-tools.new");
        fs::create_dir_all(&fresh).unwrap();
        fs::write(fresh.join("new.txt"), "n").unwrap();
        swap(root, &fresh).unwrap();
        assert!(managed_dir(root).join("new.txt").is_file());
        assert!(!managed_dir(root).join("old.txt").exists());
        assert!(!root.join("platform-tools.old").exists());
    }

    #[test]
    fn differs_logic() {
        let m = Meta { etag: Some("a".into()), length: Some(10), ..Default::default() };
        assert!(!differs(&m, &Some("a".into()), &None, Some(99)));
        assert!(differs(&m, &Some("b".into()), &None, Some(10)));
        let m2 = Meta { length: Some(10), ..Default::default() };
        assert!(!differs(&m2, &None, &None, Some(10)));
        assert!(differs(&m2, &None, &None, Some(11)));
        assert!(differs(&Meta::default(), &None, &None, None));
    }
}
