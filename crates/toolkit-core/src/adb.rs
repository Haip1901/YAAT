//! Thin async wrapper around the `adb` executable.
//! Everything else in the crate talks to devices only through this type, so a
//! future native (socket :5037) implementation can replace it without touching
//! the feature modules.

use crate::error::{Error, Result};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::{process::Command, time::timeout};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug, Clone)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

impl Output {
    /// stdout and stderr joined, trimmed. adb prints useful errors on either.
    pub fn text(&self) -> String {
        let mut s = self.stdout.trim().to_string();
        let e = self.stderr.trim();
        if !e.is_empty() {
            if !s.is_empty() {
                s.push('\n');
            }
            s.push_str(e);
        }
        s
    }
}

#[derive(Clone)]
pub struct Adb {
    configured: Arc<RwLock<Option<PathBuf>>>,
    /// Private adb server port for this app (0 = adb's default 5037).
    /// Keeps us away from old adb servers started by other tools (3uTools, Mi Flash...).
    server_port: Arc<RwLock<u16>>,
    /// App-managed platform-tools folder; preferred over everything else when it holds an adb.
    managed: Arc<RwLock<Option<PathBuf>>>,
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "adb.exe"
    } else {
        "adb"
    }
}

fn is_file(p: &Path) -> bool {
    p.is_file()
}

impl Adb {
    pub fn new(configured: Option<PathBuf>) -> Self {
        Self {
            configured: Arc::new(RwLock::new(configured)),
            server_port: Arc::new(RwLock::new(0)),
            managed: Arc::new(RwLock::new(None)),
        }
    }

    /// `Some(dir)` makes `<dir>/adb` win over the configured path; `None` disables it.
    pub fn set_managed_dir(&self, dir: Option<PathBuf>) {
        *self.managed.write().unwrap() = dir;
    }

    /// Stops the adb server using a plain blocking process (for use before replacing adb itself).
    pub fn kill_server_blocking(&self) {
        let Ok(path) = self.resolve() else { return };
        let mut cmd = std::process::Command::new(path);
        cmd.arg("kill-server").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let port = self.server_port();
        if port != 0 {
            cmd.env("ANDROID_ADB_SERVER_PORT", port.to_string());
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let _ = cmd.status();
    }

    pub fn set_server_port(&self, port: u16) {
        *self.server_port.write().unwrap() = port;
    }

    pub fn server_port(&self) -> u16 {
        *self.server_port.read().unwrap()
    }

    pub fn set_path(&self, p: Option<PathBuf>) {
        *self.configured.write().unwrap() = p;
    }

    /// Resolution order: app-managed platform-tools -> configured path -> next to our exe -> platform-tools
    /// next to our exe -> ANDROID_HOME / ANDROID_SDK_ROOT -> PATH.
    pub fn resolve(&self) -> Result<PathBuf> {
        if let Some(dir) = self.managed.read().unwrap().clone() {
            let c = dir.join(exe_name());
            if is_file(&c) {
                return Ok(c);
            }
        }
        if let Some(p) = self.configured.read().unwrap().clone() {
            let candidate = if p.is_dir() { p.join(exe_name()) } else { p };
            if is_file(&candidate) {
                return Ok(candidate);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                for c in [dir.join(exe_name()), dir.join("platform-tools").join(exe_name())] {
                    if is_file(&c) {
                        return Ok(c);
                    }
                }
            }
        }
        for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
            if let Ok(root) = std::env::var(var) {
                let c = Path::new(&root).join("platform-tools").join(exe_name());
                if is_file(&c) {
                    return Ok(c);
                }
            }
        }
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                let c = dir.join(exe_name());
                if is_file(&c) {
                    return Ok(c);
                }
            }
        }
        Err(Error::AdbNotFound)
    }

    fn command(&self, args: &[&str]) -> Result<Command> {
        let path = self.resolve()?;
        let mut cmd = Command::new(path);
        cmd.args(args)
            .stdin(Stdio::null())
            .kill_on_drop(true);
        let port = self.server_port();
        if port != 0 {
            cmd.env("ANDROID_ADB_SERVER_PORT", port.to_string());
        }
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW: no console flash for every adb call.
            cmd.creation_flags(0x0800_0000);
        }
        Ok(cmd)
    }

    /// Start the adb server detached from our pipes. Without this, the daemon
    /// forked by the first call can keep our stdout pipe open and hang us.
    pub async fn start_server(&self) -> Result<()> {
        let mut cmd = self.command(&["start-server"])?;
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
        let status = timeout(Duration::from_secs(20), cmd.status())
            .await
            .map_err(|_| Error::Timeout)??;
        if status.success() {
            Ok(())
        } else {
            Err(Error::Adb("Không khởi động được adb server".into()))
        }
    }

    pub async fn run(&self, args: &[&str]) -> Result<Output> {
        self.run_timeout(args, DEFAULT_TIMEOUT).await
    }

    pub async fn run_timeout(&self, args: &[&str], dur: Duration) -> Result<Output> {
        let mut cmd = self.command(args)?;
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let out = timeout(dur, cmd.output())
            .await
            .map_err(|_| Error::Timeout)??;
        Ok(Output {
            stdout: String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
            stderr: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
            success: out.status.success(),
        })
    }

    /// `adb -s <serial> shell <cmd>`; the command goes through the device shell.
    pub async fn shell(&self, serial: &str, cmd: &str) -> Result<String> {
        self.shell_timeout(serial, cmd, DEFAULT_TIMEOUT).await
    }

    pub async fn shell_timeout(&self, serial: &str, cmd: &str, dur: Duration) -> Result<String> {
        let out = self
            .run_timeout(&["-s", serial, "shell", cmd], dur)
            .await?;
        // `adb shell` exit status is the remote status on modern adb; we still
        // return stdout when the status is non-zero because `pm` prints errors there.
        if !out.success && out.stdout.trim().is_empty() {
            return Err(Error::Adb(out.text()));
        }
        Ok(out.stdout)
    }

    /// Spawn for streaming (binary-safe `exec-out`). Caller reads stdout.
    pub fn spawn_piped(&self, args: &[&str]) -> Result<tokio::process::Child> {
        let mut cmd = self.command(args)?;
        cmd.stdout(Stdio::piped()).stderr(Stdio::null());
        Ok(cmd.spawn()?)
    }

    pub async fn version(&self) -> Result<String> {
        let out = self.run(&["version"]).await?;
        Ok(out.stdout.lines().next().unwrap_or("").trim().to_string())
    }
}

