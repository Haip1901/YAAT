//! Windows Firewall: make sure this app and its adb are allowed in and out on every network profile.
//!
//! The classic failure: the first time a program listens, Windows asks "allow access?". Pressing
//! Cancel (or a Public network) silently creates *block* rules, and block beats allow. That kills
//! mDNS discovery, so QR/code pairing hangs. We do not switch the firewall off; we only remove the
//! program's old rules and add allow rules for the two executables we own.
//! Changing rules needs administrator rights, so `fix` shows one UAC prompt.

use crate::error::Result;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProgramState {
    pub path: String,
    pub allow_in: bool,
    pub allow_out: bool,
    pub blocked: bool,
    /// Raw PowerShell output, shown to the user when something looks wrong.
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FirewallStatus {
    /// false on non-Windows: nothing to do.
    pub supported: bool,
    /// Every program is allowed in and out and nothing blocks it.
    pub ok: bool,
    pub programs: Vec<ProgramState>,
}

/// Parses lines like `Inbound|Allow|True` (one per rule) printed by our PowerShell query.
pub fn summarize(path: &str, out: &str) -> ProgramState {
    let mut st = ProgramState { path: path.to_string(), allow_in: false, allow_out: false, blocked: false, detail: out.trim().to_string() };
    for line in out.lines() {
        let parts: Vec<String> = line.trim().split('|').map(|p| p.trim().to_lowercase()).collect();
        if parts.len() != 3 || parts[2] != "true" {
            continue;
        }
        let inbound = parts[0] == "inbound";
        match parts[1].as_str() {
            "block" => st.blocked = true,
            "allow" if inbound => st.allow_in = true,
            "allow" => st.allow_out = true,
            _ => {}
        }
    }
    st
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// PowerShell that removes every existing rule for `programs` and adds fresh allow rules.
/// Writes `OK` or the error text to `log` so the caller can show what happened.
pub fn fix_script(programs: &[PathBuf], log: &Path) -> String {
    let log = ps_quote(&log.display().to_string());
    let mut s = format!("$ErrorActionPreference = 'Stop'\n$log = {log}\ntry {{\n");
    for (i, p) in programs.iter().enumerate() {
        let p = ps_quote(&p.display().to_string());
        s.push_str(&format!(
            "  Get-NetFirewallApplicationFilter | Where-Object {{ $_.Program -ieq {p} }} | Get-NetFirewallRule | Remove-NetFirewallRule\n\
             \x20 New-NetFirewallRule -DisplayName 'ADB Toolkit {i} in' -Direction Inbound -Action Allow -Program {p} -Profile Any | Out-Null\n\
             \x20 New-NetFirewallRule -DisplayName 'ADB Toolkit {i} out' -Direction Outbound -Action Allow -Program {p} -Profile Any | Out-Null\n"
        ));
    }
    s.push_str("  'OK' | Out-File -Encoding ascii $log\n} catch {\n  ($_ | Out-String) | Out-File -Encoding utf8 $log\n  exit 1\n}\n");
    s
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::error::Error;
    use std::process::Command;
    use std::os::windows::process::CommandExt;

    fn ps(script: &str) -> std::io::Result<std::process::Output> {
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .creation_flags(0x0800_0000)
            .output()
    }

    pub fn status(programs: &[PathBuf]) -> Result<FirewallStatus> {
        let mut out = Vec::new();
        for p in programs {
            let path = p.display().to_string();
            let script = format!(
                "Get-NetFirewallApplicationFilter | Where-Object {{ $_.Program -ieq {} }} | Get-NetFirewallRule | ForEach-Object {{ \"$($_.Direction)|$($_.Action)|$($_.Enabled)\" }}",
                ps_quote(&path)
            );
            let o = ps(&script).map_err(|e| Error::other(format!("Không chạy được PowerShell: {e}")))?;
            let mut text = String::from_utf8_lossy(&o.stdout).to_string();
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.trim().is_empty() {
                text.push_str("\n[stderr] ");
                text.push_str(err.trim());
            }
            out.push(summarize(&path, &text));
        }
        let ok = out.iter().all(|p| p.allow_in && p.allow_out && !p.blocked);
        Ok(FirewallStatus { supported: true, ok, programs: out })
    }

    pub fn fix(programs: &[PathBuf]) -> Result<()> {
        let file = std::env::temp_dir().join("adb-toolkit-firewall.ps1");
        let log = std::env::temp_dir().join("adb-toolkit-firewall.log");
        let _ = std::fs::remove_file(&log);
        std::fs::write(&file, fix_script(programs, &log))?;
        let f = ps_quote(&file.display().to_string());
        let launcher = format!(
            "try {{ $p = Start-Process powershell -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File',{f}; exit $p.ExitCode }} catch {{ exit 1223 }}"
        );
        let o = ps(&launcher).map_err(|e| Error::other(format!("Không chạy được PowerShell: {e}")))?;
        let _ = std::fs::remove_file(&file);
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        if said.trim() == "OK" {
            return Ok(());
        }
        if o.status.code() == Some(1223) {
            return Err(Error::other("Bạn đã từ chối quyền quản trị, tường lửa chưa được sửa"));
        }
        let why = said.trim();
        Err(Error::other(if why.is_empty() { "Sửa tường lửa thất bại (script quản trị không chạy)".to_string() } else { format!("Sửa tường lửa thất bại: {why}") }))
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn status(_: &[PathBuf]) -> Result<FirewallStatus> {
        Ok(FirewallStatus { supported: false, ok: true, programs: vec![] })
    }
    pub fn fix(_: &[PathBuf]) -> Result<()> {
        Ok(())
    }
}

/// Programs that must be reachable: this app and the adb it runs.
pub fn programs(adb: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        v.push(exe);
    }
    v.push(adb.to_path_buf());
    v
}

/// Programs we already fixed successfully, remembered on disk because the PowerShell
/// query is unreliable on some Windows builds (e.g. Test Mode / IoT editions).
fn fixed_file(root: &Path) -> PathBuf {
    root.join("firewall-fixed.json")
}

fn load_fixed(root: &Path) -> Vec<String> {
    std::fs::read(fixed_file(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn key(p: &Path) -> String {
    p.display().to_string().to_lowercase()
}

pub fn status(root: &Path, programs: &[PathBuf]) -> Result<FirewallStatus> {
    let mut st = imp::status(programs)?;
    if st.supported {
        let fixed = load_fixed(root);
        for p in st.programs.iter_mut() {
            if !p.blocked && fixed.contains(&p.path.to_lowercase()) {
                p.allow_in = true;
                p.allow_out = true;
            }
        }
        st.ok = st.programs.iter().all(|p| p.allow_in && p.allow_out && !p.blocked);
    }
    Ok(st)
}

pub fn fix(root: &Path, programs: &[PathBuf]) -> Result<()> {
    imp::fix(programs)?;
    let mut fixed = load_fixed(root);
    for p in programs {
        if !fixed.contains(&key(p)) {
            fixed.push(key(p));
        }
    }
    crate::config::write_atomic(&fixed_file(root), &serde_json::to_vec(&fixed)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarize_parses_lines() {
        let s = summarize("x", "Inbound|Allow|True\r\nOutbound|Allow|True\r\n");
        assert!(s.allow_in && s.allow_out && !s.blocked);
        let s = summarize("x", "Inbound|Block|True\nInbound|Allow|False");
        assert!(s.blocked && !s.allow_in);
        let s = summarize("x", "");
        assert!(!s.allow_in && !s.allow_out && !s.blocked);
        let s = summarize("x", "garbage\n[stderr] boom");
        assert!(!s.allow_in && s.detail.contains("boom"));
    }

    #[test]
    fn script_escapes_quotes_and_covers_each_program() {
        let s = fix_script(&[PathBuf::from(r"C:\Users\o'neil\app.exe"), PathBuf::from(r"C:\adb.exe")], Path::new(r"C:\t\f.log"));
        assert!(s.contains(r"'C:\Users\o''neil\app.exe'"));
        assert_eq!(s.matches("New-NetFirewallRule").count(), 4);
        assert!(s.contains("Remove-NetFirewallRule") && s.contains("catch"));
    }
}
