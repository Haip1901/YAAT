//! "Thông tin máy": everything the `adb shell` can tell about a connected phone, read in one round trip.
//! Read-only apart from [`reboot`]. Fields that a vendor does not expose stay `None`.

use crate::adb::{is_safe_token, Adb};
use crate::{Error, Result};
use serde::Serialize;
use std::{collections::HashMap, time::Duration};
use tokio::io::AsyncReadExt;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    pub level: Option<u32>,
    /// "charging" | "discharging" | "not_charging" | "full" | "unknown"
    pub status: Option<String>,
    /// "good" | "overheat" | "dead" | "over_voltage" | "cold" | "failure" | "unknown"
    pub health: Option<String>,
    pub temp_c: Option<f32>,
    pub voltage_mv: Option<u32>,
    /// "usb" | "ac" | "wireless" | None when unplugged
    pub plugged: Option<String>,
    pub cycle_count: Option<u32>,
    /// full-charge capacity versus design capacity, when the kernel exposes both
    pub health_pct: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneInfo {
    pub brand: Option<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub marketing_name: Option<String>,
    pub codename: Option<String>,
    pub android: Option<String>,
    pub sdk: Option<u32>,
    pub security_patch: Option<String>,
    pub build: Option<String>,
    pub fingerprint: Option<String>,
    pub serial: Option<String>,
    pub baseband: Option<String>,
    pub bootloader: Option<String>,
    pub region: Option<String>,
    pub abi: Option<String>,
    pub soc: Option<String>,
    pub cpu_cores: Option<u32>,
    pub ram_total_mb: Option<u64>,
    pub ram_avail_mb: Option<u64>,
    pub storage_total: Option<u64>,
    pub storage_used: Option<u64>,
    pub screen: Option<String>,
    pub density: Option<u32>,
    pub refresh_hz: Option<f32>,
    pub battery: Battery,
    pub uptime_secs: Option<u64>,
    pub wifi_ip: Option<String>,
    pub operator: Option<String>,
    pub sim_state: Option<String>,
    /// Some(true) = unlocked, Some(false) = locked
    pub bootloader_unlocked: Option<bool>,
    pub verified_boot: Option<String>,
    pub root_hint: bool,
    pub knox_tripped: Option<bool>,
    pub encryption: Option<String>,
    pub treble: Option<bool>,
    pub ab_slots: Option<bool>,
}

const SCRIPT: &str = r#"
echo @@props; getprop
echo @@mem; head -n 3 /proc/meminfo
echo @@cpu; grep -m1 -i -E 'hardware|model name' /proc/cpuinfo; grep -c ^processor /proc/cpuinfo
echo @@df; df -k /data 2>/dev/null | tail -n 1
echo @@wm; wm size 2>/dev/null; wm density 2>/dev/null
echo @@bat; dumpsys battery 2>/dev/null
echo @@bsys; for f in cycle_count charge_full charge_full_design; do echo "$f=$(cat /sys/class/power_supply/battery/$f 2>/dev/null)"; done
echo @@disp; dumpsys display 2>/dev/null | grep -m4 -E 'fps=|refreshRate=|renderFrameRate='
echo @@up; cat /proc/uptime
echo @@ip; ip -o -4 addr show wlan0 2>/dev/null
echo @@su; ls /system/bin/su /system/xbin/su /sbin/su /debug_ramdisk/su /product/bin/su 2>/dev/null
"#;

fn sections(text: &str) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    let mut cur = String::new();
    for line in text.lines() {
        if let Some(name) = line.trim().strip_prefix("@@") {
            cur = name.to_string();
            map.entry(cur.clone()).or_default();
        } else if !cur.is_empty() {
            let e = map.entry(cur.clone()).or_default();
            e.push_str(line);
            e.push('\n');
        }
    }
    map
}

/// `[ro.product.model]: [SM-A075F]` -> map
pub fn parse_props(text: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for l in text.lines() {
        let l = l.trim();
        if let Some(rest) = l.strip_prefix('[') {
            if let Some((k, v)) = rest.split_once("]: [") {
                m.insert(k.to_string(), v.trim_end_matches(']').to_string());
            }
        }
    }
    m
}

fn non_empty(s: Option<&String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty() && v != "unknown")
}

fn first_prop(p: &HashMap<String, String>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| non_empty(p.get(*k)))
}

