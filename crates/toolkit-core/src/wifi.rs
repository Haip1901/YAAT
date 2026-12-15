//! Wireless ADB: QR pairing (Android 11+), manual pairing, connect, and
//! the classic `adb tcpip 5555` flow.

use crate::{
    adb::{is_safe_token, Adb},
    error::{Error, Result},
};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use rand::{distr::Alphanumeric, Rng};
use serde::Serialize;
use std::{net::IpAddr, time::Duration};
use tokio::{
    sync::{mpsc::UnboundedSender, watch},
    time::{interval, sleep, sleep_until, Instant},
};

const PAIR_TYPE: &str = "_adb-tls-pairing._tcp.local.";
const CONNECT_TYPE: &str = "_adb-tls-connect._tcp.local.";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrSession {
    pub name: String,
    pub password: String,
    /// Content to encode in the QR code.
    pub payload: String,
}

pub fn new_qr_session() -> QrSession {
    let mut rng = rand::rng();
    let rand_str = |rng: &mut rand::rngs::ThreadRng, n: usize| -> String {
        (0..n).map(|_| rng.sample(Alphanumeric) as char).collect()
    };
    let name = format!("adbkit-{}", rand_str(&mut rng, 8));
    let password = rand_str(&mut rng, 10);
    QrSession { payload: format!("WIFI:T:ADB;S:{name};P:{password};;"), name, password }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiEvent {
    /// waiting | pairing | paired | connecting | done | error
    pub stage: &'static str,
    pub message: String,
    pub serial: Option<String>,
}

fn ev(stage: &'static str, message: impl Into<String>, serial: Option<String>) -> WifiEvent {
    WifiEvent { stage, message: message.into(), serial }
}

fn is_host_port(s: &str) -> bool {
    is_safe_token(s) && s.contains(':')
}

pub async fn pair_manual(adb: &Adb, addr: &str, code: &str) -> Result<String> {
    if !is_host_port(addr) || !code.chars().all(|c| c.is_ascii_alphanumeric()) || code.is_empty() {
        return Err(Error::other("Địa chỉ hoặc mã ghép nối không hợp lệ"));
    }
    let out = adb.run_timeout(&["pair", addr, code], Duration::from_secs(30)).await?;
    let t = out.text();
    if t.contains("Successfully paired") {
        Ok(t)
    } else {
        Err(Error::Adb(if t.is_empty() { "Ghép nối thất bại".into() } else { t }))
    }
}

pub async fn connect(adb: &Adb, addr: &str) -> Result<String> {
    if !is_host_port(addr) {
        return Err(Error::other("Địa chỉ không hợp lệ (cần dạng 192.168.1.5:5555)"));
    }
    let out = adb.run_timeout(&["connect", addr], Duration::from_secs(15)).await?;
    let t = out.text();
    // `adb connect` exits 0 even on failure, so look at the text.
    if t.contains("connected to") || t.contains("already connected") {
        Ok(t)
    } else {
        Err(Error::Adb(if t.is_empty() { "Không kết nối được".into() } else { t }))
    }
}

pub async fn disconnect(adb: &Adb, addr: &str) -> Result<()> {
    if !is_host_port(addr) {
        return Err(Error::other("Địa chỉ không hợp lệ"));
    }
    adb.run(&["disconnect", addr]).await?;
    Ok(())
}

// ---------- adb tcpip ----------

/// Picks the Wi-Fi IPv4 from `ip -o -4 addr show` output.
pub fn parse_wifi_ip(text: &str) -> Option<String> {
    let mut fallback = None;
    for line in text.lines() {
        // "23: wlan0    inet 192.168.1.20/24 brd ..."
        let mut it = line.split_whitespace();
        let iface = it.nth(1)?;
        let ip = line
            .split_whitespace()
            .skip_while(|t| *t != "inet")
            .nth(1)
            .and_then(|a| a.split('/').next())?
            .to_string();
        if iface == "lo" || ip.starts_with("127.") {
            continue;
        }
        if iface.starts_with("wlan") || iface.starts_with("wifi") {
            return Some(ip);
        }
        if !(iface.starts_with("rmnet") || iface.starts_with("ccmni") || iface.starts_with("dummy") || iface.starts_with("v4-")) {
            fallback.get_or_insert(ip);
        }
    }
    fallback
}

/// Classic flow: `adb tcpip <port>` on a USB device, then `adb connect <ip>:<port>`.
/// Returns the new wireless serial.
pub async fn enable_tcpip(adb: &Adb, serial: &str, port: u16) -> Result<String> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial không hợp lệ"));
    }
    if serial.contains(':') {
        return Err(Error::other("Thiết bị này đã kết nối qua Wi-Fi. Hãy cắm cáp USB để bật tcpip."));
    }
    let ip_text = adb.shell(serial, "ip -o -4 addr show 2>/dev/null").await?;
    let ip = parse_wifi_ip(&ip_text)
        .ok_or_else(|| Error::other("Không tìm thấy địa chỉ Wi-Fi của điện thoại. Hãy bật Wi-Fi và kết nối cùng mạng với máy tính."))?;

    let port_s = port.to_string();
    let out = adb.run(&["-s", serial, "tcpip", &port_s]).await?;
    if !out.success && !out.text().contains("restarting in TCP mode") {
        return Err(Error::Adb(out.text()));
    }
    let addr = format!("{ip}:{port}");
    let mut last = Error::other("Không kết nối được");
    for _ in 0..8 {
        sleep(Duration::from_millis(900)).await; // adbd restarts; the port is not open immediately
        match connect(adb, &addr).await {
            Ok(_) => return Ok(addr),
            Err(e) => last = e,
        }
    }
    Err(last)
}

