//! Bulk label+icon extraction using a tiny dex run through `app_process`
//! (the same technique scrcpy uses). One adb call yields name + rendered PNG for
//! many packages; no APK pulling, no app installation.
//!
//! Wire format (big endian): repeated frames
//!   'I' u16 len + pkg, u16 len + label, u32 len + png, u16 len + versionName, i64 apkBytes, i64 totalBytes
//!   'S' u16 len + pkg, u32 len + text   (scan mode, "key\tvalue\n" lines)
//!   'E' u16 len + pkg, u16 len + message
//!   'Z' end of stream

use crate::{
    adb::{is_safe_token, Adb},
    error::{Error, Result},
};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

static HELPER_DEX: &[u8] = include_bytes!(env!("TK_HELPER_DEX"));
const LOG_PATH: &str = "/data/local/tmp/tk-helper.log";
pub const ICON_SIZE: u32 = 96;

pub fn available() -> bool {
    !HELPER_DEX.is_empty()
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn remote_path() -> String {
    format!("/data/local/tmp/tk-{:016x}.dex", fnv1a(HELPER_DEX))
}

/// Pushes the helper once per content hash (read-only file, as Android 14+ requires).
pub async fn ensure_pushed(adb: &Adb, serial: &str) -> Result<String> {
    if !available() {
        return Err(Error::other("Chưa có helper.dex (xem helper/README.md)"));
    }
    let remote = remote_path();
    let check = adb.shell(serial, &format!("[ -f {remote} ] && echo yes")).await.unwrap_or_default();
    if check.trim() == "yes" {
        return Ok(remote);
    }
    let local = std::env::temp_dir().join(format!("tk-helper-{:016x}.dex", fnv1a(HELPER_DEX)));
    tokio::fs::write(&local, HELPER_DEX).await?;
    let local_s = local.to_string_lossy().to_string();
    let out = adb.run(&["-s", serial, "push", &local_s, &remote]).await?;
    if !out.success {
        return Err(Error::Adb(format!("Không đẩy được helper: {}", out.text())));
    }
    adb.shell(serial, &format!("chmod 444 {remote}")).await?;
    Ok(remote)
}

/// Version and sizes reported next to each icon. A size of -1 means Android would not tell.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    pub version_name: String,
    pub apk_bytes: i64,
    pub total_bytes: i64,
}

#[derive(Debug)]
pub enum Msg {
    Icon { package: String, label: String, png: Vec<u8>, meta: Meta },
    Failed { package: String, message: String },
    Scan { package: String, blob: String },
}

