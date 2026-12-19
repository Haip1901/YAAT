//! Optimisation (ART `dex2oat` compile) and the one-line activation of Shizuku / Scene.
//! Nothing here flashes or rewrites system files: `cmd package compile` is the stock Android
//! command and `--reset` returns every app to the system default.

use crate::{
    adb::{is_safe_token, Adb},
    error::{Error, Result},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::{io::AsyncBufReadExt, sync::watch};

pub const SHIZUKU_PKG: &str = "moe.shizuku.privileged.api";
pub const SCENE_PKG: &str = "com.omarea.vtools";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// The system's own background optimisation job (what the phone runs while charging at night).
    Background,
    /// Compile what each app actually uses (profile guided). Good default.
    SpeedProfile,
    /// Compile everything the app has: fastest start, biggest storage and longest wait.
    Speed,
    /// Compile all code of all apps. Rarely worth the storage.
    Everything,
    /// Back to what the system chose.
    Reset,
}

impl Mode {
    /// Arguments after `cmd package`; `target` is a package or `-a` for everything.
    pub fn args(self, target: &str) -> Vec<String> {
        match self {
            Mode::Background => vec!["bg-dexopt-job".into()],
            Mode::SpeedProfile => vec!["compile".into(), "-m".into(), "speed-profile".into(), "-f".into(), target.into()],
            Mode::Speed => vec!["compile".into(), "-m".into(), "speed".into(), "-f".into(), target.into()],
            Mode::Everything => vec!["compile".into(), "-m".into(), "everything".into(), "-f".into(), target.into()],
            Mode::Reset => vec!["compile".into(), "--reset".into(), target.into()],
        }
    }
}

pub fn valid_package(p: &str) -> bool {
    let mut parts = p.split('.');
    let ok_seg = |s: &str| !s.is_empty() && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    parts.clone().count() >= 2 && p.len() < 200 && parts.all(ok_seg)
}

/// Runs the compile and reports every output line. `package: None` means all apps.
pub async fn compile(
    adb: &Adb,
    serial: &str,
    mode: Mode,
    package: Option<&str>,
    mut on_line: impl FnMut(String),
    mut cancel: watch::Receiver<bool>,
) -> Result<bool> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let target = match package {
        Some(p) if valid_package(p) => p.to_string(),
        Some(_) => return Err(Error::other("Tên package không hợp lệ")),
        None => "-a".to_string(),
    };
    let mut args: Vec<String> = vec!["-s".into(), serial.into(), "shell".into(), "cmd".into(), "package".into()];
    args.extend(mode.args(&target));
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let mut child = adb.spawn_piped(&refs)?;
    let stdout = child.stdout.take().ok_or_else(|| Error::other("no stdout"))?;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let deadline = tokio::time::sleep(Duration::from_secs(60 * 45));
    tokio::pin!(deadline);
    let mut ok = true;
    loop {
        tokio::select! {
            _ = cancel.changed() => { let _ = child.kill().await; return Ok(false) },
            _ = &mut deadline => { let _ = child.kill().await; return Err(Error::other("Quá thời gian chờ (45 phút)")) },
            line = lines.next_line() => match line {
                Ok(Some(l)) => {
                    let l = l.trim().to_string();
                    if l.is_empty() { continue }
                    if l.starts_with("Failure") || l.contains("Error") || l.contains("Exception") { ok = false }
                    on_line(l);
                }
                _ => break,
            },
        }
    }
    let _ = child.wait().await;
    Ok(ok)
}

/// `pm trim-caches`: frees app caches until `bytes` of space are free. Cheap and safe, apps just
/// rebuild their cache.
pub async fn trim_caches(adb: &Adb, serial: &str) -> Result<String> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let out = adb.shell_timeout(serial, "pm trim-caches 999G 2>&1", Duration::from_secs(120)).await?;
    Ok(out.trim().to_string())
}

// ---------- Shizuku / Scene ----------

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HelperStatus {
    pub shizuku_installed: bool,
    pub shizuku_running: bool,
    /// Shizuku can be started from adb: its `libshizuku.so` was found (current versions) or the older
    /// start.sh exists (Shizuku exports it the first time its app is opened).
    pub shizuku_script: bool,
    /// Full path of `libshizuku.so` inside the installed app (the folder name is random per install,
    /// so it is looked up, never hard-coded). The app's own "show command" runs exactly this file.
    pub shizuku_lib: Option<String>,
    pub scene_installed: bool,
    pub scene_script: bool,
}

pub fn shizuku_start_path() -> String {
    format!("/sdcard/Android/data/{SHIZUKU_PKG}/start.sh")
}
/// Same spelling as the command Scene itself shows (`/storage/emulated/0` is what `/sdcard` points to).
pub fn scene_script_path() -> String {
    format!("/storage/emulated/0/Android/data/{SCENE_PKG}/up.sh")
}

/// A path printed by the phone is only ever put back into a shell command when it looks like an
/// app install path: `/data/app/~~random==/moe.shizuku...-random==/lib/arm64/libshizuku.so`.
pub fn safe_lib_path(p: &str) -> bool {
    p.starts_with("/data/app/")
        && p.ends_with("/libshizuku.so")
        && !p.contains("..")
        && p.chars().all(|c| c.is_ascii_alphanumeric() || "/._-~=+".contains(c))
}

