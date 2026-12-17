//! Phones that are plugged in but invisible to adb: Samsung Download mode, MTP file-transfer mode,
//! fastboot, Qualcomm EDL, MediaTek BROM. Detection only, through Windows' own device list; nothing is
//! ever written to the phone.

use crate::{Error, Result};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    pub name: String,
    pub total: u64,
    pub free: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsbDevice {
    pub vid: String,
    pub pid: String,
    pub serial: Option<String>,
    pub name: String,
    pub vendor: Option<String>,
    /// adb | fastboot | samsung-download | samsung-mtp | mtp | qualcomm-edl | mediatek-brom
    pub mode: String,
    pub storages: Vec<Storage>,
    /// `COM8` of the "SAMSUNG Mobile USB Modem" port (Samsung phones in MTP mode)
    pub com_port: Option<String>,
}

fn vendor_of(vid: &str) -> Option<&'static str> {
    match vid {
        "04e8" => Some("Samsung"),
        "18d1" => Some("Google"),
        "2717" => Some("Xiaomi"),
        "22d9" => Some("Oppo / Realme"),
        "05c6" => Some("Qualcomm"),
        "0e8d" => Some("MediaTek"),
        "12d1" => Some("Huawei"),
        "2a70" => Some("OnePlus"),
        "0bb4" => Some("HTC"),
        "19d2" => Some("ZTE"),
        "1004" => Some("LG"),
        "22b8" => Some("Motorola"),
        "0fce" => Some("Sony"),
        _ => None,
    }
}

/// Mode from the USB ids plus what Windows calls the device. None = not a phone mode we care about.
pub fn classify(vid: &str, pid: &str, text: &str) -> Option<&'static str> {
    let t = text.to_lowercase();
    match (vid, pid) {
        ("04e8", "685d") => return Some("samsung-download"),
        ("05c6", "9008") => return Some("qualcomm-edl"),
        ("0e8d", "0003") | ("0e8d", "2000") | ("0e8d", "2001") => return Some("mediatek-brom"),
        ("18d1", "4ee0") => return Some("fastboot"),
        _ => {}
    }
    if t.contains("bootloader interface") || t.contains("fastboot") {
        return Some("fastboot");
    }
    if t.contains("wpd") || t.contains("mtp") || t.contains("portable") || t.contains("ptp") || (vid == "04e8" && t.contains("modem")) {
        return Some(if vid == "04e8" { "samsung-mtp" } else { "mtp" });
    }
    if t.contains("adb interface") || t.contains("android composite adb") {
        return Some("adb");
    }
    None
}

fn split_id(id: &str) -> Option<(String, String, bool, String)> {
    // USB\VID_04E8&PID_6860\SERIAL   |   USB\VID_04E8&PID_6860&MI_00\6&1a2b&0&0000
    let up = id.to_uppercase();
    let rest = up.strip_prefix("USB\\VID_")?;
    let vid = rest.get(..4)?.to_lowercase();
    let rest = rest.get(4..)?.strip_prefix("&PID_")?;
    let pid = rest.get(..4)?.to_lowercase();
    let after = rest.get(4..)?;
    let is_mi = after.starts_with("&MI_");
    let serial = after.rsplit('\\').next().unwrap_or("").to_string();
    Some((vid, pid, is_mi, serial))
}

