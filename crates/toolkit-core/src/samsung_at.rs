//! Samsung phones in MTP mode expose a "SAMSUNG Mobile USB Modem" COM port that answers
//! `AT+DEVCONINFO` with model, firmware versions, serial, IMEI and so on. This is the same read-only
//! query the Samsung tools use; no other command is ever sent.

use crate::{Error, Result};
use serde::Serialize;
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SamsungAt {
    pub port: String,
    pub model: Option<String>,
    /// (label, value): AP/CP, CSC, BL when they can be told apart, otherwise numbered
    pub versions: Vec<(String, String)>,
    pub serial: Option<String>,
    pub imei: Option<String>,
    pub imei2: Option<String>,
    /// binary/bootloader bit letter, the 5th character from the end of the BL (or AP) version
    pub bit: Option<String>,
    pub unique_number: Option<String>,
    pub mcc: Option<String>,
    pub mnc: Option<String>,
    pub usb_mode: Option<String>,
    pub lock: Option<String>,
    pub raw: String,
}

/// `COM8`, `COM12`: the only port names we ever open.
pub fn valid_port(p: &str) -> bool {
    p.strip_prefix("COM").is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.chars().all(|c| c.is_ascii_digit()))
}

fn fields(line: &str) -> Vec<(String, String)> {
    line.split(';')
        .filter_map(|f| {
            let f = f.trim();
            let open = f.find('(')?;
            let close = f.rfind(')')?;
            (close > open).then(|| (f[..open].trim().to_string(), f[open + 1..close].trim().to_string()))
        })
        .collect()
}

fn label_versions(model: Option<&str>, list: &str) -> Vec<(String, String)> {
    let items: Vec<&str> = list.split('/').map(str::trim).filter(|s| !s.is_empty()).collect();
    let code = model.map(|m| m.trim_start_matches("SM-")).unwrap_or("");
    let mut ap_cp: Vec<&str> = Vec::new();
    let (mut csc, mut bl) = (None, None);
    for it in &items {
        let rest = it.strip_prefix(code).unwrap_or(it);
        if rest.starts_with('O') && csc.is_none() {
            csc = Some(*it);
        } else if rest.chars().nth(2) == Some('S') && bl.is_none() {
            bl = Some(*it);
        } else {
            ap_cp.push(it);
        }
    }
    let mut out = Vec::new();
    if let Some(first) = ap_cp.first() {
        let all_same = ap_cp.iter().all(|x| x == first);
        out.push((if all_same { "AP / CP".to_string() } else { "AP".to_string() }, first.to_string()));
        if !all_same {
            for (n, x) in ap_cp.iter().enumerate().skip(1) {
                out.push((if n == 1 { "CP".to_string() } else { format!("#{}", n + 1) }, x.to_string()));
            }
        }
    }
    if let Some(c) = csc {
        out.push(("CSC".into(), c.into()));
    }
    if let Some(b) = bl {
        out.push(("BL".into(), b.into()));
    }
    out
}

fn bit_of(ver: &str) -> Option<String> {
    let c: Vec<char> = ver.chars().collect();
    (c.len() >= 6).then(|| c[c.len() - 5]).filter(|ch| ch.is_ascii_alphanumeric()).map(|ch| ch.to_string())
}

pub fn parse(port: &str, text: &str) -> Option<SamsungAt> {
    // skip the echoed command line: the answer is the one carrying the MN(...) field
    let line = text.lines().find(|l| l.contains("MN("))?;
    let line = if line.contains("DEVCONINFO:") { line.split_once("DEVCONINFO:").map_or(line, |(_, r)| r) } else { line };
    let f = fields(line);
    let get = |k: &str| f.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
    let model = get("MN");
    let versions = get("VER").map(|v| label_versions(model.as_deref(), &v)).unwrap_or_default();
    if model.is_none() && versions.is_empty() {
        return None;
    }
    let bit = versions
        .iter()
        .find(|(k, _)| k == "BL")
        .or_else(|| versions.first())
        .and_then(|(_, v)| bit_of(v));
    Some(SamsungAt {
        port: port.to_string(),
        bit,
        imei2: get("IMEI2").filter(|v| v.chars().all(|c| c.is_ascii_digit())),
        versions,
        serial: get("SN"),
        imei: get("IMEI").filter(|v| v.chars().all(|c| c.is_ascii_digit())),
        unique_number: get("UN"),
        mcc: get("MCC"),
        mnc: get("MNC"),
        usb_mode: get("CON"),
        lock: get("LOCK"),
        model,
        raw: line.trim().to_string(),
    })
}