// ---------- QR pairing ----------

#[derive(Debug, Clone)]
struct Found {
    ip: String,
    port: u16,
}

fn best_ip<I: IntoIterator<Item = IpAddr>>(addrs: I) -> Option<String> {
    let all: Vec<IpAddr> = addrs.into_iter().collect();
    all.iter()
        .find(|a| a.is_ipv4())
        .or_else(|| all.first())
        .map(|a| a.to_string())
}

/// Fallback discovery through adb's own mDNS (`adb mdns services`).
fn parse_adb_mdns(text: &str, kind: &str, name_prefix: Option<&str>) -> Vec<Found> {
    text.lines()
        .filter_map(|l| {
            let cols: Vec<&str> = l.split_whitespace().collect();
            if cols.len() < 3 || !cols[1].contains(kind) {
                return None;
            }
            if let Some(p) = name_prefix {
                if !cols[0].starts_with(p) {
                    return None;
                }
            }
            let (ip, port) = cols[2].rsplit_once(':')?;
            Some(Found { ip: ip.to_string(), port: port.parse().ok()? })
        })
        .collect()
}

/// Waits for the phone to scan the QR code, pairs, then connects.
/// Progress is reported through `events`; `cancel` flips to true to abort.
pub async fn qr_pair(
    adb: &Adb,
    session: &QrSession,
    events: UnboundedSender<WifiEvent>,
    mut cancel: watch::Receiver<bool>,
) -> Result<String> {
    let send = |e: WifiEvent| {
        let _ = events.send(e);
    };
    let daemon = ServiceDaemon::new().map_err(|e| Error::other(format!("mDNS: {e}")))?;
    let pair_rx = daemon.browse(PAIR_TYPE).map_err(|e| Error::other(format!("mDNS: {e}")))?;
    let conn_rx = daemon.browse(CONNECT_TYPE).map_err(|e| Error::other(format!("mDNS: {e}")))?;

    send(ev("waiting", "Mở Tuỳ chọn nhà phát triển → Gỡ lỗi không dây → Ghép nối bằng mã QR, rồi quét mã.", None));

    let deadline = Instant::now() + Duration::from_secs(150);
    let mut paired_ip: Option<String> = None;
    let mut poll = interval(Duration::from_secs(2));
    let result: Result<String> = loop {
        let mut pair_found: Option<Found> = None;
        let mut conn_found: Option<Found> = None;
        tokio::select! {
            r = cancel.changed() => {
                let _ = r;
                break Err(Error::Cancelled);
            }
            _ = sleep_until(deadline) => break Err(Error::Timeout),
            e = pair_rx.recv_async(), if paired_ip.is_none() => {
                if let Ok(ServiceEvent::ServiceResolved(info)) = e {
                    if info.get_fullname().starts_with(&format!("{}.", session.name)) {
                        if let Some(ip) = best_ip(info.get_addresses().iter().map(|a| a.to_ip_addr())) {
                            pair_found = Some(Found { ip, port: info.get_port() });
                        }
                    }
                }
            }
            e = conn_rx.recv_async(), if paired_ip.is_some() => {
                if let Ok(ServiceEvent::ServiceResolved(info)) = e {
                    if let Some(ip) = best_ip(info.get_addresses().iter().map(|a| a.to_ip_addr())) {
                        if Some(&ip) == paired_ip.as_ref() {
                            conn_found = Some(Found { ip, port: info.get_port() });
                        }
                    }
                }
            }
            _ = poll.tick() => {
                if let Ok(o) = adb.run_timeout(&["mdns", "services"], Duration::from_secs(5)).await {
                    if paired_ip.is_none() {
                        pair_found = parse_adb_mdns(&o.stdout, "_adb-tls-pairing", Some(&session.name)).into_iter().next();
                    } else {
                        conn_found = parse_adb_mdns(&o.stdout, "_adb-tls-connect", None)
                            .into_iter()
                            .find(|f| Some(&f.ip) == paired_ip.as_ref());
                    }
                }
            }
        }

        if let Some(f) = pair_found {
            send(ev("pairing", format!("Đã thấy điện thoại ({}), đang ghép nối…", f.ip), None));
            let addr = format!("{}:{}", f.ip, f.port);
            match pair_manual(adb, &addr, &session.password).await {
                Ok(_) => {
                    paired_ip = Some(f.ip);
                    send(ev("paired", "Ghép nối thành công, đang tìm cổng kết nối…", None));
                }
                Err(e) => break Err(e),
            }
        }
        if let Some(f) = conn_found {
            send(ev("connecting", format!("Đang kết nối {}:{}…", f.ip, f.port), None));
            let addr = format!("{}:{}", f.ip, f.port);
            match connect(adb, &addr).await {
                Ok(_) => break Ok(addr),
                Err(e) => break Err(e),
            }
        }
    };
    let _ = daemon.shutdown();
    result
}