/// Turns raw adb output into something a human can act on. adb dumps its whole usage text
/// when a subcommand is unknown (very old adb) and says "unknown host service" when the
/// *server* is old, so both get a plain explanation instead of a wall of text.
pub fn explain(text: &str) -> String {
    let t = text.trim();
    if t.contains("unknown host service") {
        return "adb server đang chạy là bản cũ nên không hiểu lệnh này. Tắt các phần mềm dùng adb cũ (3uTools, Mi Flash, Minimal ADB…), chạy `taskkill /f /im adb.exe` rồi thử lại. Hoặc đặt cổng adb riêng trong Cài đặt.".into();
    }
    if t.starts_with("Android Debug Bridge version") && t.len() > 300 {
        let ver = t.lines().next().unwrap_or("").trim();
        return format!("adb quá cũ, không hỗ trợ lệnh này ({ver}). Hãy dùng platform-tools mới nhất và chỉ đường dẫn trong Cài đặt.");
    }
    if t.chars().count() > 400 {
        let cut: String = t.chars().take(400).collect();
        return format!("{cut}…");
    }
    t.to_string()
}

/// "Android Debug Bridge version 1.0.41" -> (1, 0, 41)
pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let rest = text.split("version ").nth(1)?;
    let mut it = rest.split(|c: char| !c.is_ascii_digit() && c != '.').next()?.split('.');
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

/// `adb pair` and wireless debugging arrived in adb 1.0.40 (platform-tools 30).
pub fn is_too_old(version_line: &str) -> bool {
    parse_version(version_line).is_some_and(|v| v < (1, 0, 40))
}

/// Package names and serials are interpolated into device shell commands, so
/// they must never contain shell metacharacters.
pub fn is_safe_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() < 256
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_old_adb() {
        assert!(explain("error: unknown host service").contains("bản cũ"));
        let dump = format!("Android Debug Bridge version 1.0.32 Revision x\n{}", "usage ".repeat(100));
        let e = explain(&dump);
        assert!(e.contains("adb quá cũ") && e.contains("1.0.32") && e.len() < 300);
        assert_eq!(explain("  Failed: wrong password "), "Failed: wrong password");
        assert!(explain(&"x".repeat(1000)).chars().count() <= 401);
    }

    #[test]
    fn parses_versions() {
        assert_eq!(parse_version("Android Debug Bridge version 1.0.41\nVersion 35.0.2"), Some((1, 0, 41)));
        assert!(is_too_old("Android Debug Bridge version 1.0.32 Revision eac51f2bb6a8-android"));
        assert!(!is_too_old("Android Debug Bridge version 1.0.41"));
        assert!(!is_too_old("garbage"));
    }
}