fn kv(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':').or_else(|| l.split_once('='))?;
        (k.trim().eq_ignore_ascii_case(key)).then(|| v.trim().to_string())
    })
}

fn meminfo_kb(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
}

pub fn parse_battery(bat: &str, sys: &str) -> Battery {
    let mut b = Battery::default();
    b.level = kv(bat, "level").and_then(|v| v.parse().ok());
    b.status = kv(bat, "status").and_then(|v| v.parse::<u32>().ok()).map(|n| {
        match n {
            2 => "charging",
            3 => "discharging",
            4 => "not_charging",
            5 => "full",
            _ => "unknown",
        }
        .to_string()
    });
    b.health = kv(bat, "health").and_then(|v| v.parse::<u32>().ok()).map(|n| {
        match n {
            2 => "good",
            3 => "overheat",
            4 => "dead",
            5 => "over_voltage",
            6 => "failure",
            7 => "cold",
            _ => "unknown",
        }
        .to_string()
    });
    b.temp_c = kv(bat, "temperature").and_then(|v| v.parse::<f32>().ok()).map(|t| t / 10.0);
    b.voltage_mv = kv(bat, "voltage").and_then(|v| v.parse().ok());
    let on = |k: &str| kv(bat, k).is_some_and(|v| v == "true");
    b.plugged = if on("AC powered") {
        Some("ac".into())
    } else if on("USB powered") {
        Some("usb".into())
    } else if on("Wireless powered") {
        Some("wireless".into())
    } else {
        None
    };
    let num = |k: &str| kv(sys, k).and_then(|v| v.parse::<u64>().ok()).filter(|v| *v > 0);
    b.cycle_count = num("cycle_count")
        .or_else(|| kv(bat, "cycle count").and_then(|v| v.parse().ok()).filter(|v: &u64| *v > 0))
        .map(|v| v as u32);
    if let (Some(full), Some(design)) = (num("charge_full"), num("charge_full_design")) {
        let pct = full * 100 / design;
        if (10..=130).contains(&pct) {
            b.health_pct = Some(pct.min(100) as u32);
        }
    }
    b
}

