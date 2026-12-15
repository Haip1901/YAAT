use crate::{adb::Adb, error::Result};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Device {
    pub serial: String,
    /// "device", "unauthorized", "offline", ...
    pub state: String,
    pub model: Option<String>,
    pub product: Option<String>,
    /// "usb" or "wifi"
    pub transport: String,
}

impl Device {
    pub fn is_ready(&self) -> bool {
        self.state == "device"
    }

    pub fn display_name(&self) -> String {
        match &self.model {
            Some(m) => m.replace('_', " "),
            None => self.serial.clone(),
        }
    }
}

fn looks_wireless(serial: &str) -> bool {
    // "192.168.1.5:5555" or mDNS style "adb-XXXX-YYYY._adb-tls-connect._tcp"
    serial.contains("._adb-tls-connect")
        || (serial.contains(':') && serial.split(':').next().is_some_and(|h| h.split('.').count() == 4))
}

pub fn parse_devices(text: &str) -> Vec<Device> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let mut it = line.split_whitespace();
        let (Some(serial), Some(state)) = (it.next(), it.next()) else {
            continue;
        };
        let mut model = None;
        let mut product = None;
        for kv in it {
            if let Some(v) = kv.strip_prefix("model:") {
                model = Some(v.to_string());
            } else if let Some(v) = kv.strip_prefix("product:") {
                product = Some(v.to_string());
            }
        }
        out.push(Device {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
            product,
            transport: if looks_wireless(serial) { "wifi" } else { "usb" }.to_string(),
        });
    }
    out
}

pub async fn list(adb: &Adb) -> Result<Vec<Device>> {
    let out = adb.run(&["devices", "-l"]).await?;
    Ok(parse_devices(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_devices() {
        let t = "List of devices attached\n\
R58M12345\tdevice usb:1-1 product:o1s model:SM_G991B device:o1s transport_id:1\n\
192.168.1.5:5555\tdevice product:x model:Pixel_7 device:y transport_id:2\n\
ZZZ\tunauthorized usb:1-2 transport_id:3\n\n";
        let d = parse_devices(t);
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].transport, "usb");
        assert_eq!(d[0].display_name(), "SM G991B");
        assert_eq!(d[1].transport, "wifi");
        assert!(!d[2].is_ready());
    }

    #[test]
    fn ignores_daemon_noise() {
        let t = "* daemon not running; starting now at tcp:5037\n* daemon started successfully\nList of devices attached\n";
        assert!(parse_devices(t).is_empty());
    }
}