/// Lines: `PNP|InstanceId|FriendlyName|Class|Manufacturer|Status` and
/// `STO|vid|pid|serial|deviceName|storageName|capacity|free`.
pub fn parse_scan(text: &str) -> Vec<UsbDevice> {
    #[derive(Default)]
    struct Acc {
        serial: Option<String>,
        names: Vec<String>,
        blob: String,
        storages: Vec<Storage>,
        com: Option<String>,
    }
    let mut groups: BTreeMap<(String, String), Acc> = BTreeMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.trim().split('|').collect();
        match f.first().copied() {
            Some("PNP") if f.len() >= 5 => {
                let Some((vid, pid, is_mi, serial)) = split_id(f[1]) else { continue };
                let a = groups.entry((vid, pid)).or_default();
                if !is_mi && !serial.contains('&') && !serial.is_empty() {
                    a.serial = Some(serial);
                }
                if !f[2].trim().is_empty() {
                    a.names.push(f[2].trim().to_string());
                }
                a.blob.push_str(&format!(" {} {} {}", f[2], f[3], f[4]));
            }
            Some("COM") if f.len() >= 3 => {
                // COM|COM8|SAMSUNG Mobile USB Modem #4 (COM8)|USB\VID_04E8&PID_6860&MI_01\...
                if let Some((vid, pid, _, _)) = f.get(3).and_then(|id| split_id(id)) {
                    let a = groups.entry((vid, pid)).or_default();
                    a.com = Some(f[1].trim().to_uppercase());
                    a.blob.push_str(&format!(" {}", f[2]));
                }
            }
            Some("STO") if f.len() >= 8 => {
                let a = groups.entry((f[1].to_lowercase(), f[2].to_lowercase())).or_default();
                a.blob.push_str(" wpd");
                if let (Ok(total), Ok(free)) = (f[6].trim().parse::<u64>(), f[7].trim().parse::<u64>()) {
                    a.storages.push(Storage { name: f[5].trim().to_string(), total, free });
                }
                if a.serial.is_none() && !f[3].is_empty() {
                    a.serial = Some(f[3].to_uppercase());
                }
                if !f[4].trim().is_empty() {
                    a.names.push(f[4].trim().to_string());
                }
            }
            _ => {}
        }
    }
    groups
        .into_iter()
        .filter_map(|((vid, pid), a)| {
            let mode = classify(&vid, &pid, &a.blob)?;
            let name = a
                .names
                .iter()
                .find(|n| !n.to_lowercase().contains("interface") && !n.to_lowercase().contains("usb composite"))
                .or(a.names.first())
                .cloned()
                .unwrap_or_else(|| vendor_of(&vid).unwrap_or("Android").to_string());
            let vendor = vendor_of(&vid).map(|s| s.to_string());
            Some(UsbDevice { vid, pid, serial: a.serial, name, vendor, mode: mode.to_string(), storages: a.storages, com_port: a.com })
        })
        .collect()
}

#[cfg(windows)]
const SCRIPT_BASE: &str = r#"
$ErrorActionPreference='SilentlyContinue'
Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -like 'USB\VID_*' } | ForEach-Object { "PNP|$($_.InstanceId)|$($_.FriendlyName)|$($_.Class)|$($_.Manufacturer)|$($_.Status)" }
Get-CimInstance Win32_PnPEntity | Where-Object { $_.PNPDeviceID -like 'USB\VID_04E8*' -and $_.Name -match '\((COM\d+)\)' } | ForEach-Object { "COM|$($matches[1])|$($_.Name)|$($_.PNPDeviceID)" }
Get-CimInstance Win32_POTSModem | Where-Object { $_.PNPDeviceID -like 'USB\VID_04E8*' -and $_.AttachedTo -match '^COM\d+$' } | ForEach-Object { "COM|$($_.AttachedTo)|$($_.Name)|$($_.PNPDeviceID)" }
Get-CimInstance Win32_SerialPort | Where-Object { $_.PNPDeviceID -like 'USB\VID_04E8*' } | ForEach-Object { "COM|$($_.DeviceID)|$($_.Name)|$($_.PNPDeviceID)" }
Get-CimInstance Win32_PnPEntity | Where-Object { $_.PNPDeviceID -like 'USB\VID_04E8*' -and $_.Name -match 'Modem' } | ForEach-Object {
  $k = Get-ItemProperty -Path ('HKLM:\SYSTEM\CurrentControlSet\Enum\' + $_.PNPDeviceID + '\Device Parameters')
  $pn = $k.PortName; if (-not $pn) { $pn = $k.AttachedTo }
  if ($pn -match '^COM\d+$') { "COM|$pn|$($_.Name)|$($_.PNPDeviceID)" }
}
"#;

/// Reading MTP storage opens a Shell/MTP session on the phone, so it only runs when asked for.
#[cfg(windows)]
const SCRIPT_STORAGE: &str = r#"
$ErrorActionPreference='SilentlyContinue'
try {
  $sh = New-Object -ComObject Shell.Application
  foreach ($d in $sh.NameSpace(17).Items()) {
    if ($d.Path -match 'usb#vid_([0-9a-f]{4})&pid_([0-9a-f]{4})#([^#]+)#') {
      $v=$matches[1]; $p=$matches[2]; $s=$matches[3]
      foreach ($st in $d.GetFolder.Items()) { "STO|$v|$p|$s|$($d.Name)|$($st.Name)|$($st.ExtendedProperty('System.Capacity'))|$($st.ExtendedProperty('System.FreeSpace'))" }
    }
  }
} catch {}
"#;

pub fn scan_blocking(with_storage: bool) -> Result<Vec<UsbDevice>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let script = if with_storage { format!("{SCRIPT_BASE}\n{SCRIPT_STORAGE}") } else { SCRIPT_BASE.to_string() };
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| Error::other(format!("Không chạy được PowerShell: {e}")))?;
        Ok(parse_scan(&String::from_utf8_lossy(&out.stdout)))
    }
    #[cfg(not(windows))]
    {
        let _ = (Error::Cancelled, with_storage);
        Ok(Vec::new())
    }
}