async fn read_str<R: AsyncRead + Unpin>(r: &mut R) -> Result<String> {
    let len = r.read_u16().await? as usize;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Reads frames until 'Z'. Split out so it can be tested without a device.
pub async fn read_frames<R: AsyncRead + Unpin>(r: &mut R, mut on_msg: impl FnMut(Msg)) -> Result<bool> {
    loop {
        let tag = match r.read_u8().await {
            Ok(t) => t,
            Err(_) => return Ok(false), // stream ended without 'Z'
        };
        match tag {
            b'I' => {
                let package = read_str(r).await?;
                let label = read_str(r).await?;
                let len = r.read_u32().await? as usize;
                if len > 4_000_000 {
                    return Err(Error::other("Khung icon quá lớn"));
                }
                let mut png = vec![0u8; len];
                r.read_exact(&mut png).await?;
                let version_name = read_str(r).await?;
                let apk_bytes = r.read_i64().await?;
                let total_bytes = r.read_i64().await?;
                on_msg(Msg::Icon { package, label, png, meta: Meta { version_name, apk_bytes, total_bytes } });
            }
            b'S' => {
                let package = read_str(r).await?;
                let len = r.read_u32().await? as usize;
                if len > 4_000_000 {
                    return Err(Error::other("Khung scan quá lớn"));
                }
                let mut buf = vec![0u8; len];
                r.read_exact(&mut buf).await?;
                on_msg(Msg::Scan { package, blob: String::from_utf8_lossy(&buf).into_owned() });
            }
            b'E' => {
                let package = read_str(r).await?;
                let message = read_str(r).await?;
                on_msg(Msg::Failed { package, message });
            }
            b'Z' => return Ok(true),
            other => return Err(Error::other(format!("Khung dữ liệu lạ: 0x{other:02x}"))),
        }
    }
}

/// Fetches icons+labels for `packages` (chunked to keep the command short).
pub async fn fetch(adb: &Adb, serial: &str, packages: &[String], on_msg: impl FnMut(Msg)) -> Result<()> {
    run(adb, serial, &format!("--size {ICON_SIZE}"), packages, on_msg).await
}

/// Collects scan info (target SDK, permissions, components, launcher, installer...) for `packages`.
pub async fn scan(adb: &Adb, serial: &str, packages: &[String], on_msg: impl FnMut(Msg)) -> Result<()> {
    run(adb, serial, "--scan", packages, on_msg).await
}

fn pkg_of(m: &Msg) -> &str {
    match m {
        Msg::Icon { package, .. } | Msg::Failed { package, .. } | Msg::Scan { package, .. } => package,
    }
}

/// Runs the helper over `names` once. Returns Ok(true) when it finished ('Z'), Ok(false) when the
/// process died; `seen` receives every package that produced a frame before that.
async fn run_once(
    adb: &Adb,
    serial: &str,
    remote: &str,
    flags: &str,
    names: &[&str],
    seen: &mut std::collections::HashSet<String>,
    on_msg: &mut impl FnMut(Msg),
) -> Result<bool> {
    let cmd = format!("CLASSPATH={remote} app_process /system/bin tk.Helper {flags} {} 2>{LOG_PATH}", names.join(" "));
    let mut child = adb.spawn_piped(&["-s", serial, "exec-out", &cmd])?;
    let mut stdout = child.stdout.take().ok_or_else(|| Error::other("no stdout"))?;
    let res = tokio::time::timeout(
        Duration::from_secs(120),
        read_frames(&mut stdout, |m| {
            seen.insert(pkg_of(&m).to_string());
            on_msg(m)
        }),
    )
    .await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    res.map_err(|_| Error::Timeout)?
}

/// One bad app (the helper can abort natively while drawing an icon) must not cost the whole
/// batch: when the process dies, the first package without a frame is the culprit. It is retried
/// label-only (name without icon) and the rest continues in a fresh process.
async fn run(
    adb: &Adb,
    serial: &str,
    flags: &str,
    packages: &[String],
    mut on_msg: impl FnMut(Msg),
) -> Result<()> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let remote = ensure_pushed(adb, serial).await?;
    let icon_mode = !flags.contains("--scan");
    let mut crashes = 0;
    for chunk in packages.chunks(250) {
        let mut todo: Vec<&str> = chunk.iter().filter(|p| is_safe_token(p)).map(|s| s.as_str()).collect();
        while !todo.is_empty() {
            let mut seen = std::collections::HashSet::new();
            let finished = run_once(adb, serial, &remote, flags, &todo, &mut seen, &mut on_msg).await?;
            if finished {
                break;
            }
            crashes += 1;
            let Some(pos) = todo.iter().position(|p| !seen.contains(*p)) else { break };
            let culprit = todo[pos];
            if crashes > 40 {
                let log = adb.shell(serial, &format!("tail -n 15 {LOG_PATH}")).await.unwrap_or_default();
                return Err(Error::Adb(format!("Helper dừng đột ngột. Nhật ký thiết bị:\n{}", log.trim())));
            }
            let mut got = false;
            if icon_mode {
                let mut s2 = std::collections::HashSet::new();
                let ok = run_once(adb, serial, &remote, "--labels", &[culprit], &mut s2, &mut on_msg).await.unwrap_or(false);
                got = ok && !s2.is_empty();
            }
            if !got {
                on_msg(Msg::Failed { package: culprit.to_string(), message: "helper crashed".into() });
            }
            todo = todo[pos + 1..].to_vec();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_i(pkg: &str, label: &str, png: &[u8]) -> Vec<u8> {
        let mut v = vec![b'I'];
        v.extend((pkg.len() as u16).to_be_bytes());
        v.extend(pkg.as_bytes());
        v.extend((label.len() as u16).to_be_bytes());
        v.extend(label.as_bytes());
        v.extend((png.len() as u32).to_be_bytes());
        v.extend(png);
        v.extend(3u16.to_be_bytes());
        v.extend(b"1.2");
        v.extend(1000i64.to_be_bytes());
        v.extend((-1i64).to_be_bytes());
        v
    }

    #[tokio::test]
    async fn decodes_frames() {
        let mut data = frame_i("com.a", "Ứng dụng 😀", b"\x89PNGxx");
        data.push(b'E');
        data.extend(5u16.to_be_bytes());
        data.extend(b"com.b");
        data.extend(4u16.to_be_bytes());
        data.extend(b"nope");
        data.push(b'Z');
        let mut got = Vec::new();
        let done = read_frames(&mut &data[..], |m| got.push(m)).await.unwrap();
        assert!(done);
        assert_eq!(got.len(), 2);
        match &got[0] {
            Msg::Icon { package, label, png, meta } => {
                assert_eq!(*meta, Meta { version_name: "1.2".into(), apk_bytes: 1000, total_bytes: -1 });
                assert_eq!(package, "com.a");
                assert_eq!(label, "Ứng dụng 😀");
                assert_eq!(png, b"\x89PNGxx");
            }
            _ => panic!(),
        }
    }

    #[tokio::test]
    async fn decodes_scan_frame() {
        let blob = "label\tFoo\ntargetSdk\t19\n";
        let mut data = vec![b'S'];
        data.extend(5u16.to_be_bytes());
        data.extend(b"com.a");
        data.extend((blob.len() as u32).to_be_bytes());
        data.extend(blob.as_bytes());
        data.push(b'Z');
        let mut got = Vec::new();
        assert!(read_frames(&mut &data[..], |m| got.push(m)).await.unwrap());
        match &got[0] {
            Msg::Scan { package, blob: b } => {
                assert_eq!(package, "com.a");
                assert!(b.contains("targetSdk\t19"));
            }
            _ => panic!(),
        }
    }

    #[tokio::test]
    async fn truncated_stream_reports_unfinished() {
        let mut data = frame_i("com.a", "A", b"p");
        data.truncate(data.len());
        let done = read_frames(&mut &data[..], |_| {}).await.unwrap();
        assert!(!done);
    }
}