pub fn parse_info(text: &str) -> PhoneInfo {
    let s = sections(text);
    let get = |k: &str| s.get(k).map(String::as_str).unwrap_or("");
    let p = parse_props(get("props"));
    let mut i = PhoneInfo::default();
    i.brand = first_prop(&p, &["ro.product.brand", "ro.product.vendor.brand"]);
    i.manufacturer = first_prop(&p, &["ro.product.manufacturer", "ro.product.vendor.manufacturer"]);
    i.model = first_prop(&p, &["ro.product.model", "ro.product.vendor.model"]);
    i.marketing_name = first_prop(
        &p,
        &["ro.product.marketname", "ro.product.vendor.marketname", "ro.config.marketing_name", "ro.vendor.oplus.market.name", "ro.product.odm.marketname"],
    );
    i.codename = first_prop(&p, &["ro.product.device", "ro.product.vendor.device"]);
    i.android = first_prop(&p, &["ro.build.version.release_or_codename", "ro.build.version.release"]);
    i.sdk = p.get("ro.build.version.sdk").and_then(|v| v.parse().ok());
    i.security_patch = first_prop(&p, &["ro.build.version.security_patch"]);
    i.build = first_prop(&p, &["ro.build.display.id"]);
    i.fingerprint = first_prop(&p, &["ro.build.fingerprint"]);
    i.serial = first_prop(&p, &["ro.serialno", "ro.boot.serialno"]);
    i.baseband = first_prop(&p, &["gsm.version.baseband", "ril.sw_ver"]).map(|v| v.split(',').next().unwrap_or("").to_string());
    i.bootloader = first_prop(&p, &["ro.bootloader", "ro.boot.bootloader"]);
    i.region = first_prop(&p, &["ro.csc.sales_code", "ro.csc.country_code", "ro.product.locale", "ro.product.locale.region"]);
    i.abi = first_prop(&p, &["ro.product.cpu.abi"]);
    let soc_mf = first_prop(&p, &["ro.soc.manufacturer"]);
    let soc_model = first_prop(&p, &["ro.soc.model"]);
    i.soc = match (soc_mf, soc_model) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (None, Some(b)) => Some(b),
        _ => first_prop(&p, &["ro.board.platform", "ro.hardware.chipname", "ro.hardware"]),
    };
    let cpu = get("cpu");
    i.cpu_cores = cpu.lines().last().and_then(|l| l.trim().parse().ok());
    let mem = get("mem");
    i.ram_total_mb = meminfo_kb(mem, "MemTotal:").map(|k| k / 1024);
    i.ram_avail_mb = meminfo_kb(mem, "MemAvailable:").map(|k| k / 1024);
    // df: "<fs> total used avail use% mount"; the filesystem name may wrap, so count from the end.
    let df: Vec<&str> = get("df").split_whitespace().collect();
    if df.len() >= 5 {
        let n = df.len();
        if let (Ok(total), Ok(used)) = (df[n - 5].parse::<u64>(), df[n - 4].parse::<u64>()) {
            i.storage_total = Some(total * 1024);
            i.storage_used = Some(used * 1024);
        }
    }
    let wm = get("wm");
    i.screen = kv(wm, "Override size").or_else(|| kv(wm, "Physical size"));
    i.density = kv(wm, "Override density").or_else(|| kv(wm, "Physical density")).and_then(|v| v.parse().ok());
    i.battery = parse_battery(get("bat"), get("bsys"));
    i.refresh_hz = get("disp")
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|t| t.parse::<f32>().ok())
        .filter(|v| (24.0..=240.0).contains(v))
        .fold(None, |a: Option<f32>, v| Some(a.map_or(v, |m| m.max(v))));
    i.uptime_secs = get("up").split_whitespace().next().and_then(|v| v.parse::<f64>().ok()).map(|v| v as u64);
    i.wifi_ip = get("ip")
        .split_whitespace()
        .skip_while(|t| *t != "inet")
        .nth(1)
        .map(|v| v.split('/').next().unwrap_or("").to_string())
        .filter(|v| !v.is_empty());
    i.operator = first_prop(&p, &["gsm.operator.alpha"]);
    i.sim_state = first_prop(&p, &["gsm.sim.state"]);
    i.verified_boot = first_prop(&p, &["ro.boot.verifiedbootstate"]);
    i.bootloader_unlocked = match (p.get("ro.boot.flash.locked").map(String::as_str), i.verified_boot.as_deref()) {
        (Some("0"), _) | (_, Some("orange")) => Some(true),
        (Some("1"), _) | (_, Some("green")) => Some(false),
        _ => p.get("ro.boot.vbmeta.device_state").map(|v| v == "unlocked"),
    };
    i.root_hint = get("su").lines().any(|l| l.trim().ends_with("/su")) || p.get("ro.debuggable").is_some_and(|v| v == "1");
    i.knox_tripped = first_prop(&p, &["ro.boot.warranty_bit", "ro.warranty_bit"]).map(|v| v != "0");
    i.encryption = first_prop(&p, &["ro.crypto.type", "ro.crypto.state"]);
    i.treble = p.get("ro.treble.enabled").map(|v| v == "true");
    i.ab_slots = p.get("ro.build.ab_update").map(|v| v == "true");
    i
}

pub async fn read(adb: &Adb, serial: &str) -> Result<PhoneInfo> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let text = adb.shell_timeout(serial, SCRIPT, Duration::from_secs(30)).await?;
    Ok(parse_info(&text))
}

/// PNG of what is on the phone screen now.
pub async fn screenshot(adb: &Adb, serial: &str) -> Result<Vec<u8>> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let mut child = adb.spawn_piped(&["-s", serial, "exec-out", "screencap", "-p"])?;
    let mut out = child.stdout.take().ok_or_else(|| Error::other("no stdout"))?;
    let mut buf = Vec::new();
    let r = tokio::time::timeout(Duration::from_secs(20), out.read_to_end(&mut buf)).await;
    let _ = child.kill().await;
    r.map_err(|_| Error::Timeout)??;
    if buf.len() < 8 || &buf[1..4] != b"PNG" {
        return Err(Error::other("Không chụp được màn hình (máy đang khoá hoặc app chặn chụp)"));
    }
    Ok(buf)
}