// ---------- pairing-code flow (auto-discovered, no IP typing) ----------

/// A phone that currently shows "Pair device with pairing code".
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PairTarget {
    pub name: String,
    pub ip: String,
    pub port: u16,
}

fn parse_adb_mdns_named(text: &str, kind: &str) -> Vec<PairTarget> {
    text.lines()
        .filter_map(|l| {
            let cols: Vec<&str> = l.split_whitespace().collect();
            if cols.len() < 3 || !cols[1].contains(kind) {
                return None;
            }
            let (ip, port) = cols[2].rsplit_once(':')?;
            Some(PairTarget { name: cols[0].to_string(), ip: ip.to_string(), port: port.parse().ok()? })
        })
        .collect()
}

/// Keeps `events` updated with the phones that are waiting for a pairing code,
/// until `cancel` flips. Uses mDNS directly plus `adb mdns services` as a
/// fallback (some networks drop one but not the other).
pub async fn browse_pairing(
    adb: &Adb,
    events: UnboundedSender<Vec<PairTarget>>,
    mut cancel: watch::Receiver<bool>,
) -> Result<()> {
    let daemon = ServiceDaemon::new().map_err(|e| Error::other(format!("mDNS: {e}")))?;
    let rx = daemon.browse(PAIR_TYPE).map_err(|e| Error::other(format!("mDNS: {e}")))?;
    let mut from_mdns: std::collections::HashMap<String, PairTarget> = Default::default();
    let mut from_adb: Vec<PairTarget> = Vec::new();
    let mut last: Vec<PairTarget> = Vec::new();
    let mut poll = interval(Duration::from_secs(3));
    loop {
        tokio::select! {
            r = cancel.changed() => { let _ = r; break; }
            e = rx.recv_async() => match e {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    if let Some(ip) = best_ip(info.get_addresses().iter().map(|a| a.to_ip_addr())) {
                        let full = info.get_fullname().to_string();
                        let name = full.split('.').next().unwrap_or("").to_string();
                        from_mdns.insert(full, PairTarget { name, ip, port: info.get_port() });
                    }
                }
                Ok(ServiceEvent::ServiceRemoved(_, full)) => { from_mdns.remove(&full); }
                Ok(_) => {}
                Err(_) => break,
            },
            _ = poll.tick() => {
                from_adb = match adb.run_timeout(&["mdns", "services"], Duration::from_secs(5)).await {
                    Ok(o) => parse_adb_mdns_named(&o.stdout, "_adb-tls-pairing"),
                    Err(_) => Vec::new(),
                };
            }
        }
        let mut list: Vec<PairTarget> = from_mdns.values().cloned().collect();
        for t in &from_adb {
            if !list.iter().any(|x| x.ip == t.ip && x.port == t.port) {
                list.push(t.clone());
            }
        }
        list.sort_by(|a, b| a.ip.cmp(&b.ip).then(a.port.cmp(&b.port)));
        if list != last {
            last = list.clone();
            let _ = events.send(list);
        }
    }
    let _ = daemon.shutdown();
    Ok(())
}