pub async fn scan(with_storage: bool) -> Result<Vec<UsbDevice>> {
    tokio::task::spawn_blocking(move || scan_blocking(with_storage)).await.map_err(|e| Error::other(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_mode_and_mtp_and_edl() {
        let t = "PNP|USB\\VID_04E8&PID_685D\\ABCDEF|SAMSUNG Mobile USB Modem|Modem|SAMSUNG|OK\n\
PNP|USB\\VID_04E8&PID_6860\\RF8N123|SM-A075F|WPD|Samsung|OK\n\
PNP|USB\\VID_04E8&PID_6860&MI_00\\6&1a2b&0&0000|SAMSUNG Android ADB Interface|USB|Samsung|OK\n\
COM|COM8|SAMSUNG Mobile USB Modem #4 (COM8)|USB\\VID_04E8&PID_6860&MI_01\\6&1a2b&0&0001\n\
STO|04e8|6860|rf8n123|Galaxy A07|Internal storage|128000000000|90000000000\n\
PNP|USB\\VID_05C6&PID_9008\\5&2f&0&1|Qualcomm HS-USB QDLoader 9008|Ports|Qualcomm|OK\n\
PNP|USB\\VID_046D&PID_C52B\\5&3&0&2|USB Receiver|USB|Logitech|OK\n";
        let d = parse_scan(t);
        let by = |m: &str| d.iter().find(|x| x.mode == m);
        assert_eq!(by("samsung-download").unwrap().serial.as_deref(), Some("ABCDEF"));
        let mtp = by("samsung-mtp").unwrap();
        assert_eq!(mtp.serial.as_deref(), Some("RF8N123"));
        assert_eq!(mtp.storages, vec![Storage { name: "Internal storage".into(), total: 128000000000, free: 90000000000 }]);
        assert_eq!(mtp.com_port.as_deref(), Some("COM8"));
        assert_eq!(by("qualcomm-edl").unwrap().vendor.as_deref(), Some("Qualcomm"));
        assert_eq!(d.len(), 3); // the Logitech receiver is not a phone
    }

    #[test]
    fn fastboot_by_name_and_google_pid() {
        assert_eq!(classify("18d1", "4ee0", ""), Some("fastboot"));
        assert_eq!(classify("2717", "ff48", "Android Bootloader Interface"), Some("fastboot"));
        assert_eq!(classify("046d", "c52b", "USB Receiver"), None);
        assert_eq!(classify("2717", "ff10", "Mi 11 WPD"), Some("mtp"));
    }
}