/// Whitelisted reboot targets only.
pub async fn reboot(adb: &Adb, serial: &str, mode: &str) -> Result<()> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let out = match mode {
        "system" => adb.run(&["-s", serial, "reboot"]).await?,
        "recovery" | "bootloader" | "fastboot" => adb.run(&["-s", serial, "reboot", mode]).await?,
        "poweroff" => adb.run(&["-s", serial, "shell", "reboot", "-p"]).await?,
        _ => return Err(Error::other("Chế độ khởi động không hợp lệ")),
    };
    // The device drops the connection while rebooting, so only a clear error counts as failure.
    if !out.success && out.text().to_lowercase().contains("error") {
        return Err(Error::Adb(out.text()));
    }
    Ok(())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn base64(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(B64[(n >> 18) as usize & 63] as char);
        s.push(B64[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "@@props\n[ro.product.brand]: [samsung]\n[ro.product.model]: [SM-A075F]\n[ro.product.manufacturer]: [samsung]\n[ro.build.version.release]: [15]\n[ro.build.version.sdk]: [35]\n[ro.serialno]: [R8YW1234]\n[ro.boot.flash.locked]: [1]\n[ro.boot.warranty_bit]: [0]\n[ro.soc.manufacturer]: [Mediatek]\n[ro.soc.model]: [MT6835]\n[gsm.version.baseband]: [A075FXXU1AXK1,A075FXXU1AXK1]\n[ro.treble.enabled]: [true]\n@@mem\nMemTotal:        3800000 kB\nMemFree:          100000 kB\nMemAvailable:    1900000 kB\n@@cpu\nHardware\t: MT6835\n8\n@@df\n/dev/block/dm-60 110000000 40000000 70000000 37% /data\n@@wm\nPhysical size: 720x1600\nPhysical density: 280\n@@bat\nCurrent Battery Service state:\n  AC powered: false\n  USB powered: true\n  Wireless powered: false\n  status: 2\n  health: 2\n  level: 58\n  voltage: 4012\n  temperature: 312\n@@bsys\ncycle_count=251\ncharge_full=4100000\ncharge_full_design=5000000\n@@disp\n    mBaseDisplayInfo=DisplayInfo{ fps=90.0, ...\n@@up\n12345.67 9999.0\n@@ip\n3: wlan0    inet 192.168.1.20/24 brd 192.168.1.255 scope global wlan0\n@@su\n";

    #[test]
    fn parses_everything() {
        let i = parse_info(SAMPLE);
        assert_eq!(i.model.as_deref(), Some("SM-A075F"));
        assert_eq!(i.android.as_deref(), Some("15"));
        assert_eq!(i.sdk, Some(35));
        assert_eq!(i.soc.as_deref(), Some("Mediatek MT6835"));
        assert_eq!(i.baseband.as_deref(), Some("A075FXXU1AXK1"));
        assert_eq!((i.ram_total_mb, i.ram_avail_mb), (Some(3710), Some(1855)));
        assert_eq!(i.cpu_cores, Some(8));
        assert_eq!(i.storage_total, Some(110000000 * 1024));
        assert_eq!(i.storage_used, Some(40000000 * 1024));
        assert_eq!(i.screen.as_deref(), Some("720x1600"));
        assert_eq!(i.density, Some(280));
        assert_eq!(i.refresh_hz, Some(90.0));
        assert_eq!(i.uptime_secs, Some(12345));
        assert_eq!(i.wifi_ip.as_deref(), Some("192.168.1.20"));
        assert_eq!(i.bootloader_unlocked, Some(false));
        assert_eq!(i.knox_tripped, Some(false));
        assert_eq!(i.treble, Some(true));
        assert!(!i.root_hint);
        let b = &i.battery;
        assert_eq!((b.level, b.voltage_mv), (Some(58), Some(4012)));
        assert_eq!(b.temp_c, Some(31.2));
        assert_eq!(b.status.as_deref(), Some("charging"));
        assert_eq!(b.plugged.as_deref(), Some("usb"));
        assert_eq!(b.cycle_count, Some(251));
        assert_eq!(b.health_pct, Some(82));
    }

    #[test]
    fn missing_sections_are_none_not_errors() {
        let i = parse_info("@@props\n[ro.product.model]: [X]\n");
        assert_eq!(i.model.as_deref(), Some("X"));
        assert!(i.battery.level.is_none() && i.storage_total.is_none() && i.refresh_hz.is_none());
        assert!(parse_info("").model.is_none());
    }

    #[test]
    fn root_hint_and_unlocked() {
        let i = parse_info("@@props\n[ro.boot.verifiedbootstate]: [orange]\n@@su\n/system/xbin/su\n");
        assert!(i.root_hint);
        assert_eq!(i.bootloader_unlocked, Some(true));
    }

    #[test]
    fn base64_matches_known() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