/// Waits for the phone's `_adb-tls-connect` service at `ip` and returns `ip:port`.
async fn find_connect_addr(adb: &Adb, ip: &str, wait: Duration) -> Result<String> {
    let daemon = ServiceDaemon::new().map_err(|e| Error::other(format!("mDNS: {e}")))?;
    let rx = daemon.browse(CONNECT_TYPE).map_err(|e| Error::other(format!("mDNS: {e}")))?;
    let deadline = Instant::now() + wait;
    let mut poll = interval(Duration::from_secs(1));
    let res = loop {
        tokio::select! {
            _ = sleep_until(deadline) => break Err(Error::Timeout),
            e = rx.recv_async() => {
                if let Ok(ServiceEvent::ServiceResolved(info)) = e {
                    if let Some(found) = best_ip(info.get_addresses().iter().map(|a| a.to_ip_addr())) {
                        if found == ip { break Ok(format!("{}:{}", found, info.get_port())); }
                    }
                }
            }
            _ = poll.tick() => {
                if let Ok(o) = adb.run_timeout(&["mdns", "services"], Duration::from_secs(5)).await {
                    if let Some(t) = parse_adb_mdns_named(&o.stdout, "_adb-tls-connect").into_iter().find(|t| t.ip == ip) {
                        break Ok(format!("{}:{}", t.ip, t.port));
                    }
                }
            }
        }
    };
    let _ = daemon.shutdown();
    res
}

/// Pairs with the chosen phone using the 6-digit code, then connects to it.
/// Returns the connected serial (`ip:port`).
pub async fn pair_with_code(adb: &Adb, target: &PairTarget, code: &str) -> Result<String> {
    let code = code.trim();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(Error::other("Mã ghép nối gồm đúng 6 chữ số"));
    }
    pair_manual(adb, &format!("{}:{}", target.ip, target.port), code).await?;
    let addr = find_connect_addr(adb, &target.ip, Duration::from_secs(20))
        .await
        .map_err(|_| Error::other("Đã ghép nối nhưng chưa thấy cổng kết nối. Hãy đảm bảo Gỡ lỗi không dây đang bật, rồi bấm Kết nối thủ công."))?;
    connect(adb, &addr).await?;
    Ok(addr)
}

// ---------- keeping wireless devices connected ----------

fn ip_of(serial: &str) -> Option<&str> {
    let (h, _) = serial.rsplit_once(':')?;
    (h.split('.').count() == 4).then_some(h)
}

