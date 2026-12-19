//! Optional companion app `com.yaat.gpu` (source in `helper/gpu-apk`). Some phones (Xiaomi 14 Ultra,
//! for one) do not let `adb shell` read the GPU clock, but an app built for an old Android version
//! (targetSdk 25) may. While the monitor is open YAAT starts the app's service; the service copies
//! the clock into a file under its own external files directory and the monitor's shell loop reads
//! that file together with the other GPU files. Nothing else about the phone is touched.

use crate::{
    adb::{is_safe_token, Adb},
    error::{Error, Result},
    install::friendly_error,
};
use serde::Serialize;
use std::time::Duration;

static APK: &[u8] = include_bytes!(env!("TK_GPU_APK"));
pub const PACKAGE: &str = "com.yaat.gpu";
/// versionCode inside the embedded APK (AndroidManifest.xml of helper/gpu-apk).
pub const VERSION_CODE: u32 = 1;
/// Where the service writes; the shell loop in `perf.rs` reads `<dir>/*`.
pub const DATA_DIR: &str = "/sdcard/Android/data/com.yaat.gpu/files";
const SERVICE: &str = "com.yaat.gpu/.GpuService";

pub fn available() -> bool {
    !APK.is_empty()
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The APK is part of this YAAT build.
    pub available: bool,
    pub installed: bool,
    /// Installed and at least as new as the embedded one.
    pub up_to_date: bool,
}

fn check_serial(serial: &str) -> Result<()> {
    if is_safe_token(serial) {
        Ok(())
    } else {
        Err(Error::other("Serial thiết bị không hợp lệ"))
    }
}

/// `versionCode=12` out of `dumpsys package`.
fn parse_version_code(dump: &str) -> Option<u32> {
    let rest = dump.split("versionCode=").nth(1)?;
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

pub async fn status(adb: &Adb, serial: &str) -> Result<Status> {
    check_serial(serial)?;
    let mut st = Status { available: available(), ..Default::default() };
    let path = adb.shell(serial, &format!("pm path {PACKAGE}")).await.unwrap_or_default();
    st.installed = path.contains("package:");
    if st.installed {
        let dump = adb.shell(serial, &format!("dumpsys package {PACKAGE} | grep -m1 versionCode")).await.unwrap_or_default();
        st.up_to_date = parse_version_code(&dump).is_some_and(|v| v >= VERSION_CODE);
    }
    Ok(st)
}

/// Cheap check used when the monitor starts.
pub async fn is_installed(adb: &Adb, serial: &str) -> bool {
    check_serial(serial).is_ok()
        && available()
        && adb.shell(serial, &format!("pm path {PACKAGE}")).await.is_ok_and(|p| p.contains("package:"))
}

/// Installs (or updates) the app. Android 14+ refuses apps built for an old Android unless asked
/// with `--bypass-low-target-sdk-block`; older adb/Android do not know that flag, so retry without.
pub async fn install(adb: &Adb, serial: &str) -> Result<String> {
    check_serial(serial)?;
    if !available() {
        return Err(Error::other("Bản YAAT này chưa kèm app đọc xung GPU (xem helper/gpu-apk/build.sh)"));
    }
    let local = std::env::temp_dir().join("yaat-gpu.apk");
    tokio::fs::write(&local, APK).await?;
    let local_s = local.to_string_lossy().to_string();
    let t = Duration::from_secs(120);
    let out = adb.run_timeout(&["-s", serial, "install", "-r", "--bypass-low-target-sdk-block", &local_s], t).await?;
    let mut text = out.text();
    let mut ok = out.success && text.contains("Success");
    if !ok && (text.contains("Unknown option") || text.contains("unknown option") || text.contains("--bypass-low-target-sdk-block")) {
        let out = adb.run_timeout(&["-s", serial, "install", "-r", &local_s], t).await?;
        text = out.text();
        ok = out.success && text.contains("Success");
    }
    let _ = tokio::fs::remove_file(&local).await;
    if ok {
        Ok("Success".into())
    } else {
        Err(Error::other(friendly_error(&text)))
    }
}

pub async fn uninstall(adb: &Adb, serial: &str) -> Result<()> {
    check_serial(serial)?;
    let _ = stop(adb, serial).await;
    let out = adb.run_timeout(&["-s", serial, "uninstall", PACKAGE], Duration::from_secs(60)).await?;
    if out.success && out.text().contains("Success") {
        Ok(())
    } else {
        Err(Error::other(out.text()))
    }
}

/// Starts (or renews) the service; it stops by itself ten minutes after the last call.
pub async fn start(adb: &Adb, serial: &str, interval_ms: u64) -> Result<()> {
    check_serial(serial)?;
    let ms = interval_ms.clamp(250, 10_000);
    adb.shell(serial, &format!("am startservice -n {SERVICE} --ei ms {ms}")).await?;
    Ok(())
}

pub async fn stop(adb: &Adb, serial: &str) -> Result<()> {
    check_serial(serial)?;
    adb.shell(serial, &format!("am stopservice -n {SERVICE}; rm -f {DATA_DIR}/*")).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_code_parse() {
        assert_eq!(parse_version_code("    versionCode=1 minSdk=21 targetSdk=25"), Some(1));
        assert_eq!(parse_version_code("versionCode=12"), Some(12));
        assert_eq!(parse_version_code(""), None);
    }

    #[test]
    fn embedded_apk_matches_declared_version() {
        if !available() {
            return;
        }
        // an APK is a zip; the manifest is binary XML so only check the magic and that it is not tiny
        assert_eq!(&APK[..2], b"PK");
        assert!(APK.len() > 2000);
    }
}