fn query_blocking(port: &str) -> Result<SamsungAt> {
    if !valid_port(port) {
        return Err(Error::other("Tên cổng COM không hợp lệ"));
    }
    let mut sp = serialport::new(port, 115_200)
        .timeout(Duration::from_millis(400))
        .open()
        .map_err(|e| Error::other(format!("Không mở được {port}: {e}. Cổng có thể đang được phần mềm khác (Odin, SamFw…) dùng.")))?;
    let _ = sp.clear(serialport::ClearBuffer::All);
    // The one and only command this module sends.
    sp.write_all(b"AT+DEVCONINFO\r\n")?;
    sp.flush()?;
    let (start, mut buf) = (Instant::now(), Vec::<u8>::new());
    let mut chunk = [0u8; 512];
    while start.elapsed() < Duration::from_secs(5) {
        match sp.read(&mut chunk) {
            Ok(0) => {}
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                let t = String::from_utf8_lossy(&buf);
                if t.contains("\nOK") || t.contains("ERROR") {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => return Err(e.into()),
        }
    }
    let text = String::from_utf8_lossy(&buf).replace("\r\n", "\n");
    parse(port, &text).ok_or_else(|| Error::other("Máy không trả lời lệnh đọc thông tin. Mở khoá màn hình, chọn chế độ truyền file (MTP) rồi thử lại."))
}

pub async fn query(port: String) -> Result<SamsungAt> {
    tokio::task::spawn_blocking(move || query_blocking(&port)).await.map_err(|e| Error::other(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "AT+DEVCONINFO\n\n+DEVCONINFO: MN(SM-N950F);BASE(SAMSUNG);VER(N950FXXUGDVG5/N950FOXMGDUGA/N950FXXUGDVG5/N950FXXSGDUG6);HIDVER(N950FXXUGDVG5);MNC(04);MCC(452);PRL();SN(R58JC25MZFN);IMEIEnable(1);IMEI(353759098300654);UN(988AD048353035525530);PN();CON(AT,MTP);LOCK(NONE);LIMIT(FALSE);SDP(RUNTIME)\n\nOK\n";

    #[test]
    fn parses_devconinfo() {
        let r = parse("COM8", SAMPLE).unwrap();
        assert_eq!(r.model.as_deref(), Some("SM-N950F"));
        assert_eq!(r.serial.as_deref(), Some("R58JC25MZFN"));
        assert_eq!(r.imei.as_deref(), Some("353759098300654"));
        assert_eq!(r.unique_number.as_deref(), Some("988AD048353035525530"));
        assert_eq!((r.mcc.as_deref(), r.mnc.as_deref()), (Some("452"), Some("04")));
        assert_eq!(r.usb_mode.as_deref(), Some("AT,MTP"));
        assert_eq!(r.lock.as_deref(), Some("NONE"));
        assert_eq!(r.bit.as_deref(), Some("G"));
        assert_eq!(
            r.versions,
            vec![
                ("AP / CP".to_string(), "N950FXXUGDVG5".to_string()),
                ("CSC".to_string(), "N950FOXMGDUGA".to_string()),
                ("BL".to_string(), "N950FXXSGDUG6".to_string())
            ]
        );
    }

    #[test]
    fn rejects_garbage_and_bad_ports() {
        assert!(parse("COM8", "OK\n").is_none());
        assert!(valid_port("COM8") && valid_port("COM12"));
        assert!(!valid_port("COM") && !valid_port("COM1234") && !valid_port("\\\\.\\COM8") && !valid_port("/dev/ttyACM0") && !valid_port("COM8;x"));
    }
}