/// Which addresses are worth an `adb connect` right now.
/// `connect_services` come from mDNS (current, random wireless-debugging ports);
/// `known` are fixed tcpip addresses seen before (e.g. 192.168.1.37:5555).
pub fn reconnect_plan(devices: &[crate::device::Device], connect_services: &[PairTarget], known: &[String]) -> (Vec<String>, Vec<String>) {
    let have = |addr: &str| devices.iter().any(|d| d.serial == addr);
    let have_ip = |ip: &str| devices.iter().any(|d| ip_of(&d.serial) == Some(ip) && d.state != "offline");
    let mut from_mdns = Vec::new();
    for s in connect_services {
        let addr = format!("{}:{}", s.ip, s.port);
        // adb itself auto-connects mDNS devices under the name "<service>._adb-tls-connect._tcp".
        let auto = devices.iter().any(|d| d.serial.starts_with(&s.name) && d.state != "offline");
        if !have(&addr) && !have_ip(&s.ip) && !auto && !from_mdns.contains(&addr) {
            from_mdns.push(addr);
        }
    }
    let mut from_known = Vec::new();
    for k in known {
        let ip = ip_of(k).unwrap_or("");
        if !have(k) && !have_ip(ip) && !from_mdns.iter().any(|a| ip_of(a) == Some(ip)) && !from_known.contains(k) {
            from_known.push(k.clone());
        }
    }
    (from_mdns, from_known)
}

async fn tcp_open(addr: &str) -> bool {
    matches!(tokio::time::timeout(Duration::from_millis(900), tokio::net::TcpStream::connect(addr)).await, Ok(Ok(_)))
}

/// One reconnect pass. Returns the addresses that were (re)connected.
/// `try_known` also probes the fixed tcpip addresses (do that less often than the mDNS ones).
pub async fn auto_reconnect_once(adb: &Adb, known: &[String], try_known: bool) -> Vec<String> {
    let Ok(devices) = crate::device::list(adb).await else { return vec![] };
    // Wireless devices often go "offline" after sleep or a Wi-Fi switch; this is the standard cure.
    if devices.iter().any(|d| d.state == "offline" && d.transport == "wifi") {
        let _ = adb.run_timeout(&["reconnect", "offline"], Duration::from_secs(8)).await;
    }
    let services = match adb.run_timeout(&["mdns", "services"], Duration::from_secs(5)).await {
        Ok(o) => parse_adb_mdns_named(&o.stdout, "_adb-tls-connect"),
        Err(_) => vec![],
    };
    let (mdns, known_addrs) = reconnect_plan(&devices, &services, if try_known { known } else { &[] });
    let mut done = Vec::new();
    for a in mdns {
        if connect(adb, &a).await.is_ok() {
            done.push(a);
        }
    }
    for a in known_addrs {
        if tcp_open(&a).await && connect(adb, &a).await.is_ok() {
            done.push(a);
        }
    }
    done
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Diagnosis {
    pub adb_version: String,
    pub local_ip: Option<String>,
    pub mdns_check: String,
    pub connect_services: Vec<PairTarget>,
    pub pairing_services: Vec<PairTarget>,
    pub devices: Vec<String>,
    /// (address, reachable) for remembered fixed addresses.
    pub known: Vec<(String, bool)>,
    pub hints: Vec<String>,
}

/// Plain-language advice from what the checks found.
pub fn hints(mdns_check: &str, connect: &[PairTarget], pairing: &[PairTarget], devices: &[crate::device::Device], known: &[(String, bool)]) -> Vec<String> {
    let mut h = Vec::new();
    let c = mdns_check.to_lowercase();
    if c.contains("unknown host service") {
        h.push("adb server đang chạy là bản cũ (3uTools, Mi Flash...) nên không có mDNS. Đóng chúng hoặc dùng cổng adb riêng của app (Cài đặt).".to_string());
    } else if !c.contains("mdns daemon version") {
        h.push("mDNS của adb không hoạt động. Thử Cập nhật platform-tools ở Cài đặt, rồi khởi động lại app.".to_string());
    }
    if connect.is_empty() && pairing.is_empty() {
        h.push("Không thấy điện thoại nào phát mDNS. Kiểm tra: (1) Gỡ lỗi không dây đang bật trên điện thoại; (2) điện thoại và máy tính cùng mạng Wi-Fi; (3) tường lửa Windows cho phép app và adb (Cài đặt › Sửa tường lửa); (4) router không bật cách ly thiết bị (AP isolation) và không tách mạng 2.4G/5G.".to_string());
    }
    for d in devices.iter().filter(|d| d.transport == "wifi" && d.state == "offline") {
        h.push(format!("{} đang offline. Thường do máy ngủ hoặc đổi Wi-Fi; app sẽ thử nối lại, nếu vẫn lỗi hãy tắt/bật Gỡ lỗi không dây.", d.serial));
    }
    for (a, ok) in known {
        if !ok {
            h.push(format!("{a} không trả lời. Máy đang ngủ, tắt Wi-Fi hoặc đã đổi IP. Nên đặt IP tĩnh cho điện thoại trong router."));
        }
    }
    if h.is_empty() {
        h.push("Không thấy vấn đề rõ ràng.".to_string());
    }
    h
}

fn local_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?; // no packet is sent; the OS just picks the outgoing interface
    Some(s.local_addr().ok()?.ip().to_string())
}