pub fn parse_status(text: &str) -> HelperStatus {
    let has = |k: &str| text.lines().any(|l| l.trim() == format!("{k}=1"));
    let lib = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("shizuku_lib="))
        .map(str::trim)
        .filter(|p| safe_lib_path(p))
        .map(String::from);
    HelperStatus {
        shizuku_installed: has("shizuku"),
        shizuku_running: has("shizuku_run"),
        shizuku_script: lib.is_some() || has("shizuku_sh"),
        shizuku_lib: lib,
        scene_installed: has("scene"),
        scene_script: has("scene_sh"),
    }
}

pub async fn status(adb: &Adb, serial: &str) -> Result<HelperStatus> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let cmd = format!(
        "pm path {SHIZUKU_PKG} >/dev/null 2>&1 && echo shizuku=1; \
         (ps -A 2>/dev/null || ps) | grep -q shizuku_server && echo shizuku_run=1; \
         p=$(pm path {SHIZUKU_PKG} 2>/dev/null | head -1); p=${{p#package:}}; d=${{p%/*}}; \
         for f in $d/lib/*/libshizuku.so; do [ -f \"$f\" ] && echo shizuku_lib=$f && break; done; \
         [ -f {} ] && echo shizuku_sh=1; \
         pm path {SCENE_PKG} >/dev/null 2>&1 && echo scene=1; \
         [ -f {} ] && echo scene_sh=1; true",
        shizuku_start_path(),
        scene_script_path()
    );
    Ok(parse_status(&adb.shell(serial, &cmd).await?))
}

/// Runs the start script that the app itself wrote. Returns what the script printed.
async fn run_script(adb: &Adb, serial: &str, path: &str, missing: &str) -> Result<String> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let exists = adb.shell(serial, &format!("[ -f {path} ] && echo yes")).await?;
    if !exists.contains("yes") {
        return Err(Error::other(missing));
    }
    let out = adb.shell_timeout(serial, &format!("sh {path} 2>&1"), Duration::from_secs(40)).await?;
    Ok(out.trim().to_string())
}

/// Current Shizuku versions start by running their own `libshizuku.so`; older ones by `start.sh`.
pub async fn start_shizuku(adb: &Adb, serial: &str) -> Result<String> {
    let st = status(adb, serial).await?;
    if let Some(lib) = st.shizuku_lib {
        let out = adb.shell_timeout(serial, &format!("{lib} 2>&1"), Duration::from_secs(40)).await?;
        return Ok(out.trim().to_string());
    }
    run_script(
        adb,
        serial,
        &shizuku_start_path(),
        "Không tìm thấy file khởi động của Shizuku: cập nhật Shizuku lên bản mới nhất, hoặc mở app Shizuku trên máy một lần rồi thử lại.",
    )
    .await
}

pub async fn activate_scene(adb: &Adb, serial: &str) -> Result<String> {
    run_script(
        adb,
        serial,
        &scene_script_path(),
        "Chưa có up.sh của Scene: mở Scene, chọn chế độ ADB/Shizuku một lần để nó tạo file, rồi thử lại.",
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_arguments() {
        assert_eq!(Mode::SpeedProfile.args("-a").join(" "), "compile -m speed-profile -f -a");
        assert_eq!(Mode::Reset.args("com.x.y").join(" "), "compile --reset com.x.y");
        assert_eq!(Mode::Background.args("-a"), vec!["bg-dexopt-job"]);
        assert_eq!(serde_json::from_str::<Mode>("\"speed-profile\"").unwrap(), Mode::SpeedProfile);
        assert!(serde_json::from_str::<Mode>("\"rm -rf\"").is_err());
    }

    #[test]
    fn package_validation() {
        assert!(valid_package("com.android.chrome"));
        assert!(valid_package("a.b_c.D1"));
        for bad in ["", "com", "com..x", "com.x;ls", "com.x y", "1com.x", "com.-x", "$(id).x"] {
            assert!(!valid_package(bad), "{bad}");
        }
    }

    #[test]
    fn status_parsing() {
        let s = parse_status("shizuku=1\nshizuku_sh=1\nscene=1\n");
        assert_eq!(
            s,
            HelperStatus { shizuku_installed: true, shizuku_running: false, shizuku_script: true, shizuku_lib: None, scene_installed: true, scene_script: false }
        );
        assert_eq!(parse_status(""), HelperStatus::default());
        assert_eq!(shizuku_start_path(), "/sdcard/Android/data/moe.shizuku.privileged.api/start.sh");
        assert_eq!(scene_script_path(), "/storage/emulated/0/Android/data/com.omarea.vtools/up.sh");
    }

    #[test]
    fn shizuku_lib_path_from_the_phone() {
        let lib = "/data/app/~~qR-wdd1D7fBBzIP4y32lxw==/moe.shizuku.privileged.api-l5-QSo3mNdm_TGHkEruPQg==/lib/arm64/libshizuku.so";
        let s = parse_status(&format!("shizuku=1\nshizuku_lib={lib}\n"));
        assert_eq!(s.shizuku_lib.as_deref(), Some(lib));
        assert!(s.shizuku_script, "the lib alone is enough to start");
        // nothing that could smuggle a second command into the shell line
        for bad in ["/data/app/x/lib/arm64/libshizuku.so; rm -rf /sdcard", "/sdcard/libshizuku.so", "/data/app/../x/libshizuku.so", "/data/app/x y/libshizuku.so", "$(id)"] {
            assert!(!safe_lib_path(bad), "{bad}");
            assert_eq!(parse_status(&format!("shizuku_lib={bad}\n")).shizuku_lib, None);
        }
    }
}