pub async fn diagnose(adb: &Adb, known: &[String]) -> Diagnosis {
    let adb_version = adb.version().await.unwrap_or_else(|_| "không chạy được adb".into());
    let mdns_check = match adb.run_timeout(&["mdns", "check"], Duration::from_secs(6)).await {
        Ok(o) => o.text(),
        Err(e) => e.to_string(),
    };
    let services = adb.run_timeout(&["mdns", "services"], Duration::from_secs(6)).await.map(|o| o.stdout).unwrap_or_default();
    let connect_services = parse_adb_mdns_named(&services, "_adb-tls-connect");
    let pairing_services = parse_adb_mdns_named(&services, "_adb-tls-pairing");
    let devs = crate::device::list(adb).await.unwrap_or_default();
    let mut known_state = Vec::new();
    for k in known {
        known_state.push((k.clone(), tcp_open(k).await));
    }
    let hints = hints(&mdns_check, &connect_services, &pairing_services, &devs, &known_state);
    Diagnosis {
        adb_version,
        local_ip: local_ip(),
        mdns_check,
        connect_services,
        pairing_services,
        devices: devs.iter().map(|d| format!("{} ({})", d.serial, d.state)).collect(),
        known: known_state,
        hints,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_payload_format() {
        let s = new_qr_session();
        assert!(s.payload.starts_with("WIFI:T:ADB;S:adbkit-"));
        assert!(s.payload.ends_with(";;"));
        assert!(s.payload.contains(&format!("P:{};", s.password)));
        assert_eq!(s.password.len(), 10);
        assert_ne!(new_qr_session().password, s.password);
    }

    #[test]
    fn finds_wifi_ip() {
        let t = "1: lo    inet 127.0.0.1/8 scope host lo\n\
2: rmnet_data1    inet 10.5.5.5/30 scope global rmnet_data1\n\
23: wlan0    inet 192.168.1.20/24 brd 192.168.1.255 scope global wlan0\n";
        assert_eq!(parse_wifi_ip(t).as_deref(), Some("192.168.1.20"));
        assert_eq!(parse_wifi_ip("1: lo    inet 127.0.0.1/8 scope host lo\n"), None);
        let eth = "5: eth0    inet 10.0.0.9/24 scope global eth0\n";
        assert_eq!(parse_wifi_ip(eth).as_deref(), Some("10.0.0.9"));
    }

    #[test]
    fn parses_adb_mdns_listing() {
        let t = "List of discovered mdns services\n\
adbkit-abc12345\t_adb-tls-pairing._tcp.\t192.168.1.20:37215\n\
adb-R58-xyz\t_adb-tls-connect._tcp.\t192.168.1.20:41789\n";
        let p = parse_adb_mdns(t, "_adb-tls-pairing", Some("adbkit-abc12345"));
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].port, 37215);
        assert!(parse_adb_mdns(t, "_adb-tls-pairing", Some("other")).is_empty());
        assert_eq!(parse_adb_mdns(t, "_adb-tls-connect", None)[0].port, 41789);
    }

    #[tokio::test]
    async fn manual_inputs_are_validated() {
        let adb = Adb::new(None);
        assert!(pair_manual(&adb, "1.2.3.4:5555; rm -rf /", "123456").await.is_err());
        assert!(pair_manual(&adb, "1.2.3.4:5555", "").await.is_err());
        assert!(connect(&adb, "no-port").await.is_err());
    }

    #[test]
    fn parses_named_pairing_services() {
        let t = "List of discovered mdns services\nadb-ABC123\t_adb-tls-pairing._tcp.\t192.168.1.37:38123\nadb-ABC123\t_adb-tls-connect._tcp.\t192.168.1.37:40111\n";
        let p = parse_adb_mdns_named(t, "_adb-tls-pairing");
        assert_eq!(p, vec![PairTarget { name: "adb-ABC123".into(), ip: "192.168.1.37".into(), port: 38123 }]);
    }

    #[tokio::test]
    async fn pair_code_must_be_six_digits() {
        let adb = Adb::new(None);
        let t = PairTarget { name: "x".into(), ip: "192.168.1.2".into(), port: 1234 };
        assert!(pair_with_code(&adb, &t, "12ab").await.is_err());
        assert!(pair_with_code(&adb, &t, "1234567").await.is_err());
    }

    fn dev(serial: &str, state: &str) -> crate::device::Device {
        crate::device::Device { serial: serial.into(), state: state.into(), model: None, product: None, transport: "wifi".into() }
    }
    fn svc(name: &str, ip: &str, port: u16) -> PairTarget {
        PairTarget { name: name.into(), ip: ip.into(), port }
    }

    #[test]
    fn plan_skips_already_connected_and_auto_connected() {
        let devices = vec![dev("192.168.1.5:5555", "device"), dev("adb-AAA-xyz._adb-tls-connect._tcp", "device")];
        let services = vec![svc("adb-AAA-xyz", "192.168.1.9", 40000), svc("adb-BBB-xyz", "192.168.1.7", 41000)];
        let known = vec!["192.168.1.5:5555".to_string(), "192.168.1.20:5555".to_string()];
        let (m, k) = reconnect_plan(&devices, &services, &known);
        assert_eq!(m, vec!["192.168.1.7:41000".to_string()]);
        assert_eq!(k, vec!["192.168.1.20:5555".to_string()]);
    }

    #[test]
    fn plan_reconnects_offline_and_prefers_mdns_port_over_known() {
        let devices = vec![dev("192.168.1.5:5555", "offline")];
        let services = vec![svc("adb-X", "192.168.1.5", 43210)];
        let (m, k) = reconnect_plan(&devices, &services, &["192.168.1.5:5555".to_string()]);
        assert_eq!(m, vec!["192.168.1.5:43210".to_string()]);
        assert!(k.is_empty());
    }

    #[test]
    fn hints_cover_main_failures() {
        let h = hints("error: unknown host service", &[], &[], &[], &[]);
        assert!(h.iter().any(|x| x.contains("bản cũ")));
        assert!(h.iter().any(|x| x.contains("tường lửa")));
        let h = hints("mdns daemon version [x]", &[svc("a", "1.1.1.1", 1)], &[], &[], &[("192.168.1.2:5555".into(), false)]);
        assert!(h.iter().any(|x| x.contains("IP tĩnh")));
        let h = hints("mdns daemon version [x]", &[svc("a", "1.1.1.1", 1)], &[], &[], &[]);
        assert_eq!(h, vec!["Không thấy vấn đề rõ ràng.".to_string()]);
    }
}
